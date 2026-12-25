//! Les écrans branchés sur ce PC, celui d'Écho compris.
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;

#[derive(Clone, Debug, PartialEq)]
pub struct Ecran {
    /// Reste le même d'un démarrage à l'autre.
    pub key: String,
    pub name: String,
    pub all: RECT,
    /// Sans la barre des tâches.
    pub work: RECT,
    pub main: bool,
    /// L'écran virtuel d'Écho : un autre PC, à travers le réseau.
    pub echo: bool,
}

/// Le principal d'abord.
pub fn all() -> Vec<Ecran> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, at: LPARAM) -> BOOL {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(m, &mut i as *mut _ as *mut MONITORINFO).as_bool() {
            let new = || DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            // La carte qui porte cet écran : celle d'Écho n'en est pas une vraie.
            let (mut d, mut n, mut echo) = (new(), 0, false);
            while EnumDisplayDevicesW(None, n, &mut d, 0).as_bool() {
                if d.DeviceName == i.szDevice {
                    echo = super::text(&d.DeviceID).contains("MttVDD") || super::text(&d.DeviceString).contains("Virtual Display");
                }
                n += 1;
            }
            let mut d = new();
            let known = EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, EDD_GET_DEVICE_INTERFACE_NAME).as_bool();
            let key = if echo { "echo".into() } else { Some(super::text(&d.DeviceID)).filter(|k| known && !k.is_empty()).unwrap_or_else(|| super::text(&i.szDevice)) };
            (*(at.0 as *mut Vec<Ecran>)).push(Ecran { key, name: String::new(), all: i.monitorInfo.rcMonitor, work: i.monitorInfo.rcWork, main: i.monitorInfo.dwFlags & 1 != 0, echo });
        }
        true.into()
    }
    let mut v: Vec<Ecran> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|e| (!e.main, e.echo, e.all.left));
    for i in 0..v.len() {
        v[i].name = if v[i].main { "Écran principal".into() } else if v[i].echo { "Écran d'Écho".into() } else { format!("Écran {}", i + 1) };
        // Deux écrans du même modèle, sur une carte qui ne les distingue pas.
        if v[..i].iter().any(|e| e.key == v[i].key) {
            v[i].key += &format!(" {i}");
        }
    }
    v
}
