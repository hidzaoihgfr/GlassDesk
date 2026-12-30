//! Les applications installées : leurs noms, leurs images, celles qui ont servi en dernier, et celles que le menu de
//! Windows avait épinglées. Tout reste sur ce PC.
use super::{text, wide};
use crate::menu::partout::is_program;
use crate::menu::{is_path, recherche::plain, reglages, App};
use anyhow::{bail, Context, Result};
use eframe::egui::{Color32, ColorImage};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Côté des images, en pixels : assez pour rester nettes sur un écran très fin.
const SIDE: i32 = 96;

pub struct Found {
    pub id: String,
    pub name: String,
    /// Le programme qu'elle ouvre, quand Windows le dit.
    pub target: Option<String>,
    item: IShellItem,
}
impl Found {
    pub fn app(&self) -> App {
        App::new(self.id.clone(), self.name.clone(), None)
    }

    /// Son image, telle que Windows la montre.
    pub fn icon(&self) -> Option<ColorImage> {
        icon_of(&self.item)
    }
}

/// L'image de ce que l'explorateur montre : une application, un programme.
pub fn icon_of(i: &IShellItem) -> Option<ColorImage> {
    // Une vieille icône n'existe qu'en petit : en grand, Windows l'entoure d'un cadre.
    image(i, SIDE).filter(|i| !is_framed(i)).or_else(|| image(i, 48)).or_else(|| image(i, 32))
}
fn image(item: &IShellItem, side: i32) -> Option<ColorImage> {
    unsafe {
        let b = item.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY | SIIGBF_SCALEUP).ok()?;
        let i = pixels(b, true);
        let _ = DeleteObject(b.into());
        i
    }
}
/// Les points d'une image de Windows. `multiplied` : ses couleurs le sont déjà par leur transparence.
pub fn pixels(b: HBITMAP, multiplied: bool) -> Option<ColorImage> {
    unsafe {
        let mut about = BITMAP::default();
        GetObjectW(b.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut about as *mut _ as *mut _));
        let (w, h) = (about.bmWidth.clamp(0, 512), about.bmHeight.abs().clamp(0, 512));
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let dc = GetDC(None);
        let lines = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 || w == 0 {
            return None;
        }
        // Une vieille image ne dit rien de sa transparence : elle est pleine.
        let solid = px.chunks_exact(4).all(|p| p[3] == 0);
        let one = |p: &[u8]| if solid { Color32::from_rgb(p[2], p[1], p[0]) } else if multiplied { Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3]) } else { Color32::from_rgba_unmultiplied(p[2], p[1], p[0], p[3]) };
        Some(ColorImage::new([w as usize, h as usize], px.chunks_exact(4).map(one).collect()))
    }
}

/// Un trait fin tout autour, et du vide juste derrière.
fn is_framed(i: &ColorImage) -> bool {
    let [w, h] = i.resolution();
    if w < 24 || h < 24 {
        return false;
    }
    let ring = |d: usize| (d..w - d).flat_map(move |x| [(x, d), (x, h - 1 - d)]).chain((d..h - d).flat_map(move |y| [(d, y), (w - 1 - d, y)])).map(|(x, y)| i.pixels()[y * w + x].a());
    let filled = |d: usize| ring(d).filter(|a| *a > 40).count() * 10 > ring(d).count() * 9;
    // Le trait est tout au bord, ou presque.
    (0..4).any(filled) && ring(7).filter(|a| *a < 20).count() * 10 > ring(7).count() * 9
}

fn name_of(i: &IShellItem, kind: SIGDN) -> String {
    unsafe {
        let Ok(p) = i.GetDisplayName(kind) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Toutes celles du menu de Windows, par ordre alphabétique.
pub fn all() -> Result<Vec<Found>> {
    let mut v: Vec<Found> = vec![];
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            if list.Next(&mut one, None).is_err() {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (id, name) = (name_of(&item, SIGDN_PARENTRELATIVEPARSING), name_of(&item, SIGDN_NORMALDISPLAY));
            if !id.is_empty() && !name.trim().is_empty() && !v.iter().any(|f| f.id == id) {
                let target = item.cast::<IShellItem2>().and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath)).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                });
                v.push(Found { id, name, target: target.filter(|t| is_path(t)), item });
            }
        }
    }
    if v.is_empty() {
        bail!("aucune application trouvée");
    }
    v.sort_by_cached_key(|f| (plain(&f.name), f.id.clone()));
    Ok(v)
}

/// Ouvre une application par son nom pour Windows. `admin` : Windows demandera confirmation.
pub fn launch(id: &str, admin: bool) -> bool {
    // Un logiciel posé dans un dossier cherche souvent ses fichiers à côté de lui : c'est de là qu'il part.
    let from = is_path(id).then(|| Path::new(id).parent().map(HSTRING::from)).flatten().unwrap_or_default();
    let plain = is_path(id) || id.starts_with("https://") || reglages::name(id).is_some();
    let what = HSTRING::from(if plain { id.to_string() } else { format!("shell:AppsFolder\\{id}") });
    let run = |verb: PCWSTR| unsafe { ShellExecuteW(None, verb, &what, None, &from, SW_SHOWNORMAL).0 as isize };
    // Sans rien préciser, c'est un double-clic : un document s'ouvre avec son application, un dossier dans l'explorateur.
    let n = run(if admin { w!("runas") } else if plain { PCWSTR::null() } else { w!("open") });
    if is_path(id) && [SE_ERR_NOASSOC, SE_ERR_ASSOCINCOMPLETE].contains(&(n as u32)) {
        // Rien ne sait ouvrir ce genre de fichier : Windows demande avec quoi.
        return run(w!("openas")) > 32;
    }
    n > 32
}

/// Montre ce fichier dans son dossier.
pub fn show(path: &str) {
    if let Err(e) = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn() {
        crate::journal!("montrer un fichier : {e}");
    }
}

/// « {6D809377-…}\\Outil\\outil.exe » : Windows note certains dossiers par leur numéro.
fn unfold(name: &str) -> String {
    let full = || {
        let (id, rest) = name.strip_prefix('{')?.split_once('}')?;
        let d = super::partout::folder(&GUID::try_from(id).ok()?)?;
        Some(format!("{}{rest}", d.display()))
    };
    full().unwrap_or_else(|| name.to_string())
}
/// Un logiciel que la personne a ouvert elle-même, sans que Windows en fasse une application.
fn is_own(path: &str) -> bool {
    let low = path.to_lowercase();
    let stem = plain(crate::menu::partout::shown(low.rsplit('\\').next().unwrap_or(&low)));
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    is_path(path) && is_program(path) && !low.ends_with(".lnk") && !low.starts_with(&windows) && !low.contains("\\temp\\") && !crate::menu::partout::is_servant(&stem) && stem != "glassdesk"
}

/// Ce que Windows note déjà lui-même : la dernière fois que chaque application a servi, en secondes depuis 1970.
/// Un logiciel qu'il ne connaît pas y est par son chemin : il a pu être effacé depuis.
pub fn recent(all: &[App]) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = vec![];
    // La première liste compte les programmes, la seconde les raccourcis.
    for id in ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"] {
        unsafe {
            let mut k = HKEY::default();
            let path = wide(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{id}\\Count"));
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, KEY_READ, &mut k).is_err() {
                continue;
            }
            for i in 0.. {
                let (mut name, mut n, mut data, mut size) = ([0u16; 1024], 1024u32, [0u8; 256], 256u32);
                match RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr()), Some(&mut size)) {
                    ERROR_SUCCESS => {}
                    // Un nom démesuré n'est pas celui d'une application.
                    ERROR_MORE_DATA => continue,
                    _ => break,
                }
                if size < 68 {
                    continue;
                }
                let when = u64::from_le_bytes(data[60..68].try_into().unwrap_or_default()) / 10_000_000;
                let Some(when) = when.checked_sub(11_644_473_600) else { continue };
                // Windows écrit ces noms en décalant chaque lettre de treize places.
                let turn = |c: char, a: u8| (((c as u8 - a) + 13) % 26 + a) as char;
                let name: String = text(&name).chars().map(|c| if c.is_ascii_lowercase() { turn(c, b'a') } else if c.is_ascii_uppercase() { turn(c, b'A') } else { c }).collect();
                let link = name.to_lowercase().strip_suffix(".lnk").map(|l| plain(l.rsplit('\\').next().unwrap_or(l)));
                let found = all.iter().find(|a| a.id.eq_ignore_ascii_case(&name) || link.as_ref().is_some_and(|l| *l == a.plain));
                if let Some(a) = found {
                    out.push((a.id.clone(), when));
                } else if link.is_none() && when > 0 {
                    let path = unfold(&name);
                    // Le programme d'une application connue compte pour elle.
                    let mine = super::partout::KNOWN.lock().as_ref().and_then(|k| k.get(&path.to_lowercase()).cloned());
                    match mine {
                        Some(id) => out.push((id, when)),
                        None if is_own(&path) => out.push((path, when)),
                        None => {}
                    }
                }
            }
            let _ = RegCloseKey(k);
        }
    }
    out
}

/// Remplace les « %NOM% » par leur valeur.
pub fn expand(s: &str) -> String {
    let mut out = String::new();
    for (i, part) in s.split('%').enumerate() {
        if i % 2 == 1 {
            out += &std::env::var(part).unwrap_or_default();
        } else {
            out += part;
        }
    }
    out
}

/// Les applications épinglées dans le menu de Windows, dans leur ordre. Windows met quelques secondes à les donner, parfois une minute.
pub fn pinned(all: &[App]) -> Result<Vec<String>> {
    let file = crate::config::store().join("epingles.json");
    let _ = std::fs::create_dir_all(crate::config::store());
    let _ = std::fs::remove_file(&file);
    let ask = format!("Export-StartLayout -Path '{}'", file.display().to_string().replace('\'', "''"));
    let mut p = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &ask]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()?;
    let start = Instant::now();
    while p.try_wait()?.is_none() {
        if start.elapsed() > Duration::from_secs(180) {
            let _ = p.kill();
            bail!("Windows met trop de temps à donner ses épinglées");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let t = std::fs::read_to_string(&file).context("Windows ne donne pas ses épinglées")?;
    let _ = std::fs::remove_file(&file);
    let v: serde_json::Value = serde_json::from_str(t.trim_start_matches('\u{feff}'))?;
    let mut out: Vec<String> = vec![];
    for one in v["pinnedList"].as_array().context("liste inattendue")? {
        let by_id = |k: &str| one[k].as_str().and_then(|id| all.iter().find(|a| a.id.eq_ignore_ascii_case(id)));
        // Un raccourci : par le nom que Windows lui donne, traduit au besoin.
        let by_link = || {
            let f = HSTRING::from(expand(one["desktopAppLink"].as_str()?));
            let i: IShellItem = unsafe { SHCreateItemFromParsingName(&f, None) }.ok()?;
            let name = plain(&name_of(&i, SIGDN_NORMALDISPLAY));
            let name = name.strip_suffix(" lnk").unwrap_or(&name).to_string();
            all.iter().find(|a| a.plain == name)
        };
        if let Some(a) = by_id("packagedAppId").or_else(|| by_id("desktopAppId")).or_else(by_link).filter(|a| !out.contains(&a.id)) {
            out.push(a.id.clone());
        }
    }
    Ok(out)
}

/// De quoi commencer quand Windows ne donne pas ses épinglées : l'essentiel, puis ce qui a servi en dernier.
pub fn usual(all: &[App], recent: &[(String, u64)]) -> Vec<String> {
    let basics = ["microsoft.windows.explorer", "windows.immersivecontrolpanel", "microsoft.windowsstore", "microsoft.windowscalculator", "microsoft.windowsnotepad", "microsoft.screensketch"];
    let first = basics.iter().filter_map(|b| all.iter().find(|a| a.id.to_lowercase().starts_with(b))).map(|a| a.id.clone());
    let mut out: Vec<String> = vec![];
    for id in first.chain(recent.iter().map(|r| r.0.clone())) {
        if !out.contains(&id) && out.len() < 18 {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_a_frame() {
        let image = |ink: &dyn Fn(usize, usize) -> bool| ColorImage::new([96, 96], (0..96 * 96).map(|i| if ink(i % 96, i / 96) { Color32::WHITE } else { Color32::TRANSPARENT }).collect());
        let edge = |x: usize, y: usize| x.min(y).min(95 - x).min(95 - y);
        let small = |x: usize, y: usize| (32..64).contains(&x) && (32..64).contains(&y);
        assert!(is_framed(&image(&|x, y| edge(x, y) == 0 || small(x, y))));
        assert!(is_framed(&image(&|x, y| edge(x, y) == 2 || small(x, y))));
        // Une icône pleine, une ronde et une minuscule n'en ont pas.
        assert!(!is_framed(&image(&|_, _| true)) && !is_framed(&image(&|x, y| (x as i32 - 48).pow(2) + (y as i32 - 48).pow(2) < 2300)) && !is_framed(&image(&small)));
    }

    #[test]
    fn fills_in_the_folders() {
        std::env::set_var("GLASSDESK_LIEU", "C:\\Ici");
        assert_eq!(expand("%GLASSDESK_LIEU%\\Programs\\Steam.lnk"), "C:\\Ici\\Programs\\Steam.lnk");
        assert_eq!(expand("sans rien"), "sans rien");
    }
}
