//! Caption files: legacy encoding detection around [`cl_model::captions`].

use crate::{IoError, Result};
pub use cl_model::captions::{CaptionFormat, CaptionWarning, Captions, Cue, write};

/// Decodes bytes to text: UTF-8 (with/without BOM), UTF-16 BOM, else detected legacy encoding.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return encoding_rs::UTF_16LE.decode(bytes).0.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return encoding_rs::UTF_16BE.decode(bytes).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(bytes, true);
    det.guess(None, chardetng::Utf8Detection::Allow).decode(bytes).0.into_owned()
}

pub fn parse(text: &str, format: CaptionFormat) -> Result<Captions> {
    cl_model::captions::parse(text, format).map_err(|e| IoError::Caption { line: e.line, msg: e.msg })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_legacy_and_bom() {
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
        let latin1 = encoding_rs::WINDOWS_1252.encode("café crème").0;
        assert_eq!(decode_text(&latin1), "café crème");
        let arabic = "مرحبا بكم في هذا المقطع الجديد، نتمنى لكم مشاهدة ممتعة";
        assert_eq!(decode_text(&encoding_rs::WINDOWS_1256.encode(arabic).0), arabic);
    }

    #[test]
    fn errors_carry_the_line() {
        let e = parse("1\n00:00:61,000 --> 00:00:62,000\nx\n", CaptionFormat::Srt);
        assert!(matches!(e, Err(IoError::Caption { line: 2, .. })));
    }
}
