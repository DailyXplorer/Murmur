//! A chapter points at a real turn. The model sees only whole seconds, so
//! resolve each timestamp to the first spoken turn in that second.
use super::{clock, MeetingSpeaker, MeetingTurn, Named, PLACEHOLDER};
use crate::meetings::store::MeetingChapter;
use std::collections::HashMap;

pub(super) const MIN_DURATION_MS: i64 = 8 * 60_000;
const MIN_GAP_MS: i64 = 3 * 60_000;
const LIMIT: usize = 12;

/// Remove the optional metadata before parsing speaker names or merging notes.
/// A cut-off block must neither produce chapters nor leak into the notes.
pub(super) fn split(output: &str) -> (&str, Option<&str>) {
    // A model sometimes wraps the entire reply, including its metadata,
    // in a Markdown fence. Leave fences inside the actual notes alone.
    let output = output.trim();
    let output = output
        .split_once('\n')
        .filter(|(first, _)| first.starts_with("```"))
        .and_then(|(_, rest)| rest.rsplit_once('\n'))
        .filter(|(_, last)| last.trim() == "```")
        .map_or(output, |(inside, _)| inside.trim_end());
    let Some((notes, rest)) = output.rsplit_once("\n<chapters>") else {
        return (output, None);
    };
    if !rest.starts_with(['\n', '\r']) {
        return (output, None);
    }
    if let Some(body) = rest.strip_suffix("\n</chapters>") {
        (notes.trim_end(), Some(body))
    } else if rest.contains("</chapters>") {
        (output, None)
    } else {
        (notes.trim_end(), None)
    }
}

pub(super) fn resolve(
    blocks: &[String],
    turns: &[MeetingTurn],
    speakers: &[MeetingSpeaker],
    named: &[Named],
) -> Vec<MeetingChapter> {
    if blocks.is_empty() {
        return Vec::new();
    }
    let mut anchors = HashMap::new();
    for (seq, turn) in turns.iter().enumerate() {
        if turn.speaker_key != PLACEHOLDER && !turn.text.trim().is_empty() {
            anchors
                .entry(clock(turn.start_ms))
                .or_insert((seq, turn.start_ms));
        }
    }
    let separator = |c: char| !c.is_alphanumeric();
    let names = speakers
        .iter()
        .filter(|s| s.name != s.default_name)
        .map(|s| &s.name)
        .chain(named.iter().map(|s| &s.name))
        .flat_map(|name| name.split(separator))
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<std::collections::HashSet<_>>();
    let mut candidates: Vec<_> = blocks
        .iter()
        .flat_map(|block| block.lines())
        .filter_map(|line| {
            let (stamp, title) = line.trim().strip_prefix('[')?.split_once("] ")?;
            let &(seq, start_ms) = anchors.get(stamp)?;
            let title = title.trim();
            if title.is_empty()
                || title.chars().count() > 100
                || title.contains(['[', ']', '<', '>', '`', '*'])
                || title.chars().any(char::is_control)
                || title
                    .split(separator)
                    .any(|word| names.contains(&word.to_lowercase()))
            {
                return None;
            }
            Some(MeetingChapter {
                start_ms,
                seq: seq as i64,
                title: title.into(),
            })
        })
        .collect();
    candidates.sort_by_key(|chapter| chapter.start_ms);
    let mut chapters: Vec<MeetingChapter> = Vec::new();
    for chapter in candidates {
        if chapters.last().is_some_and(|last| {
            chapter.start_ms - last.start_ms < MIN_GAP_MS
                || super::same_name(&chapter.title, &last.title)
        }) {
            continue;
        }
        chapters.push(chapter);
        if chapters.len() == LIMIT {
            break;
        }
    }
    chapters
}

#[cfg(test)]
mod tests {
    use super::super::tests::turn;
    use super::*;

    #[test]
    fn only_a_complete_final_block_produces_topics() {
        assert_eq!(split("Notes."), ("Notes.", None));
        assert_eq!(split("Notes.\n<chapters>\n[00:00] Start"), ("Notes.", None));
        let reply = "Notes.\n<chapters>\n[00:00] Start\n</chapters>\nMore notes.";
        assert_eq!(split(reply), (reply, None));
        let (body, block) = split("Notes.\r\n<chapters>\r\n[00:00] Start\r\n</chapters>\r\n");
        assert_eq!(body, "Notes.");
        assert_eq!(block.unwrap().trim(), "[00:00] Start");
    }

    #[test]
    fn enclosing_fence_does_not_hide_section_or_final_metadata() {
        let (notes, topics) =
            split("```markdown\n# Notes\nSummary.\n<chapters>\n[00:00] Start\n</chapters>\n```");
        assert_eq!(notes, "# Notes\nSummary.");
        assert_eq!(topics.unwrap().trim(), "[00:00] Start");
    }

    #[test]
    fn punctuation_splits_names_and_topics_the_same_way() {
        let turns = [turn("s1", 0, "Intro")];
        for name in ["Jane-Doe", "Jane O'Doe", "J.D."] {
            let topic = format!("[00:00] {name} explains\n[00:00] Budget, costs & risks");
            let people = [Named {
                key: "s1".into(),
                name: name.into(),
            }];
            let chapters = resolve(&[topic], &turns, &[], &people);
            assert_eq!(chapters[0].title, "Budget, costs & risks");
        }
    }

    #[test]
    fn sort_then_filter_by_speech_time_topic_and_distance() {
        let turns = vec![
            turn("me", 405, "First"),
            turn("me", 600, "Also first"),
            turn("me", 179_999, "Early"),
            turn(PLACEHOLDER, 240_000, "Gap"),
            turn("s1", 300_000, "Discussion"),
            turn("s1", 600_000, "Vote"),
        ];
        let topics = resolve(&["[10:00] Vote\n[00:00] Overview\n[02:59] Too early\n[04:00] Missing\n[04:30] Invented\n[05:00] [[me]]\n[05:00] Jane explains\n[05:00] Overview".into()],
            &turns,&[], &[Named{key:"s1".into(), name:"Jane Doe".into()}]);
        assert_eq!(topics.len(), 2);
        assert_eq!((topics[0].seq, topics[0].start_ms), (0, 405));
        assert_eq!((topics[1].seq, topics[1].start_ms), (5, 600_000));
    }

    #[test]
    fn only_twelve_topics_survive_across_parts() {
        let turns: Vec<_> = (0..15)
            .map(|i| turn("me", i * MIN_GAP_MS, "Talk"))
            .collect();
        let blocks: Vec<_> = turns
            .iter()
            .enumerate()
            .map(|(i, t)| format!("[{}] Topic {i}", clock(t.start_ms)))
            .collect();
        assert_eq!(resolve(&blocks, &turns, &[], &[]).len(), 12);
    }
}
