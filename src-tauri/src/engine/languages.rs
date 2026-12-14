//! Languages follow the model on disk. A download doesn't change routing
//! until its ready marker replaces the previous model's marker.
use crate::local_models::{asr_in_use, manifest, LocalModels};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalLanguages {
    Parakeet,
    Nano,
}

impl LocalLanguages {
    pub fn from_models(models: &LocalModels) -> Self {
        if manifest::uses_nano() && asr_in_use(models.dir()).is_nano() {
            Self::Nano
        } else {
            Self::Parakeet
        }
    }

    pub fn for_app(app: &tauri::AppHandle) -> Self {
        match crate::commands::local_models::models(app) {
            Ok(models) => Self::from_models(&models),
            Err(_) if manifest::uses_nano() => Self::Nano,
            Err(_) => Self::Parakeet,
        }
    }

    pub fn all(self) -> &'static [&'static str] {
        match self {
            Self::Parakeet => &[
                "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt",
                "lv", "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk",
            ],
            // One acoustic language, two script choices in the UI.
            Self::Nano => &[
                "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi",
                "zh-Hans", "zh-Hant",
            ],
        }
    }

    pub fn supports(self, language: &str) -> bool {
        language == "auto" || self.all().contains(&language)
    }
}

#[cfg(test)]
mod tests {
    use super::LocalLanguages::*;

    #[test]
    fn both_engines_accept_auto_and_only_offer_known_codes() {
        for model in [Nano, Parakeet] {
            for code in ["auto", "en", "fr", "de", "es"] {
                assert!(model.supports(code));
            }
            for code in ["tr", "ca", "no", "", "FR"] {
                assert!(!model.supports(code));
            }
        }
        for code in ["ja", "zh-Hans", "zh-Hant", "ko", "ar", "vi"] {
            assert!(Nano.supports(code) && !Parakeet.supports(code));
        }
        assert_eq!(
            Parakeet
                .all()
                .iter()
                .filter(|code| !Nano.supports(code))
                .count(),
            16
        );
    }
}
