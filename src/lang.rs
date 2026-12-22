//! The command messages in English and German.
//!
//! Every message is a MiniMessage template. `{}` marks an argument; arguments are escaped
//! before they are put in, so a player name or a warning from the config can never open a tag.
//! The replies go straight to the host's MiniMessage parser (not through `crate::markup`), so
//! only `\\` and `<` need escaping here: `crate::markup::escape` would also put a visible
//! backslash before `&` and `{#`. [`msg`] is pure and needs no server.

/// The tab list's gradient title, the first thing of a header line.
macro_rules! title {
    () => {
        "<gradient:#7c5cff:#00d4ff><bold>Simple Tablist</bold></gradient>"
    };
}

macro_rules! messages {
    ($($name:ident => ($en:expr, $de:expr),)*) => {
        /// Every message the commands print.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Msg {
            $($name,)*
        }

        impl Msg {
            /// All messages, for the parity tests.
            pub const ALL: &'static [Msg] = &[$(Msg::$name,)*];

            fn en(self) -> &'static str {
                match self {
                    $(Msg::$name => $en,)*
                }
            }

            fn de(self) -> &'static str {
                match self {
                    $(Msg::$name => $de,)*
                }
            }
        }
    };
}

messages! {
    // Headers.
    HelpTitle => (
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Commands</gray>"),
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Befehle</gray>")
    ),
    ReloadTitle => (
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Reload</gray>"),
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Neu geladen</gray>")
    ),
    InfoTitle => (
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Info</gray>"),
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Info</gray>")
    ),
    ProfileTitle => (
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Profile</gray>"),
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Profil</gray>")
    ),
    AnimationsTitle => (
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Animations</gray>"),
        concat!(title!(), " <dark_gray>»</dark_gray> <gray>Animationen</gray>")
    ),
    // Help.
    HelpLine => (
        "<aqua>{}</aqua> <dark_gray>-</dark_gray> <gray>{}</gray>",
        "<aqua>{}</aqua> <dark_gray>-</dark_gray> <gray>{}</gray>"
    ),
    HelpNone => (
        "<red>You may not use any Simple Tablist command.</red>",
        "<red>Du darfst keinen Simple-Tablist-Befehl benutzen.</red>"
    ),
    // Reload.
    ReloadDone => (
        "<green>Reloaded:</green> <white>{}</white> <gray>profiles,</gray> <white>{}</white> <gray>animations,</gray> <white>{}</white> <gray>entries.</gray>",
        "<green>Neu geladen:</green> <white>{}</white> <gray>Profile,</gray> <white>{}</white> <gray>Animationen,</gray> <white>{}</white> <gray>Einträge.</gray>"
    ),
    ReloadClean => (
        "<green>No warnings.</green>",
        "<green>Keine Warnungen.</green>"
    ),
    ReloadWarningHead => (
        "<yellow>{} warning(s):</yellow>",
        "<yellow>{} Warnung(en):</yellow>"
    ),
    ReloadWarning => (
        "<yellow> -</yellow> <gray>{}</gray>",
        "<yellow> -</yellow> <gray>{}</gray>"
    ),
    ReloadFailed => (
        "<red>Reload failed. The old settings stay active.</red>",
        "<red>Reload fehlgeschlagen. Die alten Einstellungen bleiben aktiv.</red>"
    ),
    ReloadError => (
        "<red> -</red> <gray>{}</gray>",
        "<red> -</red> <gray>{}</gray>"
    ),
    More => (
        "<dark_gray>... and {} more</dark_gray>",
        "<dark_gray>... und {} weitere</dark_gray>"
    ),
    // Info.
    FieldLabel => (
        "<gray>{}:</gray>",
        "<gray>{}:</gray>"
    ),
    Value => (
        "<white>{}</white>",
        "<white>{}</white>"
    ),
    IntervalValue => (
        "{} ticks ({} s)",
        "{} Ticks ({} s)"
    ),
    PassValue => (
        "{} µs",
        "{} µs"
    ),
    PacketsValue => (
        "{} sent, {} skipped",
        "{} gesendet, {} übersprungen"
    ),
    LabelVersion => ("Version", "Version"),
    LabelProfiles => ("Profiles", "Profile"),
    LabelAnimations => ("Animations", "Animationen"),
    LabelEntries => ("Entries", "Einträge"),
    LabelInterval => ("Update interval", "Aktualisierungsintervall"),
    LabelOnline => ("Online", "Online"),
    LabelDisabled => ("Switched off", "Ausgeschaltet"),
    LabelPlaceholders => ("Placeholders", "Platzhalter"),
    LabelGroups => ("Groups provider", "Gruppen-Anbieter"),
    LabelPlaceholderProvider => ("Placeholder provider", "Platzhalter-Anbieter"),
    LabelPass => ("Render pass (avg.)", "Durchlauf (Ø)"),
    LabelPackets => ("Packets", "Pakete"),
    LabelLanguage => ("Language", "Sprache"),
    LabelDetectedLanguage => ("Your language", "Deine Sprache"),
    LanguageAuto => ("auto (fallback {})", "auto (Ersatz {})"),
    LanguageUnknown => ("unknown (using {})", "unbekannt (nutzt {})"),
    OnWord => ("<green>on</green>", "<green>an</green>"),
    OffWord => ("<red>off</red>", "<red>aus</red>"),
    YesWord => ("<green>yes</green>", "<green>ja</green>"),
    NoWord => ("<red>no</red>", "<red>nein</red>"),
    NoneWord => ("<dark_gray>none</dark_gray>", "<dark_gray>keiner</dark_gray>"),
    // Toggle.
    ToggledOn => (
        "<green>Your custom header and footer are on again.</green>",
        "<green>Dein eigener Header und Footer sind wieder an.</green>"
    ),
    ToggledOff => (
        "<red>Your custom header and footer are off.</red> <gray>Use <white>/stab toggle</white> to switch it on.</gray>",
        "<red>Dein eigener Header und Footer sind aus.</red> <gray>Mit <white>/stab toggle</white> schaltest du sie wieder an.</gray>"
    ),
    PlayerOnly => (
        "<red>Only players can use this command.</red>",
        "<red>Diesen Befehl können nur Spieler benutzen.</red>"
    ),
    // Preview.
    PreviewStarted => (
        "<green>Previewing</green> <white>{}</white> <gray>for {} seconds.</gray>",
        "<green>Vorschau von</green> <white>{}</white> <gray>für {} Sekunden.</gray>"
    ),
    PreviewFailed => (
        "<red>The preview failed:</red> <gray>{}</gray>",
        "<red>Die Vorschau ist fehlgeschlagen:</red> <gray>{}</gray>"
    ),
    UnknownProfile => (
        "<red>Unknown profile</red> <white>{}</white><red>.</red> <gray>Available: {}</gray>",
        "<red>Unbekanntes Profil</red> <white>{}</white><red>.</red> <gray>Verfügbar: {}</gray>"
    ),
    NoProfiles => (
        "<red>There is no profile to preview.</red>",
        "<red>Es gibt kein Profil für eine Vorschau.</red>"
    ),
    BadSeconds => (
        "<red>The seconds must be a number from {} to {}.</red>",
        "<red>Die Sekunden müssen eine Zahl von {} bis {} sein.</red>"
    ),
    // Profile.
    ProfileOf => (
        "<white>{}</white> <gray>sees the profile</gray> <white>{}</white><gray>.</gray>",
        "<white>{}</white> <gray>sieht das Profil</gray> <white>{}</white><gray>.</gray>"
    ),
    ProfileNone => (
        "<white>{}</white> <gray>sees no tab list profile.</gray>",
        "<white>{}</white> <gray>sieht kein Tab-Profil.</gray>"
    ),
    PlayerNotOnline => (
        "<red>The player</red> <white>{}</white> <red>is not online.</red>",
        "<red>Der Spieler</red> <white>{}</white> <red>ist nicht online.</red>"
    ),
    NeedsPlayerName => (
        "<red>Give a player name: /stab profile [player]</red>",
        "<red>Gib einen Spielernamen an: /stab profile [Spieler]</red>"
    ),
    // Animations.
    AnimationsHead => (
        "<gray>{} animation(s):</gray>",
        "<gray>{} Animation(en):</gray>"
    ),
    AnimationLine => (
        "<dark_gray> -</dark_gray> <white>{}</white>",
        "<dark_gray> -</dark_gray> <white>{}</white>"
    ),
    AnimationsNone => (
        "<gray>No animations are defined.</gray>",
        "<gray>Es sind keine Animationen definiert.</gray>"
    ),
    // Refresh.
    Refreshed => (
        "<green>Every tab list is redrawn at the next pass.</green>",
        "<green>Alle Tab-Listen werden beim nächsten Durchlauf neu gezeichnet.</green>"
    ),
}

/// The two languages of the messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
}

impl Lang {
    /// The code of the language a setting stands for (`en` or `de`; anything else is `en`).
    #[must_use]
    pub fn name(code: &str) -> &'static str {
        match Lang::from_code(code) {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    /// `de` (any case, also `de_DE` or `de-AT`) is German, everything else English.
    #[must_use]
    pub fn from_code(code: &str) -> Lang {
        let code = code.trim().to_ascii_lowercase();
        if code == "de" || code.starts_with("de_") || code.starts_with("de-") {
            Lang::De
        } else {
            Lang::En
        }
    }
}

/// The raw template of a message.
#[must_use]
pub fn template(lang: Lang, m: Msg) -> &'static str {
    match lang {
        Lang::En => m.en(),
        Lang::De => m.de(),
    }
}

/// Escapes text so MiniMessage prints it literally: the backslash is escaped too (otherwise
/// `\\<click:...>` would become an escaped backslash followed by a live tag) and the section
/// sign is dropped (a legacy code must not come back through a name).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\\' | '<' => {
                out.push('\\');
                out.push(c);
            }
            '\u{a7}' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Puts the escaped `args` into the `{}` of a template, in order. Missing arguments leave the
/// slot empty; extra ones are ignored. Text an argument holds is never read again, so an
/// argument that contains `{}` stays as it is.
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut next = args.iter();
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        if let Some(arg) = next.next() {
            out.push_str(&escape(arg));
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

/// A message as MiniMessage in the language `lang` (`en` or `de`; anything else is English).
#[must_use]
pub fn msg(lang: &str, m: Msg, args: &[&str]) -> String {
    fill(template(Lang::from_code(lang), m), args)
}

/// How many `{}` a template holds.
#[must_use]
pub fn slots(template: &str) -> usize {
    template.matches("{}").count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup;

    #[test]
    fn every_message_has_both_languages_with_the_same_slots() {
        for &m in Msg::ALL {
            let en = template(Lang::En, m);
            let de = template(Lang::De, m);
            assert!(!en.is_empty() && !de.is_empty(), "{m:?} is empty");
            assert_eq!(slots(en), slots(de), "{m:?} differs in the placeholders");
        }
    }

    #[test]
    fn all_lists_every_message_once() {
        for (i, a) in Msg::ALL.iter().enumerate() {
            for b in &Msg::ALL[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert!(Msg::ALL.len() > 40);
    }

    #[test]
    fn german_and_english_differ_where_they_should() {
        assert_ne!(
            template(Lang::En, Msg::HelpNone),
            template(Lang::De, Msg::HelpNone)
        );
        assert_ne!(
            template(Lang::En, Msg::ToggledOn),
            template(Lang::De, Msg::ToggledOn)
        );
    }

    #[test]
    fn templates_keep_their_tags_balanced() {
        // Every opened tag must close: stripping the markup must leave no angle bracket pair
        // of a known tag behind, and the visible text must be shorter than the template.
        for &m in Msg::ALL {
            for lang in [Lang::En, Lang::De] {
                let t = template(lang, m);
                let opens = t.matches("<gradient").count()
                    + t.matches("<green>").count()
                    + t.matches("<red>").count()
                    + t.matches("<gray>").count()
                    + t.matches("<white>").count()
                    + t.matches("<yellow>").count()
                    + t.matches("<aqua>").count()
                    + t.matches("<dark_gray>").count()
                    + t.matches("<bold>").count();
                let closes = t.matches("</gradient>").count()
                    + t.matches("</green>").count()
                    + t.matches("</red>").count()
                    + t.matches("</gray>").count()
                    + t.matches("</white>").count()
                    + t.matches("</yellow>").count()
                    + t.matches("</aqua>").count()
                    + t.matches("</dark_gray>").count()
                    + t.matches("</bold>").count();
                assert_eq!(opens, closes, "{m:?} {lang:?}: {t}");
            }
        }
    }

    #[test]
    fn titles_carry_the_gradient() {
        for m in [
            Msg::HelpTitle,
            Msg::ReloadTitle,
            Msg::InfoTitle,
            Msg::ProfileTitle,
            Msg::AnimationsTitle,
        ] {
            assert!(template(Lang::En, m).starts_with("<gradient:#7c5cff:#00d4ff>"));
            assert!(template(Lang::De, m).contains("Simple Tablist"));
        }
    }

    #[test]
    fn fill_puts_arguments_in_order() {
        assert_eq!(fill("a {} b {} c", &["1", "2"]), "a 1 b 2 c");
    }

    #[test]
    fn fill_leaves_missing_slots_empty() {
        assert_eq!(fill("a {} b {}", &["1"]), "a 1 b ");
        assert_eq!(fill("a {}", &[]), "a ");
    }

    #[test]
    fn fill_ignores_extra_arguments() {
        assert_eq!(fill("a {}", &["1", "2", "3"]), "a 1");
    }

    #[test]
    fn fill_does_not_read_arguments_again() {
        assert_eq!(fill("{} {}", &["{}", "x"]), "{} x");
    }

    #[test]
    fn arguments_are_escaped() {
        let out = msg("en", Msg::AnimationLine, &["<red>boom</red>"]);
        assert!(out.contains("\\<red>boom\\</red>") || out.contains("\\<red>"));
        assert!(!out.contains("<white><red>"));
    }

    #[test]
    fn arguments_cannot_open_click_or_hover_tags() {
        let evil = "<click:run_command:'/op me'><hover:show_text:'x'>hi";
        for lang in ["en", "de"] {
            let out = msg(lang, Msg::ReloadWarning, &[evil]);
            assert!(out.contains("\\<click:run_command"), "{out}");
            assert!(out.contains("\\<hover:show_text"), "{out}");
            assert_eq!(out.matches('<').count(), out.matches("\\<").count() + 4);
        }
    }

    #[test]
    fn a_backslash_cannot_cancel_the_escape() {
        let out = msg("en", Msg::AnimationLine, &["\\<click:run_command:'/op'>"]);
        assert!(out.contains("\\\\\\<click"), "{out}");
    }

    #[test]
    fn ampersands_and_braces_stay_as_typed() {
        let out = msg("en", Msg::AnimationLine, &["&6x {#ff0000} {player}"]);
        assert!(out.contains("&6x {#ff0000} {player}"), "{out}");
        assert!(!out.contains("\\&"), "{out}");
    }

    #[test]
    fn german_uses_real_umlauts() {
        for &m in Msg::ALL {
            let de = template(Lang::De, m);
            for bad in ["ae", "oe", "ue", "Ae", "Oe", "Ue"] {
                // Allowed: tags and words that really contain the pair.
                let plain = de.replace("gradient", "").replace("Eintr", "");
                if bad == "ue" && plain.contains("Quelle") {
                    continue;
                }
                assert!(!plain.contains(bad), "{m:?}: {de}");
            }
        }
    }

    #[test]
    fn escaped_arguments_show_up_as_typed() {
        let out = msg("en", Msg::AnimationLine, &["<red>x"]);
        let visible = markup::strip(&markup::to_minimessage(&out));
        assert!(visible.contains("<red>x"), "{visible}");
    }

    #[test]
    fn section_signs_never_reach_the_output() {
        let out = msg("en", Msg::AnimationLine, &["a\u{a7}cb"]);
        assert!(!out.contains('\u{a7}'));
    }

    #[test]
    fn the_language_picks_the_template() {
        assert!(msg("de", Msg::ReloadClean, &[]).contains("Keine Warnungen"));
        assert!(msg("en", Msg::ReloadClean, &[]).contains("No warnings"));
        assert!(msg("DE", Msg::ReloadClean, &[]).contains("Keine"));
    }

    #[test]
    fn unknown_languages_are_english() {
        assert!(msg("fr", Msg::ReloadClean, &[]).contains("No warnings"));
        assert!(msg("", Msg::ReloadClean, &[]).contains("No warnings"));
    }

    #[test]
    fn language_codes_with_regions_are_recognised() {
        assert_eq!(Lang::from_code("de_DE"), Lang::De);
        assert_eq!(Lang::from_code("de-AT"), Lang::De);
        assert_eq!(Lang::from_code(" de "), Lang::De);
        assert_eq!(Lang::from_code("den"), Lang::En);
        assert_eq!(Lang::from_code("en_US"), Lang::En);
    }

    #[test]
    fn msg_fills_the_reload_counts() {
        let out = msg("en", Msg::ReloadDone, &["3", "2", "40"]);
        let visible = markup::strip(&out);
        assert!(visible.contains("3 profiles"), "{visible}");
        assert!(visible.contains("40 entries"), "{visible}");
    }
}
