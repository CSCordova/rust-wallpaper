use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    },
    UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    },
};

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[derive(Clone)]
pub struct Monitor {
    pub id: String,
    pub rect: RECT,
    pub label: String,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data as *mut Vec<Monitor>);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(
            monitor,
            (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>(),
        ) != 0
        {
            let r = info.monitorInfo.rcMonitor;
            let end = info
                .szDevice
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(info.szDevice.len());
            list.push(Monitor {
                id: String::from_utf16_lossy(&info.szDevice[..end]),
                rect: r,
                label: format!(
                    "Pantalla {}  ({} × {}){}",
                    list.len() + 1,
                    r.right - r.left,
                    r.bottom - r.top,
                    if info.monitorInfo.dwFlags & 1 != 0 {
                        " · Principal"
                    } else {
                        ""
                    }
                ),
            });
        }
        1
    }
    let mut list = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut list as *mut _ as LPARAM,
        );
    }
    list
}

pub fn open_file(owner: HWND) -> Result<Option<PathBuf>, String> {
    let mut buffer = vec![0u16; 32768];
    let filter =
        wide("Fondos locales\0*.png;*.jpg;*.jpeg;*.gif;*.webp;*.bmp;*.mp4;*.webm\0Videos MP4 y WebM\0*.mp4;*.webm\0Imágenes y GIF\0*.png;*.jpg;*.jpeg;*.gif;*.webp;*.bmp\0Todos los archivos\0*.*\0");
    let title = wide("Elegir un fondo de este equipo");
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let end = buffer.iter().position(|v| *v == 0).unwrap_or(buffer.len());
        Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..end]))))
    } else {
        let error = unsafe { windows_sys::Win32::UI::Controls::Dialogs::CommDlgExtendedError() };
        if error == 0 {
            Ok(None)
        } else {
            Err(format!(
                "No se pudo abrir el selector de archivos ({error})."
            ))
        }
    }
}

pub fn open_folder(owner: HWND) -> Result<Option<PathBuf>, String> {
    use windows_sys::Win32::{System::Com::*, UI::Shell::*};
    unsafe {
        let initialized = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        if initialized < 0 {
            return Err("No se pudo iniciar el selector de carpetas de Windows.".into());
        }
        let title = wide("Elige una carpeta de fondos de pantalla");
        let mut display = [0u16; 260];
        let dialog = BROWSEINFOW {
            hwndOwner: owner,
            pszDisplayName: display.as_mut_ptr(),
            lpszTitle: title.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            ..std::mem::zeroed()
        };
        let item = SHBrowseForFolderW(&dialog);
        let result = if item.is_null() {
            Ok(None)
        } else {
            let mut buffer = vec![0u16; 32768];
            let success = SHGetPathFromIDListEx(
                item,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                GPFIDL_DEFAULT,
            );
            CoTaskMemFree(item.cast());
            if success == 0 {
                Err("No se pudo obtener la ruta de esa carpeta.".into())
            } else {
                let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
                Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..end]))))
            }
        };
        CoUninitialize();
        result
    }
}
