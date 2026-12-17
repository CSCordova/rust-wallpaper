//! Read-only inspection of Explorer's wallpaper layers; does not attach windows.
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    UI::WindowsAndMessaging::*,
};

unsafe fn class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let count = GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..count.max(0) as usize])
}

unsafe fn report(hwnd: HWND) {
    let mut rect: RECT = std::mem::zeroed();
    GetWindowRect(hwnd, &mut rect);
    println!("hwnd={hwnd:p} parent={:p} class={} visible={} style={:#x} ex={:#x} rect=({},{},{},{}) prev={:p} next={:p}",
        GetParent(hwnd), class(hwnd), IsWindowVisible(hwnd), GetWindowLongPtrW(hwnd, GWL_STYLE),
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE), rect.left, rect.top, rect.right, rect.bottom,
        GetWindow(hwnd, GW_HWNDPREV), GetWindow(hwnd, GW_HWNDNEXT));
}

unsafe extern "system" fn child(hwnd: HWND, data: LPARAM) -> BOOL {
    if matches!(
        class(hwnd).as_str(),
        "WorkerW" | "SHELLDLL_DefView" | "SysListView32" | "LumaWallpaperSurface"
    ) {
        report(hwnd);
    }
    if class(hwnd) == "LumaWallpaperSurface" {
        (*(data as *mut Vec<HWND>)).push(hwnd);
    }
    1
}

unsafe extern "system" fn top(hwnd: HWND, data: LPARAM) -> BOOL {
    if matches!(
        class(hwnd).as_str(),
        "Progman" | "WorkerW" | "LumaWallpaperSurface"
    ) {
        if IsWindowVisible(hwnd) != 0 {
            report(hwnd);
        }
        EnumChildWindows(hwnd, Some(child), data);
    }
    1
}

fn main() {
    unsafe {
        let progman: Vec<u16> = "Progman\0".encode_utf16().collect();
        let shell = FindWindowW(progman.as_ptr(), null());
        println!("Explorer Progman={shell:p}");
        let mut surfaces: Vec<HWND> = Vec::new();
        EnumWindows(Some(top), &mut surfaces as *mut _ as LPARAM);
        if std::env::args().any(|arg| arg == "--assert-layered") {
            assert!(
                !surfaces.is_empty(),
                "No hay un fondo de ur-wallpaper aplicado"
            );
            let icons = FindWindowExW(
                shell,
                std::ptr::null_mut(),
                "SHELLDLL_DefView\0"
                    .encode_utf16()
                    .collect::<Vec<_>>()
                    .as_ptr(),
                null(),
            );
            for surface in surfaces {
                assert_eq!(
                    GetParent(surface),
                    shell,
                    "El fondo debe ser hermano de los iconos, no hijo de WorkerW"
                );
                assert_ne!(
                    GetWindowLongPtrW(surface, GWL_EXSTYLE) & WS_EX_LAYERED as isize,
                    0
                );
                assert_ne!(IsWindowVisible(surface), 0);
                assert_eq!(
                    GetWindow(surface, GW_HWNDPREV),
                    icons,
                    "El fondo debe quedar inmediatamente detrás de los iconos"
                );
                let mut alpha = 0;
                let mut flags = 0;
                assert_ne!(
                    GetLayeredWindowAttributes(
                        surface,
                        std::ptr::null_mut(),
                        &mut alpha,
                        &mut flags
                    ),
                    0
                );
                assert_eq!(alpha, 255);
                assert_ne!(flags & LWA_ALPHA, 0);
            }
            println!("PASS: jerarquía, orden y composición del fondo configurados correctamente");
        }
    }
}
