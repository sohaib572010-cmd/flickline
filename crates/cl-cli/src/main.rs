//! `flickline-cli` — headless entry point for the engine (§6.10).

mod bench;
mod commands;
mod showcase;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "flickline-cli", version, about = "Flickline headless tools")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Probe a media file (JSON).
    Probe { file: PathBuf },
    /// Create a project from media files laid out sequentially on the main track.
    NewProject {
        #[arg(long, num_args = 1..)]
        media: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        /// Optional title text overlay.
        #[arg(long)]
        title: Option<String>,
        /// Apply this effect id to every clip (e.g. fx.oldtv).
        #[arg(long)]
        effect: Option<String>,
        /// Add this transition between clips (e.g. tr.mix).
        #[arg(long)]
        transition: Option<String>,
        /// Apply this filter LUT to every clip (e.g. lut.tealorange).
        #[arg(long)]
        filter: Option<String>,
        /// Overlay media stacked above the main track (picture-in-picture).
        #[arg(long, num_args = 1..)]
        overlay: Vec<PathBuf>,
        /// Extra effect clips (effect track) spanning the project, e.g. fx.grain.
        #[arg(long, num_args = 1..)]
        effect_clip: Vec<String>,
    },
    /// Render one frame to PNG/JPEG.
    RenderFrame {
        project: PathBuf,
        /// Timecode HH:MM:SS:FF or seconds.
        #[arg(long, default_value = "0")]
        time: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        width: Option<u32>,
    },
    /// Export a project.
    Export {
        project: PathBuf,
        /// e.g. 1080p-h264, 720p-hevc, 4k-av1, 1080p-prores, 1080p-vp9.
        #[arg(long, default_value = "1080p-h264")]
        preset: String,
        #[arg(long)]
        out: PathBuf,
        /// Disable hardware encoders.
        #[arg(long)]
        no_hw: bool,
        #[arg(long)]
        fps: Option<f64>,
    },
    /// Generate proxies (indexed MJPEG, ≤960 px) for every video in a project
    /// and record them in the project file.
    Proxy {
        project: PathBuf,
        /// Output directory (default: $XDG_CACHE_HOME/flickline/proxies).
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Generate test media with the ffmpeg CLI.
    GenMedia {
        #[arg(long)]
        out: PathBuf,
        /// Duration of the long fixture (seconds).
        #[arg(long, default_value_t = 60)]
        seconds: u32,
    },
    /// Generate a 60 s project with every kind of clip, and its media, in a folder.
    GenShowcase { dir: PathBuf },
    /// Generate a stress project (§21.3).
    GenStress {
        #[arg(long, default_value_t = 1000)]
        clips: usize,
        #[arg(long, default_value_t = 20)]
        tracks: usize,
        #[arg(long)]
        out: PathBuf,
        /// Media file used by every clip.
        #[arg(long)]
        media: Option<PathBuf>,
    },
    /// Benchmarks.
    Bench {
        #[command(subcommand)]
        which: bench::BenchCmd,
    },
    /// List GPU adapters.
    Adapters,
    /// List built-in effects/transitions/filters.
    Assets,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Probe { file } => commands::probe(&file),
        Cmd::NewProject { media, out, title, effect, transition, filter, overlay, effect_clip } => {
            commands::new_project(&media, &out, title, effect, transition, filter, &overlay, &effect_clip)
        }
        Cmd::RenderFrame { project, time, out, width } => commands::render_frame(&project, &time, &out, width),
        Cmd::Export { project, preset, out, no_hw, fps } => commands::export(&project, &preset, &out, !no_hw, fps),
        Cmd::GenMedia { out, seconds } => commands::gen_media(&out, seconds),
        Cmd::GenShowcase { dir } => showcase::generate(&dir),
        Cmd::Proxy { project, dir } => commands::proxy(&project, dir),
        Cmd::GenStress { clips, tracks, out, media } => commands::gen_stress(clips, tracks, &out, media.as_deref()),
        Cmd::Bench { which } => bench::run(which),
        Cmd::Adapters => {
            for a in cl_render::list_adapters() {
                println!("{} [{} / {}] {}", a.name, a.backend, a.device_type, a.driver);
            }
            Ok(())
        }
        Cmd::Assets => {
            for kind in [cl_render::effects::ShaderKind::Effect, cl_render::effects::ShaderKind::Transition] {
                for a in cl_assets::list(kind) {
                    println!("{:<12} {:<20} {:<12} {}", a.kind, a.id, a.category, a.name);
                }
            }
            for r in cl_assets::luts::recipes() {
                println!("{:<12} {:<20} {:<12} {}", "filter", r.id, r.category, r.name);
            }
            Ok(())
        }
    }
}
