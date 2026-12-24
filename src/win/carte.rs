//! La carte graphique : création, textures, et les deux façons de dessiner un écran entier (une scène, ou une image).
use anyhow::{anyhow, Context, Result};
use windows::core::{s, Interface, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// Une image sur la carte graphique, prête à être montrée.
#[derive(Clone)]
pub struct Layer {
    pub texture: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    pub size: (u32, u32),
}

/// Ce qu'une scène reçoit : voir `scenes/commun.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Moment {
    pub size: [f32; 2],
    pub time: f32,
    pub _a: f32,
    pub mouse: [f32; 2],
    pub _b: [f32; 2],
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    pub name: String,
    scene: ID3D11VertexShader,
    quad: ID3D11VertexShader,
    mix: ID3D11PixelShader,
    linear: ID3D11SamplerState,
    numbers: ID3D11Buffer,
    end: ID3D11Query,
    /// Pas de vraie carte graphique : le processeur dessine à sa place.
    pub soft: bool,
}

/// L'image nouvelle par-dessus l'ancienne, chacune agrandie pour couvrir l'écran.
const MIX: &str = r#"
struct V { float4 p : SV_Position; float2 t : TEXCOORD; };
Texture2D a : register(t0); Texture2D b : register(t1); SamplerState s : register(s0);
cbuffer C : register(b0) { float4 ua; float4 ub; float k; float3 unused; };
V vs(uint i : SV_VertexID) { V v; v.t = float2((i << 1) & 2, i & 2); v.p = float4(v.t.x * 2 - 1, 1 - v.t.y * 2, 0, 1); return v; }
float4 fs(V v) : SV_Target {
    float3 x = a.Sample(s, v.t * ua.xy + ua.zw).rgb;
    float3 y = b.Sample(s, v.t * ub.xy + ub.zw).rgb;
    return float4(lerp(y, x, k), 1);
}
"#;

fn compile(entry: PCSTR, kind: PCSTR) -> Result<Vec<u8>> {
    let (mut done, mut wrong) = (None, None);
    unsafe {
        let read = |b: &ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        D3DCompile(MIX.as_ptr() as *const _, MIX.len(), None, None, None, entry, kind, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut done, Some(&mut wrong)).map_err(|e| anyhow!("{e} {}", wrong.map(|w| String::from_utf8_lossy(&read(&w)).to_string()).unwrap_or_default()))?;
        Ok(read(&done.context("programme vide")?))
    }
}

/// Partie d'une image à montrer pour couvrir un écran sans la déformer.
fn cover(image: (u32, u32), screen: (u32, u32)) -> [f32; 4] {
    let (i, s) = (image.0.max(1) as f32 / image.1.max(1) as f32, screen.0.max(1) as f32 / screen.1.max(1) as f32);
    let (x, y) = if i > s { (s / i, 1.0) } else { (1.0, i / s) };
    [x, y, (1.0 - x) / 2.0, (1.0 - y) / 2.0]
}

impl Gpu {
    pub fn new() -> Result<Gpu> {
        let make = |kind, flags| -> Result<(ID3D11Device, ID3D11DeviceContext)> {
            let (mut d, mut c) = (None, None);
            unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | flags, Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut c))? };
            Ok((d.context("carte graphique absente")?, c.context("carte graphique absente")?))
        };
        let none = D3D11_CREATE_DEVICE_FLAG(0);
        let (device, ctx) = make(D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
            .or_else(|_| make(D3D_DRIVER_TYPE_HARDWARE, none))
            .or_else(|_| make(D3D_DRIVER_TYPE_WARP, none))
            .context("la carte graphique n'a pas pu être utilisée")?;
        unsafe {
            // Le lecteur vidéo de Windows s'en sert aussi, depuis ses propres fils.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = device.cast()?;
            // Un jeu, ou n'importe quelle autre application, passe toujours devant le fond d'écran.
            let _ = dxgi.SetGPUThreadPriority(-7);
            let adapter = dxgi.GetAdapter()?;
            let (q, m) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("fs"), s!("ps_5_0"))?);
            let (mut scene, mut quad, mut mix, mut linear, mut numbers) = (None, None, None, None, None);
            device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/scene.vs")), None, Some(&mut scene))?;
            device.CreateVertexShader(&q, None, Some(&mut quad))?;
            device.CreatePixelShader(&m, None, Some(&mut mix))?;
            let d = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MaxLOD: f32::MAX, ..Default::default() };
            device.CreateSamplerState(&d, Some(&mut linear))?;
            let d = D3D11_BUFFER_DESC { ByteWidth: 48, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            device.CreateBuffer(&d, None, Some(&mut numbers))?;
            let mut end = None;
            device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut end))?;
            let about = adapter.GetDesc()?;
            Ok(Gpu {
                factory: adapter.GetParent()?,
                name: super::text(&about.Description),
                // Le dessin par le processeur se présente toujours sous ce numéro.
                soft: about.VendorId == 0x1414 && about.DeviceId == 0x8c,
                end: end.context("repère absent")?,
                scene: scene.context("programme absent")?,
                quad: quad.context("programme absent")?,
                mix: mix.context("programme absent")?,
                linear: linear.context("réglage absent")?,
                numbers: numbers.context("réglage absent")?,
                device,
                ctx,
            })
        }
    }

    /// La carte répond-elle encore ? Une mise à jour de son pilote la fait disparaître.
    pub fn is_alive(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason() }.is_ok()
    }

    /// Marque la fin de ce qui vient d'être demandé.
    pub fn mark(&self) {
        unsafe {
            self.ctx.End(&self.end);
            self.ctx.Flush();
        }
    }
    /// Tout ce qui précède la marque est-il dessiné ? Répond tout de suite.
    pub fn passed(&self) -> bool {
        let mut done = windows::core::BOOL(0);
        unsafe {
            let _ = self.ctx.GetData(&self.end, Some(&mut done as *mut _ as *mut _), 4, 0);
        }
        done.as_bool()
    }

    pub fn layer(&self, w: u32, h: u32, pixels: Option<&[u8]>) -> Result<Layer> {
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: FORMAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, CPUAccessFlags: 0, MiscFlags: 0 };
        let first = pixels.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as *const _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        let (mut t, mut v) = (None, None);
        unsafe {
            self.device.CreateTexture2D(&d, first.as_ref().map(|f| f as *const _), Some(&mut t))?;
            let texture = t.context("texture absente")?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut v))?;
            Ok(Layer { texture, view: v.context("vue absente")?, size: (w, h) })
        }
    }

    /// Remplace les points d'une image. Ordre : bleu, vert, rouge, transparence.
    pub fn update(&self, l: &Layer, pixels: &[u8]) {
        if pixels.len() == (l.size.0 * l.size.1 * 4) as usize {
            unsafe { self.ctx.UpdateSubresource(&l.texture, 0, None, pixels.as_ptr() as *const _, l.size.0 * 4, 0) };
        }
    }

    pub fn target(&self, t: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let mut v = None;
        unsafe { self.device.CreateRenderTargetView(t, None, Some(&mut v))? };
        v.context("vue absente")
    }

    /// Texture que le processeur peut lire.
    pub fn readable(&self, w: u32, h: u32) -> Result<ID3D11Texture2D> {
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: FORMAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0 };
        let mut t = None;
        unsafe { self.device.CreateTexture2D(&d, None, Some(&mut t))? };
        t.context("texture absente")
    }

    /// Lit une image copiée plus tôt. Rouge, vert, bleu, transparence.
    pub fn read(&self, through: &ID3D11Texture2D, size: (u32, u32)) -> Result<Vec<u8>> {
        let (w, h) = (size.0 as usize, size.1 as usize);
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(through, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut v = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                let line = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
                v.extend(line.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]));
            }
            self.ctx.Unmap(through, 0);
            Ok(v)
        }
    }

    pub fn program(&self, code: &[u8]) -> Result<ID3D11PixelShader> {
        let mut p = None;
        unsafe { self.device.CreatePixelShader(code, None, Some(&mut p))? };
        p.context("programme absent")
    }

    /// Lie une fenêtre à la carte. L'échange d'images le plus moderne ne passe pas toujours sous les icônes du bureau :
    /// Windows recopie donc chaque image, ce qui marche partout.
    pub fn chain(&self, window: HWND, w: u32, h: u32) -> Result<IDXGISwapChain1> {
        let d = DXGI_SWAP_CHAIN_DESC1 { Width: w, Height: h, Format: FORMAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 1, SwapEffect: DXGI_SWAP_EFFECT_DISCARD, ..Default::default() };
        unsafe {
            let c = self.factory.CreateSwapChainForHwnd(&self.device, window, &d, None, None)?;
            let _ = self.factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            Ok(c)
        }
    }

    unsafe fn begin(&self, to: &ID3D11RenderTargetView, size: (u32, u32), numbers: &[u8]) {
        let c = &self.ctx;
        let mut all = [0u8; 48];
        all[..numbers.len()].copy_from_slice(numbers);
        c.UpdateSubresource(&self.numbers, 0, None, all.as_ptr() as *const _, 0, 0);
        c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
        c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
    }

    pub fn draw_scene(&self, program: &ID3D11PixelShader, to: &ID3D11RenderTargetView, m: Moment) {
        unsafe {
            self.begin(to, (m.size[0] as u32, m.size[1] as u32), bytemuck::bytes_of(&m));
            self.ctx.VSSetShader(&self.scene, None);
            self.ctx.PSSetShader(program, None);
            self.ctx.Draw(3, 0);
        }
    }

    /// Montre `new`, en fondu depuis `old` : `k` va de 0 à 1.
    pub fn draw_images(&self, new: &Layer, old: Option<&Layer>, k: f32, to: &ID3D11RenderTargetView, size: (u32, u32)) {
        let (a, b) = (cover(new.size, size), cover(old.unwrap_or(new).size, size));
        let n: [f32; 12] = [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], k, 0.0, 0.0, 0.0];
        unsafe {
            self.begin(to, size, bytemuck::bytes_of(&n));
            let c = &self.ctx;
            c.VSSetShader(&self.quad, None);
            c.PSSetShader(&self.mix, None);
            c.PSSetSamplers(0, Some(&[Some(self.linear.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(new.view.clone()), Some(old.unwrap_or(new).view.clone())]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cover;

    #[test]
    fn covers_without_stretching() {
        // Vidéo large sur écran 16/9 : les côtés sont coupés, jamais écrasés.
        let c = cover((2560, 1080), (1920, 1080));
        assert!((c[0] - 0.75).abs() < 0.001 && c[1] == 1.0 && (c[2] - 0.125).abs() < 0.001);
        let c = cover((1080, 1920), (1920, 1080));
        assert!(c[0] == 1.0 && (c[1] - 0.316).abs() < 0.001);
        assert_eq!(cover((1920, 1080), (3840, 2160)), [1.0, 1.0, 0.0, 0.0]);
    }
}
