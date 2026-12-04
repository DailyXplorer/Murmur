//! What `murmur-meetings-helper` prints: one JSON object per line on stdout.
//! Unknown message types are ignored, so the helper can grow without
//! breaking an older app.

use serde::{Deserialize, Deserializer, Serialize};

use super::align::TimedWord;
use super::merge::Track;
use super::speakers::Segment;
use super::tokens::key;

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Download,
    /// The first load of the models, compiled for this Mac.
    Compile,
    Asr,
    Diarize,
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    ModelMissing,
    Unsupported,
    Io,
    Crash,
    #[serde(other)]
    Other,
}

/// A word heard on device, with its times in seconds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Word {
    pub w: String,
    pub s: f64,
    pub e: f64,
}

/// One diarized turn, with its times in seconds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Turn {
    pub spk: String,
    pub s: f64,
    pub e: f64,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Progress {
        phase: Phase,
        #[serde(default)]
        track: Option<Track>,
        fraction: f64,
    },
    Models {
        ready: bool,
        bytes: u64,
    },
    Words {
        track: Track,
        #[serde(deserialize_with = "known_words")]
        words: Vec<Word>,
    },
    Diarization {
        track: Track,
        segments: Vec<Turn>,
    },
    Error {
        stage: String,
        code: ErrorCode,
        #[serde(default)]
        message: String,
    },
    Done,
    #[serde(other)]
    Unknown,
}

// The model's `<unk>` tokens never leave the parser (`engine::local::unknown`).
fn known_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(crate::engine::local::unknown::text_without_unknown(&text))
}

fn known_words<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Word>, D::Error> {
    let words = Vec::<Word>::deserialize(deserializer)?;
    Ok(crate::engine::local::unknown::words_without_unknown(words))
}

fn some_known_words<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<Word>>, D::Error> {
    let words = Option::<Vec<Word>>::deserialize(deserializer)?;
    Ok(words.map(crate::engine::local::unknown::words_without_unknown))
}

pub fn parse_line(line: &str) -> serde_json::Result<Message> {
    serde_json::from_str(line)
}

/// What Murmur asks `serve`, one JSON object per line on its stdin.
#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub enum Request<'a> {
    /// Transcribe a 16 kHz mono WAV of at most 15 s, listening for the custom
    /// words in `terms` and, at lower priority, the visible window
    /// `screen_terms`.
    Transcribe {
        id: u64,
        wav: &'a std::path::Path,
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        terms: &'a [String],
        /// Uncommon terms visible in the frontmost window, held to a closer
        /// spelling match than custom words. A helper that does not know this
        /// field ignores it.
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        screen_terms: &'a [String],
        /// Work no one waits on, run at a lower priority. Absent for
        /// dictation, which runs at the highest.
        #[serde(skip_serializing_if = "Option::is_none")]
        background: Option<bool>,
        /// The language spoken, as a code such as `fr`. Absent when the
        /// model is to detect it.
        #[serde(skip_serializing_if = "Option::is_none")]
        language: Option<&'a str>,
        /// Asks for the words of the text with their times.
        #[serde(skip_serializing_if = "Option::is_none")]
        words: Option<bool>,
    },
}

/// What `serve` prints, one JSON object per line on its stdout.
#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub enum Reply {
    /// The models are loaded: requests are answered from now on.
    Ready,
    Text {
        id: u64,
        #[serde(deserialize_with = "known_text")]
        text: String,
        /// The words of `text` with their times, when the request asked and
        /// the text is the one the model timed.
        #[serde(default, deserialize_with = "some_known_words")]
        words: Option<Vec<Word>>,
    },
    /// A failed request, or without `id` a failed load.
    Error {
        #[serde(default)]
        id: Option<u64>,
        code: ErrorCode,
        #[serde(default)]
        message: String,
    },
    #[serde(other)]
    Unknown,
}

#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub fn parse_reply(line: &str) -> serde_json::Result<Reply> {
    serde_json::from_str(line)
}

fn ms(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1000.0).round() as u64
}

/// The words in time order, by comparison key. Punctuation is dropped.
pub fn timed_words(words: &[Word]) -> Vec<TimedWord> {
    let mut timed: Vec<TimedWord> = words
        .iter()
        .map(|word| TimedWord {
            key: key(&word.w),
            start_ms: ms(word.s),
            end_ms: ms(word.e.max(word.s)),
        })
        .filter(|word| !word.key.is_empty())
        .collect();
    timed.sort_by_key(|word| word.start_ms);
    timed
}

pub fn segments(turns: &[Turn]) -> Vec<Segment> {
    turns
        .iter()
        .filter(|turn| turn.e > turn.s)
        .map(|turn| Segment {
            speaker: turn.spk.clone(),
            start_ms: ms(turn.s),
            end_ms: ms(turn.e),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_type_parses() {
        assert_eq!(
            parse_line(r#"{"type":"progress","phase":"download","fraction":0.42}"#).unwrap(),
            Message::Progress {
                phase: Phase::Download,
                track: None,
                fraction: 0.42
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"progress","phase":"asr","track":"system","fraction":1}"#)
                .unwrap(),
            Message::Progress {
                phase: Phase::Asr,
                track: Some(Track::System),
                fraction: 1.0
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"models","ready":true,"missing":[],"bytes":512}"#).unwrap(),
            Message::Models {
                ready: true,
                bytes: 512
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"words","track":"mic","words":[{"w":"Plateforme,","s":12.32,"e":12.81,"c":0.9}]}"#)
                .unwrap(),
            Message::Words {
                track: Track::Mic,
                words: vec![Word {
                    w: "Plateforme,".into(),
                    s: 12.32,
                    e: 12.81
                }]
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"diarization","track":"system","segments":[{"spk":"S1","s":10.1,"e":14.9,"q":0.8}]}"#)
                .unwrap(),
            Message::Diarization {
                track: Track::System,
                segments: vec![Turn {
                    spk: "S1".into(),
                    s: 10.1,
                    e: 14.9
                }]
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"error","stage":"diarize","code":"crash","message":"boom"}"#)
                .unwrap(),
            Message::Error {
                stage: "diarize".into(),
                code: ErrorCode::Crash,
                message: "boom".into()
            }
        );
        assert_eq!(parse_line(r#"{"type":"done"}"#).unwrap(), Message::Done);
    }

    #[test]
    fn unknown_types_and_values_are_tolerated() {
        assert_eq!(
            parse_line(r#"{"type":"vad","track":"mic","segments":[[0.5,3.2]]}"#).unwrap(),
            Message::Unknown
        );
        assert_eq!(
            parse_line(r#"{"type":"progress","phase":"warmup","fraction":0.1}"#).unwrap(),
            Message::Progress {
                phase: Phase::Other,
                track: None,
                fraction: 0.1
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"error","stage":"asr","code":"new_code"}"#).unwrap(),
            Message::Error {
                stage: "asr".into(),
                code: ErrorCode::Other,
                message: String::new()
            }
        );
    }

    #[test]
    fn serve_requests_and_replies_round_trip() {
        assert_eq!(
            serde_json::to_string(&Request::Transcribe {
                id: 7,
                wav: std::path::Path::new("/tmp/piece 7.wav"),
                terms: &[],
                screen_terms: &[],
                background: None,
                language: None,
                words: None,
            })
            .unwrap(),
            r#"{"type":"transcribe","id":7,"wav":"/tmp/piece 7.wav"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Transcribe {
                id: 8,
                wav: std::path::Path::new("/tmp/piece 8.wav"),
                terms: &["Siobhán".to_string(), "Kubernetes".to_string()],
                screen_terms: &["useSettingsStore".to_string()],
                background: Some(true),
                language: Some("fr"),
                words: Some(true),
            })
            .unwrap(),
            r#"{"type":"transcribe","id":8,"wav":"/tmp/piece 8.wav","terms":["Siobhán","Kubernetes"],"screen_terms":["useSettingsStore"],"background":true,"language":"fr","words":true}"#
        );
        assert_eq!(parse_reply(r#"{"type":"ready"}"#).unwrap(), Reply::Ready);
        assert_eq!(
            parse_reply(r#"{"type":"text","id":7,"text":"Bonjour à tous."}"#).unwrap(),
            Reply::Text {
                id: 7,
                text: "Bonjour à tous.".into(),
                words: None,
            }
        );
        assert_eq!(
            parse_reply(
                r#"{"type":"text","id":9,"text":"Bonjour à tous.","words":[{"w":"Bonjour","s":0.32,"e":0.71},{"w":"à","s":0.8,"e":0.9},{"w":"tous.","s":0.9,"e":1.25}]}"#
            )
            .unwrap(),
            Reply::Text {
                id: 9,
                text: "Bonjour à tous.".into(),
                words: Some(vec![
                    Word {
                        w: "Bonjour".into(),
                        s: 0.32,
                        e: 0.71
                    },
                    Word {
                        w: "à".into(),
                        s: 0.8,
                        e: 0.9
                    },
                    Word {
                        w: "tous.".into(),
                        s: 0.9,
                        e: 1.25
                    },
                ]),
            }
        );
        assert_eq!(
            parse_reply(
                r#"{"type":"error","id":7,"stage":"transcribe","code":"io","message":"bad wav"}"#
            )
            .unwrap(),
            Reply::Error {
                id: Some(7),
                code: ErrorCode::Io,
                message: "bad wav".into()
            }
        );
        assert_eq!(
            parse_reply(r#"{"type":"error","stage":"load","code":"model_missing"}"#).unwrap(),
            Reply::Error {
                id: None,
                code: ErrorCode::ModelMissing,
                message: String::new()
            }
        );
        assert_eq!(
            parse_reply(r#"{"type":"progress","phase":"compile","fraction":0.5}"#).unwrap(),
            Reply::Unknown
        );
        for line in ["not json", r#"{"type":"text","id":7}"#, r#"{"id":7}"#] {
            assert!(parse_reply(line).is_err(), "{line}");
        }
    }

    #[test]
    fn malformed_lines_are_errors_not_panics() {
        for line in [
            "",
            "not json",
            "{",
            r#"{"type":"words","track":"mic"}"#,
            "[1,2]",
        ] {
            assert!(parse_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn words_become_sorted_millisecond_keys_without_punctuation() {
        let words = [
            Word {
                w: "Jeudi.".into(),
                s: 2.0,
                e: 2.4,
            },
            Word {
                w: "–".into(),
                s: 1.5,
                e: 1.5,
            },
            Word {
                w: "Livré".into(),
                s: 1.0,
                e: 1.4004,
            },
        ];
        assert_eq!(
            timed_words(&words),
            [
                TimedWord {
                    key: "livre".into(),
                    start_ms: 1_000,
                    end_ms: 1_400
                },
                TimedWord {
                    key: "jeudi".into(),
                    start_ms: 2_000,
                    end_ms: 2_400
                },
            ]
        );
        let turns = [
            Turn {
                spk: "S1".into(),
                s: 0.0,
                e: 1.25,
            },
            Turn {
                spk: "S2".into(),
                s: 3.0,
                e: 3.0,
            },
        ];
        assert_eq!(
            segments(&turns),
            [Segment {
                speaker: "S1".into(),
                start_ms: 0,
                end_ms: 1_250
            }]
        );
    }

    #[test]
    fn unknown_tokens_from_the_model_never_reach_the_app() {
        assert_eq!(
            parse_reply(
                r#"{"type":"text","id":3,"text":"Le mot <unk> civis <unk> signifie citoyen <unk>.","words":[{"w":"Le","s":0,"e":0.1},{"w":"mot","s":0.1,"e":0.2},{"w":"<unk>","s":0.2,"e":0.3},{"w":"civis","s":0.3,"e":0.4},{"w":"<unk>","s":0.4,"e":0.5},{"w":"signifie","s":0.5,"e":0.6},{"w":"citoyen","s":0.6,"e":0.7},{"w":"<unk>.","s":0.7,"e":0.8}]}"#
            )
            .unwrap(),
            Reply::Text {
                id: 3,
                text: "Le mot civis signifie citoyen.".into(),
                words: Some(
                    [("Le", 0.0, 0.1), ("mot", 0.1, 0.2), ("civis", 0.3, 0.4), ("signifie", 0.5, 0.6), ("citoyen.", 0.6, 0.8)]
                        .map(|(w, s, e)| Word { w: w.into(), s, e })
                        .to_vec()
                ),
            }
        );
        assert_eq!(
            parse_line(r#"{"type":"words","track":"system","words":[{"w":"<unk>","s":1,"e":2},{"w":"Bonjour","s":2,"e":3}]}"#)
                .unwrap(),
            Message::Words {
                track: Track::System,
                words: vec![Word { w: "Bonjour".into(), s: 2.0, e: 3.0 }],
            }
        );
    }
}
