//! Habille la barre des tâches de Windows 11.
//!
//! Cette barre est dessinée par l'explorateur, qui ne propose aucun réglage pour la rendre transparente. GlassDesk passe
//! donc par l'interface de diagnostic de Windows, celle des outils de développement de Microsoft : l'explorateur charge
//! cette bibliothèque, qui trouve le fond de la barre et change seulement son pinceau.
//! Si GlassDesk se ferme, même brutalement, la barre redevient normale.
#![cfg(windows)]

#[allow(warnings)]
mod liens {
    include!(concat!(env!("OUT_DIR"), "/liens.rs"));
}
use liens::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Mutex;
use windows_core::{implement, w, IInspectable, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCWSTR};

/// Le nom sous lequel l'explorateur demande cette bibliothèque. Le même est écrit dans `src/win/barre.rs`.
const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a31);
/// Fenêtre invisible qui reçoit les réglages. Son nom change si leur sens change.
const CLASS: PCWSTR = w!("GlassDeskBarre1");
/// Nouveau réglage : l'aspect (premier octet) et le voile (deuxième), puis le numéro du programme GlassDesk.
const SET: u32 = WM_APP + 1;
/// Un GlassDesk vient de se fermer.
const GONE: u32 = WM_APP + 2;

#[derive(Clone, Copy, PartialEq)]
struct State {
    /// 0 : normale. 1 : transparente. 2 : verre dépoli.
    look: u8,
    /// Voile noir, de 0 (rien) à 255.
    veil: u8,
    owner: u32,
}
static STATE: Mutex<State> = Mutex::new(State { look: 0, veil: 0, owner: 0 });

fn state() -> State {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Un morceau du fond de la barre, tel que Windows l'avait fait.
struct Piece {
    what: UIElement,
    fill: Option<Brush>,
    opacity: f64,
    /// Le pinceau posé par GlassDesk, et pour quel réglage.
    ours: RefCell<Option<(State, Brush)>>,
}

/// Ce que chaque fil d'affichage de l'explorateur connaît : ces objets ne se touchent que depuis leur fil.
#[derive(Default)]
struct Here {
    window: HWND,
    pieces: HashMap<u64, Rc<Piece>>,
    /// Éléments qui appartiennent au fond de la barre.
    inside: HashSet<u64>,
}
thread_local!(static HERE: RefCell<Here> = RefCell::default());

impl Piece {
    fn apply(&self, s: State) -> Result<()> {
        let plain = s.look == 0;
        // Rien n'a changé : le même pinceau reste, sinon la barre clignoterait. Windows l'a peut-être remplacé, en changeant de thème.
        let ours = self.ours.try_borrow().ok().and_then(|o| o.clone());
        if let Some((_, b)) = ours.filter(|(o, _)| (o.look, o.veil) == (s.look, s.veil)) {
            let shape = self.what.cast::<Shape>()?;
            return if shape.Fill().is_ok_and(|f| f == b) { Ok(()) } else { shape.SetFill(&b) };
        }
        match (self.what.cast::<Shape>(), &self.fill) {
            // Le fond lui-même : on change son pinceau.
            (Ok(shape), Some(fill)) => {
                let black = |a: u8| Color { A: a, R: 0, G: 0, B: 0 };
                let b: Brush = match s.look {
                    0 => fill.clone(),
                    2 => {
                        let b = AcrylicBrush::new()?;
                        b.SetBackgroundSource(AcrylicBackgroundSource::HostBackdrop)?;
                        b.SetTintColor(black(255))?;
                        b.SetTintOpacity(0.10 + 0.75 * s.veil as f64 / 255.0)?;
                        b.SetFallbackColor(black(120))?;
                        b.cast()?
                    }
                    _ => SolidColorBrush::CreateInstanceWithColor(black(s.veil))?.cast()?,
                };
                shape.SetFill(&b)?;
                if let Ok(mut o) = self.ours.try_borrow_mut() {
                    *o = Some((s, b));
                }
                self.what.SetOpacity(self.opacity)
            }
            // Les traits qui l'entourent disparaissent.
            _ => self.what.SetOpacity(if plain { self.opacity } else { 0.0 }),
        }
    }
}

/// Rien n'est tenu pendant qu'on change un élément : Windows peut rappeler cette bibliothèque avant d'avoir fini.
fn apply_here() {
    let s = state();
    let all: Vec<Rc<Piece>> = HERE.with(|h| h.try_borrow().map(|h| h.pieces.values().cloned().collect()).unwrap_or_default());
    for p in all {
        let _ = p.apply(s);
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        SET => {
            let s = State { look: wp.0 as u8, veil: (wp.0 >> 8) as u8, owner: lp.0 as u32 };
            let old = std::mem::replace(&mut *STATE.lock().unwrap_or_else(|e| e.into_inner()), s);
            if old.owner != s.owner {
                watch(hwnd, s.owner);
            }
            apply_here();
            LRESULT(1)
        }
        GONE => {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            // Un GlassDesk plus récent a pu prendre le relais.
            if s.owner == lp.0 as u32 {
                *s = State { look: 0, veil: 0, owner: 0 };
                drop(s);
                apply_here();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Demande à Windows de prévenir quand GlassDesk se ferme.
unsafe fn watch(hwnd: HWND, pid: u32) {
    unsafe extern "system" fn gone(at: *mut c_void, _: bool) {
        let (hwnd, pid) = *Box::from_raw(at as *mut (isize, u32));
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), GONE, WPARAM(0), LPARAM(pid as isize));
    }
    let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
        // Déjà parti.
        let _ = PostMessageW(Some(hwnd), GONE, WPARAM(0), LPARAM(pid as isize));
        return;
    };
    let mut wait = HANDLE::default();
    let at = Box::into_raw(Box::new((hwnd.0 as isize, pid)));
    if RegisterWaitForSingleObject(&mut wait, p, Some(gone), Some(at as *const _), INFINITE, WT_EXECUTEONLYONCE).is_err() {
        drop(Box::from_raw(at));
        let _ = CloseHandle(p);
    }
}

fn me() -> HINSTANCE {
    let mut m = HMODULE::default();
    unsafe {
        let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, PCWSTR(me as *const () as *const u16), &mut m);
    }
    HINSTANCE(m.0)
}

unsafe fn open_window() -> HWND {
    let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me(), lpszClassName: CLASS, ..Default::default() };
    RegisterClassW(&class);
    let h = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None).unwrap_or_default();
    watch(h, state().owner);
    h
}

#[implement(IVisualTreeServiceCallback2)]
struct Watcher {
    tools: IXamlDiagnostics,
}

impl Watcher_Impl {
    fn seen(&self, link: &ParentChildRelation, e: &VisualElement, gone: bool) {
        #[cfg(feature = "essai")]
        note(link, &e.Type.to_string(), &e.Name.to_string(), gone);
        // Appelé pour chaque élément dessiné par l'explorateur : les noms sont comparés sans être copiés.
        let is = |b: &windows_core::BSTR, t: &str| b.len() == t.len() && b.iter().zip(t.bytes()).all(|(a, b)| *a == b as u16);
        // Ce morceau est-il à habiller ? `Some(true)` : c'est le fond lui-même.
        let (fill, _gone) = HERE.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return (None, None) };
            if gone {
                h.inside.remove(&e.Handle);
                return (None, h.pieces.remove(&e.Handle));
            }
            // Le fond de la barre, et le trait au bord de l'écran, rangé ailleurs.
            let edge = is(&e.Name, "ScreenEdgeStroke");
            let inside = is(&e.Type, "Taskbar.TaskbarBackground") || h.inside.contains(&link.Parent);
            if inside {
                h.inside.insert(e.Handle);
            }
            let fill = inside && is(&e.Name, "BackgroundFill");
            ((fill || edge || inside && is(&e.Name, "BackgroundStroke")).then_some(fill), None)
        });
        let Some(fill) = fill else { return };
        let Ok(what) = unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast::<UIElement>()) else { return };
        let p = Rc::new(Piece { fill: if fill { what.cast::<Shape>().and_then(|s| s.Fill()).ok() } else { None }, opacity: what.Opacity().unwrap_or(1.0), what, ours: RefCell::new(None) });
        let _ = p.apply(state());
        let first = HERE.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return false };
            h.pieces.insert(e.Handle, p);
            h.window.0.is_null()
        });
        if first {
            let w = unsafe { open_window() };
            HERE.with(|h| {
                if let Ok(mut h) = h.try_borrow_mut() {
                    h.window = w;
                }
            });
        }
    }
}

impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, link: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        self.seen(link, e, how == Remove);
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}

/// Note l'arbre de la barre dans un fichier, pour les essais.
#[cfg(feature = "essai")]
fn note(link: &ParentChildRelation, kind: &str, name: &str, gone: bool) {
    use std::io::Write;
    static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
    thread_local!(static DEPTH: RefCell<HashMap<u64, usize>> = RefCell::default());
    let depth = DEPTH.with(|d| {
        let mut d = d.borrow_mut();
        let n = d.get(&link.Parent).map(|n| n + 1).unwrap_or(0);
        d.insert(link.Child, n);
        n
    });
    let mut f = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let f = f.get_or_insert_with(|| std::fs::File::create("C:\\Users\\Public\\glassdesk-arbre.txt").expect("journal"));
    let _ = writeln!(f, "{}{}{kind}{}{name}", "  ".repeat(depth), if gone { "- " } else { "" }, if name.is_empty() { "" } else { " #" });
}

// ---------------- Chargement par l'explorateur ----------------

struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}

#[implement(IObjectWithSite)]
struct Entry;

impl IObjectWithSite_Impl for Entry_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        let Some(site) = site.as_ref() else { return Ok(()) };
        let (service, tools): (IVisualTreeService3, IXamlDiagnostics) = (site.cast()?, site.cast()?);
        // Le premier réglage arrive avec le chargement : la barre n'est jamais montrée à moitié habillée.
        if let Ok(b) = unsafe { tools.GetInitializationData() } {
            let n: Vec<u32> = b.to_string().split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if let [look, veil, owner] = n[..] {
                *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State { look: look as u8, veil: veil as u8, owner };
            }
        }
        // Depuis un autre fil : appelée d'ici, cette fonction attendrait le fil qui l'attend.
        let all = Shared((service, tools));
        std::thread::spawn(move || {
            let all = all;
            let (service, tools) = all.0;
            let w: IVisualTreeServiceCallback2 = Watcher { tools }.into();
            if let Ok(w) = w.cast::<IVisualTreeServiceCallback>() {
                let _ = unsafe { service.AdviseVisualTreeChange(&w) };
            }
            // L'explorateur garde cette bibliothèque : rien n'est rendu.
            std::mem::forget((service, w));
        });
        Ok(())
    }
    fn GetSite(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(HRESULT(0x80004001u32 as i32).into())
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, _: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let e: IObjectWithSite = Entry.into();
        unsafe { e.query(iid, out) }.ok()
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Appelée par Windows, avec des adresses valables.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if *class != ID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let f: IClassFactory = Factory.into();
    f.query(iid, out)
}

/// L'explorateur ne doit jamais la décharger : des éléments de la barre s'en servent.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    HRESULT(1)
}
