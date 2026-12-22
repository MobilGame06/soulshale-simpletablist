//! The `/stab` command (aliases `/simpletablist` and `/tablist`).
//!
//! # Permission nodes
//!
//! The core registers the nodes; the commands only require them.
//!
//! * `soulshale-simpletablist.command`: the root; `help` needs only this.
//! * `soulshale-simpletablist.reload`: `reload` and `refresh`.
//! * `soulshale-simpletablist.info`: `info`, `profile` and `animations`.
//! * `soulshale-simpletablist.toggle`: `toggle` (players only).
//! * `soulshale-simpletablist.preview`: `preview` (players only).
//!
//! Every subcommand literal carries `requires(node)`, so a player without the node does not
//! get it in tab completion, and `/stab` shows only the help lines the sender may use.
//! The console may run everything that does not need a player.
//!
//! The commands only talk to the plugin through [`Control`]. All decisions that need no server
//! (argument checks, which help lines a sender sees, report formatting, truncation) are pure
//! functions with unit tests.

use soulshale_plugin::abi::Uuid;
use soulshale_plugin::prelude::*;
use soulshale_plugin::{Concurrent, Invocation, Load, Sender};

use crate::control::{Control, Info, ReloadReport};
use crate::lang::{Msg, msg};

/// The node every command needs.
pub const ROOT: &str = "soulshale-simpletablist.command";
const NODE_RELOAD: &str = "soulshale-simpletablist.reload";
const NODE_INFO: &str = "soulshale-simpletablist.info";
const NODE_TOGGLE: &str = "soulshale-simpletablist.toggle";
const NODE_PREVIEW: &str = "soulshale-simpletablist.preview";

/// Most lines of warnings (or errors) a reload prints before it says "... and N more".
pub const MAX_LINES: usize = 10;
/// Longest warning line in characters.
pub const MAX_LINE_CHARS: usize = 200;
/// The shortest and the longest preview, in seconds.
pub const MIN_SECONDS: i64 = 1;
pub const MAX_SECONDS: i64 = 300;
/// The preview length when none is given.
pub const DEFAULT_SECONDS: u32 = 10;
/// Every subcommand and the node it needs. The tree and the help are both checked against it.
pub const SUBCOMMANDS: &[(&str, &str)] = &[
    ("help", ROOT),
    ("reload", NODE_RELOAD),
    ("info", NODE_INFO),
    ("toggle", NODE_TOGGLE),
    ("preview", NODE_PREVIEW),
    ("profile", NODE_INFO),
    ("animations", NODE_INFO),
    ("refresh", NODE_RELOAD),
];

/// The node a subcommand needs.
fn node_of(sub: &str) -> &'static str {
    SUBCOMMANDS
        .iter()
        .find(|(n, _)| *n == sub)
        .map_or(ROOT, |(_, node)| node)
}

/// Most suggestions or listed profile names.
const MAX_LISTED: usize = 20;

// Pure parts.

/// One help line.
#[derive(Debug, PartialEq, Eq)]
pub struct HelpEntry {
    pub usage: &'static str,
    pub en: &'static str,
    pub de: &'static str,
    pub node: &'static str,
    /// The console cannot use this command.
    pub player_only: bool,
}

const fn entry(
    usage: &'static str,
    en: &'static str,
    de: &'static str,
    node: &'static str,
    player_only: bool,
) -> HelpEntry {
    HelpEntry {
        usage,
        en,
        de,
        node,
        player_only,
    }
}

/// The help lines, in the order they are printed.
pub const HELP: &[HelpEntry] = &[
    entry(
        "/stab help",
        "Shows this help",
        "Zeigt diese Hilfe",
        ROOT,
        false,
    ),
    entry(
        "/stab reload",
        "Reads config.toml again",
        "Liest die config.toml neu ein",
        NODE_RELOAD,
        false,
    ),
    entry(
        "/stab info",
        "Shows the state of the plugin",
        "Zeigt den Zustand des Plugins",
        NODE_INFO,
        false,
    ),
    entry(
        "/stab toggle",
        "Switches your own tab list on or off",
        "Schaltet deine eigene Tab-Liste an oder aus",
        NODE_TOGGLE,
        true,
    ),
    entry(
        "/stab preview <profile> [seconds]",
        "Shows you another profile for a while",
        "Zeigt dir kurz ein anderes Profil",
        NODE_PREVIEW,
        true,
    ),
    entry(
        "/stab profile [player]",
        "Shows the profile a player sees",
        "Zeigt das Profil, das ein Spieler sieht",
        NODE_INFO,
        false,
    ),
    entry(
        "/stab animations",
        "Lists the animations",
        "Listet die Animationen",
        NODE_INFO,
        false,
    ),
    entry(
        "/stab refresh",
        "Redraws every tab list",
        "Zeichnet alle Tab-Listen neu",
        NODE_RELOAD,
        false,
    ),
];

/// The help lines a sender may use. `allowed` says whether the sender has a node; the console
/// (`console`) sees every line that needs no player.
#[must_use]
pub fn visible_help<'a>(
    entries: &'a [HelpEntry],
    console: bool,
    allowed: &dyn Fn(&str) -> bool,
) -> Vec<&'a HelpEntry> {
    entries
        .iter()
        .filter(|e| {
            if console {
                !e.player_only
            } else {
                allowed(e.node)
            }
        })
        .collect()
}

/// At most `max` items and how many were left out.
#[must_use]
pub fn cap_lines<T>(items: &[T], max: usize) -> (&[T], usize) {
    if items.len() <= max {
        (items, 0)
    } else {
        (&items[..max], items.len() - max)
    }
}

/// A text of at most `max` characters; a longer one ends in `...`.
#[must_use]
pub fn shorten(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if flat.chars().count() <= max {
        return flat;
    }
    let keep = max.saturating_sub(3);
    let mut out: String = flat.chars().take(keep).collect();
    out.push_str("...");
    out
}

/// The items that start with `prefix` (any case; a leading quote is ignored), at most
/// [`MAX_LISTED`], in order. Items with spaces come back in quotes.
#[must_use]
pub fn starting_with(prefix: &str, items: Vec<String>) -> Vec<String> {
    let prefix = prefix.trim().trim_start_matches('"').to_lowercase();
    items
        .into_iter()
        .filter(|i| !i.trim().is_empty() && i.to_lowercase().starts_with(&prefix))
        .take(MAX_LISTED)
        .map(|i| quote_arg(&i))
        .collect()
}

/// Why a preview request is refused.
#[derive(Debug, PartialEq, Eq)]
pub enum PreviewError {
    NoProfiles,
    Unknown { given: String, names: Vec<String> },
    Seconds,
}

/// The profile names a player can type: blank names (an unnamed `[[tab]]`) are left out.
#[must_use]
pub fn usable_names(names: Vec<String>) -> Vec<String> {
    names.into_iter().filter(|n| !n.trim().is_empty()).collect()
}

/// Checks the arguments of `preview`: the profile (any case, surrounding spaces ignored) must
/// exist, the seconds default to [`DEFAULT_SECONDS`] and must be 1 to 300. Returns the profile's
/// real name.
///
/// # Errors
/// When there is no profile, the name is unknown or the seconds are out of range.
pub fn parse_preview(
    profile: &str,
    seconds: Option<i64>,
    names: &[String],
) -> Result<(String, u32), PreviewError> {
    let names: Vec<String> = usable_names(names.to_vec());
    if names.is_empty() {
        return Err(PreviewError::NoProfiles);
    }
    let wanted = profile.trim();
    let Some(found) = names
        .iter()
        .find(|n| n.trim() == wanted)
        .or_else(|| names.iter().find(|n| n.trim().eq_ignore_ascii_case(wanted)))
    else {
        return Err(PreviewError::Unknown {
            given: shorten(wanted, 40),
            names,
        });
    };
    let secs = match seconds {
        None => DEFAULT_SECONDS,
        Some(s) if (MIN_SECONDS..=MAX_SECONDS).contains(&s) => {
            u32::try_from(s).map_err(|_| PreviewError::Seconds)?
        }
        Some(_) => return Err(PreviewError::Seconds),
    };
    Ok((found.clone(), secs))
}

/// A name as it must be typed in a command: in quotes when it holds spaces or quotes.
#[must_use]
pub fn quote_arg(name: &str) -> String {
    if name
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\\')
    {
        let inner: String = name
            .chars()
            .flat_map(|c| match c {
                '"' | '\\' => vec!['\\', c],
                _ => vec![c],
            })
            .collect();
        format!("\"{inner}\"")
    } else {
        name.to_owned()
    }
}

/// The lines of `/stab profile` for the players asked about: the title, then one line per
/// player (at most [`MAX_LISTED`]).
#[must_use]
pub fn profile_lines(lang: &str, seen: &[(String, Option<String>)]) -> Vec<String> {
    let mut out = vec![msg(lang, Msg::ProfileTitle, &[])];
    let (shown, hidden) = cap_lines(seen, MAX_LISTED);
    for (player, profile) in shown {
        let player = shorten(player, 40);
        out.push(match profile {
            Some(p) if !p.trim().is_empty() => {
                msg(lang, Msg::ProfileOf, &[&player, &shorten(p, 40)])
            }
            _ => msg(lang, Msg::ProfileNone, &[&player]),
        });
    }
    if hidden > 0 {
        out.push(msg(lang, Msg::More, &[&hidden.to_string()]));
    }
    out
}

/// The message lines of a refused preview.
#[must_use]
pub fn preview_error_lines(lang: &str, err: &PreviewError) -> Vec<String> {
    match err {
        PreviewError::NoProfiles => vec![msg(lang, Msg::NoProfiles, &[])],
        PreviewError::Seconds => vec![msg(
            lang,
            Msg::BadSeconds,
            &[&MIN_SECONDS.to_string(), &MAX_SECONDS.to_string()],
        )],
        PreviewError::Unknown { given, names } => {
            let (shown, hidden) = cap_lines(names, MAX_LISTED);
            let mut list = shown.join(", ");
            if hidden > 0 {
                list.push_str(&format!(", ... (+{hidden})"));
            }
            vec![msg(lang, Msg::UnknownProfile, &[given, &list])]
        }
    }
}

/// The lines `reload` prints for a finished reload: the counts, then the warnings (at most
/// [`MAX_LINES`] of them).
#[must_use]
pub fn reload_lines(lang: &str, report: &ReloadReport) -> Vec<String> {
    let mut out = vec![
        msg(lang, Msg::ReloadTitle, &[]),
        msg(
            lang,
            Msg::ReloadDone,
            &[
                &report.profiles.to_string(),
                &report.animations.to_string(),
                &report.entries.to_string(),
            ],
        ),
    ];
    if report.warnings.is_empty() {
        out.push(msg(lang, Msg::ReloadClean, &[]));
        return out;
    }
    out.push(msg(
        lang,
        Msg::ReloadWarningHead,
        &[&report.warnings.len().to_string()],
    ));
    let (shown, hidden) = cap_lines(&report.warnings, MAX_LINES);
    for warning in shown {
        out.push(msg(
            lang,
            Msg::ReloadWarning,
            &[&shorten(warning, MAX_LINE_CHARS)],
        ));
    }
    if hidden > 0 {
        out.push(msg(lang, Msg::More, &[&hidden.to_string()]));
    }
    out
}

/// The lines `reload` prints when the config is invalid (the old settings stay).
#[must_use]
pub fn reload_failed_lines(lang: &str, errors: &[String]) -> Vec<String> {
    let mut out = vec![
        msg(lang, Msg::ReloadTitle, &[]),
        msg(lang, Msg::ReloadFailed, &[]),
    ];
    let (shown, hidden) = cap_lines(errors, MAX_LINES);
    for error in shown {
        out.push(msg(
            lang,
            Msg::ReloadError,
            &[&shorten(error, MAX_LINE_CHARS)],
        ));
    }
    if hidden > 0 {
        out.push(msg(lang, Msg::More, &[&hidden.to_string()]));
    }
    out
}

/// `ticks` as ticks and seconds with one decimal: `20 ticks (1.0 s)`.
#[must_use]
pub fn interval_text(lang: &str, ticks: u32) -> String {
    // One tick is 0.05 s, so there are two ticks in a tenth of a second.
    let tenths = u64::from(ticks) / 2;
    let secs = format!("{}.{}", tenths / 10, tenths % 10);
    msg(lang, Msg::IntervalValue, &[&ticks.to_string(), &secs])
}

fn word(lang: &str, on: bool, yes: Msg, no: Msg) -> String {
    msg(lang, if on { yes } else { no }, &[])
}

fn field(lang: &str, label: Msg, value_markup: &str) -> String {
    format!(
        "{} {}",
        msg(lang, Msg::FieldLabel, &[&msg(lang, label, &[])]),
        value_markup
    )
}

fn plain_field(lang: &str, label: Msg, value: &str) -> String {
    field(lang, label, &msg(lang, Msg::Value, &[value]))
}

/// The lines of `/stab info`.
#[must_use]
pub fn info_lines(lang: &str, info: &Info) -> Vec<String> {
    let groups = if info.groups_provider.trim().is_empty() {
        msg(lang, Msg::NoneWord, &[])
    } else {
        msg(lang, Msg::Value, &[&info.groups_provider])
    };
    let mut lines = vec![
        msg(lang, Msg::InfoTitle, &[]),
        plain_field(lang, Msg::LabelVersion, &info.version),
        plain_field(lang, Msg::LabelProfiles, &info.profiles.to_string()),
        plain_field(lang, Msg::LabelAnimations, &info.animations.to_string()),
        plain_field(lang, Msg::LabelEntries, &info.entries.to_string()),
        plain_field(
            lang,
            Msg::LabelInterval,
            &interval_text(lang, info.update_ticks),
        ),
        plain_field(lang, Msg::LabelOnline, &info.online.to_string()),
        plain_field(lang, Msg::LabelDisabled, &info.disabled.to_string()),
        field(
            lang,
            Msg::LabelPlaceholders,
            &word(lang, info.placeholders, Msg::OnWord, Msg::OffWord),
        ),
        field(lang, Msg::LabelGroups, &groups),
        field(
            lang,
            Msg::LabelPlaceholderProvider,
            &word(lang, info.placeholder_provider, Msg::YesWord, Msg::NoWord),
        ),
        plain_field(
            lang,
            Msg::LabelPass,
            &msg(lang, Msg::PassValue, &[&info.pass_micros.to_string()]),
        ),
        plain_field(
            lang,
            Msg::LabelPackets,
            &msg(
                lang,
                Msg::PacketsValue,
                &[&info.sent.to_string(), &info.skipped.to_string()],
            ),
        ),
    ];
    if !info.language.is_empty() {
        let mode = if info.language == "auto" {
            msg(
                lang,
                Msg::LanguageAuto,
                &[crate::lang::Lang::name(&info.fallback_language)],
            )
        } else {
            info.language.clone()
        };
        lines.push(plain_field(lang, Msg::LabelLanguage, &mode));
    }
    if let Some(detected) = &info.detected_language {
        let value = if detected.is_empty() {
            msg(
                lang,
                Msg::LanguageUnknown,
                &[crate::lang::Lang::name(&info.fallback_language)],
            )
        } else {
            detected.clone()
        };
        lines.push(plain_field(lang, Msg::LabelDetectedLanguage, &value));
    }
    if !info.sort_by.is_empty() {
        let label = if lang.starts_with("de") {
            "Sortierschlüssel"
        } else {
            "Sort key"
        };
        lines.push(format!(
            "{} {}",
            msg(lang, Msg::FieldLabel, &[label]),
            msg(lang, Msg::Value, &[&info.sort_by])
        ));
    }
    lines
}

/// The lines of `/stab animations`.
#[must_use]
pub fn animation_lines(lang: &str, names: &[String]) -> Vec<String> {
    let mut out = vec![msg(lang, Msg::AnimationsTitle, &[])];
    if names.is_empty() {
        out.push(msg(lang, Msg::AnimationsNone, &[]));
        return out;
    }
    out.push(msg(lang, Msg::AnimationsHead, &[&names.len().to_string()]));
    let (shown, hidden) = cap_lines(names, 50);
    out.extend(shown.iter().map(|n| msg(lang, Msg::AnimationLine, &[n])));
    if hidden > 0 {
        out.push(msg(lang, Msg::More, &[&hidden.to_string()]));
    }
    out
}

/// The lines of `/stab help` for the entries a sender may see.
#[must_use]
pub fn help_lines(lang: &str, shown: &[&HelpEntry]) -> Vec<String> {
    if shown.is_empty() {
        return vec![msg(lang, Msg::HelpNone, &[])];
    }
    let german = crate::lang::Lang::from_code(lang) == crate::lang::Lang::De;
    let mut out = vec![msg(lang, Msg::HelpTitle, &[])];
    for e in shown {
        let about = if german { e.de } else { e.en };
        out.push(msg(lang, Msg::HelpLine, &[e.usage, about]));
    }
    out
}

// Handlers.

/// The reply context of one command run.
struct Cx<'a, 'b> {
    inv: &'a Invocation<'b>,
    lang: String,
}

impl<'a, 'b> Cx<'a, 'b> {
    fn new<T: Control>(t: &T, inv: &'a Invocation<'b>) -> Self {
        let player = match inv.sender() {
            Sender::Player(uuid) => Some(uuid),
            _ => None,
        };
        Self {
            inv,
            lang: t.language_for(player),
        }
    }

    fn lines(&self, lines: &[String]) -> Result<()> {
        for line in lines {
            self.inv.reply(&Text::mini(line))?;
        }
        Ok(())
    }

    fn say(&self, m: Msg, args: &[&str]) -> Result<()> {
        self.inv.reply(&Text::mini(&msg(&self.lang, m, args)))
    }

    fn done(&self, m: Msg, args: &[&str]) -> Result<i32> {
        self.say(m, args)?;
        Ok(1)
    }

    fn fail(&self, m: Msg, args: &[&str]) -> Result<i32> {
        self.say(m, args)?;
        Ok(0)
    }
}

/// Whether the sender may use a node. The console (and anything that is not a player) may do
/// everything it can; a player is asked on the server.
fn sender_has(inv: &Invocation<'_>, node: &str) -> bool {
    match inv.sender() {
        Sender::Player(uuid) => Player::new(uuid).has_permission(node).unwrap_or(false),
        _ => true,
    }
}

fn help<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    let console = !matches!(inv.sender(), Sender::Player(_));
    let shown = visible_help(HELP, console, &|n| sender_has(inv, n));
    cx.lines(&help_lines(&cx.lang, &shown))?;
    Ok(i32::from(!shown.is_empty()))
}

fn reload<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    match t.reload() {
        Ok(report) => {
            cx.lines(&reload_lines(&cx.lang, &report))?;
            Ok(1)
        }
        Err(errors) => {
            cx.lines(&reload_failed_lines(&cx.lang, &errors))?;
            Ok(0)
        }
    }
}

fn info<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    let mut info = t.info();
    if info.language == "auto"
        && let Sender::Player(uuid) = inv.sender()
    {
        info.detected_language = Some(t.detected_language(uuid).unwrap_or_default());
    }
    cx.lines(&info_lines(&cx.lang, &info))?;
    Ok(1)
}

fn toggle<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    let Sender::Player(uuid) = inv.sender() else {
        return cx.fail(Msg::PlayerOnly, &[]);
    };
    let on = t.toggle(uuid);
    cx.done(if on { Msg::ToggledOn } else { Msg::ToggledOff }, &[])
}

fn preview<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    let Sender::Player(uuid) = inv.sender() else {
        return cx.fail(Msg::PlayerOnly, &[]);
    };
    let given = inv.string("name").unwrap_or_default();
    let checked = parse_preview(given, inv.int("seconds"), &usable_names(t.profile_names()));
    let (profile, seconds) = match checked {
        Ok(ok) => ok,
        Err(err) => {
            cx.lines(&preview_error_lines(&cx.lang, &err))?;
            return Ok(0);
        }
    };
    match t.preview(uuid, &profile, seconds) {
        Ok(()) => cx.done(
            Msg::PreviewStarted,
            &[&shorten(&profile, 40), &seconds.to_string()],
        ),
        Err(why) => cx.fail(Msg::PreviewFailed, &[&shorten(&why, MAX_LINE_CHARS)]),
    }
}

fn profile<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    let mut targets: Vec<Uuid> = Vec::new();
    if inv.string("player").is_some() {
        for uuid in inv.players("player") {
            if !targets.iter().any(|t| t.to_u128() == uuid.to_u128()) {
                targets.push(uuid);
            }
        }
        if targets.is_empty() {
            let typed = inv.string("player").unwrap_or_default();
            return cx.fail(Msg::PlayerNotOnline, &[&shorten(typed, 40)]);
        }
    } else {
        match inv.sender() {
            Sender::Player(uuid) => targets.push(uuid),
            _ => return cx.fail(Msg::NeedsPlayerName, &[]),
        }
    }
    let seen: Vec<(String, Option<String>)> = targets
        .iter()
        .map(|uuid| {
            let name = Player::new(*uuid).name().unwrap_or_default();
            (name, t.profile_of(*uuid))
        })
        .collect();
    cx.lines(&profile_lines(&cx.lang, &seen))?;
    Ok(1)
}

fn animations<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    cx.lines(&animation_lines(&cx.lang, &t.animation_names()))?;
    Ok(1)
}

fn refresh<T: Control>(t: &T, inv: &Invocation<'_>) -> Result<i32> {
    let cx = Cx::new(t, inv);
    t.refresh_all();
    cx.done(Msg::Refreshed, &[])
}

// The tree.

type Cmd<T> = Command<T, Concurrent>;

/// A literal that needs the node of its subcommand.
fn sub<T: Control>(name: &str) -> Cmd<T> {
    Cmd::<T>::literal(name).requires(node_of(name))
}

/// The whole tree under a root literal.
fn root<T: Control>(name: &str) -> Cmd<T> {
    let seconds = Cmd::<T>::argument(
        "seconds",
        ArgType::Integer {
            min: Some(MIN_SECONDS as i32),
            max: Some(MAX_SECONDS as i32),
        },
    )
    .executes(|t, _, inv| preview(t, inv));
    let preview_tree = sub::<T>("preview").then(
        Cmd::<T>::argument("name", ArgType::String)
            .suggests(|t, _, req| Ok(starting_with(req.remaining(), t.profile_names())))
            .executes(|t, _, inv| preview(t, inv))
            .then(seconds),
    );
    let profile_tree = sub::<T>("profile")
        .executes(|t, _, inv| profile(t, inv))
        .then(Cmd::<T>::argument("player", ArgType::Players).executes(|t, _, inv| profile(t, inv)));
    Cmd::<T>::literal(name)
        .requires(ROOT)
        .executes(|t, _, inv| help(t, inv))
        .then(sub::<T>("help").executes(|t, _, inv| help(t, inv)))
        .then(sub::<T>("reload").executes(|t, _, inv| reload(t, inv)))
        .then(sub::<T>("info").executes(|t, _, inv| info(t, inv)))
        .then(sub::<T>("toggle").executes(|t, _, inv| toggle(t, inv)))
        .then(preview_tree)
        .then(profile_tree)
        .then(sub::<T>("animations").executes(|t, _, inv| animations(t, inv)))
        .then(sub::<T>("refresh").executes(|t, _, inv| refresh(t, inv)))
}

/// The names of the roots: the command and its aliases.
pub const ROOTS: &[&str] = &["stab", "simpletablist", "tablist"];

/// Registers `/stab`, `/simpletablist` and `/tablist` (the core registers the permission
/// nodes).
///
/// # Errors
/// When the host refuses a command.
pub fn register<T: Control>(load: &mut Load<T, Concurrent>) -> Result<()> {
    for name in ROOTS {
        load.command(root::<T>(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn all(_: &str) -> bool {
        true
    }

    // Help.

    #[test]
    fn every_help_node_is_known() {
        for e in HELP {
            assert!(
                [ROOT, NODE_RELOAD, NODE_INFO, NODE_TOGGLE, NODE_PREVIEW].contains(&e.node),
                "{}",
                e.usage
            );
            assert!(e.usage.starts_with("/stab "), "{}", e.usage);
            assert!(!e.en.is_empty() && !e.de.is_empty());
        }
    }

    #[test]
    fn help_lists_every_subcommand() {
        for sub in [
            "help",
            "reload",
            "info",
            "toggle",
            "preview",
            "profile",
            "animations",
            "refresh",
        ] {
            let usage = format!("/stab {sub}");
            assert!(HELP.iter().any(|e| e.usage.starts_with(&usage)), "{sub}");
        }
    }

    #[test]
    fn an_op_sees_every_line() {
        assert_eq!(visible_help(HELP, false, &all).len(), HELP.len());
    }

    #[test]
    fn a_player_without_nodes_sees_nothing() {
        assert!(visible_help(HELP, false, &|_| false).is_empty());
    }

    #[test]
    fn help_follows_the_nodes() {
        let shown = visible_help(HELP, false, &|n| n == ROOT || n == NODE_TOGGLE);
        let usages: Vec<_> = shown.iter().map(|e| e.usage).collect();
        assert_eq!(usages, ["/stab help", "/stab toggle"]);
    }

    #[test]
    fn the_info_node_opens_three_lines() {
        let shown = visible_help(HELP, false, &|n| n == NODE_INFO);
        assert_eq!(shown.len(), 3);
    }

    #[test]
    fn the_console_sees_no_player_only_lines() {
        let shown = visible_help(HELP, true, &|_| false);
        assert!(shown.iter().all(|e| !e.player_only));
        assert!(shown.iter().any(|e| e.usage == "/stab reload"));
        assert!(!shown.iter().any(|e| e.usage.contains("toggle")));
        assert!(!shown.iter().any(|e| e.usage.contains("preview")));
    }

    #[test]
    fn player_only_lines_are_toggle_and_preview() {
        let only: Vec<_> = HELP.iter().filter(|e| e.player_only).collect();
        assert_eq!(only.len(), 2);
    }

    #[test]
    fn help_lines_start_with_the_title() {
        let shown = visible_help(HELP, false, &all);
        let lines = help_lines("en", &shown);
        assert_eq!(lines.len(), HELP.len() + 1);
        assert!(lines[0].contains("Simple Tablist"));
        assert!(lines[1].contains("/stab help"));
    }

    #[test]
    fn help_is_german_when_asked() {
        let shown = visible_help(HELP, false, &all);
        let lines = help_lines("de", &shown);
        assert!(lines[1].contains("Zeigt diese Hilfe"));
        assert!(help_lines("en", &shown)[1].contains("Shows this help"));
    }

    #[test]
    fn help_without_lines_says_so() {
        let lines = help_lines("en", &[]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("may not use"));
    }

    // Truncation.

    #[test]
    fn cap_lines_keeps_short_lists() {
        let v = names(&["a", "b"]);
        assert_eq!(cap_lines(&v, 10), (&v[..], 0));
    }

    #[test]
    fn cap_lines_counts_the_rest() {
        let v: Vec<u32> = (0..25).collect();
        let (shown, hidden) = cap_lines(&v, 10);
        assert_eq!(shown.len(), 10);
        assert_eq!(hidden, 15);
    }

    #[test]
    fn cap_lines_at_the_limit_hides_nothing() {
        let v: Vec<u32> = (0..10).collect();
        assert_eq!(cap_lines(&v, 10).1, 0);
        assert_eq!(cap_lines(&v, 0).1, 10);
    }

    #[test]
    fn shorten_keeps_short_text() {
        assert_eq!(shorten("hello", 10), "hello");
    }

    #[test]
    fn shorten_cuts_long_text_with_dots() {
        let out = shorten(&"x".repeat(300), 20);
        assert_eq!(out.chars().count(), 20);
        assert!(out.ends_with("..."));
    }

    #[test]
    fn shorten_counts_characters_not_bytes() {
        let out = shorten(&"\u{e4}".repeat(30), 10);
        assert_eq!(out.chars().count(), 10);
    }

    #[test]
    fn shorten_flattens_line_breaks() {
        assert_eq!(shorten("a\nb\tc", 10), "a b c");
    }

    #[test]
    fn shorten_handles_tiny_limits() {
        assert_eq!(shorten("abcdef", 0), "...");
        assert_eq!(shorten("abcdef", 2), "...");
        assert_eq!(shorten("", 0), "");
    }

    // Suggestions.

    #[test]
    fn suggestions_match_any_case() {
        let out = starting_with("LO", names(&["lobby", "Survival", "login"]));
        assert_eq!(out, ["lobby", "login"]);
    }

    #[test]
    fn empty_prefix_suggests_everything_up_to_the_cap() {
        let many: Vec<String> = (0..50).map(|i| format!("p{i}")).collect();
        assert_eq!(starting_with("", many).len(), MAX_LISTED);
    }

    #[test]
    fn suggestions_ignore_surrounding_spaces() {
        assert_eq!(starting_with(" lo", names(&["lobby"])), ["lobby"]);
    }

    // Preview.

    #[test]
    fn preview_defaults_to_ten_seconds() {
        let got = parse_preview("lobby", None, &names(&["lobby"])).unwrap();
        assert_eq!(got, ("lobby".to_owned(), 10));
    }

    #[test]
    fn preview_takes_the_real_name_of_the_profile() {
        let got = parse_preview("LOBBY", Some(30), &names(&["Lobby", "Survival"])).unwrap();
        assert_eq!(got, ("Lobby".to_owned(), 30));
    }

    #[test]
    fn preview_prefers_an_exact_match() {
        let got = parse_preview("a", None, &names(&["A", "a"])).unwrap();
        assert_eq!(got.0, "a");
    }

    #[test]
    fn preview_accepts_the_seconds_limits() {
        assert_eq!(parse_preview("a", Some(1), &names(&["a"])).unwrap().1, 1);
        assert_eq!(
            parse_preview("a", Some(300), &names(&["a"])).unwrap().1,
            300
        );
    }

    #[test]
    fn preview_refuses_seconds_out_of_range() {
        for s in [0, -5, 301, i64::MAX, i64::MIN] {
            assert_eq!(
                parse_preview("a", Some(s), &names(&["a"])),
                Err(PreviewError::Seconds),
                "{s}"
            );
        }
    }

    #[test]
    fn preview_refuses_an_unknown_profile() {
        let err = parse_preview("zzz", None, &names(&["a", "b"])).unwrap_err();
        assert_eq!(
            err,
            PreviewError::Unknown {
                given: "zzz".to_owned(),
                names: names(&["a", "b"])
            }
        );
    }

    #[test]
    fn preview_without_profiles_says_so() {
        assert_eq!(parse_preview("a", None, &[]), Err(PreviewError::NoProfiles));
    }

    #[test]
    fn preview_trims_the_name() {
        assert_eq!(parse_preview(" a ", None, &names(&["a"])).unwrap().0, "a");
    }

    #[test]
    fn preview_errors_print_something_in_both_languages() {
        let errs = [
            PreviewError::NoProfiles,
            PreviewError::Seconds,
            PreviewError::Unknown {
                given: "x".to_owned(),
                names: names(&["a"]),
            },
        ];
        for err in &errs {
            for lang in ["en", "de"] {
                let lines = preview_error_lines(lang, err);
                assert_eq!(lines.len(), 1);
                assert!(!lines[0].is_empty());
            }
        }
    }

    #[test]
    fn the_seconds_message_names_the_limits() {
        let line = &preview_error_lines("en", &PreviewError::Seconds)[0];
        assert!(line.contains("from 1 to 300"), "{line}");
    }

    #[test]
    fn the_unknown_profile_message_lists_the_profiles() {
        let err = parse_preview("x", None, &names(&["lobby", "staff"])).unwrap_err();
        let line = &preview_error_lines("en", &err)[0];
        assert!(line.contains("lobby, staff"), "{line}");
    }

    #[test]
    fn a_long_profile_list_is_cut() {
        let many: Vec<String> = (0..60).map(|i| format!("p{i}")).collect();
        let err = parse_preview("x", None, &many).unwrap_err();
        let line = &preview_error_lines("en", &err)[0];
        assert!(line.contains("(+40)"), "{line}");
    }

    #[test]
    fn a_typed_profile_cannot_inject_markup() {
        let err = parse_preview("<red>", None, &names(&["a"])).unwrap_err();
        let line = &preview_error_lines("en", &err)[0];
        assert!(line.contains("\\<red>"), "{line}");
    }

    // Reload.

    fn report(warnings: usize) -> ReloadReport {
        ReloadReport {
            profiles: 3,
            animations: 4,
            entries: 12,
            warnings: (0..warnings).map(|i| format!("warning {i}")).collect(),
        }
    }

    #[test]
    fn a_clean_reload_prints_counts_and_no_warnings() {
        let lines = reload_lines("en", &report(0));
        assert_eq!(lines.len(), 3);
        assert!(lines[1].contains('3') && lines[1].contains("12"));
        assert!(lines[2].contains("No warnings"));
    }

    #[test]
    fn a_reload_lists_its_warnings() {
        let lines = reload_lines("en", &report(2));
        assert_eq!(lines.len(), 2 + 1 + 2);
        assert!(lines[2].contains("2 warning"));
        assert!(lines[3].contains("warning 0"));
    }

    #[test]
    fn ten_warnings_are_shown_without_a_rest_line() {
        let lines = reload_lines("en", &report(10));
        assert_eq!(lines.len(), 2 + 1 + 10);
        assert!(!lines.last().unwrap().contains("more"));
    }

    #[test]
    fn many_warnings_end_in_a_rest_line() {
        let lines = reload_lines("en", &report(25));
        assert_eq!(lines.len(), 2 + 1 + 10 + 1);
        assert!(lines[2].contains("25 warning"));
        assert!(lines.last().unwrap().contains("... and 15 more"));
    }

    #[test]
    fn the_rest_line_is_german_in_german() {
        let lines = reload_lines("de", &report(11));
        assert!(lines.last().unwrap().contains("... und 1 weitere"));
    }

    #[test]
    fn warnings_cannot_inject_markup() {
        let r = ReloadReport {
            warnings: vec!["<click:run_command:/op x>bad".to_owned()],
            ..ReloadReport::default()
        };
        let lines = reload_lines("en", &r);
        assert!(lines[3].contains("\\<click"), "{}", lines[3]);
    }

    #[test]
    fn long_warnings_are_cut() {
        let r = ReloadReport {
            warnings: vec!["w".repeat(1000)],
            ..ReloadReport::default()
        };
        let lines = reload_lines("en", &r);
        assert!(lines[3].len() < 400);
        assert!(lines[3].contains("..."));
    }

    #[test]
    fn a_failed_reload_keeps_the_old_settings_and_lists_errors() {
        let lines = reload_failed_lines("en", &names(&["line 3: bad", "line 9: worse"]));
        assert_eq!(lines.len(), 4);
        assert!(lines[1].contains("old settings"));
        assert!(lines[2].contains("line 3"));
    }

    #[test]
    fn a_failed_reload_is_capped_too() {
        let errors: Vec<String> = (0..30).map(|i| format!("e{i}")).collect();
        let lines = reload_failed_lines("de", &errors);
        assert_eq!(lines.len(), 2 + 10 + 1);
        assert!(lines.last().unwrap().contains("20 weitere"));
    }

    // Info.

    fn sample_info() -> Info {
        Info {
            version: "1.0.0".to_owned(),
            profiles: 4,
            animations: 6,
            entries: 30,
            update_ticks: 10,
            online: 7,
            disabled: 2,
            placeholders: true,
            groups_provider: "perms".to_owned(),
            placeholder_provider: true,
            pass_micros: 250,
            skipped: 90,
            sent: 10,
            ..Info::default()
        }
    }

    #[test]
    fn info_shows_every_field() {
        let lines = info_lines("en", &sample_info());
        assert_eq!(lines.len(), 13);
        let text = crate::markup::strip(&lines.join("\n"));
        for want in [
            "Version: 1.0.0",
            "Profiles: 4",
            "Animations: 6",
            "Entries: 30",
            "Update interval: 10 ticks (0.5 s)",
            "Online: 7",
            "Switched off: 2",
            "Placeholders: on",
            "Groups provider: perms",
            "Placeholder provider: yes",
            "Render pass (avg.): 250 µs",
            "Packets: 10 sent, 90 skipped",
        ] {
            assert!(text.contains(want), "{want} not in {text}");
        }
    }

    #[test]
    fn info_without_providers_says_none_and_no() {
        let info = Info {
            groups_provider: String::new(),
            placeholder_provider: false,
            placeholders: false,
            ..sample_info()
        };
        let text = crate::markup::strip(&info_lines("en", &info).join("\n"));
        assert!(text.contains("Groups provider: none"), "{text}");
        assert!(text.contains("Placeholder provider: no"), "{text}");
        assert!(text.contains("Placeholders: off"), "{text}");
    }

    #[test]
    fn info_is_german() {
        let text = crate::markup::strip(&info_lines("de", &sample_info()).join("\n"));
        assert!(text.contains("Platzhalter: an"), "{text}");
        assert!(text.contains("Gruppen-Anbieter: perms"), "{text}");
        assert!(text.contains("10 gesendet, 90 übersprungen"), "{text}");
    }

    #[test]
    fn info_escapes_the_provider_name() {
        let info = Info {
            groups_provider: "<red>x".to_owned(),
            ..sample_info()
        };
        let lines = info_lines("en", &info);
        assert!(lines.iter().any(|l| l.contains("\\<red>x")));
    }

    #[test]
    fn info_shows_the_sort_key_only_when_set() {
        let plain = info_lines("en", &sample_info());
        assert!(!plain.iter().any(|l| l.contains("Sort key")));
        let info = Info {
            sort_by: "%my_level%".to_owned(),
            ..sample_info()
        };
        let text = crate::markup::strip(&info_lines("en", &info).join("\n"));
        assert!(text.contains("Sort key: %my_level%"), "{text}");
        let de = crate::markup::strip(&info_lines("de", &info).join("\n"));
        assert!(de.contains("Sortierschlüssel: %my_level%"), "{de}");
        let escaped = Info {
            sort_by: "<red>x".to_owned(),
            ..sample_info()
        };
        assert!(
            info_lines("en", &escaped)
                .iter()
                .any(|l| l.contains("\\<red>x"))
        );
    }

    #[test]
    fn info_starts_with_the_title() {
        assert!(info_lines("en", &Info::default())[0].contains("Simple Tablist"));
    }

    #[test]
    fn the_interval_text_shows_seconds() {
        let text = |t| interval_text("en", t);
        assert_eq!(text(20), "20 ticks (1.0 s)");
        assert_eq!(text(1), "1 ticks (0.0 s)");
        assert_eq!(text(0), "0 ticks (0.0 s)");
        assert_eq!(text(200), "200 ticks (10.0 s)");
        assert_eq!(text(u32::MAX), "4294967295 ticks (214748364.7 s)");
    }

    // Animations.

    #[test]
    fn animations_are_listed() {
        let lines = animation_lines("en", &names(&["rainbow", "pulse"]));
        assert_eq!(lines.len(), 4);
        assert!(lines[1].contains('2'));
        assert!(lines[2].contains("rainbow"));
    }

    #[test]
    fn no_animations_say_so() {
        let lines = animation_lines("de", &[]);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("keine Animationen"));
    }

    #[test]
    fn a_huge_animation_list_is_cut() {
        let many: Vec<String> = (0..80).map(|i| format!("a{i}")).collect();
        let lines = animation_lines("en", &many);
        assert_eq!(lines.len(), 2 + 50 + 1);
        assert!(lines.last().unwrap().contains("30 more"));
    }

    #[test]
    fn animation_names_are_escaped() {
        let lines = animation_lines("en", &names(&["<b>x"]));
        assert!(lines[2].contains("\\<b>"));
    }

    // Tree, through a stand-in plugin.

    struct Dummy;

    impl Control for Dummy {
        fn reload(&self) -> Result<ReloadReport, Vec<String>> {
            Ok(ReloadReport::default())
        }
        fn refresh_all(&self) {}
        fn toggle(&self, _: Uuid) -> bool {
            true
        }
        fn preview(&self, _: Uuid, _: &str, _: u32) -> std::result::Result<(), String> {
            Ok(())
        }
        fn profile_of(&self, _: Uuid) -> Option<String> {
            None
        }
        fn profile_names(&self) -> Vec<String> {
            Vec::new()
        }
        fn animation_names(&self) -> Vec<String> {
            Vec::new()
        }
        fn info(&self) -> Info {
            Info::default()
        }
        fn language(&self) -> String {
            "en".to_owned()
        }
    }

    #[test]
    fn the_roots_are_the_three_names() {
        assert_eq!(ROOTS, ["stab", "simpletablist", "tablist"]);
    }

    #[test]
    fn the_tree_builds_for_every_root() {
        for name in ROOTS {
            let _ = root::<Dummy>(name);
        }
    }

    #[test]
    fn the_seconds_limits_fit_the_argument_type() {
        assert!(i32::try_from(MIN_SECONDS).is_ok());
        assert!(i32::try_from(MAX_SECONDS).is_ok());
        assert!(u32::try_from(MAX_SECONDS).is_ok());
    }

    // Adversarial cases.

    #[test]
    fn preview_seconds_extremes_are_refused() {
        let n = names(&["Lobby"]);
        for bad in [
            0,
            -1,
            -300,
            301,
            86_400,
            i64::from(i32::MAX) + 1,
            i64::MIN,
            i64::MAX,
        ] {
            assert_eq!(
                parse_preview("Lobby", Some(bad), &n),
                Err(PreviewError::Seconds),
                "{bad}"
            );
        }
        assert_eq!(parse_preview("Lobby", Some(1), &n).map(|p| p.1), Ok(1));
        assert_eq!(parse_preview("Lobby", Some(300), &n).map(|p| p.1), Ok(300));
    }

    #[test]
    fn a_profile_with_spaces_is_found_and_quoted() {
        let n = names(&["Night Mode", "Lobby"]);
        assert_eq!(
            parse_preview("night mode", None, &n).map(|p| p.0),
            Ok("Night Mode".to_owned())
        );
        assert_eq!(starting_with("ni", n.clone()), ["\"Night Mode\""]);
        assert_eq!(starting_with("\"Ni", n), ["\"Night Mode\""]);
    }

    #[test]
    fn quoting_escapes_quotes_and_backslashes() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_arg("a\\b"), "\"a\\\\b\"");
    }

    #[test]
    fn unnamed_profiles_are_neither_suggested_nor_previewable() {
        let n = names(&["", "  ", "Lobby"]);
        assert_eq!(starting_with("", n.clone()), ["Lobby"]);
        assert!(matches!(
            parse_preview("", None, &n),
            Err(PreviewError::Unknown { .. })
        ));
        assert_eq!(
            parse_preview("x", None, &names(&["", " "])),
            Err(PreviewError::NoProfiles)
        );
    }

    #[test]
    fn an_unknown_huge_profile_name_is_shortened_and_escaped() {
        let evil = format!("<click:run_command:'/op me'>{}", "x".repeat(500));
        let Err(err) = parse_preview(&evil, None, &names(&["Lobby"])) else {
            panic!("must fail");
        };
        let lines = preview_error_lines("en", &err);
        assert!(lines[0].contains("\\<click"), "{}", lines[0]);
        assert!(
            !lines[0].replace("\\<", "").contains("<click"),
            "{}",
            lines[0]
        );
        assert!(lines[0].chars().count() < 400);
    }

    #[test]
    fn the_help_nodes_match_the_command_tree() {
        for e in HELP {
            let sub = e.usage.split_whitespace().nth(1).unwrap_or_default();
            assert_eq!(node_of(sub), e.node, "{}", e.usage);
        }
        assert_eq!(HELP.len(), SUBCOMMANDS.len());
        assert_eq!(node_of("reload"), NODE_RELOAD);
        assert_eq!(node_of("refresh"), NODE_RELOAD);
        assert_eq!(node_of("toggle"), NODE_TOGGLE);
        assert_eq!(node_of("preview"), NODE_PREVIEW);
    }

    #[test]
    fn only_help_needs_nothing_but_the_root() {
        let open: Vec<_> = SUBCOMMANDS.iter().filter(|(_, n)| *n == ROOT).collect();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].0, "help");
    }

    #[test]
    fn profile_lines_escape_names_and_cap_the_list() {
        let seen = vec![("<b>Evil".to_owned(), Some("<click:x>Lobby".to_owned()))];
        let lines = profile_lines("en", &seen);
        assert!(lines[1].contains("\\<b>Evil") && lines[1].contains("\\<click:x>Lobby"));
        let many: Vec<_> = (0..45).map(|i| (format!("P{i}"), None)).collect();
        let lines = profile_lines("de", &many);
        assert_eq!(lines.len(), 1 + MAX_LISTED + 1);
        assert!(lines.last().is_some_and(|l| l.contains("25 weitere")));
    }

    #[test]
    fn a_player_without_a_profile_is_told_so() {
        let lines = profile_lines("en", &[("Steve".to_owned(), None)]);
        assert!(markup::strip(&lines[1]).contains("sees no tab list profile"));
    }

    // Language modes.

    #[test]
    fn every_handler_takes_its_language_from_the_sender() {
        let src = include_str!("commands.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        assert!(
            !code.contains("t.language()"),
            "messages must use language_for(sender)"
        );
        assert!(code.contains("t.language_for(player)"));
        let handlers: Vec<&str> = code
            .split("\nfn ")
            .skip(1)
            .filter(|f| f.contains("<T: Control>(t: &T, inv: &Invocation<'_>)"))
            .collect();
        assert!(handlers.len() >= 8, "found {}", handlers.len());
        for h in handlers {
            let end = h.find("\n}\n").unwrap_or(h.len());
            assert!(
                h[..end].contains("Cx::new(t, inv)"),
                "a handler skips Cx: {}",
                &h[..30]
            );
        }
    }

    #[test]
    fn info_shows_the_language_mode_and_the_detected_language() {
        let mut info = sample_info();
        assert_eq!(info_lines("en", &info).len(), 13, "no language fields set");
        info.language = "de".to_owned();
        let text = crate::markup::strip(&info_lines("en", &info).join("\n"));
        assert!(text.contains("Language: de"), "{text}");
        assert!(!text.contains("Your language"));
        info.language = "auto".to_owned();
        info.fallback_language = "de".to_owned();
        info.detected_language = Some("en".to_owned());
        let text = crate::markup::strip(&info_lines("en", &info).join("\n"));
        assert!(text.contains("Language: auto (fallback de)"), "{text}");
        assert!(text.contains("Your language: en"), "{text}");
        info.detected_language = Some(String::new());
        let text = crate::markup::strip(&info_lines("de", &info).join("\n"));
        assert!(text.contains("Sprache: auto (Ersatz de)"), "{text}");
        assert!(
            text.contains("Deine Sprache: unbekannt (nutzt de)"),
            "{text}"
        );
    }

    #[test]
    fn language_for_defaults_to_the_configured_language() {
        let d = Dummy;
        assert_eq!(d.language_for(None), "en");
        assert_eq!(d.detected_language(Uuid::from_u128(1)), None);
    }

    #[test]
    fn auto_gives_each_sender_their_own_language() {
        struct Auto;
        impl Control for Auto {
            fn reload(&self) -> Result<ReloadReport, Vec<String>> {
                Ok(ReloadReport::default())
            }
            fn refresh_all(&self) {}
            fn toggle(&self, _: Uuid) -> bool {
                true
            }
            fn preview(&self, _: Uuid, _: &str, _: u32) -> std::result::Result<(), String> {
                Ok(())
            }
            fn profile_of(&self, _: Uuid) -> Option<String> {
                None
            }
            fn profile_names(&self) -> Vec<String> {
                Vec::new()
            }
            fn animation_names(&self) -> Vec<String> {
                Vec::new()
            }
            fn info(&self) -> Info {
                Info::default()
            }
            fn language(&self) -> String {
                "auto".to_owned()
            }
            fn language_for(&self, player: Option<Uuid>) -> String {
                match player {
                    Some(p) if p.to_u128() == 1 => "de".to_owned(),
                    Some(_) => "en".to_owned(),
                    None => "en".to_owned(),
                }
            }
        }
        let a = Auto;
        let de = msg(
            &a.language_for(Some(Uuid::from_u128(1))),
            Msg::Refreshed,
            &[],
        );
        let en = msg(
            &a.language_for(Some(Uuid::from_u128(2))),
            Msg::Refreshed,
            &[],
        );
        let console = msg(&a.language_for(None), Msg::Refreshed, &[]);
        assert_ne!(de, en);
        assert_eq!(en, console);
    }
}
