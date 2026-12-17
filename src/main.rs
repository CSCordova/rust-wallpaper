#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "windows"))]
compile_error!("ur-wallpaper necesita Windows 10 u 11 para integrarse con el escritorio.");

mod app;
mod engine;
mod platform;
mod startup;
mod thumbnails;
mod tray;
mod video;

fn app_icon() -> eframe::egui::IconData {
    let mut rgba = vec![0; 64 * 64 * 4];
    for y in 0..64_i32 {
        for x in 0..64_i32 {
            let moon = (x - 30).pow(2) + (y - 33).pow(2) <= 26_i32.pow(2);
            let cutout = (x - 41).pow(2) + (y - 24).pow(2) <= 23_i32.pow(2);
            if moon && !cutout {
                let offset = ((y * 64 + x) * 4) as usize;
                rgba[offset..offset + 4].copy_from_slice(&[78, 104, 187, 255]);
            }
        }
    }
    eframe::egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
}

fn main() -> eframe::Result {
    if std::env::args().any(|arg| arg == "--close-window") {
        tray::request(tray::CLOSE_WINDOW);
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--quit") {
        tray::request(tray::EXIT);
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--hide") {
        tray::request(tray::HIDE);
        return Ok(());
    }
    let resume = std::env::args().any(|arg| arg == "--resume");
    let background = std::env::args().any(|arg| arg == "--background");
    let enable_autostart = std::env::args().any(|arg| arg == "--enable-autostart");
    let _instance = match tray::Instance::acquire(background) {
        Ok(Some(instance)) => instance,
        Ok(None) => return Ok(()),
        Err(error) => {
            eprintln!("{error}");
            return Ok(());
        }
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("ur-wallpaper · Fondos locales")
            .with_visible(!background)
            .with_taskbar(!background)
            .with_icon(app_icon())
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([1080.0, 690.0])
            .with_drag_and_drop(true),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "ur-wallpaper",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::WallpaperApp::new(
                cc,
                resume || background,
                background,
                enable_autostart,
            )))
        }),
    )
}
