//! Writes the procedurally synthesized SFX to `assets/sfx/*.wav`.

fn main() -> std::io::Result<()> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sfx");
    std::fs::create_dir_all(&dir)?;
    for s in cl_assets::sfx::ALL {
        let v = cl_assets::sfx::synthesize(s.id);
        std::fs::write(dir.join(format!("{}.wav", s.id)), cl_assets::sfx::wav_bytes(&v))?;
    }
    std::fs::write(
        dir.join("LICENSE.txt"),
        "These sound effects were procedurally synthesized for Flickline (crates/cl-assets/src/sfx.rs).\nThey are dedicated to the public domain under CC0 1.0.\n",
    )?;
    println!("wrote {} SFX to {}", cl_assets::sfx::ALL.len(), dir.display());
    Ok(())
}
