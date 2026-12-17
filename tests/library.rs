use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ur_wallpaper::{
    library::{self, Kind},
    media::{Media, MediaFrame},
    model::{AppliedWallpaper, Fit, Settings},
};

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ur-wallpaper-library-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let Ok(real) = self.0.canonicalize() else {
            return;
        };
        let temp = std::env::temp_dir().canonicalize().unwrap();
        if real.parent() == Some(temp.as_path())
            && real
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("ur-wallpaper-library-test-")
        {
            let _ = fs::remove_dir_all(real);
        }
    }
}

#[test]
fn lists_only_wallpapers_and_folders_without_walking_the_tree() {
    let sandbox = Sandbox::new();
    let roots = vec![sandbox.0.clone()];
    fs::create_dir(sandbox.0.join("Paisajes")).unwrap();
    for name in [
        "Paisajes/oculto.png",
        "Zebra.GIF",
        "aurora.jpg",
        "notas.txt",
        "video.mp4",
    ] {
        fs::write(sandbox.0.join(name), b"example").unwrap();
    }
    let listing = library::scan(&sandbox.0, &roots).unwrap();
    assert_eq!(
        listing
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Paisajes", "aurora.jpg", "video.mp4", "Zebra.GIF"]
    );
    assert_eq!(listing.entries[0].kind, Kind::Folder);
    assert_eq!(listing.entries[2].kind, Kind::Video);
    assert_eq!(listing.entries[3].kind, Kind::Gif);
    assert!(!listing.limited);
}

#[test]
fn rejects_escaping_the_library_and_windows_reserved_names() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("Biblioteca");
    fs::create_dir(&root).unwrap();
    let roots = vec![root.clone()];
    for name in [
        "../fuera", "C:\\otra", "..", "CON", "nul.png", "LPT9.gif", "nombre.",
    ] {
        assert!(
            library::create_folder(&root, name, &roots).is_err(),
            "accepted {name}"
        );
    }
    assert!(library::scan(&root.join(".."), &roots).is_err());
    assert!(library::create_folder(&sandbox.0, "Fuera", &roots).is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
}

#[test]
fn rename_never_replaces_an_existing_wallpaper() {
    let sandbox = Sandbox::new();
    let roots = vec![sandbox.0.clone()];
    let first = sandbox.0.join("uno.png");
    let second = sandbox.0.join("dos.png");
    fs::write(&first, b"first").unwrap();
    fs::write(&second, b"second").unwrap();
    assert!(library::rename(&first, "dos.png", &roots).is_err());
    assert_eq!(fs::read(&first).unwrap(), b"first");
    assert_eq!(fs::read(&second).unwrap(), b"second");
    let renamed = library::rename(&first, "tres.png", &roots).unwrap();
    assert!(!first.exists());
    assert_eq!(fs::read(renamed).unwrap(), b"first");
}

#[test]
fn creates_moves_and_remaps_files_without_changing_other_references() {
    let sandbox = Sandbox::new();
    let roots = vec![sandbox.0.clone()];
    let folder = library::create_folder(&sandbox.0, "Noche", &roots).unwrap();
    let original = sandbox.0.join("luna.gif");
    fs::write(&original, b"moon").unwrap();
    let moved = library::move_into(&original, &folder, &roots).unwrap();
    assert!(!original.exists());
    assert_eq!(fs::read(&moved).unwrap(), b"moon");
    let renamed_folder = library::rename(&folder, "Paisajes", &roots).unwrap();
    assert_eq!(
        library::remap(&moved, &folder, &renamed_folder),
        renamed_folder.join("luna.gif")
    );
    let mut settings = Settings {
        files: vec![moved.clone()],
        selected: Some(moved.clone()),
        browse_dir: Some(folder.clone()),
        ..Settings::default()
    };
    settings.remap_paths(&folder, &renamed_folder);
    assert_eq!(settings.files, vec![renamed_folder.join("luna.gif")]);
    assert_eq!(settings.selected, Some(renamed_folder.join("luna.gif")));
    assert_eq!(settings.browse_dir, Some(renamed_folder.clone()));
    let unrelated = sandbox.0.join("Noche2/fondo.png");
    assert_eq!(
        library::remap(&unrelated, &folder, &renamed_folder),
        unrelated
    );
    assert!(library::move_into(&renamed_folder, &renamed_folder, &roots).is_err());
    assert!(library::rename(&sandbox.0, "Otro", &roots).is_err());
}

#[test]
fn import_copies_the_file_and_keeps_both_existing_files_intact() {
    let sandbox = Sandbox::new();
    let destination = sandbox.0.join("Biblioteca");
    fs::create_dir(&destination).unwrap();
    let source = sandbox.0.join("exterior.webp");
    fs::write(&source, b"original").unwrap();
    let roots = vec![destination.clone()];
    let copied = library::copy_into(&source, &destination, &roots).unwrap();
    assert_eq!(fs::read(&source).unwrap(), b"original");
    assert_eq!(fs::read(&copied).unwrap(), b"original");
    fs::write(&copied, b"edited").unwrap();
    assert!(library::copy_into(&source, &destination, &roots).is_err());
    assert_eq!(fs::read(copied).unwrap(), b"edited");
    assert_eq!(fs::read(source).unwrap(), b"original");
}

#[test]
fn old_settings_keep_existing_files_and_default_to_an_empty_folder_library() {
    let settings: Settings =
        serde_json::from_str(r#"{"files":["foto.png"],"selected":"foto.png","monitor":1}"#)
            .unwrap();
    assert_eq!(settings.files, vec![PathBuf::from("foto.png")]);
    assert_eq!(settings.monitor, 1);
    assert!(settings.folders.is_empty());
    assert!(settings.browse_dir.is_none());
    assert!(!settings.start_with_windows);
}

#[test]
fn restores_the_last_applied_wallpaper_instead_of_the_last_preview() {
    let mut settings = Settings {
        selected: Some("aplicado.png".into()),
        monitor: 1,
        fit: Fit::Fit,
        fps: 12,
        ..Settings::default()
    };
    let applied = AppliedWallpaper::from_settings(&settings).unwrap();
    settings.selected = Some("solo-vista-previa.gif".into());
    settings.monitor = 0;
    settings.fps = 60;
    applied.restore(&mut settings);
    assert_eq!(settings.selected, Some(PathBuf::from("aplicado.png")));
    assert_eq!(
        (settings.monitor, settings.fps, settings.fit),
        (1, 12, Fit::Fit)
    );
    settings.last_applied = Some(applied);
    settings.remap_paths(
        std::path::Path::new("aplicado.png"),
        std::path::Path::new("renombrado.png"),
    );
    assert_eq!(
        settings.last_applied.unwrap().path,
        PathBuf::from("renombrado.png")
    );
}

#[test]
fn small_preview_preserves_aspect_and_color_without_full_resolution_copy() {
    let media = Media {
        width: 1600,
        height: 400,
        original_size: [1600, 400],
        frames: vec![MediaFrame {
            pixels: vec![0xff4400; 1600 * 400],
            delay: Duration::ZERO,
        }],
        duration: Duration::ZERO,
    };
    let (width, height, rgba) = media.preview_rgba(0, 400, 300);
    assert_eq!((width, height), (400, 100));
    assert_eq!(rgba.len(), 400 * 100 * 4);
    assert!(rgba
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p == &[255, 68, 0, 255]));
}
