//! Les notifications et le panneau de l'heure. Un autre programme de Windows les dessine, « ShellExperienceHost ».
use crate::ilot::{children, class};
use crate::liens::*;
use std::cell::RefCell;
use std::sync::OnceLock;
use windows_core::{implement, w, IInspectable, Interface, Result, PCWSTR};

/// Est-on dans ce programme-là, ou dans l'explorateur ?
pub fn is_here() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| std::env::current_exe().is_ok_and(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("ShellExperienceHost.exe"))))
}

const CLASS: PCWSTR = w!("GlassDeskPanneaux1");
#[cfg(feature = "essai")]
const DUMP: u32 = WM_APP + 30;

#[derive(Default)]
struct Here {
    window: HWND,
    tops: Vec<UIElement>,
    seen: std::collections::HashSet<u64>,
}
thread_local!(static HERE: RefCell<Here> = RefCell::default());

#[implement(IVisualTreeServiceCallback2)]
pub struct Watcher {
    pub tools: IXamlDiagnostics,
}
impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, link: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        let gone = how == Remove;
        #[cfg(feature = "essai")]
        crate::note(link, e, gone);
        window();
        // Une racine : son parent n'a jamais été annoncé.
        let top = HERE.with(|h| {
            let mut h = h.borrow_mut();
            h.seen.insert(e.Handle);
            !gone && !h.seen.contains(&link.Parent)
        });
        if top {
            if let Ok(what) = unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast::<UIElement>()) {
                HERE.with(|h| h.borrow_mut().tops.push(what));
            }
        }
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}

/// La fenêtre invisible de ce fil, ouverte la première fois.
fn window() -> HWND {
    let h = HERE.with(|h| h.try_borrow().map(|h| h.window).unwrap_or_default());
    if !h.0.is_null() {
        return h;
    }
    let w = unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: crate::me(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(crate::me()), None).unwrap_or_default()
    };
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.window = w;
        }
    });
    w
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    #[cfg(feature = "essai")]
    if msg == DUMP {
        dump();
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ---------------- Essais : de quoi ces panneaux sont faits ----------------

#[cfg(feature = "essai")]
fn dump() {
    use std::io::Write;
    let tops = HERE.with(|h| h.borrow().tops.clone());
    let mut t = format!("=== fil {:?}, {} racines\r\n", std::thread::current().id(), tops.len());
    for u in &tops {
        if let Ok(d) = u.cast::<DependencyObject>() {
            tree(&d, u, 0, &mut t);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("C:\\Users\\Public\\glassdesk-panneaux.txt") {
        let _ = f.write_all(t.as_bytes());
    }
}
#[cfg(feature = "essai")]
fn tree(e: &DependencyObject, root: &UIElement, depth: usize, out: &mut String) {
    let kind = class(e);
    let mut l = format!("{}{}", " ".repeat(depth), kind.strip_prefix("Windows.UI.Xaml.").unwrap_or(&kind));
    if let Ok(f) = e.cast::<FrameworkElement>() {
        let name = f.Name().map(|n| n.to_string()).unwrap_or_default();
        if !name.is_empty() {
            l += &format!("#{name}");
        }
        let at = f.TransformToVisual(root).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).unwrap_or_default();
        l += &format!(" {:.0}x{:.0} en {:.0},{:.0}", f.ActualWidth().unwrap_or(0.0), f.ActualHeight().unwrap_or(0.0), at.X, at.Y);
        if let Ok(m) = f.Margin() {
            if m.Left + m.Top + m.Right + m.Bottom != 0.0 {
                l += &format!(" marge {},{},{},{}", m.Left, m.Top, m.Right, m.Bottom);
            }
        }
        l += &format!(" thème {}", f.ActualTheme().map(|t| t.0).unwrap_or(-1));
    }
    if let Ok(u) = e.cast::<UIElement>() {
        if u.Visibility().is_ok_and(|v| v != Visibility::Visible) {
            l += " CACHÉ";
        }
        let o = u.Opacity().unwrap_or(1.0);
        if o != 1.0 {
            l += &format!(" opacité {o:.2}");
        }
        if let Ok(s) = u.Shadow() {
            l += &format!(" ombre {}", s.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).unwrap_or_default());
        }
        if let Ok(t) = u.Translation() {
            if t.Z != 0.0 {
                l += &format!(" z {}", t.Z);
            }
        }
    }
    let round = |r: Result<CornerRadius>| r.map(|r| if r.TopLeft + r.BottomRight > 0.0 { format!(" coins {},{},{},{}", r.TopLeft, r.TopRight, r.BottomRight, r.BottomLeft) } else { String::new() }).unwrap_or_default();
    if let Ok(b) = e.cast::<Border>() {
        l += &format!(" fond {} bord {} {}{}", paint(b.Background()), paint(b.BorderBrush()), b.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(b.CornerRadius()));
    } else if let Ok(p) = e.cast::<Panel>() {
        l += &format!(" fond {}", paint(p.Background()));
        if let Ok(g) = e.cast::<Grid>() {
            l += &format!(" bord {} {}{}", paint(g.BorderBrush()), g.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(g.CornerRadius()));
        }
    } else if let Ok(c) = e.cast::<Control>() {
        l += &format!(" fond {} bord {} {}", paint(c.Background()), paint(c.BorderBrush()), c.BorderThickness().map(|t| t.Left).unwrap_or(0.0));
    } else if let Ok(c) = e.cast::<ContentPresenter>() {
        l += &format!(" fond {}{}", paint(c.Background()), round(c.CornerRadius()));
    } else if let Ok(s) = e.cast::<Shape>() {
        l += &format!(" couleur {} trait {}", paint(s.Fill()), paint(s.Stroke()));
    } else if let Ok(t) = e.cast::<TextBlock>() {
        l += &format!(" « {} » {}", t.Text().map(|t| t.to_string().chars().take(30).collect::<String>()).unwrap_or_default(), paint(t.Foreground()));
    }
    *out += &l;
    *out += "\r\n";
    for c in children(e) {
        tree(&c, root, depth + 1, out);
    }
}
#[cfg(feature = "essai")]
fn paint(b: Result<Brush>) -> String {
    let Ok(b) = b else { return "-".into() };
    let kind = b.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).map(|n| n.to_string()).unwrap_or_default();
    let c = |c: Result<Color>| c.map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c.A, c.R, c.G, c.B)).unwrap_or_default();
    let mut t = kind.rsplit('.').next().unwrap_or_default().to_string();
    if let Ok(s) = b.cast::<SolidColorBrush>() {
        t = c(s.Color());
    }
    if let Ok(a) = b.cast::<AcrylicBrush>() {
        t += &format!("({} à {:.2}, secours {}{})", c(a.TintColor()), a.TintOpacity().unwrap_or(0.0), c(a.FallbackColor()), if a.BackgroundSource().is_ok_and(|s| s == AcrylicBackgroundSource::HostBackdrop) { ", bureau" } else { "" });
    }
    let o = b.Opacity().unwrap_or(1.0);
    if o != 1.0 {
        t += &format!(" à {o:.2}");
    }
    t
}
