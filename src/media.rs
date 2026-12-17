use image::{AnimationDecoder, ImageReader};
use std::{fs::File, io::BufReader, path::Path, time::Duration};

pub const MEMORY_LIMIT: usize = 128 * 1024 * 1024;
const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MAX_FRAMES: usize = 1500;

pub struct MediaFrame {
    /// Top-down 32-bit BGRX, ready for Windows DIB blitting.
    pub pixels: Vec<u32>,
    pub delay: Duration,
}

pub struct Media {
    pub width: u32,
    pub height: u32,
    pub original_size: [u32; 2],
    pub frames: Vec<MediaFrame>,
    pub duration: Duration,
}

impl Media {
    pub fn load(path: &Path) -> Result<Self, String> {
        let file =
            File::open(path).map_err(|e| format!("No se puede abrir {}: {e}", path.display()))?;
        if file.metadata().map_err(|e| e.to_string())?.len() > MAX_FILE_SIZE {
            return Err("El archivo supera 256 MB. Usa una versión más pequeña.".into());
        }
        let mut reader = ImageReader::new(BufReader::new(file))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits.clone());
        if reader.format() == Some(image::ImageFormat::Gif) {
            let mut decoder = image::codecs::gif::GifDecoder::new(reader.into_inner())
                .map_err(|e| format!("GIF inválido: {e}"))?;
            use image::ImageDecoder;
            decoder.set_limits(limits).map_err(|e| e.to_string())?;
            let (ow, oh) = decoder.dimensions();
            // Bound animation memory and the amount copied each frame.
            let scale = (1280.0 / ow as f64).min(720.0 / oh as f64).min(1.0);
            let width = (ow as f64 * scale).round().max(1.0) as u32;
            let height = (oh as f64 * scale).round().max(1.0) as u32;
            let frame_bytes = width as usize * height as usize * 4;
            let mut frames = Vec::new();
            let mut duration = Duration::ZERO;
            for decoded in decoder.into_frames() {
                if frames.len() >= MAX_FRAMES || (frames.len() + 1) * frame_bytes > MEMORY_LIMIT {
                    return Err("Este GIF necesita demasiada memoria (límite: 128 MB / 1500 fotogramas). Reduce su resolución o duración.".into());
                }
                let frame = decoded.map_err(|e| format!("No se pudo decodificar el GIF: {e}"))?;
                let (num, den) = frame.delay().numer_denom_ms();
                let delay = if num == 0 {
                    Duration::from_millis(100)
                } else {
                    Duration::from_secs_f64(num as f64 / den.max(1) as f64 / 1000.0)
                };
                let resized = image::imageops::resize(
                    frame.buffer(),
                    width,
                    height,
                    image::imageops::FilterType::Triangle,
                );
                frames.push(MediaFrame {
                    pixels: bgrx(&resized),
                    delay,
                });
                duration += delay;
            }
            if frames.is_empty() {
                return Err("El GIF no contiene fotogramas.".into());
            }
            Ok(Self {
                width,
                height,
                original_size: [ow, oh],
                frames,
                duration,
            })
        } else {
            let decoded = reader
                .decode()
                .map_err(|e| format!("Imagen no compatible o dañada: {e}"))?;
            let original_size = [decoded.width(), decoded.height()];
            let decoded = if decoded.width() > 3840 || decoded.height() > 2160 {
                decoded.resize(3840, 2160, image::imageops::FilterType::Lanczos3)
            } else {
                decoded
            };
            let width = decoded.width();
            let height = decoded.height();
            let frame = MediaFrame {
                pixels: bgrx(&decoded.to_rgba8()),
                delay: Duration::from_secs(1),
            };
            Ok(Self {
                width,
                height,
                original_size,
                frames: vec![frame],
                duration: Duration::ZERO,
            })
        }
    }

    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }

    pub fn bytes(&self) -> usize {
        self.frames.iter().map(|f| f.pixels.len() * 4).sum()
    }

    /// Small, bilinear BGRX-to-RGBA preview. Never creates a full-size RGBA copy.
    pub fn preview_rgba(
        &self,
        frame: usize,
        max_width: u32,
        max_height: u32,
    ) -> (u32, u32, Vec<u8>) {
        let scale = (max_width.max(1) as f64 / self.width as f64)
            .min(max_height.max(1) as f64 / self.height as f64)
            .min(1.0);
        let width = (self.width as f64 * scale).round().max(1.0) as u32;
        let height = (self.height as f64 * scale).round().max(1.0) as u32;
        let pixels = &self.frames[frame].pixels;
        let mut out = vec![0; width as usize * height as usize * 4];
        for y in 0..height {
            let sy = ((y as f64 + 0.5) * self.height as f64 / height as f64 - 0.5).max(0.0);
            let y0 = (sy as u32).min(self.height - 1);
            let y1 = (y0 + 1).min(self.height - 1);
            let fy = sy - y0 as f64;
            for x in 0..width {
                let sx = ((x as f64 + 0.5) * self.width as f64 / width as f64 - 0.5).max(0.0);
                let x0 = (sx as u32).min(self.width - 1);
                let x1 = (x0 + 1).min(self.width - 1);
                let fx = sx - x0 as f64;
                let samples = [
                    pixels[(y0 * self.width + x0) as usize],
                    pixels[(y0 * self.width + x1) as usize],
                    pixels[(y1 * self.width + x0) as usize],
                    pixels[(y1 * self.width + x1) as usize],
                ];
                let offset = ((y * width + x) * 4) as usize;
                for (channel, shift) in [16, 8, 0].into_iter().enumerate() {
                    let c = samples.map(|p| ((p >> shift) & 255) as f64);
                    out[offset + channel] = ((c[0] * (1.0 - fx) + c[1] * fx) * (1.0 - fy)
                        + (c[2] * (1.0 - fx) + c[3] * fx) * fy)
                        .round() as u8;
                }
                out[offset + 3] = 255;
            }
        }
        (width, height, out)
    }

    pub fn frame_at(&self, elapsed: Duration) -> usize {
        if !self.animated() || self.duration.is_zero() {
            return 0;
        }
        let mut time = elapsed.as_nanos() % self.duration.as_nanos();
        for (index, frame) in self.frames.iter().enumerate() {
            if time < frame.delay.as_nanos() {
                return index;
            }
            time -= frame.delay.as_nanos();
        }
        0
    }
}

fn bgrx(image: &image::RgbaImage) -> Vec<u32> {
    image
        .pixels()
        .map(|p| {
            // Transparent assets are composited over the same dark background as Fit mode.
            let a = p[3] as u32;
            let r = (p[0] as u32 * a + 15 * (255 - a)) / 255;
            let g = (p[1] as u32 * a + 21 * (255 - a)) / 255;
            let b = (p[2] as u32 * a + 32 * (255 - a)) / 255;
            (r << 16) | (g << 8) | b
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_obeys_frame_delays_and_loops() {
        let media = Media {
            width: 1,
            height: 1,
            original_size: [1, 1],
            frames: vec![
                MediaFrame {
                    pixels: vec![0],
                    delay: Duration::from_millis(100),
                },
                MediaFrame {
                    pixels: vec![1],
                    delay: Duration::from_millis(250),
                },
            ],
            duration: Duration::from_millis(350),
        };
        for (millis, index) in [(0, 0), (99, 0), (100, 1), (349, 1), (350, 0), (701, 0)] {
            assert_eq!(media.frame_at(Duration::from_millis(millis)), index);
        }
    }
    #[test]
    fn transparency_is_composited_in_bgr_order() {
        let image =
            image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 255, 255, 255, 0]).unwrap();
        assert_eq!(bgrx(&image), vec![0xff0000, 0x0f1520]);
    }
}
