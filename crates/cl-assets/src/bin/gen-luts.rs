//! Writes `assets/luts/manifest.json`; with `--cube` also writes each built-in
//! filter as a 33³ `.cube` file (≈1 MB each, so not committed — the app bakes
//! recipes at startup).

fn main() -> std::io::Result<()> {
    let cubes = std::env::args().any(|a| a == "--cube");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/luts");
    std::fs::create_dir_all(&dir)?;
    let mut manifest = Vec::new();
    for r in cl_assets::luts::recipes() {
        let lut = cl_assets::luts::bake(&r, 33);
        let file = format!("{}.cube", r.id.trim_start_matches("lut."));
        if cubes {
            std::fs::write(dir.join(&file), cl_render::lut::write_cube(r.name, &lut))?;
        }
        manifest.push(serde_json::json!({"id": r.id, "name": r.name, "category": r.category, "file": file}));
    }
    std::fs::write(dir.join("manifest.json"), serde_json::to_string_pretty(&manifest).unwrap_or_default())?;
    println!("wrote {} LUTs to {}", manifest.len(), dir.display());
    Ok(())
}
