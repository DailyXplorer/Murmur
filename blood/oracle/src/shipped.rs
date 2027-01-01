//! The app's own source files, compiled in place. Only what they import from
//! modules that need Tauri, serde or a database is replaced by the few lines
//! below, each a copy of the item it stands for.

// The operations use part of each file; the app uses the rest.
#![allow(dead_code)]

#[path = "../../../src-tauri/src/audio_toolkit"]
pub mod audio_toolkit {
    pub mod constants;
    pub mod gain;
    pub mod pauses;
    pub mod release_tail;
    pub mod text;
    pub mod text_passes;

    // For the tests of those files.
    #[cfg(test)]
    pub use text::{apply_custom_words_counted, normalize_transcription_output};
}

#[path = "../../../src-tauri/src/meetings"]
pub mod meetings {
    pub mod chunking;
    pub mod tokens;

    pub mod protocol {
        /// `meetings/protocol.rs`, without serde.
        #[derive(Debug, Clone, PartialEq)]
        pub struct Word {
            pub w: String,
            pub s: f64,
            pub e: f64,
        }
    }
}

pub mod insights {
    pub mod stats {
        /// `insights/stats.rs`, whose other items need chrono and specta.
        pub fn is_cjk(c: char) -> bool {
            matches!(c as u32,
                0x3005..=0x3007
                | 0x3040..=0x30FF
                | 0x3400..=0x4DBF
                | 0x4E00..=0x9FFF
                | 0xF900..=0xFAFF
                | 0x20000..=0x2FFFF)
        }
    }
}

#[path = "../../../src-tauri/src/engine"]
pub mod engine {

    pub mod local {
        pub mod holes;
        pub mod seams;
        pub mod unknown;

        /// `engine/local/mod.rs`.
        pub const SAMPLES_PER_SECOND: usize = 16_000;

        pub mod session {
            /// `engine/local/session.rs`.
            #[derive(Debug, Default, Clone, PartialEq)]
            pub struct Heard {
                pub text: String,
                pub words: Vec<std::ops::Range<f64>>,
            }
        }
    }
}
