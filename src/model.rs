use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    #[default]
    Fill,
    Fit,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorTarget {
    #[default]
    One,
    All,
    Selected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedWallpaper {
    pub path: PathBuf,
    pub monitor: usize,
    #[serde(default)]
    pub device: Option<String>,
    pub fps: u32,
    pub fit: Fit,
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
}

impl AppliedWallpaper {
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        Some(Self {
            path: settings.selected.clone()?,
            monitor: settings.monitor,
            device: None,
            fps: settings.fps,
            fit: settings.fit,
            pause_fullscreen: settings.pause_fullscreen,
            pause_battery: settings.pause_battery,
        })
    }

    pub fn restore(&self, settings: &mut Settings) {
        settings.selected = Some(self.path.clone());
        settings.monitor = self.monitor;
        settings.fps = self.fps.clamp(1, 60);
        settings.fit = self.fit;
        settings.pause_fullscreen = self.pause_fullscreen;
        settings.pause_battery = self.pause_battery;
    }
}

impl Fit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => "Rellenar",
            Self::Fit => "Ajustar",
            Self::Stretch => "Estirar",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub files: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub browse_dir: Option<PathBuf>,
    pub selected: Option<PathBuf>,
    pub last_applied: Option<AppliedWallpaper>,
    pub wallpapers: Vec<AppliedWallpaper>,
    pub layout_saved: bool,
    pub monitor_target: MonitorTarget,
    pub selected_monitors: Vec<String>,
    pub start_with_windows: bool,
    pub monitor: usize,
    pub fps: u32,
    pub fit: Fit,
    pub pause_fullscreen: bool,
    pub pause_battery: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            folders: Vec::new(),
            browse_dir: None,
            selected: None,
            last_applied: None,
            wallpapers: Vec::new(),
            layout_saved: false,
            monitor_target: MonitorTarget::One,
            selected_monitors: Vec::new(),
            start_with_windows: false,
            monitor: 0,
            fps: 24,
            fit: Fit::Fill,
            pause_fullscreen: true,
            pause_battery: true,
        }
    }
}

impl Settings {
    pub fn remap_paths(&mut self, old: &std::path::Path, new: &std::path::Path) {
        for path in &mut self.files {
            *path = crate::library::remap(path, old, new);
        }
        if let Some(path) = &mut self.selected {
            *path = crate::library::remap(path, old, new);
        }
        if let Some(path) = &mut self.browse_dir {
            *path = crate::library::remap(path, old, new);
        }
        if let Some(applied) = &mut self.last_applied {
            applied.path = crate::library::remap(&applied.path, old, new);
        }
        for applied in &mut self.wallpapers {
            applied.path = crate::library::remap(&applied.path, old, new);
        }
    }

    pub fn saved_wallpapers(&self) -> Vec<AppliedWallpaper> {
        if self.layout_saved {
            self.wallpapers.clone()
        } else {
            self.last_applied
                .clone()
                .or_else(|| AppliedWallpaper::from_settings(self))
                .into_iter()
                .collect()
        }
    }

    pub fn targets(&self, devices: &[String]) -> Vec<usize> {
        devices
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                match self.monitor_target {
                    MonitorTarget::One => i == self.monitor,
                    MonitorTarget::All => true,
                    MonitorTarget::Selected => self.selected_monitors.contains(id),
                }
                .then_some(i)
            })
            .collect()
    }

    pub fn path() -> PathBuf {
        // Stable on-disk name: retain existing settings and locally owned albums
        // across the application rename without moving the user's files.
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("LumaWallpaper")
            .join("settings.json")
    }

    pub fn albums_path() -> PathBuf {
        Self::path()
            .parent()
            .expect("settings parent")
            .join("Álbumes")
    }

    pub fn load() -> Result<Self, String> {
        match fs::read(Self::path()) {
            Ok(bytes) => {
                let mut settings: Self = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("No se pudo leer la configuración: {e}"))?;
                settings.fps = settings.fps.clamp(1, 60);
                Ok(settings)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("No se pudo abrir la configuración: {e}")),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        fs::create_dir_all(path.parent().ok_or("Ruta de configuración inválida")?)
            .map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Keep the last good file if writing the new settings fails.
        let pending = path.with_extension("tmp");
        fs::write(&pending, data).map_err(|e| e.to_string())?;
        fs::rename(pending, path).map_err(|e| format!("No se pudieron guardar los ajustes: {e}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Running,
    Manual,
    Fullscreen,
    Battery,
    Locked,
    DisplayOff,
}

impl Playback {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Activo en el escritorio",
            Self::Manual => "En pausa",
            Self::Fullscreen => "En pausa por pantalla completa",
            Self::Battery => "En pausa por batería",
            Self::Locked => "En pausa por sesión bloqueada",
            Self::DisplayOff => "En pausa por pantalla apagada",
        }
    }
}

pub fn playback_policy(
    settings: &Settings,
    manual: bool,
    locked: bool,
    display_off: bool,
    on_battery: bool,
    fullscreen: bool,
) -> Playback {
    if manual {
        Playback::Manual
    } else if locked {
        Playback::Locked
    } else if display_off {
        Playback::DisplayOff
    } else if settings.pause_battery && on_battery {
        Playback::Battery
    } else if settings.pause_fullscreen && fullscreen {
        Playback::Fullscreen
    } else {
        Playback::Running
    }
}

/// Source and destination rectangles, in pixels. Fill crops symmetrically.
pub fn placement(sw: i32, sh: i32, dw: i32, dh: i32, fit: Fit) -> ([i32; 4], [i32; 4]) {
    if fit == Fit::Stretch {
        return ([0, 0, sw, sh], [0, 0, dw, dh]);
    }
    let scale_x = dw as f64 / sw.max(1) as f64;
    let scale_y = dh as f64 / sh.max(1) as f64;
    if fit == Fit::Fit {
        let scale = scale_x.min(scale_y);
        let w = ((sw as f64 * scale).round() as i32).max(1);
        let h = ((sh as f64 * scale).round() as i32).max(1);
        ([0, 0, sw, sh], [(dw - w) / 2, (dh - h) / 2, w, h])
    } else {
        let scale = scale_x.max(scale_y);
        let w = ((dw as f64 / scale).round() as i32).clamp(1, sw.max(1));
        let h = ((dh as f64 / scale).round() as i32).clamp(1, sh.max(1));
        ([(sw - w) / 2, (sh - h) / 2, w, h], [0, 0, dw, dh])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_crops_landscape_for_portrait_screen() {
        assert_eq!(
            placement(1920, 1080, 1080, 1920, Fit::Fill),
            ([656, 0, 608, 1080], [0, 0, 1080, 1920])
        );
    }

    #[test]
    fn fit_preserves_image_with_letterbox() {
        assert_eq!(
            placement(1920, 1080, 1000, 1000, Fit::Fit),
            ([0, 0, 1920, 1080], [0, 218, 1000, 563])
        );
    }

    #[test]
    fn pause_reasons_have_priority_and_respect_settings() {
        let settings = Settings::default();
        assert_eq!(
            playback_policy(&settings, false, false, false, true, true),
            Playback::Battery
        );
        assert_eq!(
            playback_policy(&settings, false, true, false, true, true),
            Playback::Locked
        );
        assert_eq!(
            playback_policy(&settings, true, true, true, true, true),
            Playback::Manual
        );
        let disabled = Settings {
            pause_battery: false,
            pause_fullscreen: false,
            ..settings
        };
        assert_eq!(
            playback_policy(&disabled, false, false, false, true, true),
            Playback::Running
        );
    }
}
