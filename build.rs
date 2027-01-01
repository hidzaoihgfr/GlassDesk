//! Prépare les scènes pour la carte graphique, les parties qui habillent la barre des tâches et les dossiers, et l'icône.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(barre, dossiers)");
    for p in ["build.rs", "scenes", "icone/glassdesk.ico", "barre/barre.dll", "dossiers/dossiers.dll"] {
        println!("cargo:rerun-if-changed={p}");
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    // Compilées juste avant, à part : c'est l'explorateur de Windows qui les charge, pas GlassDesk.
    for p in ["barre", "dossiers"] {
        if Path::new(&format!("{p}/{p}.dll")).exists() {
            println!("cargo:rustc-cfg={p}");
        }
    }
    if windows {
        scenes(&out);
        let mut r = winresource::WindowsResource::new();
        r.set_icon("icone/glassdesk.ico").set_language(0x040c);
        for (k, v) in [("ProductName", "GlassDesk"), ("FileDescription", "GlassDesk"), ("OriginalFilename", "GlassDesk.exe"), ("LegalCopyright", "")] {
            r.set(k, v);
        }
        if let Err(e) = r.compile() {
            println!("cargo:warning=icône absente : {e}");
        }
    }
}

/// Chaque scène, écrite une seule fois en WGSL, est traduite pour Direct3D puis compilée.
fn scenes(out: &Path) {
    let common = std::fs::read_to_string("scenes/commun.wgsl").unwrap();
    for f in std::fs::read_dir("scenes").unwrap() {
        let f = f.unwrap().path();
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        if name == "commun" || f.extension().is_none_or(|e| e != "wgsl") {
            continue;
        }
        let text = format!("{common}\n{}", std::fs::read_to_string(&f).unwrap());
        let m = naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{name} : {}", e.emit_to_string(&text)));
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&m).unwrap_or_else(|e| panic!("{name} : {}", e.emit_to_string(&text)));
        let mut hlsl = String::new();
        let o = naga::back::hlsl::Options { shader_model: naga::back::hlsl::ShaderModel::V5_0, fake_missing_bindings: true, ..Default::default() };
        naga::back::hlsl::Writer::new(&mut hlsl, &o, &Default::default()).write(&m, &info, None).unwrap();
        std::fs::write(out.join(format!("{name}.fs")), compile(&name, &hlsl, "fs", "ps_5_0")).unwrap();
        std::fs::write(out.join("scene.vs"), compile(&name, &hlsl, "vs", "vs_5_0")).unwrap();
    }
}

#[cfg(windows)]
fn compile(name: &str, code: &str, entry: &str, kind: &str) -> Vec<u8> {
    use windows::core::PCSTR;
    use windows::Win32::Graphics::Direct3D::Fxc::*;
    let (entry, kind) = (format!("{entry}\0"), format!("{kind}\0"));
    let (mut done, mut wrong) = (None, None);
    let start = std::time::Instant::now();
    unsafe {
        let r = D3DCompile(code.as_ptr() as *const _, code.len(), None, None, None, PCSTR(entry.as_ptr()), PCSTR(kind.as_ptr()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut done, Some(&mut wrong));
        let read = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        if r.is_err() {
            panic!("{name} : {}", wrong.map(|w| String::from_utf8_lossy(&read(&w)).to_string()).unwrap_or_default());
        }
        println!("cargo:warning={name} {} : {} ms", entry.trim_end_matches('\0'), start.elapsed().as_millis());
        read(&done.unwrap())
    }
}
/// Depuis une autre machine, on vérifie seulement que tout se tient.
#[cfg(not(windows))]
fn compile(_: &str, _: &str, _: &str, _: &str) -> Vec<u8> {
    vec![]
}
