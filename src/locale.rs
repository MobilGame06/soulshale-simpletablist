//! The client language of each player, for `general.language = "auto"`.
//!
//! The server reports a locale such as `en_us` or `de_at` (at join with the client options,
//! and again when the player changes it). [`resolve`] is pure: it turns the setting, the
//! fallback and the locale of the sender into `en` or `de`. [`LocaleStore`] keeps the locale of
//! every online player, bounded and cleared on quit.

use std::collections::HashMap;
use std::sync::Mutex;

/// The longest locale text that is taken as a locale (real ones are like `en_us`, 5 to 10).
pub const MAX_LOCALE_CHARS: usize = 32;

/// The most players the store remembers (a safety net; a quit removes the entry).
pub const MAX_PLAYERS: usize = 65_536;

/// Cleans a reported locale: trimmed and lowercase. `None` when it cannot be a locale (empty,
/// too long, or anything but ASCII letters, digits, `_` and `-` in the usual shape).
#[must_use]
pub fn normalize(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() || text.chars().count() > MAX_LOCALE_CHARS {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let mut parts = lower.split(['_', '-']);
    let language = parts.next()?;
    let language_ok =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    let rest_ok = parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    (language_ok && rest_ok).then_some(lower)
}

/// The language a normalized or raw locale stands for: `Some("de")` for German (`de`, `deu`,
/// `de_de`, `de-AT`, ...), `Some("en")` for any other usable locale, `None` when unknown.
#[must_use]
pub fn detect(locale: Option<&str>) -> Option<&'static str> {
    let norm = normalize(locale?)?;
    let language = norm.split(['_', '-']).next().unwrap_or_default();
    Some(if language == "de" || language == "deu" {
        "de"
    } else {
        "en"
    })
}

/// The language of the messages for one sender. `setting` is `general.language`, `fallback`
/// is `general.fallback_language`, `locale` the sender's locale (`None` for the console, a
/// command block or a player whose locale is not known). Fixed `en` and `de` are returned
/// unchanged; only `auto` looks at the locale.
#[must_use]
pub fn resolve(setting: &str, fallback: &str, locale: Option<&str>) -> String {
    if setting != "auto" {
        return setting.to_owned();
    }
    match detect(locale) {
        Some(lang) => lang.to_owned(),
        None if fallback == "de" => "de".to_owned(),
        None => "en".to_owned(),
    }
}

/// The locales of the online players.
#[derive(Debug, Default)]
pub struct LocaleStore {
    by_player: Mutex<HashMap<u128, String>>,
}

impl LocaleStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers (or replaces) the locale of a player. An unusable locale removes the entry,
    /// so the fallback applies. A new player is refused once the store is full.
    pub fn set(&self, player: u128, raw: &str) {
        let mut map = self.by_player.lock().unwrap_or_else(|e| e.into_inner());
        match normalize(raw) {
            Some(locale) => {
                if map.len() < MAX_PLAYERS || map.contains_key(&player) {
                    map.insert(player, locale);
                }
            }
            None => {
                map.remove(&player);
            }
        }
    }

    /// The normalized locale of a player, if known.
    #[must_use]
    pub fn get(&self, player: u128) -> Option<String> {
        self.by_player
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&player)
            .cloned()
    }

    /// Drops a player (quit).
    pub fn remove(&self, player: u128) {
        self.by_player
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&player);
    }

    /// How many players are stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_player
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(locale: Option<&str>, fallback: &str) -> String {
        resolve("auto", fallback, locale)
    }

    #[test]
    fn german_locales_get_german() {
        for l in [
            "de",
            "de_de",
            "de_at",
            "de_ch",
            "de-ch",
            "DE_de",
            "De_AT",
            "  de_de  ",
            "deu",
            "de_de_x",
            "de-DE",
        ] {
            assert_eq!(auto(Some(l), "en"), "de", "{l}");
        }
    }

    #[test]
    fn other_locales_get_english() {
        for l in [
            "en_us", "en_gb", "fr_fr", "es_es", "dee_xx", "dk_dk", "nl_nl", "ja_jp", "zh_cn", "en",
            "ger",
        ] {
            assert_eq!(auto(Some(l), "de"), "en", "{l}");
        }
    }

    #[test]
    fn unknown_locales_use_the_fallback() {
        let long = "x".repeat(200);
        let long_de = format!("de_{}", "a".repeat(200));
        let cases: Vec<Option<&str>> = vec![
            None,
            Some(""),
            Some("   "),
            Some("garbage"),
            Some("de de"),
            Some("de__de"),
            Some("_de"),
            Some("de_"),
            Some("ünï_çödé"),
            Some("日本語"),
            Some("de\u{0}_de"),
            Some(&long),
            Some(&long_de),
            Some("de_de\n"),
            Some("<red>"),
        ];
        for l in cases {
            // "de_de\n" trims to a valid German locale; everything else is unknown.
            if l == Some("de_de\n") {
                assert_eq!(auto(l, "en"), "de");
                continue;
            }
            assert_eq!(auto(l, "en"), "en", "{l:?}");
            assert_eq!(auto(l, "de"), "de", "{l:?}");
        }
    }

    #[test]
    fn fixed_languages_ignore_the_locale() {
        for l in [None, Some("de_de"), Some("en_us"), Some("garbage")] {
            assert_eq!(resolve("en", "de", l), "en");
            assert_eq!(resolve("de", "en", l), "de");
        }
    }

    #[test]
    fn a_bad_fallback_means_english() {
        assert_eq!(resolve("auto", "fr", None), "en");
        assert_eq!(resolve("auto", "auto", None), "en");
        assert_eq!(resolve("auto", "", None), "en");
    }

    #[test]
    fn detect_reports_unknown_as_none() {
        assert_eq!(detect(None), None);
        assert_eq!(detect(Some("")), None);
        assert_eq!(detect(Some("de_AT")), Some("de"));
        assert_eq!(detect(Some("en_us")), Some("en"));
    }

    #[test]
    fn store_keeps_replaces_and_forgets() {
        let s = LocaleStore::new();
        assert!(s.is_empty());
        s.set(1, "EN_US");
        assert_eq!(s.get(1).as_deref(), Some("en_us"));
        s.set(1, "de_de");
        assert_eq!(s.get(1).as_deref(), Some("de_de"));
        s.set(1, "???");
        assert_eq!(s.get(1), None, "an unusable locale clears the entry");
        s.set(2, "de");
        s.remove(2);
        assert!(s.is_empty());
    }

    #[test]
    fn store_stays_bounded() {
        let s = LocaleStore::new();
        for p in 0..(MAX_PLAYERS as u128 + 100) {
            s.set(p, "en_us");
        }
        assert_eq!(s.len(), MAX_PLAYERS);
        // Known players can still change.
        s.set(0, "de_de");
        assert_eq!(s.get(0).as_deref(), Some("de_de"));
        // A quit makes room.
        s.remove(0);
        s.set(MAX_PLAYERS as u128 + 500, "de");
        assert_eq!(s.len(), MAX_PLAYERS);
    }

    #[test]
    fn the_locale_can_arrive_after_join_and_change() {
        let s = LocaleStore::new();
        let get = |s: &LocaleStore| resolve("auto", "en", s.get(7).as_deref());
        assert_eq!(get(&s), "en", "unknown before the event: fallback");
        s.set(7, "de_de");
        assert_eq!(get(&s), "de");
        s.set(7, "fr_fr");
        assert_eq!(get(&s), "en");
        s.remove(7);
        assert_eq!(get(&s), "en");
    }
}
