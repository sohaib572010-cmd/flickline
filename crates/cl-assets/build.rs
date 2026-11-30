//! Embeds `assets/{effects,transitions}/*.{json,wgsl}` (ADR-0010).

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut out = String::from(
        "/// (manifest json, wgsl) pairs embedded at build time.\npub static SHADERS: &[(&str, &str)] = &[\n",
    );
    for folder in ["effects", "transitions"] {
        let dir = root.join(folder);
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut names: Vec<_> = std::fs::read_dir(&dir).map_or_default(|rd| rd.flatten().map(|e| e.path()).collect());
        names.sort();
        for json in names.iter().filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let wgsl = json.with_extension("wgsl");
            if wgsl.exists() {
                println!("cargo:rerun-if-changed={}", json.display());
                println!("cargo:rerun-if-changed={}", wgsl.display());
                let _ = writeln!(
                    out,
                    "    (include_str!({:?}), include_str!({:?})),",
                    json.display().to_string(),
                    wgsl.display().to_string()
                );
            }
        }
    }
    out.push_str(
        "];\n\n/// (filename, wav bytes) pairs for bundled CC0 sound effects.\npub static SFX: &[(&str, &[u8])] = &[\n",
    );
    let sfx_dir = root.join("sfx");
    println!("cargo:rerun-if-changed={}", sfx_dir.display());
    let mut wavs: Vec<_> = std::fs::read_dir(&sfx_dir).map_or_default(|rd| rd.flatten().map(|e| e.path()).collect());
    wavs.sort();
    for wav in wavs.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"))) {
        if let Some(name) = wav.file_name().and_then(|n| n.to_str()) {
            println!("cargo:rerun-if-changed={}", wav.display());
            let _ = writeln!(out, "    ({name:?}, include_bytes!({:?})),", wav.display().to_string());
        }
    }
    out.push_str("];\n");
    let dest = Path::new(&std::env::var("OUT_DIR").unwrap_or_else(|_| ".".into())).join("embedded.rs");
    if let Err(e) = std::fs::write(&dest, out) {
        println!("cargo:warning=failed to write embedded.rs: {e}");
    }
}
