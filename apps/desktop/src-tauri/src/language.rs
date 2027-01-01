//! The interface language: what `settings.json` keeps, and what "system" means.
//!
//! Seven languages, English as the reference. Log messages and the copied
//! diagnostic are not concerned: they serve bug reports (`AGENTS.md`).

use serde::{Deserialize, Deserializer, Serialize};
use tauri::AppHandle;

use crate::CmdResult;

/// What someone chose. [`LanguageSetting::System`] is the default, and is not
/// written to the file.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LanguageSetting {
    #[default]
    System,
    #[serde(untagged)]
    Chosen(Language),
}

impl LanguageSetting {
    pub fn is_system(&self) -> bool {
        *self == Self::System
    }

    /// The language the interface uses for this setting, `system` being the
    /// system's language when it is one of ours.
    pub fn resolve(self, system: Language) -> Language {
        match self {
            Self::System => system,
            Self::Chosen(language) => language,
        }
    }

    /// The setting as `settings.json` holds it: a language this version does not
    /// know, chosen in a newer one, reads as `system` instead of making the
    /// whole file unreadable. `set_language` does not read its argument this way.
    pub fn from_file<'de, D: Deserializer<'de>>(value: D) -> Result<Self, D::Error> {
        let said = String::deserialize(value)?;
        Ok(serde_json::from_value(said.into()).unwrap_or_default())
    }
}

/// A language the interface is written in. Portuguese is Brazil's, Chinese the
/// simplified writing.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    En,
    Fr,
    Es,
    De,
    Pt,
    Zh,
    Ja,
}

impl Language {
    #[cfg(test)]
    pub const ALL: [Self; 7] = [
        Self::En,
        Self::Fr,
        Self::Es,
        Self::De,
        Self::Pt,
        Self::Zh,
        Self::Ja,
    ];

    /// As a text's languages are keyed, and as the catalogs are named.
    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Fr => "fr",
            Language::Es => "es",
            Language::De => "de",
            Language::Pt => "pt",
            Language::Zh => "zh",
            Language::Ja => "ja",
        }
    }
}

/// The system's display language, English when it is none of ours.
///
/// The display language and not the regional format: someone reading Windows in
/// English with French dates expects an English interface.
pub fn system_language() -> Language {
    imp::system_language()
}

/// A locale tag as environments write it — `fr_FR.UTF-8`, `zh-Hans-CN`, `fr` —
/// to one of our languages, whatever the region. For Chinese, the writing
/// decides, or else the region: ours is the simplified one.
#[cfg_attr(windows, allow(dead_code))]
fn from_tag(tag: &str) -> Option<Language> {
    // The encoding and the modifier end the tag: they are no region.
    let tag = tag.split(['.', '@']).next()?.to_ascii_lowercase();
    let mut parts = tag.split(['_', '-']);
    let language = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    match language {
        "en" => Some(Language::En),
        "fr" => Some(Language::Fr),
        "es" => Some(Language::Es),
        "de" => Some(Language::De),
        "pt" => Some(Language::Pt),
        "ja" => Some(Language::Ja),
        "zh" if rest.contains(&"hans") => Some(Language::Zh),
        "zh" if rest.contains(&"hant") => None,
        "zh" => {
            // A region has two letters or three digits, any other writing four
            // letters. A single letter starts an extension, which has none.
            let mut parts = rest.iter().take_while(|part| part.len() > 1);
            let region = parts.find(|part| match part.len() {
                2 => part.bytes().all(|b| b.is_ascii_alphabetic()),
                3 => part.bytes().all(|b| b.is_ascii_digit()),
                _ => false,
            });
            match region {
                None | Some(&"cn" | &"sg") => Some(Language::Zh),
                Some(_) => None,
            }
        }
        _ => None,
    }
}

/// A Windows LANGID to one of our languages, English when it is none of them:
/// the primary language, its low ten bits, whatever the region. Chinese has one
/// primary language for both writings, so its simplified ones are named.
#[cfg_attr(not(windows), allow(dead_code))]
fn from_langid(langid: u16) -> Language {
    /// `zh-Hans`, `zh-CN` and `zh-SG`.
    const SIMPLIFIED: [u16; 3] = [0x0004, 0x0804, 0x1004];
    match langid & 0x3FF {
        0x0C => Language::Fr,
        0x0A => Language::Es,
        0x07 => Language::De,
        0x16 => Language::Pt,
        0x11 => Language::Ja,
        0x04 if SIMPLIFIED.contains(&langid) => Language::Zh,
        _ => Language::En,
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

    use super::{from_langid, Language};

    pub fn system_language() -> Language {
        // SAFETY: no arguments, returns a LANGID.
        from_langid(unsafe { GetUserDefaultUILanguage() })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{from_tag, Language};

    /// The variables that decide messages' language, in their order of priority.
    pub fn system_language() -> Language {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find(|v| !v.is_empty())
            .and_then(|tag| from_tag(&tag))
            .unwrap_or(Language::En)
    }
}

/// The setting, the language it resolves to, and the system's, as the interface
/// reads them: the "System" choice names the system's language, whatever is
/// chosen now.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanguageStatus {
    pub setting: LanguageSetting,
    pub language: Language,
    pub system: Language,
}

fn status(setting: LanguageSetting) -> LanguageStatus {
    let system = system_language();
    LanguageStatus {
        setting,
        language: setting.resolve(system),
        system,
    }
}

/// The language setting, the default when the settings cannot be read: whatever
/// shows text must still be able to say what went wrong.
fn setting(app: &AppHandle) -> LanguageSetting {
    crate::storage::store(app)
        .and_then(|s| s.read_settings())
        .map(|s| s.preferences.language)
        .unwrap_or_default()
}

/// The language the interface shows, for text Rust renders (the tray).
pub fn current(app: &AppHandle) -> Language {
    setting(app).resolve(system_language())
}

/// The interface language.
#[tauri::command]
pub fn get_language(app: AppHandle) -> LanguageStatus {
    status(setting(&app))
}

/// Changes the interface language and saves it, and rebuilds the tray menu in
/// it.
#[tauri::command]
pub fn set_language(app: AppHandle, setting: LanguageSetting) -> CmdResult<LanguageStatus> {
    let store = crate::storage::store(&app)?;
    let mut settings = store.read_settings()?;
    if settings.preferences.language != setting {
        settings.preferences.language = setting;
        store.write_settings(&settings)?;
    }
    crate::tray::refresh(&app);
    Ok(status(setting))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags_give_our_languages() {
        for (tag, language) in [
            ("fr_FR.UTF-8", Some(Language::Fr)),
            ("fr-CA", Some(Language::Fr)),
            ("en_GB", Some(Language::En)),
            ("es_MX.UTF-8", Some(Language::Es)),
            ("de_AT", Some(Language::De)),
            ("de_DE@euro", Some(Language::De)),
            ("pt_PT", Some(Language::Pt)),
            ("ja_JP.UTF-8", Some(Language::Ja)),
            ("ZH", Some(Language::Zh)),
            ("zh.UTF-8", Some(Language::Zh)),
            ("zh_CN.UTF-8", Some(Language::Zh)),
            ("zh_SG", Some(Language::Zh)),
            ("zh-Hans-TW", Some(Language::Zh)),
            ("zh_TW", None),
            ("zh_HK.UTF-8", None),
            ("zh_MO", None),
            ("zh-Hant", None),
            ("zh-Hant-CN", None),
            ("zh-Latn", Some(Language::Zh)),
            ("zh-Latn-CN", Some(Language::Zh)),
            ("zh-Latn-TW", None),
            ("zh-Latn-419", None),
            ("zh-419", None),
            ("zh-1901", Some(Language::Zh)),
            ("zh-u-ca-chinese", Some(Language::Zh)),
            ("zh-TW-u-ca-chinese", None),
            ("it_IT", None),
            ("", None),
        ] {
            assert_eq!(from_tag(tag), language, "{tag}");
        }
    }

    /// Two regions of each: only Chinese looks at it, for its writing.
    #[test]
    fn a_windows_language_gives_ours() {
        for (langid, language) in [
            (0x040C, Language::Fr),
            (0x0C0C, Language::Fr),
            (0x0C0A, Language::Es),
            (0x080A, Language::Es),
            (0x0407, Language::De),
            (0x0C07, Language::De),
            (0x0416, Language::Pt),
            (0x0816, Language::Pt),
            (0x0411, Language::Ja),
            (0x0011, Language::Ja),
            (0x0004, Language::Zh),
            (0x0804, Language::Zh),
            (0x1004, Language::Zh),
            // Taiwan, Hong Kong, Macao: the traditional writing.
            (0x0404, Language::En),
            (0x0C04, Language::En),
            (0x1404, Language::En),
            (0x0409, Language::En),
            // Italian.
            (0x0410, Language::En),
        ] {
            assert_eq!(from_langid(langid), language, "{langid:#06x}");
        }
    }

    /// What `set_language` is given: the window offers these alone, so another
    /// one is refused rather than read as the system's, as the file is.
    #[test]
    fn an_unknown_language_is_not_a_choice() {
        let choice = |said: &str| serde_json::from_value::<LanguageSetting>(said.into()).ok();
        assert_eq!(choice("ja"), Some(LanguageSetting::Chosen(Language::Ja)));
        assert_eq!(choice("system"), Some(LanguageSetting::System));
        assert_eq!(choice("xx"), None);
    }

    #[test]
    fn a_setting_resolves_to_a_language() {
        assert_eq!(LanguageSetting::System.resolve(Language::Fr), Language::Fr);
        assert_eq!(
            LanguageSetting::Chosen(Language::En).resolve(Language::Fr),
            Language::En
        );
        assert_eq!(
            LanguageSetting::Chosen(Language::Fr).resolve(Language::En),
            Language::Fr
        );
    }
}
