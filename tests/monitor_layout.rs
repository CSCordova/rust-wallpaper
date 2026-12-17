use luma_wallpaper::{
    library::{self, Kind},
    model::{AppliedWallpaper, MonitorTarget, Settings},
};
use std::path::{Path, PathBuf};

#[test]
fn targets_one_all_or_a_subset_of_three_monitors_without_duplicates() {
    let devices = vec!["DISPLAY-A".into(), "DISPLAY-B".into(), "DISPLAY-C".into()];
    let mut settings = Settings {
        monitor: 1,
        ..Settings::default()
    };
    assert_eq!(settings.targets(&devices), vec![1]);
    settings.monitor_target = MonitorTarget::All;
    assert_eq!(settings.targets(&devices), vec![0, 1, 2]);
    settings.monitor_target = MonitorTarget::Selected;
    settings.selected_monitors = vec![
        "DISPLAY-C".into(),
        "DISPLAY-A".into(),
        "DISPLAY-C".into(),
        "disconnected".into(),
    ];
    assert_eq!(settings.targets(&devices), vec![0, 2]);
    assert!(settings.targets(&[]).is_empty());
    settings.selected_monitors.clear();
    assert!(settings.targets(&devices).is_empty());
}

#[test]
fn migrates_legacy_settings_but_does_not_resurrect_explicitly_removed_wallpapers() {
    let mut settings: Settings =
        serde_json::from_str(r#"{"selected":"old.gif","monitor":2}"#).unwrap();
    let legacy = settings.saved_wallpapers();
    assert_eq!(legacy.len(), 1);
    assert_eq!(legacy[0].monitor, 2);
    assert_eq!(legacy[0].path, PathBuf::from("old.gif"));
    settings.layout_saved = true;
    assert!(settings.saved_wallpapers().is_empty());
    settings.wallpapers = legacy;
    settings.selected = Some("preview.mp4".into());
    assert_eq!(
        settings.saved_wallpapers()[0].path,
        PathBuf::from("old.gif")
    );
}

#[test]
fn keeps_independent_assignments_and_remaps_all_paths() {
    let mut settings = Settings {
        layout_saved: true,
        selected: Some("album/one.mp4".into()),
        ..Settings::default()
    };
    let mut first = AppliedWallpaper::from_settings(&settings).unwrap();
    first.device = Some("DISPLAY-A".into());
    let mut second = first.clone();
    second.monitor = 2;
    second.device = Some("DISPLAY-C".into());
    second.path = "album/two.webm".into();
    settings.wallpapers = vec![first, second];
    settings.remap_paths(Path::new("album"), Path::new("renamed"));
    let restored: Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert_eq!(restored.saved_wallpapers().len(), 2);
    assert_eq!(
        restored.wallpapers[0].path,
        PathBuf::from("renamed/one.mp4")
    );
    assert_eq!(
        restored.wallpapers[1].path,
        PathBuf::from("renamed/two.webm")
    );
    assert_eq!(restored.wallpapers[1].device.as_deref(), Some("DISPLAY-C"));
}

#[test]
fn includes_local_video_formats_in_the_gallery_and_preserves_image_classification() {
    for file in ["video.MP4", "video.WebM"] {
        assert!(library::supported(Path::new(file)));
        assert!(library::is_video(Path::new(file)));
        assert_eq!(library::media_kind(Path::new(file)), Kind::Video);
    }
    assert_eq!(library::media_kind(Path::new("image.webp")), Kind::Image);
    assert_eq!(library::media_kind(Path::new("animation.gif")), Kind::Gif);
    assert!(!library::supported(Path::new("script.html")));
}
