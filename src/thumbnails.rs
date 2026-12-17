use eframe::egui;
use image::{AnimationDecoder, ImageDecoder, ImageReader};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
};

const CACHE_LIMIT: usize = 64;
const QUEUE_LIMIT: usize = 24;
const WIDTH: u32 = 256;
const HEIGHT: u32 = 192;

struct Job {
    generation: u64,
    path: PathBuf,
    album: bool,
}
struct Ready {
    generation: u64,
    path: PathBuf,
    image: Result<egui::ColorImage, String>,
}
struct Cached {
    texture: Option<egui::TextureHandle>,
    touched: u64,
}

pub struct Thumbnails {
    tx: Option<mpsc::SyncSender<Job>>,
    rx: mpsc::Receiver<Ready>,
    worker: Option<thread::JoinHandle<()>>,
    visible: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    cache: HashMap<PathBuf, Cached>,
    pending: HashSet<PathBuf>,
    clock: u64,
}

impl Thumbnails {
    pub fn new(ctx: egui::Context, visible: bool) -> Self {
        let (tx, jobs) = mpsc::sync_channel::<Job>(QUEUE_LIMIT);
        let (results, rx) = mpsc::channel();
        let visible = Arc::new(AtomicBool::new(visible));
        let generation = Arc::new(AtomicU64::new(0));
        let show = visible.clone();
        let current = generation.clone();
        let worker = thread::spawn(move || {
            while let Ok(job) = jobs.recv() {
                if !show.load(Ordering::Relaxed)
                    || job.generation != current.load(Ordering::Relaxed)
                {
                    if show.load(Ordering::Relaxed) {
                        ctx.request_repaint();
                    }
                    continue;
                }
                let image = decode(&job.path, job.album);
                if results
                    .send(Ready {
                        generation: job.generation,
                        path: job.path,
                        image,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx: Some(tx),
            rx,
            worker: Some(worker),
            visible,
            generation,
            cache: HashMap::new(),
            pending: HashSet::new(),
            clock: 0,
        }
    }

    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending.clear();
        self.cache.clear();
        while self.rx.try_recv().is_ok() {}
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible.store(visible, Ordering::Relaxed);
        if !visible {
            self.clear();
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(ready) = self.rx.try_recv() {
            if ready.generation != self.generation.load(Ordering::Relaxed)
                || !self.visible.load(Ordering::Relaxed)
            {
                continue;
            }
            self.pending.remove(&ready.path);
            self.clock += 1;
            let texture = ready.image.ok().map(|image| {
                ctx.load_texture("gallery-thumbnail", image, egui::TextureOptions::LINEAR)
            });
            self.cache.insert(
                ready.path,
                Cached {
                    texture,
                    touched: self.clock,
                },
            );
            while self.cache.len() > CACHE_LIMIT {
                if let Some(oldest) = self
                    .cache
                    .iter()
                    .min_by_key(|(_, v)| v.touched)
                    .map(|(p, _)| p.clone())
                {
                    self.cache.remove(&oldest);
                }
            }
        }
    }

    pub fn get(&mut self, path: &Path, album: bool) -> Option<(egui::TextureId, egui::Vec2)> {
        if !album && ur_wallpaper::library::is_video(path) {
            return None;
        }
        self.clock += 1;
        if let Some(cached) = self.cache.get_mut(path) {
            cached.touched = self.clock;
            return cached.texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        if !self.pending.contains(path) && self.pending.len() < QUEUE_LIMIT {
            let job = Job {
                path: path.to_owned(),
                album,
                generation: self.generation.load(Ordering::Relaxed),
            };
            if self.tx.as_ref().is_some_and(|tx| tx.try_send(job).is_ok()) {
                self.pending.insert(path.to_owned());
            }
        }
        None
    }
}
impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.visible.store(false, Ordering::Relaxed);
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn decode(path: &Path, album: bool) -> Result<egui::ColorImage, String> {
    let cover;
    let path = if album {
        // A bounded, shallow cover lookup: no recursive indexing of the album.
        let mut candidates = fs::read_dir(path)
            .map_err(|e| e.to_string())?
            .take(256)
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_file())
                    && ur_wallpaper::library::supported(&e.path())
                    && !ur_wallpaper::library::is_video(&e.path())
            })
            .map(|e| e.path())
            .collect::<Vec<_>>();
        candidates.sort();
        cover = candidates.into_iter().next().ok_or("Álbum sin portada")?;
        cover.as_path()
    } else {
        path
    };
    let file = File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
        return Err("Archivo demasiado grande".into());
    }
    let mut reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits.clone());
    let image = if reader.format() == Some(image::ImageFormat::Gif) {
        let mut decoder =
            image::codecs::gif::GifDecoder::new(reader.into_inner()).map_err(|e| e.to_string())?;
        decoder.set_limits(limits).map_err(|e| e.to_string())?;
        let frame = decoder
            .into_frames()
            .next()
            .ok_or("GIF vacío")?
            .map_err(|e| e.to_string())?;
        image::DynamicImage::ImageRgba8(frame.into_buffer())
    } else {
        reader.decode().map_err(|e| e.to_string())?
    };
    let small = image
        .thumbnail(WIDTH.min(image.width()), HEIGHT.min(image.height()))
        .to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [small.width() as usize, small.height() as usize],
        small.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_cover_decodes_only_the_first_frame_even_for_long_animations() {
        let path =
            std::env::temp_dir().join(format!("ur-wallpaper-thumb-{}.gif", std::process::id()));
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(File::create(&path).unwrap());
            for _ in 0..1501 {
                encoder
                    .encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
                        1,
                        1,
                        image::Rgba([255, 0, 0, 255]),
                    )))
                    .unwrap();
            }
        }
        let thumb = decode(&path, false).unwrap();
        assert_eq!(thumb.size, [1, 1]);
        assert_eq!(thumb.pixels[0], egui::Color32::RED);
        fs::remove_file(path).unwrap();
    }
}
