//! Minimal WGSL preprocessor: `#include "file"` and `#define NAME value`.

use std::collections::HashMap;

/// Built-in includable sources.
pub fn builtin(name: &str) -> Option<&'static str> {
    match name {
        "common.wgsl" => Some(include_str!("shaders/common.wgsl")),
        "fx_header.wgsl" => Some(include_str!("shaders/fx_header.wgsl")),
        _ => None,
    }
}

/// Expands includes (once each) and defines.
pub fn preprocess(src: &str, resolve: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut seen = Vec::new();
    let mut defines: HashMap<String, String> = HashMap::new();
    let mut out = String::with_capacity(src.len() * 2);
    expand(src, resolve, &mut seen, &mut defines, &mut out, 0)?;
    Ok(out)
}

fn expand(
    src: &str,
    resolve: &dyn Fn(&str) -> Option<String>,
    seen: &mut Vec<String>,
    defines: &mut HashMap<String, String>,
    out: &mut String,
    depth: usize,
) -> Result<(), String> {
    if depth > 16 {
        return Err("include depth exceeded".into());
    }
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("#include") {
            let name = rest.trim().trim_matches('"').to_owned();
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let body = builtin(&name)
                .map(str::to_owned)
                .or_else(|| resolve(&name))
                .ok_or_else(|| format!("include not found: {name}"))?;
            expand(&body, resolve, seen, defines, out, depth + 1)?;
        } else if let Some(rest) = t.strip_prefix("#define") {
            let mut it = rest.trim().splitn(2, char::is_whitespace);
            let k = it.next().unwrap_or_default().to_owned();
            let v = it.next().unwrap_or_default().trim().to_owned();
            if !k.is_empty() {
                defines.insert(k, v);
            }
        } else {
            out.push_str(&substitute(line, defines));
            out.push('\n');
        }
    }
    Ok(())
}

fn substitute(line: &str, defines: &HashMap<String, String>) -> String {
    if defines.is_empty() {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if let Some(v) = defines.get(word.as_str()) {
            out.push_str(v);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for ch in line.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_and_define() {
        let src = "#define K 3.0\n#include \"a\"\n#include \"a\"\nlet x = K + KK;";
        let out = preprocess(src, &|n| (n == "a").then(|| "fn a() {}".to_owned())).unwrap();
        assert_eq!(out.matches("fn a()").count(), 1);
        assert!(out.contains("let x = 3.0 + KK;"));
        assert!(preprocess("#include \"missing\"", &|_| None).is_err());
    }
}
