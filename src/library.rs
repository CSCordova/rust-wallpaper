//! Local, shallow directory browsing and explicit file operations.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Gif,
    Video,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Carpeta",
            Self::Image => "Imagen",
            Self::Gif => "GIF",
            Self::Video => "Video",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub search: String,
    pub kind: Kind,
    pub bytes: u64,
}

pub struct Listing {
    pub entries: Vec<Entry>,
    pub limited: bool,
}
const ENTRY_LIMIT: usize = 50_000;

pub fn supported(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        matches!(
            ext.to_string_lossy().to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "mp4" | "webm"
        )
    })
}

pub fn is_video(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        matches!(
            ext.to_string_lossy().to_ascii_lowercase().as_str(),
            "mp4" | "webm"
        )
    })
}

pub fn media_kind(path: &Path) -> Kind {
    if is_video(path) {
        Kind::Video
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
    {
        Kind::Gif
    } else {
        Kind::Image
    }
}

fn entry(path: PathBuf, kind: Kind, bytes: u64) -> Entry {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let search = name.to_lowercase();
    Entry {
        path,
        name,
        search,
        kind,
        bytes,
    }
}

pub fn album_entry(path: PathBuf) -> Entry {
    entry(path, Kind::Folder, 0)
}

pub fn loose_files(files: &[PathBuf]) -> Listing {
    let mut entries: Vec<_> = files
        .iter()
        .filter(|p| supported(p))
        .map(|p| {
            entry(
                p.clone(),
                media_kind(p),
                fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            )
        })
        .collect();
    sort(&mut entries);
    Listing {
        entries,
        limited: false,
    }
}

pub fn scan(path: &Path, roots: &[PathBuf]) -> Result<Listing, String> {
    checked_directory(path, roots)?;
    let directory =
        fs::read_dir(path).map_err(|e| format!("No se puede abrir {}: {e}", path.display()))?;
    let mut entries = Vec::new();
    let mut limited = false;
    for child in directory {
        let child = child.map_err(|e| format!("No se pudo leer una entrada: {e}"))?;
        let file_type = child.file_type().map_err(|e| e.to_string())?;
        // Do not follow junctions/symlinks outside the linked library.
        if file_type.is_symlink() {
            continue;
        }
        let path = child.path();
        let kind = if file_type.is_dir() {
            Kind::Folder
        } else if file_type.is_file() && supported(&path) {
            media_kind(&path)
        } else {
            continue;
        };
        if entries.len() == ENTRY_LIMIT {
            limited = true;
            break;
        }
        let bytes = if kind == Kind::Folder {
            0
        } else {
            child.metadata().map(|m| m.len()).unwrap_or(0)
        };
        entries.push(entry(path, kind, bytes));
    }
    sort(&mut entries);
    Ok(Listing { entries, limited })
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        (a.kind != Kind::Folder)
            .cmp(&(b.kind != Kind::Folder))
            .then_with(|| a.search.cmp(&b.search))
    });
}

pub fn valid_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name != name.trim()
        || name.ends_with('.')
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err(
            "Escribe un nombre sin barras, caracteres especiales ni puntos o espacios al final."
                .into(),
        );
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"));
    if reserved {
        return Err("Ese nombre está reservado por Windows. Elige otro.".into());
    }
    Ok(())
}

pub fn checked_directory(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let real = fs::canonicalize(path).map_err(|e| format!("La carpeta no está disponible: {e}"))?;
    if !real.is_dir() {
        return Err("El destino debe ser una carpeta.".into());
    }
    if roots
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .any(|root| real.starts_with(root))
    {
        Ok(real)
    } else {
        Err("Elige una carpeta dentro de las carpetas añadidas a la biblioteca.".into())
    }
}

fn checked_source(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if metadata.file_type().is_symlink() {
        return Err("No se pueden mover ni renombrar enlaces.".into());
    }
    if metadata.is_file() && !supported(path) {
        return Err("Solo puedes organizar archivos de fondos compatibles.".into());
    }
    let real = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let roots: Vec<_> = roots
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    if roots.iter().any(|r| r.starts_with(&real)) {
        return Err("No se puede modificar una carpeta raíz de la biblioteca.".into());
    }
    if !roots.iter().any(|r| real.starts_with(r)) {
        return Err(
            "Añade primero la carpeta del archivo a la biblioteca para organizarlo.".into(),
        );
    }
    Ok(real)
}

pub fn create_folder(parent: &Path, name: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    valid_name(name)?;
    checked_directory(parent, roots)?;
    let target = parent.join(name);
    fs::create_dir(&target).map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    Ok(target)
}

pub fn rename(source: &Path, name: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    valid_name(name)?;
    checked_source(source, roots)?;
    let target = source
        .parent()
        .ok_or("El archivo no tiene carpeta de origen")?
        .join(name);
    if source.is_file() && !supported(&target) {
        return Err("Conserva una extensión compatible: PNG, JPG, GIF, WebP o BMP.".into());
    }
    if target == source {
        return Ok(target);
    }
    move_no_replace(source, &target)?;
    Ok(target)
}

pub fn move_into(source: &Path, destination: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let real_source = checked_source(source, roots)?;
    let real_destination = checked_directory(destination, roots)?;
    if real_destination.starts_with(&real_source) {
        return Err("Una carpeta no puede moverse dentro de sí misma.".into());
    }
    let target = destination.join(source.file_name().ok_or("Nombre de archivo inválido")?);
    if source
        .parent()
        .and_then(|p| fs::canonicalize(p).ok())
        .as_ref()
        == Some(&real_destination)
    {
        return Ok(source.to_owned());
    }
    move_no_replace(source, &target)?;
    Ok(target)
}

fn move_no_replace(source: &Path, target: &Path) -> Result<(), String> {
    // The Windows call fails atomically when the destination exists: never
    // overwrite a wallpaper if another process creates the name concurrently.
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_COPY_ALLOWED};
        let source: Vec<_> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let target: Vec<_> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_COPY_ALLOWED) } == 0 {
            return Err(format!(
                "No se pudo mover o renombrar. No se reemplazan archivos existentes: {}",
                io::Error::last_os_error()
            ));
        }
    }
    #[cfg(not(windows))]
    {
        if target.exists() {
            return Err("Ya existe un archivo con ese nombre.".into());
        }
        fs::rename(source, target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn copy_into(source: &Path, destination: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    checked_directory(destination, roots)?;
    if !supported(source) {
        return Err("Elige una imagen o GIF compatible.".into());
    }
    let target = destination.join(source.file_name().ok_or("Nombre inválido")?);
    if fs::canonicalize(source).ok() == fs::canonicalize(&target).ok() && target.exists() {
        return Ok(target);
    }
    let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
    if !is_video(source) && input.metadata().map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
        return Err("El archivo supera 256 MB.".into());
    }
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| format!("No se pudo importar. No se reemplazan archivos existentes: {e}"))?;
    if let Err(error) = io::copy(&mut input, &mut output).and_then(|_| output.sync_all()) {
        drop(output);
        let _ = fs::remove_file(&target);
        return Err(format!("No se pudo terminar la copia: {error}"));
    }
    Ok(target)
}

pub fn remap(path: &Path, old: &Path, new: &Path) -> PathBuf {
    path.strip_prefix(old)
        .map(|suffix| new.join(suffix))
        .unwrap_or_else(|_| path.to_owned())
}
