//! Current-user logon registration; no service, elevation or scheduled task.
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "ur-wallpaper";
const LEGACY_VALUE_NAME: &str = "LumaWallpaper";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn command(executable: &Path) -> Result<Vec<u16>, String> {
    let path: Vec<_> = executable.as_os_str().encode_wide().collect();
    if path.contains(&0) || path.contains(&(b'"' as u16)) {
        return Err("Ruta del ejecutable inválida.".into());
    }
    let mut command = vec![b'"' as u16];
    command.extend(path);
    command.extend("\" --background --resume".encode_utf16());
    // Windows documents a 260-character limit for Run values.
    if command.len() > 259 {
        return Err("La ruta de ur-wallpaper es demasiado larga para el inicio de Windows. Muévela a una carpeta más corta.".into());
    }
    command.push(0);
    Ok(command)
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut key = std::ptr::null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        if status != ERROR_SUCCESS {
            return Err(format!(
                "No se pudo abrir la configuración de inicio de Windows ({status})."
            ));
        }
        let result = if enabled {
            match std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| command(&exe))
            {
                Ok(command) => RegSetValueExW(
                    key,
                    wide(VALUE_NAME).as_ptr(),
                    0,
                    REG_SZ,
                    command.as_ptr().cast(),
                    (command.len() * 2) as u32,
                ),
                Err(error) => {
                    RegCloseKey(key);
                    return Err(error);
                }
            }
        } else {
            RegDeleteValueW(key, wide(VALUE_NAME).as_ptr())
        };
        if result != ERROR_SUCCESS && (enabled || result != ERROR_FILE_NOT_FOUND) {
            RegCloseKey(key);
            return Err(format!(
                "No se pudo cambiar el inicio con Windows ({result})."
            ));
        }
        // Replace the old Run value only after the new command was saved.
        // Disabling startup also removes an entry left by an older version.
        let legacy = RegDeleteValueW(key, wide(LEGACY_VALUE_NAME).as_ptr());
        RegCloseKey(key);
        if legacy != ERROR_SUCCESS && legacy != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "No se pudo actualizar el registro anterior de inicio ({legacy})."
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_quotes_spaces_and_always_starts_in_background() {
        let text = String::from_utf16_lossy(
            &command(Path::new("C:\\Mis apps\\ur-wallpaper.exe")).unwrap(),
        );
        assert_eq!(
            text,
            "\"C:\\Mis apps\\ur-wallpaper.exe\" --background --resume\0"
        );
    }
    #[test]
    fn rejects_command_injection_and_overlong_run_paths() {
        assert!(command(Path::new("C:\\ur-wallpaper\" --other.exe")).is_err());
        assert!(command(Path::new(&format!(
            "C:\\{}\\ur-wallpaper.exe",
            "a".repeat(260)
        )))
        .is_err());
    }
}
