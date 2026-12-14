//! Export formats for a meeting: Markdown (summary and transcript, shared with
//! Copy so copied and saved text always match) and SRT / WebVTT subtitles.

use chrono::{DateTime, FixedOffset, TimeZone};
use std::collections::HashMap;
use std::fmt::Write;

use super::merge::PLACEHOLDER;
use super::store::{MeetingChapter, MeetingSpeaker, MeetingTurn};
use super::summary::resolve_markers;

/// File names stay short enough for every file system and dialog.
const MAX_FILE_STEM_CHARS: usize = 80;

pub struct Transcript<'a> {
    pub title: Option<&'a str>,
    /// The start, in the time zone the reader expects.
    pub started_at: DateTime<FixedOffset>,
    pub duration_ms: i64,
    pub speakers: &'a [MeetingSpeaker],
    pub turns: &'a [MeetingTurn],
}

/// `04:07` under an hour, `1:02:09` from one hour on, like the app.
pub fn clock(milliseconds: i64) -> String {
    let seconds = milliseconds.max(0) / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub fn default_title(started_at: &DateTime<FixedOffset>) -> String {
    format!("Meeting · {}", started_at.format("%-d %b %Y"))
}

/// Keeps names from turning into Markdown emphasis or links.
fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '*' | '_' | '[' | ']' | '`' | '#') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// The title and the line under it: date, length and how many spoke.
fn header(transcript: &Transcript) -> String {
    let mut speaking: Vec<&str> = transcript
        .turns
        .iter()
        .map(|turn| turn.speaker_key.as_str())
        .filter(|key| *key != PLACEHOLDER)
        .collect();
    speaking.sort_unstable();
    speaking.dedup();
    let title = transcript
        .title
        .map(str::to_string)
        .unwrap_or_else(|| default_title(&transcript.started_at));
    format!(
        "# {}\n{} · {} · {} speaker{}\n",
        escape(&title),
        transcript.started_at.format("%-d %b %Y · %H:%M"),
        clock(transcript.duration_ms),
        speaking.len(),
        if speaking.len() == 1 { "" } else { "s" }
    )
}

/// The summary section, with each `[[key]]` marker replaced by the speaker's
/// name.
fn summary_section(transcript: &Transcript, summary: &str) -> String {
    let names: HashMap<&str, String> = transcript
        .speakers
        .iter()
        .map(|speaker| (speaker.key.as_str(), escape(&speaker.name)))
        .collect();
    format!(
        "## Summary\n\n{}\n",
        resolve_markers(summary.trim(), &names)
    )
}

fn chapter_section(chapters: &[MeetingChapter]) -> String {
    if chapters.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n## Chapters\n\n");
    for chapter in chapters {
        let _ = writeln!(
            out,
            "- {} {}",
            clock(chapter.start_ms),
            escape(&chapter.title)
        );
    }
    out
}

pub fn summary_markdown(
    transcript: &Transcript,
    summary: &str,
    chapters: &[MeetingChapter],
) -> String {
    format!(
        "{}\n{}{}",
        header(transcript),
        summary_section(transcript, summary),
        chapter_section(chapters)
    )
}

pub fn transcript_markdown(transcript: &Transcript) -> String {
    format!("{}\n{}", header(transcript), transcript_section(transcript))
}

/// The summary, when there is one, then the transcript: the sections Copy and
/// Export write, under one header, for the file the Trash receives.
pub fn notes_markdown(
    transcript: &Transcript,
    summary: Option<&str>,
    chapters: &[MeetingChapter],
) -> String {
    let mut out = header(transcript);
    if let Some(summary) = summary.filter(|summary| !summary.trim().is_empty()) {
        out.push('\n');
        out.push_str(&summary_section(transcript, summary));
        out.push_str(&chapter_section(chapters));
    }
    out.push('\n');
    out.push_str(&transcript_section(transcript));
    out
}

/// When a meeting started, in this Mac's time zone.
pub fn local_start(started_at_ms: i64) -> Option<DateTime<FixedOffset>> {
    chrono::Local
        .timestamp_millis_opt(started_at_ms)
        .single()
        .map(|start| start.fixed_offset())
}

/// The turns, a block per change of speaker, under their heading.
fn transcript_section(transcript: &Transcript) -> String {
    let names: HashMap<&str, &str> = transcript
        .speakers
        .iter()
        .map(|speaker| (speaker.key.as_str(), speaker.name.as_str()))
        .collect();
    let mut out = String::from("## Transcript\n");

    let mut previous: Option<&str> = None;
    for turn in transcript.turns {
        if turn.speaker_key == PLACEHOLDER {
            let _ = write!(
                out,
                "\n*[Part {}–{} could not be transcribed]*\n",
                clock(turn.start_ms),
                clock(turn.end_ms)
            );
            previous = None;
            continue;
        }
        if previous != Some(turn.speaker_key.as_str()) {
            let name = names
                .get(turn.speaker_key.as_str())
                .copied()
                .unwrap_or(turn.speaker_key.as_str());
            let _ = write!(out, "\n**{}** ({})\n", escape(name), clock(turn.start_ms));
        } else {
            out.push('\n');
        }
        out.push_str(&turn.text);
        out.push('\n');
        previous = Some(turn.speaker_key.as_str());
    }
    out
}

/// `00:04:07,500` (SRT) or `00:04:07.500` (WebVTT).
fn subtitle_clock(milliseconds: i64, separator: char) -> String {
    let total_ms = milliseconds.max(0);
    let total_seconds = total_ms / 1000;
    let ms = total_ms % 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{ms:03}")
}

fn clean_speaker_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalizes line endings and drops empty lines so a cue never splits into
/// two blocks in SRT or WebVTT.
fn clean_cue_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Escapes characters that WebVTT cue parsers treat as markup or timing
/// arrows (`-->`).
fn escape_vtt(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

struct SubtitleCue {
    start_ms: i64,
    end_ms: i64,
    speaker: String,
    text: String,
}

fn subtitle_cues(transcript: &Transcript) -> Vec<SubtitleCue> {
    let names: HashMap<&str, &str> = transcript
        .speakers
        .iter()
        .map(|speaker| (speaker.key.as_str(), speaker.name.as_str()))
        .collect();
    transcript
        .turns
        .iter()
        .filter(|turn| turn.speaker_key != PLACEHOLDER)
        .filter_map(|turn| {
            let text = clean_cue_text(&turn.text);
            if text.is_empty() {
                return None;
            }
            let speaker = clean_speaker_name(
                names
                    .get(turn.speaker_key.as_str())
                    .copied()
                    .unwrap_or(turn.speaker_key.as_str()),
            );
            let start_ms = turn.start_ms.max(0);
            let end_ms = turn.end_ms.max(start_ms.saturating_add(1));
            Some(SubtitleCue {
                start_ms,
                end_ms,
                speaker,
                text,
            })
        })
        .collect()
}

fn cue_payload(cue: &SubtitleCue, vtt: bool) -> String {
    let raw = if cue.speaker.is_empty() {
        cue.text.clone()
    } else {
        format!("{}: {}", cue.speaker, cue.text)
    };
    if vtt {
        escape_vtt(&raw)
    } else {
        raw
    }
}

/// SubRip (`.srt`) subtitles: one numbered cue per spoken turn, with its
/// timestamps and speaker name.
pub fn transcript_srt(transcript: &Transcript) -> String {
    let mut out = String::new();
    for (index, cue) in subtitle_cues(transcript).iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let _ = writeln!(
            out,
            "{}\n{} --> {}\n{}",
            index + 1,
            subtitle_clock(cue.start_ms, ','),
            subtitle_clock(cue.end_ms, ','),
            cue_payload(cue, false),
        );
    }
    out
}

/// WebVTT (`.vtt`) subtitles: one cue per spoken turn, with its timestamps
/// and speaker name.
pub fn transcript_vtt(transcript: &Transcript) -> String {
    let mut out = String::from("WEBVTT\n");
    for cue in subtitle_cues(transcript) {
        let _ = writeln!(
            out,
            "\n{} --> {}\n{}",
            subtitle_clock(cue.start_ms, '.'),
            subtitle_clock(cue.end_ms, '.'),
            cue_payload(&cue, true),
        );
    }
    out
}

/// `2026-10-17 Weekly sync.md`, with characters that file systems refuse
/// replaced.
pub fn file_name(started_at: &DateTime<FixedOffset>, title: Option<&str>) -> String {
    file_name_with_extension(started_at, title, "md")
}

/// `2026-10-17 Weekly sync.<extension>`, with characters that file systems
/// refuse replaced.
pub fn file_name_with_extension(
    started_at: &DateTime<FixedOffset>,
    title: Option<&str>,
    extension: &str,
) -> String {
    let title: String = title
        .unwrap_or("Meeting")
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = format!("{} {}", started_at.format("%Y-%m-%d"), title.trim());
    let stem: String = stem.chars().take(MAX_FILE_STEM_CHARS).collect();
    format!("{}.{}", stem.trim_end_matches(['.', ' ']), extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rfc3339: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(rfc3339).unwrap()
    }

    fn speaker(key: &str, name: &str) -> MeetingSpeaker {
        MeetingSpeaker {
            key: key.into(),
            name: name.into(),
            default_name: name.into(),
            color_index: 0,
        }
    }

    fn turn(key: &str, start_ms: i64, end_ms: i64, text: &str) -> MeetingTurn {
        MeetingTurn {
            speaker_key: key.into(),
            start_ms,
            end_ms,
            text: text.into(),
            low_confidence: false,
        }
    }

    fn french_meeting() -> (Vec<MeetingSpeaker>, Vec<MeetingTurn>) {
        (
            vec![speaker("me", "Me"), speaker("s1", "Speaker 2")],
            vec![
                turn("me", 12_000, 15_000, "Bonjour à tous, on commence ?"),
                turn("me", 19_000, 22_000, "Premier point : le budget."),
                turn("s1", 41_000, 44_000, "Oui, il est validé."),
                turn(PLACEHOLDER, 600_000, 1_200_000, ""),
                turn(
                    "s1",
                    1_203_000,
                    1_206_000,
                    "Et le planning glisse d’une semaine.",
                ),
                turn("me", 3_700_000, 3_702_000, "Merci, à jeudi."),
            ],
        )
    }

    #[test]
    fn the_transcript_exports_as_golden_markdown() {
        let (speakers, turns) = french_meeting();
        let markdown = transcript_markdown(&Transcript {
            title: Some("Point hebdo"),
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 3_732_000,
            speakers: &speakers,
            turns: &turns,
        });
        assert_eq!(
            markdown,
            "# Point hebdo
17 Oct 2026 · 14:05 · 1:02:12 · 2 speakers

## Transcript

**Me** (00:12)
Bonjour à tous, on commence ?

Premier point : le budget.

**Speaker 2** (00:41)
Oui, il est validé.

*[Part 10:00–20:00 could not be transcribed]*

**Speaker 2** (20:03)
Et le planning glisse d’une semaine.

**Me** (1:01:40)
Merci, à jeudi.
"
        );
    }

    #[test]
    fn renamed_speakers_appear_by_their_new_name() {
        let (mut speakers, turns) = french_meeting();
        speakers[1].name = "Sam_K".into();
        let markdown = transcript_markdown(&Transcript {
            title: None,
            started_at: at("2026-03-02T09:30:00Z"),
            duration_ms: 65_000,
            speakers: &speakers,
            turns: &turns[2..3],
        });
        assert_eq!(
            markdown,
            "# Meeting · 2 Mar 2026
2 Mar 2026 · 09:30 · 01:05 · 1 speaker

## Transcript

**Sam\\_K** (00:41)
Oui, il est validé.
"
        );
    }

    #[test]
    fn an_english_meeting_without_turns_still_has_its_header() {
        let markdown = transcript_markdown(&Transcript {
            title: Some("Q4 *planning*"),
            started_at: at("2026-12-01T16:00:00-05:00"),
            duration_ms: 0,
            speakers: &[],
            turns: &[],
        });
        assert_eq!(
            markdown,
            "# Q4 \\*planning\\*\n1 Dec 2026 · 16:00 · 00:00 · 0 speakers\n\n## Transcript\n"
        );
    }

    #[test]
    fn the_summary_exports_with_names_in_place_of_markers() {
        let (mut speakers, turns) = french_meeting();
        speakers[1].name = "Camille_R".into();
        let markdown = summary_markdown(
            &Transcript {
                title: Some("Point hebdo"),
                started_at: at("2026-10-17T14:05:00+02:00"),
                duration_ms: 3_732_000,
                speakers: &speakers,
                turns: &turns,
            },
            "Suivi entre [[me]] et [[s1]].\n\n**Budget**\n- Validé par [[s1]]\n  - Sans réserve\n\n**Actions**\n- [[me]] — relancer [[s7]] — jeudi\n",
            &[],
        );
        assert_eq!(
            markdown,
            "# Point hebdo
17 Oct 2026 · 14:05 · 1:02:12 · 2 speakers

## Summary

Suivi entre Me et Camille\\_R.

**Budget**
- Validé par Camille\\_R
  - Sans réserve

**Actions**
- Me — relancer s7 — jeudi
"
        );
    }

    #[test]
    fn the_notes_hold_the_summary_then_the_transcript_as_copy_writes_them() {
        let (speakers, turns) = french_meeting();
        let transcript = Transcript {
            title: Some("Point hebdo"),
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 3_732_000,
            speakers: &speakers,
            turns: &turns,
        };
        let summary = summary_markdown(&transcript, "Suivi entre [[me]] et [[s1]].", &[]);
        let chapters = [MeetingChapter {
            seq: 1,
            start_ms: 3_720_100,
            title: "Budget".into(),
        }];
        let notes = notes_markdown(&transcript, Some("Context"), &chapters);
        assert!(notes.contains("\n## Chapters\n\n- 1:02:00 Budget\n\n## Transcript"));
        assert!(notes.starts_with(&summary_markdown(&transcript, "Context", &chapters)));
        let only_transcript = transcript_markdown(&transcript);
        let (header, summary_section) = summary.split_once("\n## Summary").unwrap();
        let (_, transcript_section) = only_transcript.split_once("\n## Transcript").unwrap();

        assert_eq!(
            notes_markdown(&transcript, Some("Suivi entre [[me]] et [[s1]]."), &[]),
            format!("{header}\n## Summary{summary_section}\n## Transcript{transcript_section}")
        );
        assert_eq!(notes_markdown(&transcript, None, &[]), only_transcript);
        assert_eq!(
            notes_markdown(&transcript, Some("  \n"), &[]),
            only_transcript
        );
    }

    #[test]
    fn file_names_are_dated_and_safe() {
        let start = at("2026-10-17T14:05:00+02:00");
        assert_eq!(
            file_name(&start, Some("Q4: plan / budget?")),
            "2026-10-17 Q4- plan - budget-.md"
        );
        assert_eq!(file_name(&start, None), "2026-10-17 Meeting.md");
        let long = file_name(&start, Some(&"x".repeat(200)));
        assert_eq!(long.chars().count(), 80 + 3);
        assert_eq!(file_name(&start, Some("Notes...")), "2026-10-17 Notes.md");
        assert_eq!(
            file_name_with_extension(&start, Some("Weekly sync"), "srt"),
            "2026-10-17 Weekly sync.srt"
        );
        assert_eq!(
            file_name_with_extension(&start, Some("Weekly sync"), "vtt"),
            "2026-10-17 Weekly sync.vtt"
        );
    }

    #[test]
    fn the_transcript_exports_as_golden_srt() {
        let (speakers, turns) = french_meeting();
        let srt = transcript_srt(&Transcript {
            title: Some("Point hebdo"),
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 3_732_000,
            speakers: &speakers,
            turns: &turns,
        });
        assert_eq!(
            srt,
            "1
00:00:12,000 --> 00:00:15,000
Me: Bonjour à tous, on commence ?

2
00:00:19,000 --> 00:00:22,000
Me: Premier point : le budget.

3
00:00:41,000 --> 00:00:44,000
Speaker 2: Oui, il est validé.

4
00:20:03,000 --> 00:20:06,000
Speaker 2: Et le planning glisse d’une semaine.

5
01:01:40,000 --> 01:01:42,000
Me: Merci, à jeudi.
"
        );
    }

    #[test]
    fn the_transcript_exports_as_golden_vtt() {
        let (speakers, turns) = french_meeting();
        let vtt = transcript_vtt(&Transcript {
            title: Some("Point hebdo"),
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 3_732_000,
            speakers: &speakers,
            turns: &turns,
        });
        assert_eq!(
            vtt,
            "WEBVTT

00:00:12.000 --> 00:00:15.000
Me: Bonjour à tous, on commence ?

00:00:19.000 --> 00:00:22.000
Me: Premier point : le budget.

00:00:41.000 --> 00:00:44.000
Speaker 2: Oui, il est validé.

00:20:03.000 --> 00:20:06.000
Speaker 2: Et le planning glisse d’une semaine.

01:01:40.000 --> 01:01:42.000
Me: Merci, à jeudi.
"
        );
    }

    #[test]
    fn subtitle_cues_preserve_milliseconds_overlaps_and_renamed_speakers() {
        let speakers = vec![speaker("me", "Me"), speaker("s1", "Sam_K")];
        let turns = vec![
            turn("me", 5, 4_850, "Starting now."),
            turn("s1", 4_200, 5_125, "Sounds good."),
            turn("s2", 3_723_456, 3_725_009, "Fallback speaker key."),
        ];
        let transcript = Transcript {
            title: None,
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 3_730_000,
            speakers: &speakers,
            turns: &turns,
        };
        assert_eq!(
            transcript_srt(&transcript),
            "1
00:00:00,005 --> 00:00:04,850
Me: Starting now.

2
00:00:04,200 --> 00:00:05,125
Sam_K: Sounds good.

3
01:02:03,456 --> 01:02:05,009
s2: Fallback speaker key.
"
        );
        assert_eq!(
            transcript_vtt(&transcript),
            "WEBVTT

00:00:00.005 --> 00:00:04.850
Me: Starting now.

00:00:04.200 --> 00:00:05.125
Sam_K: Sounds good.

01:02:03.456 --> 01:02:05.009
s2: Fallback speaker key.
"
        );
    }

    #[test]
    fn subtitle_cues_sanitize_edge_cases_and_escape_vtt_markup() {
        let speakers = vec![speaker("s1", "A & B\n<dev>")];
        let turns = vec![
            turn("s1", -500, -100, "Line 1\r\n\r\n  Line 2  "),
            turn("s1", 10_000, 10_000, "Zero length --> fixed <tag> & more"),
            turn("s1", 15_000, 14_000, "   \n  "),
            turn(PLACEHOLDER, 20_000, 25_000, ""),
        ];
        let transcript = Transcript {
            title: None,
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 30_000,
            speakers: &speakers,
            turns: &turns,
        };
        assert_eq!(
            transcript_srt(&transcript),
            "1
00:00:00,000 --> 00:00:00,001
A & B <dev>: Line 1
Line 2

2
00:00:10,000 --> 00:00:10,001
A & B <dev>: Zero length --> fixed <tag> & more
"
        );
        assert_eq!(
            transcript_vtt(&transcript),
            "WEBVTT

00:00:00.000 --> 00:00:00.001
A &amp; B &lt;dev&gt;: Line 1
Line 2

00:00:10.000 --> 00:00:10.001
A &amp; B &lt;dev&gt;: Zero length --&gt; fixed &lt;tag&gt; &amp; more
"
        );
    }

    #[test]
    fn empty_or_placeholder_only_transcripts_export_cleanly() {
        let turns = vec![turn(PLACEHOLDER, 0, 10_000, "")];
        let transcript = Transcript {
            title: None,
            started_at: at("2026-10-17T14:05:00+02:00"),
            duration_ms: 10_000,
            speakers: &[],
            turns: &turns,
        };
        assert_eq!(transcript_srt(&transcript), "");
        assert_eq!(transcript_vtt(&transcript), "WEBVTT\n");
    }
}
