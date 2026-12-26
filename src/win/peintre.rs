//! Dessine une interface dans une fenêtre transparente : la carte graphique pose les formes préparées par egui.
use anyhow::{anyhow, Context, Result};
use eframe::egui::{epaint, ClippedPrimitive, TextureId, TexturesDelta};
use std::collections::HashMap;
use windows::core::{s, Interface, PCSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;

/// Une forme de cette « image » n'ajoute rien : elle efface, et laisse voir ce qu'il y a derrière la fenêtre.
pub const HOLE: TextureId = TextureId::User(1);

/// Les couleurs d'egui sont déjà multipliées par leur transparence, et se mélangent telles quelles.
const CODE: &str = r#"
cbuffer C : register(b0) { float2 size; float2 unused; };
struct V { float4 p : SV_Position; float2 t : TEXCOORD; float4 c : COLOR; };
V vs(float2 p : POSITION, float2 t : TEXCOORD, float4 c : COLOR) { V v; v.p = float4(p.x / size.x * 2 - 1, 1 - p.y / size.y * 2, 0, 1); v.t = t; v.c = c; return v; }
Texture2D i : register(t0); SamplerState s : register(s0);
float4 fs(V v) : SV_Target { return i.Sample(s, v.t) * v.c; }
"#;

fn compile(entry: PCSTR, kind: PCSTR) -> Result<Vec<u8>> {
    let (mut done, mut wrong) = (None, None);
    unsafe {
        let read = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        D3DCompile(CODE.as_ptr() as *const _, CODE.len(), None, None, None, entry, kind, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut done, Some(&mut wrong)).map_err(|e| anyhow!("{e} {}", wrong.map(|w| String::from_utf8_lossy(&read(&w)).to_string()).unwrap_or_default()))?;
        Ok(read(&done.context("programme vide")?))
    }
}

struct Image {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    /// Avec des versions plus petites, pour rester nette quand elle est réduite.
    mips: bool,
}

pub struct Canvas {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: IDXGISwapChain2,
    ready: HANDLE,
    view: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    /// Ce qui relie l'image à la fenêtre : à garder en vie.
    _screen: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
    vertices: (Option<ID3D11Buffer>, usize),
    indices: (Option<ID3D11Buffer>, usize),
    numbers: ID3D11Buffer,
    images: HashMap<TextureId, Image>,
    /// Poser une forme, ou l'effacer.
    blends: [Option<ID3D11BlendState>; 2],
}

impl Canvas {
    pub fn new(window: HWND, (w, h): (u32, u32)) -> Result<Canvas> {
        let make = |kind| -> Result<(ID3D11Device, ID3D11DeviceContext)> {
            let (mut d, mut c) = (None, None);
            unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut c))? };
            Ok((d.context("carte graphique absente")?, c.context("carte graphique absente")?))
        };
        let (device, ctx) = make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?;
        unsafe {
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(8),
                Height: h.max(8),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let swap: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&device, &d, None)?.cast()?;
            swap.SetMaximumFrameLatency(1)?;
            let ready = swap.GetFrameLatencyWaitableObject();
            let screen: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = screen.CreateTargetForHwnd(window, true)?;
            let visual = screen.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            screen.Commit()?;

            let (vs, fs) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("fs"), s!("ps_5_0"))?);
            let (mut v, mut f, mut layout, mut numbers, mut blend, mut erase, mut raster, mut linear) = (None, None, None, None, None, None, None, None);
            device.CreateVertexShader(&vs, None, Some(&mut v))?;
            device.CreatePixelShader(&fs, None, Some(&mut f))?;
            let one = |name: PCSTR, format, at| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: 0, Format: format, InputSlot: 0, AlignedByteOffset: at, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 };
            let at = |o: usize| o as u32;
            use epaint::Vertex;
            let parts = [
                one(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, at(std::mem::offset_of!(Vertex, pos))),
                one(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, at(std::mem::offset_of!(Vertex, uv))),
                one(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, at(std::mem::offset_of!(Vertex, color))),
            ];
            device.CreateInputLayout(&parts, &vs, Some(&mut layout))?;
            let d = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            device.CreateBuffer(&d, None, Some(&mut numbers))?;
            let mut d = D3D11_BLEND_DESC::default();
            d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&d, Some(&mut blend))?;
            (d.RenderTarget[0].SrcBlend, d.RenderTarget[0].SrcBlendAlpha) = (D3D11_BLEND_ZERO, D3D11_BLEND_ZERO);
            device.CreateBlendState(&d, Some(&mut erase))?;
            let d = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() };
            device.CreateRasterizerState(&d, Some(&mut raster))?;
            let d = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MipLODBias: -0.4, MaxLOD: f32::MAX, ..Default::default() };
            device.CreateSamplerState(&d, Some(&mut linear))?;
            let numbers = numbers.context("réglage absent")?;
            // Un seul programme sert à tout : il reste en place une fois pour toutes.
            ctx.IASetInputLayout(layout.as_ref());
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(v.as_ref(), None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(numbers.clone())]));
            ctx.PSSetShader(f.as_ref(), None);
            ctx.PSSetSamplers(0, Some(&[linear]));
            ctx.RSSetState(raster.as_ref());
            ctx.OMSetBlendState(blend.as_ref(), None, u32::MAX);
            Ok(Canvas { device, ctx, swap, ready, view: None, size: (w.max(8), h.max(8)), _screen: (screen, target, visual), vertices: (None, 0), indices: (None, 0), numbers, images: HashMap::new(), blends: [blend, erase] })
        }
    }

    pub fn resize(&mut self, (w, h): (u32, u32)) -> Result<()> {
        if self.size != (w, h) {
            self.view = None;
            unsafe {
                self.ctx.OMSetRenderTargets(None, None);
                // L'ancienne image doit vraiment être lâchée avant d'en changer la taille.
                self.ctx.Flush();
                self.swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT)?;
            }
            self.size = (w, h);
        }
        Ok(())
    }

    /// Signale que l'image d'avant est partie vers l'écran : la suivante montrera ainsi la souris au plus juste.
    pub fn signal(&self) -> HANDLE {
        self.ready
    }
    /// Attend ce signal, mais pas plus longtemps que ça. `true` : il est venu.
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.ready, ms) == WAIT_OBJECT_0 }
    }

    fn image(&mut self, id: TextureId, d: &epaint::ImageDelta) -> Result<()> {
        let epaint::ImageData::Color(i) = &d.image;
        let [w, h] = i.resolution().map(|v| v as u32);
        // Rouge, vert, bleu, transparence : c'est ainsi qu'une couleur est rangée.
        let px = i.pixels().as_ptr() as *const core::ffi::c_void;
        unsafe {
            if let Some([x, y]) = d.pos {
                let Some(t) = self.images.get(&id) else { return Ok(()) };
                let b = D3D11_BOX { left: x as u32, top: y as u32, front: 0, right: x as u32 + w, bottom: y as u32 + h, back: 1 };
                self.ctx.UpdateSubresource(&t.texture, 0, Some(&b), px, w * 4, 0);
                if t.mips {
                    self.ctx.GenerateMips(&t.view);
                }
                return Ok(());
            }
            let mips = d.options.mipmap_mode.is_some();
            let d = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: if mips { 0 } else { 1 },
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if mips { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32,
                CPUAccessFlags: 0,
                MiscFlags: if mips { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
            };
            let (mut t, mut v) = (None, None);
            self.device.CreateTexture2D(&d, None, Some(&mut t))?;
            let texture = t.context("image absente")?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut v))?;
            let view = v.context("image absente")?;
            self.ctx.UpdateSubresource(&texture, 0, None, px, w * 4, 0);
            if mips {
                self.ctx.GenerateMips(&view);
            }
            self.images.insert(id, Image { texture, view, mips });
        }
        Ok(())
    }

    /// Copie ces données dans une mémoire de la carte, agrandie s'il le faut.
    fn fill(&self, to: &mut (Option<ID3D11Buffer>, usize), kind: D3D11_BIND_FLAG, parts: &[&[u8]]) -> Result<()> {
        let all: usize = parts.iter().map(|p| p.len()).sum();
        unsafe {
            if to.1 < all || to.0.is_none() {
                to.1 = (all * 3 / 2).max(64 * 1024);
                let d = D3D11_BUFFER_DESC { ByteWidth: to.1 as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: kind.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() };
                to.0 = None;
                self.device.CreateBuffer(&d, None, Some(&mut to.0))?;
            }
            let b = to.0.as_ref().context("mémoire absente")?;
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            let mut at = m.pData as *mut u8;
            for p in parts {
                std::ptr::copy_nonoverlapping(p.as_ptr(), at, p.len());
                at = at.add(p.len());
            }
            self.ctx.Unmap(b, 0);
        }
        Ok(())
    }

    /// Montre ces formes. `scale` : pixels par point.
    pub fn paint(&mut self, shapes: &[ClippedPrimitive], change: &TexturesDelta, scale: f32) -> Result<()> {
        for (id, all) in &change.set {
            for d in all {
                self.image(*id, d)?;
            }
        }
        let meshes: Vec<(&ClippedPrimitive, &epaint::Mesh)> = shapes.iter().filter_map(|s| if let epaint::Primitive::Mesh(m) = &s.primitive { Some((s, m)) } else { None }).filter(|(_, m)| !m.indices.is_empty()).collect();
        // Les points et leurs numéros, à la suite les uns des autres.
        fn raw<T>(v: &[T]) -> &[u8] {
            unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
        }
        let (mut v, mut i) = (std::mem::take(&mut self.vertices), std::mem::take(&mut self.indices));
        let filled = self.fill(&mut v, D3D11_BIND_VERTEX_BUFFER, &meshes.iter().map(|(_, m)| raw(&m.vertices)).collect::<Vec<_>>()).and_then(|_| self.fill(&mut i, D3D11_BIND_INDEX_BUFFER, &meshes.iter().map(|(_, m)| raw(&m.indices)).collect::<Vec<_>>()));
        (self.vertices, self.indices) = (v, i);
        filled?;
        let (w, h) = self.size;
        unsafe {
            if self.view.is_none() {
                let b: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.device.CreateRenderTargetView(&b, None, Some(&mut self.view))?;
            }
            let view = self.view.as_ref().context("image absente")?;
            self.ctx.ClearRenderTargetView(view, &[0.0; 4]);
            self.ctx.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            let numbers = [w as f32 / scale, h as f32 / scale, 0.0, 0.0f32];
            self.ctx.UpdateSubresource(&self.numbers, 0, None, numbers.as_ptr() as *const _, 0, 0);
            self.ctx.IASetVertexBuffers(0, 1, Some(&self.vertices.0), Some(&(std::mem::size_of::<epaint::Vertex>() as u32)), Some(&0));
            self.ctx.IASetIndexBuffer(self.indices.0.as_ref(), DXGI_FORMAT_R32_UINT, 0);
            let (mut from, mut base, mut erasing) = (0u32, 0i32, false);
            for (s, m) in meshes {
                let c = s.clip_rect;
                let to = |v: f32, most: u32| ((v * scale).round() as i32).clamp(0, most as i32);
                let r = RECT { left: to(c.min.x, w), top: to(c.min.y, h), right: to(c.max.x, w), bottom: to(c.max.y, h) };
                // Un trou n'a pas d'image : le premier point de celle des lettres est tout blanc.
                let hole = m.texture_id == HOLE;
                let image = if hole { TextureId::default() } else { m.texture_id };
                if hole != std::mem::replace(&mut erasing, hole) {
                    self.ctx.OMSetBlendState(self.blends[hole as usize].as_ref(), None, u32::MAX);
                }
                if let (true, Some(t)) = (r.right > r.left && r.bottom > r.top, self.images.get(&image)) {
                    self.ctx.RSSetScissorRects(Some(&[r]));
                    self.ctx.PSSetShaderResources(0, Some(&[Some(t.view.clone())]));
                    self.ctx.DrawIndexed(m.indices.len() as u32, from, base);
                }
                from += m.indices.len() as u32;
                base += m.vertices.len() as i32;
            }
            if erasing {
                self.ctx.OMSetBlendState(self.blends[0].as_ref(), None, u32::MAX);
            }
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        for id in &change.free {
            self.images.remove(id);
        }
        Ok(())
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.ready);
        }
    }
}
