// All window and player handles stay on this native thread.
use super::*;
struct Slot {
    video: Option<Video>, // terminate the renderer before destroying its parent
    surface: Surface,
    image: Option<Arc<Media>>,
    config: AppliedWallpaper,
    policy: Settings,
    manual: bool,
    playback: Playback,
    elapsed: Duration,
    was_running: bool,
    frame: usize,
    fullscreen: bool,
    decoder: Option<String>,
}
impl Slot {
    unsafe fn create(config: AppliedWallpaper, image: Option<Arc<Media>>) -> Result<Self, String> {
        let surface = Surface::create(config.monitor)?;
        let video = if let Some(image) = &image {
            surface.draw(image, 0, config.fit)?;
            None
        } else {
            Some(Video::open(&config.path, surface.hwnd, config.fit)?)
        };
        let mut policy = Settings::default();
        config.restore(&mut policy);
        Ok(Self {
            video,
            surface,
            image,
            config,
            policy,
            manual: false,
            playback: Playback::Running,
            elapsed: Duration::ZERO,
            was_running: false,
            frame: 0,
            fullscreen: false,
            decoder: None,
        })
    }
}

fn resolve(config: &mut AppliedWallpaper, displays: &[Monitor]) -> Option<String> {
    let index = if let Some(id) = &config.device {
        displays.iter().position(|m| &m.id == id)?
    } else {
        config.monitor
    };
    let monitor = displays.get(index)?;
    config.monitor = index;
    config.device = Some(monitor.id.clone());
    Some(monitor.id.clone())
}

fn commit(status: &Arc<Mutex<Status>>, config: &AppliedWallpaper) {
    let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
    state.desired.retain(|p| {
        if p.device.is_none() {
            p.monitor != config.monitor
        } else {
            p.device != config.device
        }
    });
    state.desired.push(config.clone());
    state.applied = Some(config.clone());
    state.revision += 1;
}

fn publish(
    status: &Arc<Mutex<Status>>,
    slots: &BTreeMap<String, Slot>,
    ctx: &eframe::egui::Context,
    gui: usize,
) {
    let screens: Vec<_> = slots
        .values()
        .map(|s| ScreenStatus {
            applied: s.config.clone(),
            name: s
                .config
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            playback: s.playback,
            decoder: s.decoder.clone(),
        })
        .collect();
    let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
    if state.screens != screens {
        state.active = !screens.is_empty();
        state.name = if screens.len() == 1 {
            screens[0].name.clone()
        } else if screens.is_empty() {
            String::new()
        } else {
            format!("{} pantallas activas", screens.len())
        };
        state.playback = if screens.is_empty() {
            None
        } else if screens.iter().all(|s| s.playback == screens[0].playback) {
            Some(screens[0].playback)
        } else {
            Some(Playback::Running)
        };
        if !screens
            .iter()
            .any(|s| Some(&s.applied) == state.applied.as_ref())
        {
            state.applied = screens.first().map(|s| s.applied.clone());
        }
        state.screens = screens;
        drop(state);
        crate::tray::repaint(ctx, gui);
    }
}

pub(super) unsafe fn run(
    rx: mpsc::Receiver<Command>,
    status: Arc<Mutex<Status>>,
    ctx: eframe::egui::Context,
    gui: usize,
    prepared: mpsc::Sender<Command>,
    assets: Arc<Mutex<HashMap<PathBuf, std::sync::Weak<Media>>>>,
) {
    let (load_tx, load_rx) = mpsc::channel::<(u64, AppliedWallpaper)>();
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_loader = cancelled.clone();
    let shared_assets = assets.clone();
    // One loader for all restored monitors. Weak entries share an image/GIF
    // already in use without retaining another gallery-sized decoded cache.
    let loader = thread::spawn(move || {
        while let Ok((token, config)) = load_rx.recv() {
            if stop_loader.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let cached = shared_assets
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&config.path)
                .and_then(|v| v.upgrade());
            let image = if let Some(image) = cached {
                Ok(image)
            } else {
                Media::load(&config.path).map(Arc::new)
            };
            if let Ok(image) = &image {
                let mut cache = shared_assets.lock().unwrap_or_else(|e| e.into_inner());
                cache.retain(|_, v| v.strong_count() > 0);
                cache.insert(config.path.clone(), Arc::downgrade(image));
            }
            if prepared
                .send(Command::Prepared(token, config, image))
                .is_err()
            {
                break;
            }
        }
    });
    let mut slots = BTreeMap::<String, Slot>::new();
    let mut pending = BTreeMap::<String, Slot>::new();
    let mut generations = HashMap::<String, u64>::new();
    let mut token = 0u64;
    let mut previous = Instant::now();
    let mut last_poll = Instant::now() - Duration::from_secs(2);
    let mut on_battery = false;
    let mut wait = Duration::from_millis(200);
    loop {
        let command = if slots.is_empty() && pending.is_empty() {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        } else {
            match rx.recv_timeout(wait) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };
        let mut work = Vec::<(AppliedWallpaper, Option<Arc<Media>>)>::new();
        if let Some(command) = command {
            match command {
                #[cfg(debug_assertions)]
                Command::Inspect(reply) => {
                    let _ = reply.send(
                        slots
                            .iter()
                            .filter_map(|(id, slot)| {
                                slot.video.as_ref().map(|v| {
                                    (
                                        id.clone(),
                                        v.property("time-pos")
                                            .and_then(|p| p.parse().ok())
                                            .unwrap_or(-1.0),
                                        v.property("hwdec-current").unwrap_or_else(|| "no".into()),
                                    )
                                })
                            })
                            .collect(),
                    );
                }
                Command::Shutdown => break,
                Command::Apply(image, settings, _name) => {
                    status.lock().unwrap_or_else(|e| e.into_inner()).error = None;
                    let displays = monitors();
                    let ids: Vec<_> = displays.iter().map(|m| m.id.clone()).collect();
                    if let Some(base) = AppliedWallpaper::from_settings(&settings) {
                        for index in settings.targets(&ids) {
                            let mut config = base.clone();
                            config.monitor = index;
                            config.device = Some(ids[index].clone());
                            token += 1;
                            generations.insert(ids[index].clone(), token);
                            pending.remove(&ids[index]);
                            work.push((config, Some(image.clone())));
                        }
                    }
                }
                Command::ApplyVideo(settings) => {
                    status.lock().unwrap_or_else(|e| e.into_inner()).error = None;
                    let displays = monitors();
                    let ids: Vec<_> = displays.iter().map(|m| m.id.clone()).collect();
                    if let Some(base) = AppliedWallpaper::from_settings(&settings) {
                        for index in settings.targets(&ids) {
                            let mut config = base.clone();
                            config.monitor = index;
                            config.device = Some(ids[index].clone());
                            token += 1;
                            generations.insert(ids[index].clone(), token);
                            pending.remove(&ids[index]);
                            work.push((config, None));
                        }
                    }
                }
                Command::Restore(configs) => {
                    status.lock().unwrap_or_else(|e| e.into_inner()).error = None;
                    let displays = monitors();
                    for mut config in configs {
                        if let Some(id) = resolve(&mut config, &displays) {
                            token += 1;
                            generations.insert(id.clone(), token);
                            pending.remove(&id);
                            if luma_wallpaper::library::is_video(&config.path) {
                                work.push((config, None));
                            } else {
                                let _ = load_tx.send((token, config));
                            }
                        }
                    }
                }
                Command::Prepared(token, config, image) => {
                    if config
                        .device
                        .as_ref()
                        .is_some_and(|id| generations.get(id) == Some(&token))
                    {
                        match image {
                            Ok(image) => work.push((config, Some(image))),
                            Err(error) => {
                                status.lock().unwrap_or_else(|e| e.into_inner()).error = Some(error)
                            }
                        }
                    }
                }
                Command::Pause(value) => {
                    for slot in slots.values_mut().chain(pending.values_mut()) {
                        slot.manual = value;
                    }
                }
                Command::PauseMonitor(id, value) => {
                    if let Some(slot) = slots.get_mut(&id) {
                        slot.manual = value;
                    }
                }
                Command::Stop => {
                    pending.clear();
                    slots.clear();
                    generations.clear();
                    let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
                    state.desired.clear();
                    state.applied = None;
                    state.error = None;
                    state.revision += 1;
                }
                Command::StopMonitor(id) => {
                    pending.remove(&id);
                    slots.remove(&id);
                    generations.remove(&id);
                    let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
                    state.desired.retain(|p| p.device.as_ref() != Some(&id));
                    state.revision += 1;
                }
                Command::RemapPaths(old, new) => {
                    let mut cache = assets.lock().unwrap_or_else(|e| e.into_inner());
                    *cache = cache
                        .drain()
                        .map(|(path, value)| {
                            (luma_wallpaper::library::remap(&path, &old, &new), value)
                        })
                        .collect();
                    drop(cache);
                    for slot in slots.values_mut().chain(pending.values_mut()) {
                        slot.config.path =
                            luma_wallpaper::library::remap(&slot.config.path, &old, &new);
                    }
                    let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
                    for config in &mut state.desired {
                        config.path = luma_wallpaper::library::remap(&config.path, &old, &new);
                    }
                    if let Some(config) = &mut state.applied {
                        config.path = luma_wallpaper::library::remap(&config.path, &old, &new);
                    }
                    state.revision += 1;
                }
            }
            crate::tray::repaint(&ctx, gui);
        }
        for (config, image) in work {
            let id = config.device.clone().unwrap_or_default();
            // Shared GIFs count only once. A collection of independent GIFs
            // cannot grow the active decoded image budget without bound.
            let mut image_sizes = HashMap::<usize, usize>::new();
            for media in slots
                .values()
                .filter_map(|s| s.image.as_ref())
                .chain(image.iter())
            {
                image_sizes.insert(Arc::as_ptr(media) as usize, media.bytes());
            }
            let result = if image_sizes.values().sum::<usize>() > 256 * 1024 * 1024 {
                Err("Los fondos de imagen/GIF activos superan 256 MB de píxeles. Reduce su tamaño o usa video.".into())
            } else {
                Slot::create(config.clone(), image)
            };
            match result {
                Ok(slot) if slot.video.is_some() => {
                    pending.insert(id, slot);
                }
                Ok(slot) => {
                    if let Some(image) = &slot.image {
                        let mut cache = assets.lock().unwrap_or_else(|e| e.into_inner());
                        cache.retain(|_, v| v.strong_count() > 0);
                        cache.insert(config.path.clone(), Arc::downgrade(image));
                    }
                    commit(&status, &config);
                    slots.insert(id, slot);
                }
                Err(error) => {
                    status.lock().unwrap_or_else(|e| e.into_inner()).error = Some(error);
                    crate::tray::repaint(&ctx, gui);
                }
            }
        }
        let now = Instant::now();
        let delta = now.duration_since(previous);
        previous = now;
        let mut repaint = false;
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
            repaint |= matches!(message.message, WM_PAINT | WM_DISPLAYCHANGE);
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        repaint |= DISPLAY_CHANGED.replace(false);
        let poll = last_poll.elapsed() >= Duration::from_secs(1);
        if poll {
            let mut power: SYSTEM_POWER_STATUS = std::mem::zeroed();
            on_battery = GetSystemPowerStatus(&mut power) != 0 && power.ACLineStatus == 0;
            last_poll = now;
        }
        let mut ready = Vec::new();
        let mut failed = Vec::new();
        for (id, slot) in &mut pending {
            if let Some(video) = &mut slot.video {
                match video.poll() {
                    Ok(true) => {
                        slot.decoder = video.property("hwdec-current");
                        ready.push(id.clone());
                    }
                    Ok(false) => (),
                    Err(error) => {
                        status.lock().unwrap_or_else(|e| e.into_inner()).error = Some(error);
                        failed.push(id.clone());
                        crate::tray::repaint(&ctx, gui);
                    }
                }
            }
        }
        for id in failed {
            pending.remove(&id);
        }
        for id in ready {
            if let Some(slot) = pending.remove(&id) {
                commit(&status, &slot.config);
                slots.insert(id, slot);
            }
        }
        let mut lost = Vec::new();
        wait = Duration::from_millis(200);
        for (id, slot) in &mut slots {
            if IsWindow(slot.surface.hwnd) == 0 || IsWindow(slot.surface.host) == 0 {
                status.lock().unwrap_or_else(|e| e.into_inner()).error=Some(format!("El escritorio o la pantalla {} cambió. Actualiza las pantallas y vuelve a aplicar el fondo.",slot.config.monitor+1));
                lost.push(id.clone());
                continue;
            }
            if poll {
                slot.fullscreen = slot.surface.fullscreen();
            }
            slot.playback = playback_policy(
                &slot.policy,
                slot.manual,
                SESSION_LOCKED.get(),
                DISPLAY_OFF.get(),
                on_battery,
                slot.fullscreen,
            );
            if let Some(video) = &mut slot.video {
                if let Err(error) = video
                    .pause(slot.playback != Playback::Running)
                    .and_then(|_| video.poll())
                {
                    status.lock().unwrap_or_else(|e| e.into_inner()).error = Some(error);
                    lost.push(id.clone());
                }
            }
            if let Some(media) = &slot.image {
                if slot.playback == Playback::Running && slot.was_running {
                    slot.elapsed += delta;
                }
                let frame = media.frame_at(slot.elapsed);
                if repaint || (slot.playback == Playback::Running && frame != slot.frame) {
                    if let Err(error) = slot.surface.draw(media, frame, slot.config.fit) {
                        let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
                        if state.error.as_ref() != Some(&error) {
                            state.error = Some(error);
                            drop(state);
                            crate::tray::repaint(&ctx, gui);
                        }
                    }
                    slot.frame = frame;
                }
                if media.animated() && slot.playback == Playback::Running {
                    wait = wait.min(Duration::from_secs_f64(
                        1.0 / slot.config.fps.clamp(1, 60) as f64,
                    ));
                }
            }
            slot.was_running = slot.playback == Playback::Running;
        }
        for id in lost {
            slots.remove(&id);
            crate::tray::repaint(&ctx, gui);
        }
        publish(&status, &slots, &ctx, gui);
    }
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(load_tx);
    let _ = loader.join();
    pending.clear();
    slots.clear();
}
