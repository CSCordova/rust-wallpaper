//! Exercises the actual native engine without modifying the user's library.
//! cargo run --example video_monitors_smoke -- <mp4> <webm> <png>
#![allow(dead_code)]
#[path = "../src/engine.rs"]
mod engine;
#[path = "../src/platform.rs"]
mod platform;
#[path = "../src/video.rs"]
mod video;
mod tray {
    pub fn repaint(ctx: &eframe::egui::Context, _: usize) {
        ctx.request_repaint();
    }
}

#[cfg(debug_assertions)]
fn main() {
    use engine::{Command, Engine};
    use luma_wallpaper::{
        media::Media,
        model::{AppliedWallpaper, MonitorTarget, Playback, Settings},
    };
    use std::{
        path::PathBuf,
        sync::{mpsc, Arc},
        thread,
        time::{Duration, Instant},
    };
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    assert_eq!(args.len(), 3, "Pass MP4, WebM and PNG fixture paths");
    let displays = platform::monitors();
    assert!(
        displays.len() >= 2,
        "Native multi-monitor test requires two connected monitors"
    );
    let config = |index: usize, path: PathBuf| {
        let settings = Settings {
            selected: Some(path),
            monitor: index,
            pause_fullscreen: false,
            pause_battery: false,
            ..Settings::default()
        };
        let mut applied = AppliedWallpaper::from_settings(&settings).unwrap();
        applied.device = Some(displays[index].id.clone());
        applied
    };
    let engine = Engine::new(eframe::egui::Context::default(), 0, vec![]);
    let wait = |predicate: &dyn Fn(&engine::Status) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let status = engine.snapshot();
            if predicate(&status) {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "Engine timed out: {:?}",
                status.error
            );
            thread::sleep(Duration::from_millis(50));
        }
    };
    let probe = || {
        let (tx, rx) = mpsc::sync_channel(1);
        engine.send(Command::Inspect(tx));
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    };
    engine.send(Command::Restore(vec![
        config(0, args[0].clone()),
        config(1, args[1].clone()),
    ]));
    let state = wait(&|s| s.screens.len() == 2);
    assert!(state.screens.iter().all(|s| s.decoder.is_some()));
    let before = probe();
    thread::sleep(Duration::from_millis(650));
    let after = probe();
    for ((id, a, decoder), (_, b, _)) in before.iter().zip(&after) {
        assert!((b - a).abs() > 0.15, "Video on {id} did not advance");
        println!("PLAYING {id}: {a:.3} -> {b:.3}, decoder={decoder}");
    }
    engine.send(Command::PauseMonitor(displays[0].id.clone(), true));
    wait(&|s| {
        s.screens
            .iter()
            .any(|s| s.applied.monitor == 0 && s.playback == Playback::Manual)
    });
    let before = probe();
    thread::sleep(Duration::from_millis(650));
    let after = probe();
    for ((id, a, _), (_, b, _)) in before.iter().zip(&after) {
        if id == &displays[0].id {
            assert!((b - a).abs() < 0.12, "Paused video kept advancing");
        } else {
            assert!((b - a).abs() > 0.15, "Pausing one screen stopped the other");
        }
    }
    println!("PASS: independent playback and pause");
    let bad = args[0].parent().unwrap().join("invalid.mp4");
    std::fs::write(&bad, b"invalid video").unwrap();
    let settings = Settings {
        selected: Some(bad),
        monitor: 0,
        ..Settings::default()
    };
    engine.send(Command::ApplyVideo(Box::new(settings)));
    let state = wait(&|s| s.error.is_some());
    assert_eq!(state.screens.len(), 2);
    assert!(state
        .screens
        .iter()
        .all(|s| s.applied.path != args[0].parent().unwrap().join("invalid.mp4")));
    println!(
        "PASS: corrupt video preserves existing wallpapers ({:?})",
        state.error
    );
    let settings = Settings {
        selected: Some(args[2].clone()),
        monitor_target: MonitorTarget::All,
        ..Settings::default()
    };
    let shared_image = Arc::new(Media::load(&args[2]).unwrap());
    engine.send(Command::Apply(
        shared_image.clone(),
        Box::new(settings),
        "fixture".into(),
    ));
    wait(&|s| s.screens.len() == displays.len() && s.screens.iter().all(|s| s.decoder.is_none()));
    println!("PASS: apply to all {} connected screens", displays.len());
    assert!(Arc::ptr_eq(
        &shared_image,
        &engine.cached_media(&args[2]).unwrap()
    ));
    println!("PASS: gallery and monitors share decoded image data");
    engine.send(Command::StopMonitor(displays[0].id.clone()));
    let state = wait(&|s| s.screens.len() == displays.len() - 1);
    assert_eq!(state.desired.len(), displays.len() - 1);
    println!("PASS: removing one screen preserves the others");
    let saved = state.desired;
    drop(engine);
    let engine = Engine::new(eframe::egui::Context::default(), 0, saved.clone());
    engine.send(Command::Restore(saved));
    let deadline = Instant::now() + Duration::from_secs(10);
    while engine.snapshot().screens.len() != displays.len() - 1 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(50));
    }
    engine.send(Command::Stop);
    let deadline = Instant::now() + Duration::from_secs(5);
    while engine.snapshot().active || !engine.snapshot().desired.is_empty() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(50));
    }
    println!("PASS: restore saved assignments and clear all");
}
#[cfg(not(debug_assertions))]
fn main() {
    eprintln!("Run this diagnostic in the debug profile.");
}
