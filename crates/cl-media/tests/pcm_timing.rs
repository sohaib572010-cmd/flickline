#![allow(clippy::expect_used, clippy::unwrap_used)]
use cl_audio::mixer::{Mixer, PcmSource};
use std::time::Instant;

#[test]
#[ignore = "manual timing: PCM_FILE=<media> PCM_PROJECT=<project.json>"]
fn pcm_timing() {
    let path = std::env::var("PCM_PROJECT").unwrap();
    let p: cl_model::Project = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let pool = cl_media::PcmPool::default();
    pool.sync_assets(p.media.values());
    let id = *p.media.keys().next().unwrap();
    let t0 = Instant::now();
    let mut buf = vec![0.0f32; 48_000 * 2];
    for s in 0..60 {
        pool.read(id, 0, s * 48_000, &mut buf);
    }
    eprintln!("pcm read 60 s: {:?}", t0.elapsed());
    let m = Mixer::new();
    let t0 = Instant::now();
    for s in 0..60 {
        let _ = m.render(&p, s * 48_000, 48_000, &pool);
    }
    eprintln!("mixer (cached pcm) 60 s: {:?}", t0.elapsed());
}
