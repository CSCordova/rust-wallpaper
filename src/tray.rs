use crate::{
    engine::{Command, Status},
    platform::wide,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ptr::{null, null_mut},
    sync::{mpsc, Arc, Mutex},
    thread,
};
use ur_wallpaper::model::{Playback, Settings};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT,
        POINT, WPARAM,
    },
    Graphics::{
        Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK},
        Gdi::*,
    },
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateMutexW, GetCurrentProcessId},
    },
    UI::{Shell::*, WindowsAndMessaging::*},
};

const ICON_MESSAGE: u32 = WM_APP + 10;
const KEY_SELECT: u32 = NIN_SELECT | 1;
pub const SHOW: u32 = WM_APP + 21;
pub const EXIT: u32 = WM_APP + 22;
pub const HIDE: u32 = WM_APP + 23;
pub const CLOSE_WINDOW: u32 = WM_APP + 24;
const OPEN_MENU: usize = 1;
const PAUSE_MENU: usize = 2;
const STOP_MENU: usize = 3;
const EXIT_MENU: usize = 4;

pub fn identity() -> String {
    // Keep the identity shared with installed versions so both executable
    // names address the same tray instance instead of running two engines.
    let mut hash = DefaultHasher::new();
    Settings::path()
        .to_string_lossy()
        .to_lowercase()
        .hash(&mut hash);
    format!("LumaTray.{:016x}", hash.finish())
}

pub struct Instance(HANDLE);
impl Instance {
    pub fn acquire(background: bool) -> Result<Option<Self>, String> {
        unsafe {
            let handle = CreateMutexW(null(), 0, wide(&format!("Local\\{}", identity())).as_ptr());
            if handle.is_null() {
                return Err(format!(
                    "No se pudo iniciar ur-wallpaper: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if !background {
                    // A second launch can arrive while the first is creating
                    // its native tray host. Wait briefly for that host.
                    for _ in 0..30 {
                        if request(SHOW) {
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                CloseHandle(handle);
                Ok(None)
            } else {
                Ok(Some(Self(handle)))
            }
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn request(message: u32) -> bool {
    unsafe {
        let hwnd = FindWindowW(wide(&identity()).as_ptr(), null());
        !hwnd.is_null() && PostMessageW(hwnd, message, 0, 0) != 0
    }
}

pub fn close_gui(hwnd: HWND) {
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        PostMessageW(hwnd, WM_PAINT, 0, 0);
    }
}

// Windows does not deliver invalidation paints to hidden windows. Post a paint
// for actual work completions so the hidden event loop stays event driven.
pub fn repaint(ctx: &eframe::egui::Context, gui: usize) {
    ctx.request_repaint();
    unsafe {
        let hwnd = gui as HWND;
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, &mut process);
        if process == GetCurrentProcessId() {
            PostMessageW(hwnd, WM_PAINT, 0, 0);
        }
    }
}

pub fn cloak(hwnd: HWND, hidden: bool) {
    if hwnd.is_null() {
        return;
    }
    let enabled: BOOL = hidden.into();
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            (&enabled as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}

pub fn shell_visible(hwnd: HWND, visible: bool) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let style = if visible {
            (style & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW
        } else {
            (style & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
    }
}

#[derive(Debug)]
pub enum Event {
    Show,
    Hide,
    Exit,
}

pub struct Tray {
    hwnd: usize,
    pub events: mpsc::Receiver<Event>,
    worker: Option<thread::JoinHandle<()>>,
}

struct State {
    gui: HWND,
    ctx: eframe::egui::Context,
    events: mpsc::Sender<Event>,
    engine: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
    icon: HICON,
    taskbar_created: u32,
}

impl Tray {
    pub fn new(
        gui: HWND,
        ctx: eframe::egui::Context,
        engine: mpsc::Sender<Command>,
        status: Arc<Mutex<Status>>,
    ) -> Result<Self, String> {
        let (events_tx, events) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let gui = gui as usize;
        let worker = thread::spawn(move || unsafe {
            let instance = GetModuleHandleW(null());
            let name = wide(&identity());
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: name.as_ptr(),
                lpfnWndProc: Some(window_proc),
                ..std::mem::zeroed()
            };
            RegisterClassW(&class);
            let icon = create_icon();
            if icon.is_null() {
                let _ = ready_tx.send(Err("No se pudo crear el icono de la bandeja.".into()));
                return;
            }
            let mut state = Box::new(State {
                gui: gui as HWND,
                ctx,
                events: events_tx,
                engine,
                status,
                icon,
                taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                name.as_ptr(),
                wide("ur-wallpaper · Bandeja").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                (&mut *state as *mut State).cast(),
            );
            if hwnd.is_null() {
                DestroyIcon(icon);
                let _ = ready_tx.send(Err("No se pudo crear la bandeja de ur-wallpaper.".into()));
                return;
            }
            if !add_icon(hwnd, icon) {
                DestroyWindow(hwnd);
                DestroyIcon(icon);
                let _ = ready_tx.send(Err("Windows no pudo añadir ur-wallpaper a la bandeja. Mantén abierta la galería e inténtalo de nuevo.".into()));
                return;
            }
            let _ = ready_tx.send(Ok(hwnd as usize));
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            DestroyIcon(icon);
        });
        match ready_rx.recv().map_err(|e| e.to_string())? {
            Ok(hwnd) => Ok(Self {
                hwnd,
                events,
                worker: Some(worker),
            }),
            Err(error) => {
                let _ = worker.join();
                Err(error)
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

unsafe fn icon_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = ICON_MESSAGE;
    data.hIcon = icon;
    let tip = wide("ur-wallpaper · Fondos de pantalla");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

unsafe fn add_icon(hwnd: HWND, icon: HICON) -> bool {
    let mut data = icon_data(hwnd, icon);
    if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
        return false;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    Shell_NotifyIconW(NIM_SETVERSION, &data);
    true
}

unsafe fn show(state: &State) {
    shell_visible(state.gui, true);
    cloak(state.gui, false);
    ShowWindow(state.gui, SW_RESTORE);
    SetForegroundWindow(state.gui);
    let _ = state.events.send(Event::Show);
    repaint(&state.ctx, state.gui as usize);
}

unsafe fn menu(hwnd: HWND, state: &State) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let status = state
        .status
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    AppendMenuW(menu, MF_STRING, OPEN_MENU, wide("Abrir galería").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(
        menu,
        MF_STRING | if status.active { 0 } else { MF_GRAYED },
        PAUSE_MENU,
        wide(if status.playback == Some(Playback::Manual) {
            "Reanudar fondo"
        } else {
            "Pausar fondo"
        })
        .as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING | if status.active { 0 } else { MF_GRAYED },
        STOP_MENU,
        wide("Quitar fondo").as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(
        menu,
        MF_STRING,
        EXIT_MENU,
        wide("Salir de ur-wallpaper").as_ptr(),
    );
    let mut point: POINT = std::mem::zeroed();
    GetCursorPos(&mut point);
    SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    match command as usize {
        OPEN_MENU => show(state),
        PAUSE_MENU => {
            let _ = state
                .engine
                .send(Command::Pause(status.playback != Some(Playback::Manual)));
        }
        STOP_MENU => {
            let _ = state.engine.send(Command::Stop);
        }
        EXIT_MENU => {
            let _ = state.events.send(Event::Exit);
            repaint(&state.ctx, state.gui as usize);
        }
        _ => (),
    }
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
    if !ptr.is_null() {
        let state = &*ptr;
        if state.taskbar_created != 0 && msg == state.taskbar_created {
            add_icon(hwnd, state.icon);
            return 0;
        }
        match msg {
            SHOW => {
                show(state);
                return 0;
            }
            HIDE => {
                let _ = state.events.send(Event::Hide);
                repaint(&state.ctx, state.gui as usize);
                return 0;
            }
            EXIT => {
                let _ = state.events.send(Event::Exit);
                repaint(&state.ctx, state.gui as usize);
                return 0;
            }
            CLOSE_WINDOW => {
                PostMessageW(state.gui, WM_CLOSE, 0, 0);
                return 0;
            }
            ICON_MESSAGE => {
                match l as u32 & 0xffff {
                    NIN_SELECT | KEY_SELECT | WM_LBUTTONDBLCLK => show(state),
                    WM_CONTEXTMENU | WM_RBUTTONUP => menu(hwnd, state),
                    _ => (),
                }
                return 0;
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                return 0;
            }
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd, state.icon));
                PostQuitMessage(0);
                return 0;
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            _ => (),
        }
    }
    DefWindowProcW(hwnd, msg, w, l)
}

unsafe fn create_icon() -> HICON {
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = 32;
    info.bmiHeader.biHeight = -32;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() {
        return null_mut();
    }
    let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, 32 * 32);
    pixels.fill(0);
    for y in 0..32_i32 {
        for x in 0..32_i32 {
            if (x - 15).pow(2) + (y - 17).pow(2) <= 13_i32.pow(2)
                && (x - 21).pow(2) + (y - 12).pow(2) > 12_i32.pow(2)
            {
                pixels[(y * 32 + x) as usize] = 0xffa7b8ff;
            }
        }
    }
    let mask_bytes = [0u8; 128];
    let mask = CreateBitmap(32, 32, 1, 1, mask_bytes.as_ptr().cast());
    if mask.is_null() {
        DeleteObject(bitmap);
        return null_mut();
    }
    let icon = CreateIconIndirect(&ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: bitmap,
    });
    DeleteObject(mask);
    DeleteObject(bitmap);
    icon
}
