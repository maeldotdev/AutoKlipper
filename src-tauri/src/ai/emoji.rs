//! Colour emojis in burned-in text. libass can only draw emojis in one colour, so each one becomes an
//! invisible square in the ASS file, FFmpeg is asked where that square lands, and the colour picture
//! (drawn by the app's own webview) is laid over it.
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use crate::error::{invalid, AppError, AppResult};
use crate::media::ffmpeg;

/// One emoji and its picture.
#[derive(Debug, Clone, Deserialize)]
pub struct Image {
    pub text: String,
    pub png: Vec<u8>,
}

/// A place in the ASS file where an emoji was swapped for a square.
struct Slot {
    emoji: usize,
    start: f64,
    end: f64,
    /// The event line with this square white, and with it black: what differs between them is the square.
    probe: [String; 2],
}

/// ponytail: each distinct position is one FFmpeg overlay on the command line, which Windows limits in length.
const MAX_PLACES: usize = 120;

fn seconds(t: &str) -> f64 {
    t.split(':').fold(0.0, |n, part| n * 60.0 + part.parse::<f64>().unwrap_or(0.0))
}

/// The tags that must be repeated after a square so the following letters look as before.
fn replayable(tags: &str) -> String {
    tags.split('\\')
        .filter(|t| !t.is_empty() && *t != "r" && !["k", "pos", "an", "fad"].iter().any(|p| t.starts_with(p)))
        .map(|t| format!("\\{t}"))
        .collect()
}

/// Remove `\fad(..)` so a probe frame is never half transparent.
fn without_fade(line: &str) -> String {
    match line.find("\\fad(") {
        Some(i) => match line[i..].find(')') {
            Some(j) => format!("{}{}", &line[..i], &line[i + j + 1..]),
            None => line.into(),
        },
        None => line.into(),
    }
}

/// Swap every known emoji in the dialogue lines for an invisible square.
fn place(ass: &str, emojis: &[Image], font: &str, boxed: Option<&str>) -> (String, Vec<Slot>) {
    let mut order: Vec<usize> = (0..emojis.len()).filter(|i| !emojis[*i].text.is_empty()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(emojis[*i].text.len()));
    // In background-box mode the third colour is the box itself, which must stay.
    let (hide, third) = match boxed {
        Some(alpha) => ("\\1a&HFF&\\2a&HFF&\\4a&HFF&", alpha),
        None => ("\\1a&HFF&\\2a&HFF&\\3a&HFF&\\4a&HFF&", "00"),
    };
    let mut slots = Vec::new();
    let mut out = String::new();
    for line in ass.lines() {
        let fields: Vec<&str> = line.splitn(10, ',').collect();
        if !line.starts_with("Dialogue:") || fields.len() < 10 {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let head = fields[..9].join(",");
        let (start, end) = (seconds(fields[1]), seconds(fields[2]));
        let (mut text, mut rest) = (String::new(), fields[9]);
        let mut tags = String::new();
        // Pieces of the finished text around each square, to build the probe lines from.
        let mut found: Vec<(usize, usize, usize, String)> = Vec::new();
        while !rest.is_empty() {
            if let Some(block) = rest.strip_prefix('{').and_then(|r| r.find('}').map(|i| &r[..i])) {
                if block == "\\r" {
                    tags.clear();
                } else {
                    tags.push_str(block);
                }
                text.push_str(&rest[..block.len() + 2]);
                rest = &rest[block.len() + 2..];
            } else if let Some(&i) = order.iter().find(|i| rest.starts_with(&emojis[**i].text)) {
                let again = replayable(&tags);
                let after = format!("{{\\fn{font}\\fscx100\\1a&H00&\\2a&H00&\\3a&H{third}&\\4a&H80&{again}}}");
                // A word that is not revealed yet shows no emoji either.
                let hidden = tags.contains("\\alpha&HFF&") && !tags.contains("\\alpha&H00&");
                let from = text.len();
                text.push_str(&format!("{{\\fnSegoe UI\\fscx165{hide}}}█"));
                if !hidden {
                    found.push((i, from, text.len(), after.clone()));
                }
                text.push_str(&after);
                rest = &rest[emojis[i].text.len()..];
            } else {
                let c = rest.chars().next().unwrap_or(' ');
                text.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        for (emoji, from, to, _) in &found {
            let lit = |colour: &str| {
                let square = format!("{{\\fnSegoe UI\\fscx165\\1c&H{colour}&\\2c&H{colour}&\\1a&H00&\\2a&H00&\\bord0\\shad0}}█{{\\bord\\shad\\1c\\2c}}");
                without_fade(&format!("{head},{}{square}{}", &text[..*from], &text[*to..]))
            };
            slots.push(Slot { emoji: *emoji, start, end, probe: [lit("FFFFFF"), lit("000000")] });
        }
        out.push_str(&format!("{head},{text}\n"));
    }
    (out, slots)
}

/// Where each slot's square lands, as (x, y, width, height). One FFmpeg run draws two frames per slot.
fn locate(exe: &Path, cwd: &Path, header: &str, slots: &[Slot], w: u32, h: u32) -> AppResult<Vec<Option<(u32, u32, u32, u32)>>> {
    let mut ass = header.to_string();
    for (n, line) in slots.iter().flat_map(|s| &s.probe).enumerate() {
        // Frame n is sampled at n + 0.9 seconds, after any pop or reveal has finished.
        let fields: Vec<&str> = line.splitn(10, ',').collect();
        ass.push_str(&format!("{},{},{},{}\n", fields[0], crate::ai::ass::time(n as f64), crate::ai::ass::time(n as f64 + 1.0), fields[3..].join(",")));
    }
    let name = format!("probe-{}.ass", uuid::Uuid::new_v4().simple());
    std::fs::write(cwd.join(&name), ass)?;
    let frames = slots.len() * 2;
    let child = ffmpeg::command(exe)
        .current_dir(cwd)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg(format!("color=c=black:s={w}x{h}:r=1:d={frames}"))
        .args(["-vf", &format!("settb=1/1000,setpts=PTS+900,ass={name},format=gray"), "-frames:v", &frames.to_string(), "-f", "rawvideo", "-"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let result = child.map_err(AppError::from).and_then(|mut child| {
        let mut out = child.stdout.take().ok_or_else(|| AppError::Internal("no FFmpeg output".into()))?;
        let size = w as usize * h as usize;
        let (mut white, mut black) = (vec![0u8; size], vec![0u8; size]);
        let mut boxes = Vec::new();
        for _ in slots {
            if out.read_exact(&mut white).and_then(|()| out.read_exact(&mut black)).is_err() {
                let _ = child.kill();
                return invalid("Could not work out where the emojis go. Remove them and export again.");
            }
            let mut b: Option<(u32, u32, u32, u32)> = None;
            for (k, _) in white.iter().zip(&black).enumerate().filter(|(_, (a, z))| a.abs_diff(**z) > 100) {
                let (x, y) = ((k % w as usize) as u32, (k / w as usize) as u32);
                let (x0, y0, x1, y1) = b.unwrap_or((x, y, x, y));
                b = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
            }
            boxes.push(b.map(|(x0, y0, x1, y1)| (x0, y0, x1 - x0 + 1, y1 - y0 + 1)));
        }
        let _ = child.wait();
        Ok(boxes)
    });
    let _ = std::fs::remove_file(cwd.join(&name));
    result
}

/// Rewrite the ASS text for colour emojis. Returns the new text, the filter chain to put after the
/// `ass` filter (empty when there are no emojis) and the picture files written into `cwd`.
pub fn apply(exe: &Path, cwd: &Path, ass: String, emojis: &[Image], style: &crate::ai::ass::Style, w: u32, h: u32) -> AppResult<(String, String, Vec<std::path::PathBuf>)> {
    if emojis.len() > 200 || emojis.iter().any(|e| e.png.len() > 500_000 || !e.png.starts_with(b"\x89PNG")) {
        return invalid("The emoji pictures could not be used.");
    }
    let boxed = style.bg_enabled.then(|| format!("{:02X}", ((1.0 - style.bg_opacity.clamp(0.0, 1.0)) * 255.0).round() as u8));
    let (text, slots) = place(&ass, emojis, crate::ai::ass::font_name(&style.font), boxed.as_deref());
    if slots.is_empty() {
        return Ok((text, String::new(), Vec::new()));
    }
    let header: String = text.lines().take_while(|l| !l.starts_with("Dialogue:")).map(|l| format!("{l}\n")).collect();
    let boxes = locate(exe, cwd, &header, &slots, w, h)?;

    // One overlay per emoji and position, switched on for every moment it is there.
    let mut places: Vec<((usize, i64, i64, u32), Vec<(f64, f64)>)> = Vec::new();
    for (slot, b) in slots.iter().zip(boxes) {
        let Some((x, y, bw, bh)) = b else { continue };
        // The square is as tall as the text line; the picture's own margin keeps the emoji a little inside it.
        let side = bh;
        let key = (slot.emoji, x as i64 + bw as i64 / 2 - side as i64 / 2, y as i64 + bh as i64 / 2 - side as i64 / 2, side);
        match places.iter_mut().find(|p| p.0 == key) {
            Some(p) => match p.1.last_mut().filter(|last| (last.1 - slot.start).abs() < 0.015) {
                Some(last) => last.1 = slot.end,
                None => p.1.push((slot.start, slot.end)),
            },
            None => places.push((key, vec![(slot.start, slot.end)])),
        }
    }
    if places.len() > MAX_PLACES {
        return invalid("This clip has too many emojis. Remove some and export again.");
    }
    let tag = uuid::Uuid::new_v4().simple().to_string();
    let mut chain = String::new();
    let mut files = Vec::new();
    for (n, ((emoji, x, y, side), times)) in places.iter().enumerate() {
        let name = format!("emo-{tag}-{emoji}.png");
        if !files.contains(&cwd.join(&name)) {
            std::fs::write(cwd.join(&name), &emojis[*emoji].png)?;
            files.push(cwd.join(&name));
        }
        let on: Vec<String> = times.iter().map(|(a, b)| format!("gte(t,{a:.3})*lt(t,{b:.3})")).collect();
        chain.push_str(&format!("[b{n}];movie={name},scale={side}:{side}[e{n}];[b{n}][e{n}]overlay=x={x}:y={y}:enable='{}'", on.join("+")));
    }
    Ok((text, chain, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ass::{add_hook, build, Style};
    use crate::ai::transcript::tests::make;

    fn image(text: &str, png: Vec<u8>) -> Image {
        Image { text: text.into(), png }
    }

    #[test]
    fn emojis_become_hidden_squares_and_hidden_words_get_no_slot() {
        let style = Style { animation: "word-reveal".into(), uppercase: false, ..Default::default() };
        let ass = build(&make(&[(0.0, "go 🔥 now")]), &style, 720, 1280);
        let (text, slots) = place(&ass, &[image("🔥", vec![])], "Segoe UI", None);
        assert!(!text.contains('🔥') && text.contains('█'));
        // Three events (one per word); the emoji is not yet revealed in the first.
        assert_eq!(slots.len(), 2);
        assert!(slots[0].probe[0].contains("&HFFFFFF&") && slots[0].probe[1].contains("&H000000&"));
    }

    #[test]
    fn karaoke_timing_is_not_repeated_after_an_emoji() {
        assert_eq!(replayable("\\an5\\pos(1,2)\\1c&H00FFFF&\\kf40\\k3\\fad(1,1)\\fscx114"), "\\1c&H00FFFF&\\fscx114");
    }

    /// The real thing: a red picture must land where the emoji was, between the two words.
    #[test]
    fn real_ffmpeg_puts_the_picture_where_the_emoji_was() {
        let Some(tools) = ffmpeg::locate(None) else { return };
        let dir = std::env::temp_dir().join(format!("clipit-emoji-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(ffmpeg::command(&tools.ffmpeg)
            .current_dir(&dir)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=16x16", "-frames:v", "1", "red.png"])
            .status()
            .unwrap()
            .success());
        let emojis = [image("🔥", std::fs::read(dir.join("red.png")).unwrap())];
        for (animation, highlight, boxed) in [("none", "none", false), ("pop-in", "active-word", false), ("fade", "karaoke-fill", false), ("none", "none", true)] {
            let style = Style { animation: animation.into(), highlight: highlight.into(), bg_enabled: boxed, pos_y: 50.0, ..Default::default() };
            let mut ass = build(&make(&[(0.0, "AA 🔥 BB")]), &style, 720, 1280);
            add_hook(&mut ass, "Title 🔥", None, 720, 1280, 2.0);
            let (text, chain, files) = apply(&tools.ffmpeg, &dir, ass, &emojis, &style, 720, 1280).unwrap();
            assert_eq!(files.len(), 1, "{animation}");
            std::fs::write(dir.join("cap.ass"), text).unwrap();
            // The middle word starts at 0.4 s in the test transcript.
            let out = ffmpeg::command(&tools.ffmpeg)
                .current_dir(&dir)
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=black:s=720x1280:r=10:d=2", "-vf"])
                .arg(format!("ass=cap.ass{chain}"))
                .args(["-ss", "0.6", "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{animation}: {}", String::from_utf8_lossy(&out.stderr));
            let red = |top: usize, bottom: usize| -> Vec<(usize, usize)> {
                (top * 720..bottom * 720).filter(|k| out.stdout[k * 3] > 200 && out.stdout[k * 3 + 1] < 60 && out.stdout[k * 3 + 2] < 60).map(|k| (k % 720, k / 720)).collect()
            };
            // In the captions (middle of the picture) and in the title (top).
            for (name, pixels) in [("caption", red(560, 720)), ("title", red(60, 200))] {
                // Full size: about the height of the text line, even for a word that was popping in.
                let (least, most) = if name == "caption" { (8_000, 12_000) } else { (2_000, 4_000) };
                assert!((least..most).contains(&pixels.len()), "{animation} {name}: {} red pixels", pixels.len());
                let cx = pixels.iter().map(|p| p.0).sum::<usize>() / pixels.len();
                let ok = if name == "caption" { (300..=420).contains(&cx) } else { cx > 360 };
                assert!(ok, "{animation} {name}: centred at {cx}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
