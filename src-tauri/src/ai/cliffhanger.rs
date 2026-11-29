//! Turns one moment into two videos: Part 1 stops just before the payoff, Part 2 starts a little before
//! that and finishes the story. Like highlight detection it reads clues in the words and does not
//! understand them, so the editor lets the user move the cut.
use serde::Serialize;

use super::transcript::Segment;
use crate::db::models::Clip;

/// Shorter than this there is no room for two parts worth watching.
pub const MIN_LEN: f64 = 12.0;
const OUTRO: &str = "Follow for part 2";

/// Words that promise something is coming.
const TEASERS: &[&str] = &["but then", "and then", "guess what", "wait", "you won't", "watch this", "what happened", "here's the", "here is the", "until", "suddenly", "the problem", "so i", "turns out"];
/// Words that sound like the thing that was promised.
const PAYOFFS: &[&str] = &["oh my", "wow", "no way", "insane", "incredible", "unbelievable", "crazy", "can't believe", "cannot believe", "what the", "holy", "boom", "it worked", "we did it", "finally"];

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Cut {
    /// Where Part 1 ends, in source seconds.
    pub cut: f64,
    /// Where Part 2 starts: a few seconds earlier, to remind viewers.
    pub resume: f64,
}

fn clues(text: &str, words: &[&str]) -> f64 {
    words.iter().filter(|w| text.contains(*w)).count() as f64
}

fn tenth(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

/// The best place to stop inside `start..end`, or `None` when the clip is too short.
pub fn find(segs: &[Segment], start: f64, end: f64) -> Option<Cut> {
    let len = end - start;
    if len < MIN_LEN {
        return None;
    }
    let (low, high) = (start + (len * 0.4).max(5.0), end - (len * 0.15).max(4.0));
    let inside: Vec<&Segment> = segs.iter().filter(|s| s.end > start && s.start < end).collect();
    let mut best: Option<(f64, f64, f64)> = None; // score, cut, start of the sentence before the cut
    for (i, s) in inside.iter().enumerate() {
        let next = inside.get(i + 1);
        let at = next.map_or(s.end + 0.15, |n| (s.end + 0.15).min(n.start.max(s.end)));
        if at < low || at > high {
            continue;
        }
        let before = s.text().to_lowercase();
        let after = next.map(|n| n.text().to_lowercase()).unwrap_or_default();
        let suspense = clues(&before, TEASERS) + if before.trim_end().ends_with('?') { 1.0 } else { 0.0 };
        let payoff = clues(&after, PAYOFFS) + if after.trim_end().ends_with('!') { 0.5 } else { 0.0 };
        // About two thirds in is where a story usually peaks.
        let score = suspense * 3.0 + payoff * 2.0 - ((at - start) / len - 0.65).abs() * 3.0;
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, at, s.start));
        }
    }
    // No sentence ends in the right stretch: stop two thirds in.
    let (cut, sentence) = best.map_or((start + len * 0.65, 0.0), |b| (b.1, b.2));
    let resume = if cut - sentence <= 6.0 { sentence } else { cut - 3.0 };
    Some(Cut { cut: tenth(cut), resume: tenth(resume.max(start)) })
}

/// The two clips made from one. The original is left as it is.
pub fn parts(clip: &Clip, at: Cut, now: &str) -> [Clip; 2] {
    let base = clip.hook.as_deref().unwrap_or(&clip.title);
    let part = |n: u8, from: f64, to: f64| {
        let mut c = clip.clone();
        c.id = format!("c-{}", uuid::Uuid::new_v4().simple());
        c.title = format!("{} (Part {n})", clip.title.chars().take(280).collect::<String>());
        c.hook = Some(format!("Part {n}: {base}").chars().take(120).collect());
        c.outro = (n == 1).then(|| OUTRO.to_string());
        c.start_sec = from;
        c.end_sec = to;
        c.export_status = "not-exported".into();
        c.export_path = None;
        c.post = None;
        c.created_at = now.into();
        c
    };
    [part(1, clip.start_sec, at.cut), part(2, at.resume, clip.end_sec)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::transcript::tests::make;

    fn story() -> Vec<Segment> {
        make(&[
            (0.0, "so today I tried the hardest jump in the game."),
            (5.0, "I failed it about forty times in a row."),
            (10.0, "then I changed one tiny thing."),
            (15.0, "and guess what happened next?"),
            (20.0, "no way it worked, that is insane!"),
            (25.0, "I could not stop laughing after that."),
        ])
    }

    #[test]
    fn stops_after_the_question_and_before_the_payoff() {
        let segs = story();
        let found = find(&segs, 0.0, 30.0).unwrap();
        assert!(found.cut >= segs[3].end && found.cut <= segs[4].start, "{found:?}");
        assert!(found.resume < found.cut && found.cut - found.resume <= 6.0, "{found:?}");
    }

    #[test]
    fn short_clips_are_left_whole_and_silence_cuts_two_thirds_in() {
        assert_eq!(find(&story(), 0.0, 11.0), None);
        let found = find(&[], 100.0, 130.0).unwrap();
        assert_eq!(found, Cut { cut: 119.5, resume: 116.5 });
    }

    #[test]
    fn two_new_clips_are_named_and_only_part_one_asks_for_more() {
        let clip: Clip = serde_json::from_value(serde_json::json!({
            "id": "a", "projectId": "p", "title": "Hard jump", "startSec": 0.0, "endSec": 30.0, "aspect": "9:16",
            "target": "tiktok", "captions": "generated", "exportStatus": "exported", "score": 80, "hue": 1, "createdAt": "x", "post": "old"
        }))
        .unwrap();
        let [one, two] = parts(&clip, Cut { cut: 19.0, resume: 15.0 }, "now");
        assert_eq!((one.start_sec, one.end_sec, two.start_sec, two.end_sec), (0.0, 19.0, 15.0, 30.0));
        assert_eq!(one.hook.as_deref(), Some("Part 1: Hard jump"));
        assert_eq!(two.title, "Hard jump (Part 2)");
        assert_eq!((one.outro.as_deref(), two.outro.as_deref()), (Some(OUTRO), None));
        assert!(one.id != two.id && one.id != clip.id && one.post.is_none() && one.export_status == "not-exported");
        one.validate().unwrap();
        two.validate().unwrap();
    }
}
