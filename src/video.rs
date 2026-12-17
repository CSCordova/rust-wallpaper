//! Thread-confined libmpv client. Frames stay in the native D3D11 renderer;
//! Rust never copies or preloads video frames.
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    path::Path,
    ptr::{null, null_mut},
    rc::Rc,
    time::{Duration, Instant},
};
use ur_wallpaper::model::Fit;
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE, HWND},
    System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    },
};

type Handle = *mut c_void;
#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *mut c_void,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}
struct Api {
    module: HMODULE,
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    property: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    command: unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int,
    wait: unsafe extern "C" fn(Handle, f64) -> *const Event,
    destroy: unsafe extern "C" fn(Handle),
    free: unsafe extern "C" fn(*mut c_void),
    error: unsafe extern "C" fn(c_int) -> *const c_char,
}
impl Drop for Api {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.module);
        }
    }
}
impl Api {
    fn load() -> Result<Rc<Self>, String> {
        let path = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .ok_or("Ruta de ur-wallpaper inválida")?
            .join("runtime/libmpv-2.dll");
        #[cfg(debug_assertions)]
        let path = if path.is_file() {
            path
        } else {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime/libmpv-2.dll")
        };
        if !path.is_file() {
            return Err("Falta el motor de video. Coloca la carpeta runtime junto a ur-wallpaper (scripts/setup-video.ps1).".into());
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            let module = LoadLibraryExW(
                wide.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            );
            if module.is_null() {
                return Err(format!(
                    "No se pudo cargar el motor de video: {}",
                    std::io::Error::last_os_error()
                ));
            }
            // Resolve every symbol before publishing the API. The module is
            // released on any missing symbol, and outlives every client handle.
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    match GetProcAddress(module, concat!($name, "\0").as_ptr()) {
                        Some(p) => {
                            std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                        }
                        None => {
                            FreeLibrary(module);
                            return Err(concat!("Motor de video incompatible: ", $name).into());
                        }
                    }
                };
            }
            let version = symbol!("mpv_client_api_version", unsafe extern "C" fn() -> u32)();
            if version >> 16 != 2 {
                FreeLibrary(module);
                return Err(
                    "Versión incompatible de libmpv. Usa el motor incluido con ur-wallpaper."
                        .into(),
                );
            }
            Ok(Rc::new(Self {
                module,
                create: symbol!("mpv_create", unsafe extern "C" fn() -> Handle),
                initialize: symbol!("mpv_initialize", unsafe extern "C" fn(Handle) -> c_int),
                option: symbol!(
                    "mpv_set_option_string",
                    unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int
                ),
                property: symbol!(
                    "mpv_set_property_string",
                    unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int
                ),
                get: symbol!(
                    "mpv_get_property_string",
                    unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char
                ),
                command: symbol!(
                    "mpv_command_async",
                    unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int
                ),
                wait: symbol!(
                    "mpv_wait_event",
                    unsafe extern "C" fn(Handle, f64) -> *const Event
                ),
                destroy: symbol!("mpv_terminate_destroy", unsafe extern "C" fn(Handle)),
                free: symbol!("mpv_free", unsafe extern "C" fn(*mut c_void)),
                error: symbol!(
                    "mpv_error_string",
                    unsafe extern "C" fn(c_int) -> *const c_char
                ),
            }))
        }
    }
    fn check(&self, code: c_int) -> Result<(), String> {
        if code >= 0 {
            Ok(())
        } else {
            unsafe {
                Err(CStr::from_ptr((self.error)(code))
                    .to_string_lossy()
                    .into_owned())
            }
        }
    }
}

pub struct Video {
    api: Rc<Api>,
    handle: Handle,
    loaded: bool,
    ready: bool,
    started: Instant,
    paused: bool,
}
impl Video {
    pub fn open(path: &Path, parent: HWND, fit: Fit) -> Result<Self, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("No se puede abrir el video: {e}"))?;
        if !path.is_file() {
            return Err("El video debe ser un archivo local.".into());
        }
        let api = Api::load()?;
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("No se pudo crear el reproductor de video.".into());
        }
        let mut video = Self {
            api,
            handle,
            loaded: false,
            ready: false,
            started: Instant::now(),
            paused: false,
        };
        let wid = (parent as usize as u32).to_string();
        for (name, value) in [
            ("config", "no"),
            ("terminal", "no"),
            ("load-scripts", "no"),
            ("audio", "no"),
            ("sub", "no"),
            ("osc", "no"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("input-cursor", "no"),
            ("input-cursor-passthrough", "yes"),
            ("input-vo-keyboard", "no"),
            ("input-media-keys", "no"),
            ("stop-screensaver", "no"),
            ("idle", "yes"),
            ("loop-file", "inf"),
            ("keep-open", "no"),
            ("vo", "gpu"),
            ("gpu-api", "d3d11"),
            ("hwdec", "auto"),
            ("scale", "bilinear"),
            ("dscale", "bilinear"),
            ("cscale", "bilinear"),
            ("deband", "no"),
            ("interpolation", "no"),
            ("vd-lavc-threads", "2"),
            ("cache", "no"),
            ("demuxer-max-bytes", "8MiB"),
            ("demuxer-max-back-bytes", "1MiB"),
            ("access-references", "no"),
            ("demuxer-lavf-o", "protocol_whitelist=file"),
            ("wid", wid.as_str()),
            ("video-unscaled", "no"),
            ("keepaspect", if fit == Fit::Stretch { "no" } else { "yes" }),
            ("panscan", if fit == Fit::Fill { "1" } else { "0" }),
        ] {
            video
                .option(name, value)
                .map_err(|e| format!("Video ({name}): {e}"))?;
        }
        video.api.check(unsafe { (video.api.initialize)(handle) })?;
        let path = path
            .to_str()
            .ok_or("El nombre del video no es Unicode válido")?;
        let strings = [
            CString::new("loadfile").unwrap(),
            CString::new(path).map_err(|e| e.to_string())?,
            CString::new("replace").unwrap(),
        ];
        let args = [
            strings[0].as_ptr(),
            strings[1].as_ptr(),
            strings[2].as_ptr(),
            null(),
        ];
        video
            .api
            .check(unsafe { (video.api.command)(handle, 1, args.as_ptr()) })?;
        Ok(video)
    }
    fn option(&mut self, name: &str, value: &str) -> Result<(), String> {
        let name = CString::new(name).map_err(|e| e.to_string())?;
        let value = CString::new(value).map_err(|e| e.to_string())?;
        self.api
            .check(unsafe { (self.api.option)(self.handle, name.as_ptr(), value.as_ptr()) })
    }
    pub fn property(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        unsafe {
            let value = (self.api.get)(self.handle, name.as_ptr());
            if value.is_null() {
                return None;
            }
            let string = CStr::from_ptr(value).to_string_lossy().into_owned();
            (self.api.free)(value.cast());
            Some(string)
        }
    }
    pub fn pause(&mut self, paused: bool) -> Result<(), String> {
        if paused != self.paused {
            self.api.check(unsafe {
                (self.api.property)(
                    self.handle,
                    c"pause".as_ptr(),
                    if paused {
                        c"yes".as_ptr()
                    } else {
                        c"no".as_ptr()
                    },
                )
            })?;
            self.paused = paused;
        }
        Ok(())
    }
    /// Drain events without waiting. A file is committed only after a video
    /// output exists, so a bad/audio-only file cannot replace a working fondo.
    pub fn poll(&mut self) -> Result<bool, String> {
        unsafe {
            loop {
                let event = &*(self.api.wait)(self.handle, 0.0);
                match event.id {
                    0 => break,
                    1 => return Err("El reproductor de video se cerró.".into()),
                    5 if event.error < 0 => self.api.check(event.error)?,
                    7 if !event.data.is_null() => {
                        let end = &*event.data.cast::<EndFile>();
                        if end.reason == 4 {
                            return Err(format!(
                                "No se pudo reproducir el video: {}",
                                self.api
                                    .check(end.error)
                                    .err()
                                    .unwrap_or_else(|| "archivo incompatible".into())
                            ));
                        }
                    }
                    8 => self.loaded = true,
                    _ => (),
                }
            }
        }
        if !self.ready && self.loaded {
            self.ready = self
                .property("video-out-params/w")
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|w| w > 0);
        }
        if !self.ready && self.started.elapsed() > Duration::from_secs(20) {
            return Err("El archivo no produjo video en 20 segundos. Comprueba que tenga una pista de video válida.".into());
        }
        Ok(self.ready)
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.handle);
        }
    }
}
