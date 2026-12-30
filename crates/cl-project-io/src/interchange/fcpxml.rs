//! Final Cut Pro X XML, version 1.10. The main track is the primary
//! storyline; everything else is connected to it in lanes.
use super::{Exported, Notes, active, file_url, kind_name, note, note_looks, rate_of, sounds};
use cl_core::{MediaId, Rational, Time, Vec2};
use cl_model::{Clip, ClipKind, MediaAsset, MediaKind, Project, TextClip, TrackKind};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const TITLE_UID: &str = ".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti";
const DISSOLVE_UID: &str = "FxPlug:4731E73A-8DAC-4113-9A30-AE85B1761265";

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

struct Writer<'a> {
    p: &'a Project,
    fps: Rational,
    notes: Notes,
    /// Resource ids of the files used.
    assets: BTreeMap<MediaId, usize>,
    styles: usize,
    transitions: bool,
    titles: bool,
}

impl Writer<'_> {
    /// Whole frames as a fraction of a second.
    fn t(&self, t: Time) -> String {
        let n = t.to_frame_round(self.fps) * self.fps.den;
        match n % self.fps.num {
            0 => format!("{}s", n / self.fps.num),
            _ => format!("{n}/{}s", self.fps.num),
        }
    }

    fn asset(&mut self, a: &MediaAsset) -> String {
        let n = self.assets.len() + 10;
        format!("r{}", self.assets.entry(a.id).or_insert(n))
    }

    /// One clip at `offset` in its parent's time; `inner` is what is connected
    /// to it. `None`: a kind the format has no counterpart for.
    fn clip(&mut self, c: &Clip, offset: &str, lane: i32, inner: &str) -> Option<String> {
        let lane_attr = if lane == 0 { String::new() } else { format!(" lane=\"{lane}\"") };
        let head =
            format!("offset=\"{offset}\" name=\"{}\" duration=\"{}\"{lane_attr}", esc(&c.name), self.t(c.duration));
        match &c.kind {
            ClipKind::Media(m) => {
                let a = self.p.media.get(&m.media)?.clone();
                let r = self.asset(&a);
                note_looks(m, true, &mut self.notes);
                if matches!(a.kind, MediaKind::Image | MediaKind::AnimatedImage) {
                    let body = self.transform(m.visual.position.base, m);
                    return Some(format!("<video ref=\"{r}\" start=\"0s\" {head}>{body}{inner}</video>\n"));
                }
                let rate = rate_of(m, &mut self.notes);
                // Times of a retimed clip count its own, stretched seconds.
                let start = m.source_in.scale_f64(1.0 / rate);
                let mut body = String::new();
                if (rate - 1.0).abs() > 1e-6 {
                    let end = a.info.duration;
                    let _ = write!(
                        body,
                        "<timeMap><timept time=\"0s\" value=\"0s\" interp=\"linear\"/><timept time=\"{}\" value=\"{}\" \
                         interp=\"linear\"/></timeMap>",
                        self.t(end.scale_f64(1.0 / rate)),
                        self.t(end)
                    );
                }
                let picture = lane >= 0;
                if picture {
                    body += &self.transform(m.visual.position.base, m);
                }
                let sound = !picture || sounds(self.p, m);
                if sound && m.audio.volume_db.base != 0.0 {
                    let _ = write!(body, "<adjust-volume amount=\"{:.1}dB\"/>", m.audio.volume_db.base);
                }
                let src = match (picture, sound) {
                    (true, false) => " srcEnable=\"video\"",
                    (false, _) => " srcEnable=\"audio\"",
                    _ => "",
                };
                Some(format!(
                    "<asset-clip ref=\"{r}\" start=\"{}\" {head}{src}>{body}{inner}</asset-clip>\n",
                    self.t(start)
                ))
            }
            ClipKind::Text(t) => Some(self.title(t, &head, inner)),
            ClipKind::Caption(k) => {
                note(&mut self.notes, "Captions are written as titles");
                let mut t = TextClip::new(k.text.clone());
                t.style = k.style.clone();
                t.visual = k.visual.clone();
                Some(self.title(&t, &head, inner))
            }
            k => {
                note(&mut self.notes, &format!("{} are left out", kind_name(k)));
                None
            }
        }
    }

    fn title(&mut self, t: &TextClip, head: &str, inner: &str) -> String {
        self.titles = true;
        self.styles += 1;
        let id = self.styles;
        note(&mut self.notes, "Texts keep their font, size and colour only");
        let s = &t.style;
        let c = s.color;
        let mut face = String::new();
        if s.bold {
            face += " bold=\"1\"";
        }
        if s.italic {
            face += " italic=\"1\"";
        }
        format!(
            "<title ref=\"r2\" start=\"3600s\" {head}><text><text-style ref=\"ts{id}\">{}</text-style></text>\
             <text-style-def id=\"ts{id}\"><text-style font=\"{}\" fontSize=\"{:.0}\" fontColor=\"{:.3} {:.3} {:.3} {:.3}\"{face} \
             alignment=\"center\"/></text-style-def>{}{inner}</title>\n",
            esc(&t.content),
            esc(&s.font_family),
            s.font_size,
            c.r,
            c.g,
            c.b,
            c.a,
            self.place(t.visual.position.base, t.visual.scale.base, t.visual.rotation.base)
        )
    }

    fn transform(&self, position: Vec2, m: &cl_model::MediaClip) -> String {
        let mut out = self.place(position, m.visual.scale.base, m.visual.rotation.base);
        let o = m.visual.opacity.base;
        if o < 1.0 {
            let _ = write!(out, "<adjust-blend amount=\"{o:.3}\"/>");
        }
        out
    }

    /// Positions are per cent of the height from the centre, y up.
    fn place(&self, at: Vec2, scale: Vec2, rotation: f32) -> String {
        if at.x == 0.0 && at.y == 0.0 && scale.x == 1.0 && scale.y == 1.0 && rotation == 0.0 {
            return String::new();
        }
        let c = &self.p.settings.canvas;
        let ratio = c.width as f32 / c.height.max(1) as f32;
        format!(
            "<adjust-transform position=\"{:.3} {:.3}\" scale=\"{:.4} {:.4}\" rotation=\"{:.2}\"/>",
            at.x * 50.0 * ratio,
            0.0 - at.y * 50.0,
            scale.x,
            scale.y,
            0.0 - rotation
        )
    }
}

/// A stretch of the primary storyline and what hangs on it.
struct Cell<'a> {
    /// `None`: a gap.
    clip: Option<&'a Clip>,
    start: Time,
    end: Time,
    inner: Vec<(&'a Clip, i32)>,
}

pub fn fcpxml(p: &Project) -> Exported {
    let mut w = Writer {
        p,
        fps: p.settings.fps,
        notes: Notes::new(),
        assets: BTreeMap::new(),
        styles: 0,
        transitions: false,
        titles: false,
    };
    let mut cells: Vec<Cell> = Vec::new();
    let mut at = Time::ZERO;
    let gap = |a: Time, b: Time| Cell { clip: None, start: a, end: b, inner: Vec::new() };
    for c in p.timeline.tracks.iter().filter(|t| t.is_main).flat_map(active) {
        if c.start > at {
            cells.push(gap(at, c.start));
        }
        at = c.end();
        // What cannot be written leaves its place empty.
        let known = matches!(c.kind, ClipKind::Media(_));
        if !known {
            note(&mut w.notes, &format!("{} are left out", kind_name(&c.kind)));
        }
        cells.push(Cell { clip: known.then_some(c), start: c.start, end: c.end(), inner: Vec::new() });
    }
    let end = p.duration();
    if end > at {
        cells.push(gap(at, end));
    }
    let (mut up, mut down) = (0, 0);
    // Index 0 is the top-most track; lanes count away from the storyline.
    let over: Vec<_> =
        p.timeline.tracks.iter().filter(|t| !t.is_main && t.kind != TrackKind::Audio && !t.hidden).collect();
    let sound: Vec<_> = p.timeline.tracks.iter().filter(|t| t.kind == TrackKind::Audio && !t.muted).collect();
    for (t, above) in over.into_iter().rev().map(|t| (t, true)).chain(sound.into_iter().map(|t| (t, false))) {
        let lane = if above {
            up += 1;
            up
        } else {
            down -= 1;
            down
        };
        for c in active(t) {
            if c.transition_out.is_some() {
                note(&mut w.notes, "Transitions outside the main track are left out");
            }
            let i = cells.partition_point(|x| x.end <= c.start);
            if let Some(cell) = cells.get_mut(i) {
                cell.inner.push((c, lane));
            }
        }
    }

    let mut spine = String::new();
    for cell in &cells {
        // The time a connected clip refers to is the source time of its host.
        let origin = match cell.clip.map(|c| &c.kind) {
            Some(ClipKind::Media(m)) if !matches!(p.media.get(&m.media).map(|a| a.kind), Some(MediaKind::Image)) => {
                // Rounded as the clip's own start is.
                m.source_in.scale_f64(1.0 / rate_of(m, &mut w.notes)).snap_to_frame(w.fps)
            }
            _ => Time::ZERO,
        };
        let mut inner = String::new();
        for (c, lane) in &cell.inner {
            let offset = w.t(origin + (c.start - cell.start));
            if let Some(x) = w.clip(c, &offset, *lane, "") {
                inner += &x;
            }
        }
        let offset = w.t(cell.start);
        if let Some(x) = cell.clip.and_then(|c| w.clip(c, &offset, 0, &inner)) {
            spine += &x;
        } else {
            let d = w.t(cell.end - cell.start);
            let _ =
                writeln!(spine, "<gap name=\"Gap\" offset=\"{offset}\" start=\"0s\" duration=\"{d}\">{inner}</gap>");
        }
        if let Some((c, tr)) = cell.clip.and_then(|c| Some((c, c.transition_out.as_ref()?))) {
            w.transitions = true;
            if tr.kind_id != "tr.mix" {
                note(&mut w.notes, "All transitions become dissolves");
            }
            let (from, _) = tr.window(c.end());
            let _ = writeln!(
                spine,
                "<transition name=\"Cross Dissolve\" offset=\"{}\" duration=\"{}\"><filter-video ref=\"r3\" name=\"Cross \
                 Dissolve\"/></transition>",
                w.t(from),
                w.t(tr.duration)
            );
        }
    }

    let c = &p.settings.canvas;
    let mut res = format!(
        "<format id=\"r1\" frameDuration=\"{}/{}s\" width=\"{}\" height=\"{}\" colorSpace=\"1-1-1 (Rec. 709)\"/>\n",
        w.fps.den, w.fps.num, c.width, c.height
    );
    if w.titles {
        let _ = writeln!(res, "<effect id=\"r2\" name=\"Basic Title\" uid=\"{TITLE_UID}\"/>");
    }
    if w.transitions {
        let _ = writeln!(res, "<effect id=\"r3\" name=\"Cross Dissolve\" uid=\"{DISSOLVE_UID}\"/>");
    }
    let mut used: Vec<_> = w.assets.iter().map(|(id, n)| (*n, *id)).collect();
    used.sort_unstable();
    for (n, id) in used {
        let Some(a) = p.media.get(&id) else { continue };
        let still = a.kind == MediaKind::Image;
        let i = &a.info;
        let mut attrs = String::new();
        if a.kind.is_visual() {
            let f = n + 10_000;
            let rate = i.fps.unwrap_or(w.fps);
            let frame = if still { String::new() } else { format!(" frameDuration=\"{}/{}s\"", rate.den, rate.num) };
            let (x, y) = i.display_size();
            let _ = writeln!(res, "<format id=\"r{f}\"{frame} width=\"{x}\" height=\"{y}\"/>");
            let _ = write!(attrs, " hasVideo=\"1\" videoSources=\"1\" format=\"r{f}\"");
        }
        if i.has_audio {
            let _ = write!(
                attrs,
                " hasAudio=\"1\" audioSources=\"1\" audioChannels=\"{}\" audioRate=\"{}\"",
                i.channels.max(1),
                i.sample_rate.max(8000)
            );
        }
        let _ = writeln!(
            res,
            "<asset id=\"r{n}\" name=\"{}\" start=\"0s\" duration=\"{}\"{attrs}><media-rep kind=\"original-media\" src=\"{}\"/></asset>",
            esc(&a.name),
            if still { "0s".into() } else { w.t(i.duration) },
            esc(&file_url(&a.path))
        );
    }
    let name = esc(&p.name);
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.10\">\n<resources>\n{res}</resources>\n\
         <library><event name=\"{name}\"><project name=\"{name}\">\n<sequence format=\"r1\" tcStart=\"0s\" tcFormat=\"NDF\" \
         duration=\"{}\" audioLayout=\"stereo\" audioRate=\"48k\">\n<spine>\n{spine}</spine>\n</sequence>\n</project></event></library>\n\
         </fcpxml>\n",
        w.t(end)
    );
    Exported { text, notes: w.notes.into_iter().collect() }
}
