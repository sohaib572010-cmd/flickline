//! Binary preview frame packets (§13): a 48-byte little-endian header
//! followed by the Y, U and V planes.
//!
//! ```text
//! 0  magic  "CLF1"     4  flags u32      8  seq u64      16 pts (flicks) i64
//! 24 width u32         28 height u32     32 y_stride u32 36 c_stride u32
//! 40 render_us u32     44 live_seq u32 (gesture step shown, 0 = committed state)
//! ```

pub const MAGIC: &[u8; 4] = b"CLF1";
pub const HEADER: usize = 48;
/// Flag: frame was rendered while paused (exact, carries gizmo-ready state).
pub const FLAG_PAUSED: u32 = 1;
/// Flag: produced during scrubbing.
pub const FLAG_SCRUB: u32 = 2;
/// Flag: live edit invalidated pre-edit lookahead frames (flush UI ring).
pub const FLAG_FLUSH: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePacket {
    pub bytes: Vec<u8>,
}

impl FramePacket {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        seq: u64,
        pts: i64,
        flags: u32,
        width: u32,
        height: u32,
        y_stride: u32,
        c_stride: u32,
        render_us: u32,
        live_seq: u32,
        planes: &[u8],
    ) -> Self {
        let mut bytes = Vec::with_capacity(HEADER + planes.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&seq.to_le_bytes());
        bytes.extend_from_slice(&pts.to_le_bytes());
        for v in [width, height, y_stride, c_stride, render_us, live_seq] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(planes);
        Self { bytes }
    }

    fn u32_at(&self, o: usize) -> u32 {
        self.bytes.get(o..o + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
    }

    pub fn seq(&self) -> u64 {
        self.bytes.get(8..16).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes)
    }

    pub fn pts(&self) -> i64 {
        self.bytes.get(16..24).and_then(|b| b.try_into().ok()).map_or(0, i64::from_le_bytes)
    }

    pub fn flags(&self) -> u32 {
        self.u32_at(4)
    }

    /// Step of the running gesture this frame shows (0 = committed state).
    pub fn live_seq(&self) -> u32 {
        self.u32_at(44)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.u32_at(24), self.u32_at(28))
    }

    pub fn strides(&self) -> (u32, u32) {
        (self.u32_at(32), self.u32_at(36))
    }

    pub fn is_valid(&self) -> bool {
        self.bytes.len() >= HEADER && &self.bytes[0..4] == MAGIC
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let p = FramePacket::new(7, -42, FLAG_PAUSED, 16, 8, 16, 8, 1234, 9, &[1, 2, 3]);
        assert_eq!(p.live_seq(), 9);
        assert!(p.is_valid());
        assert_eq!(p.seq(), 7);
        assert_eq!(p.pts(), -42);
        assert_eq!(p.flags(), FLAG_PAUSED);
        assert_eq!(p.size(), (16, 8));
        assert_eq!(p.strides(), (16, 8));
        assert_eq!(p.bytes.len(), HEADER + 3);
    }
}
