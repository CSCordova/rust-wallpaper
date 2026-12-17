use crate::{
    platform::{monitors, wide, Monitor},
    video::Video,
};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use ur_wallpaper::{
    media::Media,
    model::{placement, playback_policy, AppliedWallpaper, Playback, Settings},
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Power::*, RemoteDesktop::*},
        UI::WindowsAndMessaging::*,
    },
};

pub enum Command {
    Apply(Arc<Media>, Box<Settings>, String),
    ApplyVideo(Box<Settings>),
    Restore(Vec<AppliedWallpaper>),
    Prepared(u64, AppliedWallpaper, Result<Arc<Media>, String>),
    PauseMonitor(String, bool),
    StopMonitor(String),
    RemapPaths(PathBuf, PathBuf),
    #[cfg(debug_assertions)]
    #[allow(dead_code)] // Used by the native integration diagnostic, never by the UI.
    Inspect(mpsc::SyncSender<Vec<(String, f64, String)>>),
    Pause(bool),
    Stop,
    Shutdown,
}

thread_local! {
    static SESSION_LOCKED: Cell<bool> = const { Cell::new(false) };
    static DISPLAY_OFF: Cell<bool> = const { Cell::new(false) };
    static DISPLAY_CHANGED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Default)]
pub struct Status {
    pub active: bool,
    pub playback: Option<Playback>,
    pub name: String,
    pub error: Option<String>,
    pub applied: Option<AppliedWallpaper>,
    pub screens: Vec<ScreenStatus>,
    pub desired: Vec<AppliedWallpaper>,
    pub revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ScreenStatus {
    pub applied: AppliedWallpaper,
    pub name: String,
    pub playback: Playback,
    pub decoder: Option<String>,
}

pub struct Engine {
    tx: mpsc::Sender<Command>,
    pub status: Arc<Mutex<Status>>,
    thread: Option<thread::JoinHandle<()>>,
    assets: Arc<Mutex<HashMap<PathBuf, std::sync::Weak<Media>>>>,
}

impl Engine {
    pub fn new(ctx: eframe::egui::Context, gui: usize, desired: Vec<AppliedWallpaper>) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status {
            desired,
            ..Status::default()
        }));
        let shared = status.clone();
        let prepared = tx.clone();
        let assets = Arc::new(Mutex::new(HashMap::new()));
        let shared_assets = assets.clone();
        let thread =
            thread::spawn(move || unsafe { run(rx, shared, ctx, gui, prepared, shared_assets) });
        Self {
            tx,
            status,
            thread: Some(thread),
            assets,
        }
    }
    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
    pub fn sender(&self) -> mpsc::Sender<Command> {
        self.tx.clone()
    }
    pub fn cached_media(&self, path: &std::path::Path) -> Option<Arc<Media>> {
        self.assets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .and_then(|m| m.upgrade())
    }
    pub fn snapshot(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

unsafe extern "system" fn wallpaper_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_WTSSESSION_CHANGE => {
            if w == WTS_SESSION_LOCK as usize {
                SESSION_LOCKED.set(true);
            }
            if w == WTS_SESSION_UNLOCK as usize {
                SESSION_LOCKED.set(false);
                DISPLAY_CHANGED.set(true);
            }
            0
        }
        WM_POWERBROADCAST if w == PBT_POWERSETTINGCHANGE as usize && l != 0 => {
            let setting = &*(l as *const POWERBROADCAST_SETTING);
            if setting.DataLength >= 1 {
                DISPLAY_OFF.set(setting.Data[0] == 0);
                DISPLAY_CHANGED.set(true);
            }
            1
        }
        WM_DISPLAYCHANGE => {
            DISPLAY_CHANGED.set(true);
            DefWindowProcW(hwnd, msg, w, l)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe extern "system" fn find_worker(hwnd: HWND, param: LPARAM) -> BOOL {
    if !FindWindowExW(hwnd, null_mut(), wide("SHELLDLL_DefView").as_ptr(), null()).is_null() {
        let worker = FindWindowExW(null_mut(), hwnd, wide("WorkerW").as_ptr(), null());
        if !worker.is_null() && IsWindowVisible(worker) != 0 {
            *(param as *mut HWND) = worker;
            return 0;
        }
    }
    1
}

/// Explorer's wallpaper host is undocumented. Fail closed instead of creating
/// a fullscreen overlay if the host cannot be found on this Windows build.
struct DesktopHost {
    parent: HWND,
    icons: HWND,
    worker: HWND,
    layered: bool,
}

unsafe fn desktop_host() -> Result<DesktopHost, String> {
    let progman = FindWindowW(wide("Progman").as_ptr(), null());
    if progman.is_null() {
        return Err("No se encontró el escritorio de Windows (Explorer).".into());
    }
    let mut result = 0;
    // Request the raised desktop. The (0xD, 0) form tears that layer down:
    // sending it before every apply can destroy an already running wallpaper.
    if SendMessageTimeoutW(progman, 0x052c, 0xD, 1, SMTO_ABORTIFHUNG, 1000, &mut result) == 0 {
        return Err(
            "El escritorio de Windows no respondió. Intenta aplicar el fondo otra vez.".into(),
        );
    }
    let icons = FindWindowExW(
        progman,
        null_mut(),
        wide("SHELLDLL_DefView").as_ptr(),
        null(),
    );
    let child_worker = FindWindowExW(progman, null_mut(), wide("WorkerW").as_ptr(), null());
    if GetWindowLongPtrW(progman, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP as isize != 0
        || (!icons.is_null() && !child_worker.is_null())
    {
        if icons.is_null() || child_worker.is_null() {
            return Err("Windows todavía está preparando las capas del escritorio. Vuelve a aplicar el fondo.".into());
        }
        // Windows 11 24H2+: the system wallpaper WorkerW is a sibling, not
        // our parent. Ordinary GDI children of that WorkerW remain invisible.
        return Ok(DesktopHost {
            parent: progman,
            icons,
            worker: child_worker,
            layered: true,
        });
    }
    let mut worker: HWND = null_mut();
    EnumWindows(Some(find_worker), &mut worker as *mut _ as LPARAM);
    if worker.is_null() {
        Err(
            "Windows no expuso un contenedor de fondo compatible. No se modificó el escritorio."
                .into(),
        )
    } else {
        Ok(DesktopHost {
            parent: worker,
            icons: null_mut(),
            worker,
            layered: false,
        })
    }
}

struct Surface {
    hwnd: HWND,
    host: HWND,
    monitor: Monitor,
    power: HPOWERNOTIFY,
}

impl Surface {
    unsafe fn create(index: usize) -> Result<Self, String> {
        let list = monitors();
        let monitor = list
            .get(index)
            .ok_or("La pantalla elegida ya no está conectada. Actualiza la lista de pantallas.")?
            .clone();
        let host = desktop_host()?;
        // Native class name retained for compatibility with existing diagnostics.
        let class_name = wide("LumaWallpaperSurface");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(wallpaper_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let mut point = POINT {
            x: monitor.rect.left,
            y: monitor.rect.top,
        };
        if ScreenToClient(host.parent, &mut point) == 0 {
            return Err("No se pudieron calcular las coordenadas del escritorio.".into());
        }
        let r = monitor.rect;
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TRANSPARENT
                | if host.layered { WS_EX_LAYERED } else { 0 },
            class_name.as_ptr(),
            wide("ur-wallpaper · Fondo").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            point.x,
            point.y,
            r.right - r.left,
            r.bottom - r.top,
            host.parent,
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(format!(
                "No se pudo crear el fondo: {}",
                std::io::Error::last_os_error()
            ));
        }
        if host.layered && SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0 {
            DestroyWindow(hwnd);
            return Err(format!(
                "No se pudo activar la composición del fondo: {}",
                std::io::Error::last_os_error()
            ));
        }
        let position_flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if SetWindowPos(
            hwnd,
            if host.layered { host.icons } else { HWND_TOP },
            0,
            0,
            0,
            0,
            position_flags,
        ) == 0
        {
            DestroyWindow(hwnd);
            return Err("Windows no pudo colocar el fondo detrás de los iconos.".into());
        }
        if host.layered && SetWindowPos(host.worker, HWND_BOTTOM, 0, 0, 0, 0, position_flags) == 0 {
            DestroyWindow(hwnd);
            return Err("Windows no pudo ordenar las capas del fondo.".into());
        }
        if IsWindowVisible(hwnd) == 0 {
            DestroyWindow(hwnd);
            return Err("La capa del escritorio está oculta. Vuelve a aplicar el fondo.".into());
        }
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let guid = GUID {
            data1: 0x6fe69556,
            data2: 0x704a,
            data3: 0x47a0,
            data4: [0x8f, 0x24, 0xc2, 0x8d, 0x93, 0x6f, 0xda, 0x47],
        };
        let power = RegisterPowerSettingNotification(hwnd, &guid, 0);
        Ok(Self {
            hwnd,
            host: host.parent,
            monitor,
            power,
        })
    }

    unsafe fn draw(
        &self,
        media: &Media,
        index: usize,
        fit: ur_wallpaper::model::Fit,
    ) -> Result<(), String> {
        let dc = GetDC(self.hwnd);
        if dc.is_null() {
            return Err("Se perdió la superficie del escritorio.".into());
        }
        let mut rect: RECT = std::mem::zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let width = rect.right.max(1);
        let height = rect.bottom.max(1);
        let (source, dest) = placement(media.width as i32, media.height as i32, width, height, fit);
        // Paint only the letterbox strips, avoiding a black clear between frames.
        let brush = CreateSolidBrush(0x0020150f);
        for area in [
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: dest[1],
            },
            RECT {
                left: 0,
                top: dest[1] + dest[3],
                right: width,
                bottom: height,
            },
            RECT {
                left: 0,
                top: dest[1],
                right: dest[0],
                bottom: dest[1] + dest[3],
            },
            RECT {
                left: dest[0] + dest[2],
                top: dest[1],
                right: width,
                bottom: dest[1] + dest[3],
            },
        ] {
            if area.right > area.left && area.bottom > area.top {
                FillRect(dc, &area, brush);
            }
        }
        DeleteObject(brush);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = media.width as i32;
        info.bmiHeader.biHeight = -(media.height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        SetStretchBltMode(dc, COLORONCOLOR);
        let drawn = StretchDIBits(
            dc,
            dest[0],
            dest[1],
            dest[2],
            dest[3],
            source[0],
            source[1],
            source[2],
            source[3],
            media.frames[index].pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        ReleaseDC(self.hwnd, dc);
        if drawn == 0 || drawn == -1 {
            Err("Windows no pudo dibujar el archivo en el escritorio.".into())
        } else {
            Ok(())
        }
    }

    unsafe fn fullscreen(&self) -> bool {
        let foreground = GetForegroundWindow();
        if foreground.is_null()
            || foreground == self.hwnd
            || foreground == self.host
            || IsIconic(foreground) != 0
        {
            return false;
        }
        let mut class = [0u16; 128];
        let len = GetClassNameW(foreground, class.as_mut_ptr(), 128).max(0) as usize;
        if matches!(
            String::from_utf16_lossy(&class[..len]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd"
        ) {
            return false;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(foreground, &mut rect) == 0 {
            return false;
        }
        let r = self.monitor.rect;
        rect.left <= r.left && rect.top <= r.top && rect.right >= r.right && rect.bottom >= r.bottom
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            WTSUnRegisterSessionNotification(self.hwnd);
            if self.power != 0 {
                UnregisterPowerSettingNotification(self.power);
            }
            DestroyWindow(self.hwnd);
            InvalidateRect(self.host, null(), 1);
        }
    }
}

#[path = "engine_loop.rs"]
mod runtime;
use runtime::run;
