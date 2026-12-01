//! The GPU/audio engine, created once in the background at startup so the
//! home screen is interactive before the GPU device exists (PLAN §3: cold
//! start ≤ 1.5 s).

use cl_audio::mixer::PcmSource;
use cl_engine::{AudioPlayer, Playback, Services};
use cl_model::Project;
use cl_project_io::settings::AppSettings;
use cl_render::AdapterPref;
use std::sync::{Arc, OnceLock};

pub(crate) struct Engine {
    pub services: Arc<Services>,
    pub playback: Playback,
    pub audio: AudioPlayer,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("audio", &self.audio).finish_non_exhaustive()
    }
}

impl Engine {
    fn create(settings: &AppSettings, data_dir: &std::path::Path) -> Result<Self, String> {
        let perf = &settings.performance;
        let pref = AdapterPref::parse(&perf.gpu_adapter);
        let mib = |m: u32| (m as usize) << 20;
        let services =
            Arc::new(Services::new(&pref, mib(perf.cpu_cache_mb), mib(perf.gpu_cache_mb)).map_err(|e| e.to_string())?);
        services.media.set_hwaccel(perf.hw_decode);
        load_custom_luts(&services.media, &data_dir.join("luts"));
        let empty = Arc::new(cl_model::new_project("empty"));
        let pcm: Arc<dyn PcmSource> = services.pcm.clone();
        let audio = AudioPlayer::start(empty.clone(), pcm, settings.audio.output_device.as_deref());
        audio.set_scrub_enabled(settings.audio.scrub_audio);
        let playback = Playback::start(services.clone(), empty, Some(audio.clock_factory()));
        tracing::info!(device = %audio.device_name(), "engine ready");
        Ok(Self { services, playback, audio })
    }

    pub fn set_project(&self, p: &Arc<Project>) {
        // Register media paths before either thread sees the project: the
        // audio mixer must never read PCM for a clip whose file is unknown.
        self.services.sync_project(p);
        self.playback.set_project(p.clone());
        self.audio.set_project(p.clone());
    }

    /// Video-only project update for pure visual property edits (sliders, text,
    /// transforms, filters): avoids waking or re-cueing the audio thread on
    /// every drag frame.
    pub fn set_project_video_only(&self, p: &Arc<Project>) {
        self.services.sync_project(p);
        self.playback.set_project(p.clone());
    }
}

fn load_custom_luts(media: &cl_media::MediaPool, dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cube"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(lut) = cl_render::lut::parse_cube(&text)
        {
            media.register_lut(&format!("custom:{stem}"), lut);
        }
    }
}

/// Lazily initialised engine shared by the app and its background threads.
#[derive(Debug, Default)]
pub(crate) struct EngineCell {
    cell: OnceLock<Result<Arc<Engine>, String>>,
}

impl EngineCell {
    /// Builds the engine (call from a background thread), invokes `on_ready`
    /// as soon as the engine can render frames, and then warms up shaders.
    pub fn init(&self, settings: &AppSettings, data_dir: &std::path::Path, on_ready: impl FnOnce(&Engine)) {
        let r = self.cell.get_or_init(|| Engine::create(settings, data_dir).map(Arc::new));
        match r {
            Ok(e) => {
                on_ready(e);
                let failed = e.services.warm_up();
                for (id, err) in failed {
                    tracing::warn!(%id, %err, "shader failed to compile; effect disabled");
                }
                // Cache the hardware encoder probe so the first export starts at once.
                let caps = cl_export::encoder::probe();
                tracing::info!(?caps, "encoders probed");
            }
            Err(e) => tracing::error!(%e, "GPU engine unavailable; preview and export disabled"),
        }
    }

    /// Waits for initialisation to finish.
    pub fn get(&self) -> Result<Arc<Engine>, String> {
        self.cell.wait().clone()
    }

    /// The engine if it is ready (never blocks).
    pub fn try_get(&self) -> Option<Arc<Engine>> {
        self.cell.get().and_then(|r| r.as_ref().ok().cloned())
    }
}
