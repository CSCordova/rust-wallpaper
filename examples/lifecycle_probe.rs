//! Read-only integration assertions for a running ur-wallpaper in the current profile.
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ptr::{null, null_mut},
};
use ur_wallpaper::model::Settings;
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    UI::WindowsAndMessaging::*,
};

struct Probe {
    pid: u32,
    gui: HWND,
    surfaces: usize,
}
unsafe fn text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let n = GetWindowTextW(hwnd, buffer.as_mut_ptr(), 256);
    String::from_utf16_lossy(&buffer[..n.max(0) as usize])
}
unsafe extern "system" fn child(hwnd: HWND, data: LPARAM) -> BOOL {
    let probe = &mut *(data as *mut Probe);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == probe.pid {
        let mut class = [0u16; 128];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), 128);
        if String::from_utf16_lossy(&class[..n.max(0) as usize]) == "LumaWallpaperSurface" {
            probe.surfaces += 1;
        }
    }
    1
}
unsafe extern "system" fn top(hwnd: HWND, data: LPARAM) -> BOOL {
    let probe = &mut *(data as *mut Probe);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == probe.pid && text(hwnd) == "ur-wallpaper · Fondos locales" {
        probe.gui = hwnd;
    }
    EnumChildWindows(hwnd, Some(child), data);
    1
}
fn main() {
    unsafe {
        let mut hash = DefaultHasher::new();
        Settings::path()
            .to_string_lossy()
            .to_lowercase()
            .hash(&mut hash);
        let class: Vec<_> = format!("LumaTray.{:016x}\0", hash.finish())
            .encode_utf16()
            .collect();
        let tray = FindWindowW(class.as_ptr(), null());
        if std::env::args().any(|a| a == "--assert-stopped") {
            assert!(tray.is_null(), "ur-wallpaper sigue ejecutándose");
            println!("PASS: ur-wallpaper salió y quitó su bandeja");
            return;
        }
        assert!(!tray.is_null(), "No se encontró la bandeja de ur-wallpaper");
        let mut pid = 0;
        GetWindowThreadProcessId(tray, &mut pid);
        let mut probe = Probe {
            pid,
            gui: null_mut(),
            surfaces: 0,
        };
        EnumWindows(Some(top), &mut probe as *mut _ as LPARAM);
        assert!(!probe.gui.is_null(), "No se encontró la ventana principal");
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            probe.gui,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        );
        let visible = IsWindowVisible(probe.gui) != 0;
        println!(
            "PID={pid} GUI_VISIBLE={visible} CLOAKED={cloaked} WALLPAPER_SURFACES={}",
            probe.surfaces
        );
        if let Some(expected) = std::env::args().find_map(|s| {
            s.strip_prefix("--surfaces=")
                .and_then(|v| v.parse::<usize>().ok())
        }) {
            assert_eq!(
                probe.surfaces, expected,
                "Cantidad incorrecta de fondos independientes"
            );
        }
        if std::env::args().any(|a| a == "--assert-background") {
            assert!(
                !visible || cloaked != 0,
                "La galería aparece al iniciar en segundo plano"
            );
            assert!(probe.surfaces > 0, "No se restauró el fondo");
        }
        if std::env::args().any(|a| a == "--assert-visible") {
            assert!(
                visible && cloaked == 0,
                "La galería no se abrió desde la bandeja"
            );
        }
        println!("PASS: estado de la bandeja y la ventana comprobados");
    }
}
