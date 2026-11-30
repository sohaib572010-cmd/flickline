//! `HH:MM:SS:FF` timecode formatting and parsing (drop-frame aware).

use crate::rational::{FrameRate, Rational};
use crate::time::Time;

/// Error parsing a timecode string.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TimecodeError {
    #[error("invalid timecode `{0}`")]
    Invalid(String),
}

/// Formats `t` as `HH:MM:SS:FF` (`;` before frames for drop-frame rates).
pub fn format(t: Time, fps: Rational) -> String {
    let neg = t.is_negative();
    let frame = t.abs().to_frame_floor(fps);
    let nominal = FrameRate::nominal(fps);
    let drop = FrameRate::is_drop_frame(fps);
    let display = if drop { frames_to_drop_display(frame, nominal) } else { frame };
    let ff = display % nominal;
    let total_s = display / nominal;
    let ss = total_s % 60;
    let mm = (total_s / 60) % 60;
    let hh = total_s / 3600;
    let sep = if drop { ';' } else { ':' };
    format!("{}{hh:02}:{mm:02}:{ss:02}{sep}{ff:02}", if neg { "-" } else { "" })
}

/// Formats as `MM:SS` for ruler labels (or `HH:MM:SS` beyond an hour).
pub fn format_ruler(t: Time) -> String {
    let s = t.as_secs_f64().max(0.0).floor() as i64;
    if s >= 3600 {
        format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Parses `HH:MM:SS:FF`, `MM:SS:FF`, `HH:MM:SS;FF` or plain seconds (`12.5`).
pub fn parse(s: &str, fps: Rational) -> Result<Time, TimecodeError> {
    let s = s.trim();
    let err = || TimecodeError::Invalid(s.to_owned());
    if !s.contains([':', ';']) {
        let secs: f64 = s.parse().map_err(|_| err())?;
        if !secs.is_finite() {
            return Err(err());
        }
        return Ok(Time::from_secs_f64(secs));
    }
    let parts: Vec<&str> = s.split([':', ';']).collect();
    let nums: Vec<i64> = parts.iter().map(|p| p.trim().parse::<i64>()).collect::<Result<_, _>>().map_err(|_| err())?;
    let (hh, mm, ss, ff) = match nums.as_slice() {
        [h, m, s, f] => (*h, *m, *s, *f),
        [m, s, f] => (0, *m, *s, *f),
        [s, f] => (0, 0, *s, *f),
        _ => return Err(err()),
    };
    let nominal = FrameRate::nominal(fps);
    if hh < 0 || !(0..60).contains(&mm) || !(0..60).contains(&ss) || !(0..nominal).contains(&ff) {
        return Err(err());
    }
    let display = ((hh * 3600 + mm * 60 + ss) * nominal) + ff;
    let frame = if FrameRate::is_drop_frame(fps) { drop_display_to_frames(display, nominal) } else { display };
    Ok(Time::from_frames(frame, fps))
}

/// Drop-frame: drops 2 (or 4 at 59.94) frame numbers each minute except every 10th.
fn drop_count(nominal: i64) -> i64 {
    nominal / 15
}

fn frames_to_drop_display(frame: i64, nominal: i64) -> i64 {
    let d = drop_count(nominal);
    let per_10min = nominal * 600 - d * 9;
    let per_min = nominal * 60 - d;
    let tens = frame / per_10min;
    let rem = frame % per_10min;
    let extra = if rem > d { d * ((rem - d) / per_min) } else { 0 };
    frame + d * 9 * tens + extra
}

fn drop_display_to_frames(display: i64, nominal: i64) -> i64 {
    let d = drop_count(nominal);
    let total_minutes = display / (nominal * 60);
    display - d * (total_minutes - total_minutes / 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn formats_non_drop() {
        let fps = FrameRate::FPS_30;
        assert_eq!(format(Time::from_frames(9 * 30 + 4, fps), fps), "00:00:09:04");
        assert_eq!(format(Time::from_secs(3661), fps), "01:01:01:00");
    }

    #[test]
    fn formats_drop() {
        let fps = FrameRate::FPS_29_97;
        // Frame 1800 is the first frame of minute 1: displayed as 00:01:00;02.
        assert_eq!(format(Time::from_frames(1800, fps), fps), "00:01:00;02");
        assert_eq!(format(Time::from_frames(17982, fps), fps), "00:10:00;00");
    }

    #[test]
    fn parses() {
        let fps = FrameRate::FPS_30;
        assert_eq!(parse("00:00:05:00", fps).unwrap(), Time::from_secs(5));
        assert_eq!(parse("05:15", fps).unwrap(), Time::from_frames(165, fps));
        assert_eq!(parse("2.5", fps).unwrap(), Time::from_millis(2500));
        assert!(parse("00:00:05:30", fps).is_err());
        assert!(parse("abc", fps).is_err());
    }

    #[test]
    fn ruler() {
        assert_eq!(format_ruler(Time::from_secs(70)), "01:10");
        assert_eq!(format_ruler(Time::from_secs(3700)), "01:01:40");
    }

    proptest! {
        #[test]
        fn roundtrip(frame in 0i64..5_000_000, idx in 0usize..10) {
            let fps = FrameRate::PRESETS[idx];
            let t = Time::from_frames(frame, fps);
            let s = format(t, fps);
            prop_assert_eq!(parse(&s, fps).unwrap(), t, "{}", s);
        }
    }
}
