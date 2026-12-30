//! File-name helpers (pure string work, no I/O).

/// Longest file stem we create, in bytes. File systems allow 255 per component;
/// this leaves room for temp-file decorations and an extension.
const MAX_STEM: usize = 180;

/// Turns arbitrary text into a file name stem that is valid on Linux, Windows
/// and macOS. Letters of every script, spaces and punctuation are kept; path
/// separators, control characters and characters Windows forbids become `_`.
/// `fallback` is used when nothing usable is left.
pub fn sanitize_file_name(name: &str, fallback: &str) -> String {
    let mut out: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if out.len() > MAX_STEM {
        let mut end = MAX_STEM;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    // Windows drops trailing dots/spaces; a leading dot would hide the file.
    let trimmed = out.trim_end_matches(['.', ' ']).trim_start_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed.chars().all(|c| c == '_') {
        return fallback.to_owned();
    }
    let base = trimmed.split('.').next().unwrap_or(trimmed).trim_end().to_ascii_uppercase();
    let numbered =
        |p: &str| base.strip_prefix(p).is_some_and(|d| d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9'));
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
    if reserved { format!("_{trimmed}") } else { trimmed.to_owned() }
}

/// A path without the Windows verbatim prefix that `canonicalize` adds:
/// `\\?\C:\a` → `C:\a`, `\\?\UNC\server\a` → `\\server\a`. Projects, other
/// programs and file URLs need the plain form; std and `FFmpeg` add the prefix
/// themselves where a path is long. Other paths come back unchanged.
pub fn plain_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix(r"\\?\") else { return path.to_owned() };
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return format!(r"\\{share}");
    }
    match rest.as_bytes() {
        [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => rest.to_owned(),
        // Volume and device names only exist in the verbatim form.
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::plain_path;
    use super::sanitize_file_name as s;

    #[test]
    fn verbatim_windows_paths_become_plain() {
        assert_eq!(plain_path(r"\\?\C:\Users\a.mp4"), r"C:\Users\a.mp4");
        assert_eq!(plain_path(r"\\?\UNC\nas\video\a.mp4"), r"\\nas\video\a.mp4");
        assert_eq!(plain_path(r"\\?\Volume{1}\a.mp4"), r"\\?\Volume{1}\a.mp4");
        assert_eq!(plain_path("/home/a.mp4"), "/home/a.mp4");
    }

    #[test]
    fn keeps_ordinary_names() {
        assert_eq!(s("My trip 2026", "x"), "My trip 2026");
        assert_eq!(s("رحلة الصيف", "x"), "رحلة الصيف");
        assert_eq!(s("v1.2 final", "x"), "v1.2 final");
    }

    #[test]
    fn replaces_forbidden_characters() {
        assert_eq!(s("A/B", "x"), "A_B");
        assert_eq!(s("a:b\\c*d?\"<>|\n", "x"), "a_b_c_d_____");
        assert_eq!(s("../../etc", "x"), "_.._etc");
    }

    #[test]
    fn handles_empty_and_reserved_names() {
        assert_eq!(s("   ", "export"), "export");
        assert_eq!(s("...", "export"), "export");
        assert_eq!(s("///", "export"), "export");
        assert_eq!(s("con", "x"), "_con");
        assert_eq!(s("COM1.txt", "x"), "_COM1.txt");
        assert_eq!(s("COM10", "x"), "COM10");
        assert_eq!(s("name. ", "x"), "name");
    }

    #[test]
    fn truncates_on_a_character_boundary() {
        let long = "ش".repeat(400);
        let r = s(&long, "x");
        assert!(r.len() <= 180 && r.chars().all(|c| c == 'ش'));
    }
}
