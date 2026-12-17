use image::{
    codecs::gif::{GifEncoder, Repeat},
    Delay, Frame, Rgba, RgbaImage,
};
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ur_wallpaper::media::Media;

struct TempFile(PathBuf);
impl TempFile {
    fn new(extension: &str) -> Self {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "ur-wallpaper-test-{}-{id}.{extension}",
            std::process::id()
        )))
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn decodes_a_local_png_with_no_animation_loop() {
    let file = TempFile::new("png");
    RgbaImage::from_pixel(7, 5, Rgba([11, 22, 33, 255]))
        .save(&file.0)
        .unwrap();
    let media = Media::load(&file.0).unwrap();
    assert_eq!(media.original_size, [7, 5]);
    assert!(!media.animated());
    assert_eq!(media.frames[0].pixels[0], 0x0b1621);
    assert_eq!(media.frame_at(Duration::from_secs(1_000_000)), 0);
}

#[test]
fn decodes_a_local_gif_and_keeps_its_frame_delays() {
    let file = TempFile::new("gif");
    {
        let mut encoder = GifEncoder::new(std::fs::File::create(&file.0).unwrap());
        encoder.set_repeat(Repeat::Infinite).unwrap();
        for (color, delay) in [([255, 0, 0, 255], 100), ([0, 0, 255, 255], 200)] {
            encoder
                .encode_frame(Frame::from_parts(
                    RgbaImage::from_pixel(10, 8, Rgba(color)),
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay, 1),
                ))
                .unwrap();
        }
    }
    let media = Media::load(&file.0).unwrap();
    assert!(media.animated());
    assert_eq!(media.duration, Duration::from_millis(300));
    assert_eq!(media.frames[0].pixels[0], 0xff0000);
    assert_eq!(media.frames[1].pixels[0], 0x0000ff);
    assert_eq!(media.frame_at(Duration::from_millis(100)), 1);
    assert_eq!(media.frame_at(Duration::from_millis(300)), 0);
}

#[test]
fn corrupt_local_file_returns_an_actionable_error() {
    let file = TempFile::new("gif");
    std::fs::write(&file.0, b"this is not an image").unwrap();
    assert!(Media::load(&file.0)
        .err()
        .unwrap()
        .contains("Imagen no compatible"));
}

#[test]
fn oversized_image_dimensions_are_rejected_before_decode() {
    let file = TempFile::new("png");
    RgbaImage::from_pixel(8193, 1, Rgba([0, 0, 0, 255]))
        .save(&file.0)
        .unwrap();
    assert!(Media::load(&file.0).is_err());
}

#[test]
fn excessive_gif_frame_count_is_rejected_instead_of_truncated() {
    let file = TempFile::new("gif");
    {
        let mut encoder = GifEncoder::new(std::fs::File::create(&file.0).unwrap());
        for _ in 0..1501 {
            encoder
                .encode_frame(Frame::new(RgbaImage::from_pixel(
                    1,
                    1,
                    Rgba([20, 40, 60, 255]),
                )))
                .unwrap();
        }
    }
    assert!(Media::load(&file.0)
        .err()
        .unwrap()
        .contains("demasiada memoria"));
}
