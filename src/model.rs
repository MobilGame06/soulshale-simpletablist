//! The configuration model (`config.toml`). Seed: the shape other modules rely on. The owner of
//! this file (task C) implements parsing, validation and defaults and may ADD fields, but must
//! not rename or remove anything that is here.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The whole `config.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub general: General,
    /// Named animations, used in any text as `{anim:name}`.
    pub animations: BTreeMap<String, AnimationDef>,
    pub names: Names,
    pub sorting: Sorting,
    pub hide: Hide,
    /// `[[tab]]`: header and footer per condition; the best match for a player wins.
    pub tab: Vec<Profile>,
    /// `[[entries]]`: extra lines in the player list (fake players).
    pub entries: Vec<CustomEntry>,
    /// Keys found in the file that this plugin does not know (set by `parse`, e.g. `tab[0].foo`).
    #[serde(skip)]
    pub unknown_keys: Vec<String>,
    /// Values `parse` had to clamp into their range (set by `parse`).
    #[serde(skip)]
    pub clamped: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct General {
    /// How often the tab list is rendered and sent, in ticks (1 to 200).
    pub update_ticks: u32,
    /// Resolve `%ns_params%` / `{ns_params}` through the host's placeholder service.
    pub placeholders: bool,
    /// Language of the plugin's own messages: `en`, `de` or `auto` (the client language of
    /// the player who runs the command).
    pub language: String,
    /// The language `auto` uses for the console and for unknown client languages: `en` or `de`.
    pub fallback_language: String,
}

impl Default for General {
    fn default() -> Self {
        Self {
            update_ticks: 5,
            placeholders: true,
            language: "en".into(),
            fallback_language: "en".into(),
        }
    }
}

/// How an animation produces its text.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AnimKind {
    /// The listed `frames`, one after another.
    #[default]
    Frames,
    /// `text` appears letter by letter, holds, then repeats.
    Typewriter,
    /// `text` scrolls through a window of `width` characters (a marquee).
    Scroll,
    /// `text` with a moving gradient over `colors`.
    Gradient,
    /// `text` with a moving rainbow.
    Rainbow,
    /// `text` fades between `colors` (a pulse).
    Pulse,
    /// `text` switches between shown and hidden (or between `colors`).
    Blink,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct AnimationDef {
    #[serde(rename = "type")]
    pub kind: AnimKind,
    /// Ticks per step (1 to 1200).
    pub interval: u32,
    /// For `frames`: the texts. Each may use colors, placeholders and `{anim:...}`.
    pub frames: Vec<String>,
    /// For every other type: the text.
    pub text: String,
    /// For `scroll`: the visible width in characters.
    pub width: usize,
    /// Colors as `#rrggbb` or names such as `gold`.
    pub colors: Vec<String>,
    /// Run backwards after the end instead of restarting.
    pub bounce: bool,
    /// Extra steps to hold at the end (typewriter, frames).
    pub hold: u32,
}

impl Default for AnimationDef {
    fn default() -> Self {
        Self {
            kind: AnimKind::Frames,
            interval: 10,
            frames: Vec::new(),
            text: String::new(),
            width: 16,
            colors: Vec::new(),
            bounce: false,
            hold: 0,
        }
    }
}

/// The name a player has in the list.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Names {
    /// Template: `{prefix}{player}{suffix}`; colors and placeholders allowed.
    pub format: String,
    /// Per group (by group name, case-insensitive): its own format.
    pub groups: BTreeMap<String, String>,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            format: "{prefix}{player}{suffix}".into(),
            groups: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SortMode {
    /// No ordering of its own (the game's).
    None,
    /// By the order of `sorting.groups`, then by name.
    #[default]
    Groups,
    /// By name only.
    Alphabetical,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Sorting {
    pub mode: SortMode,
    /// Group names, the first is shown on top. Groups not listed come last.
    pub groups: Vec<String>,
    /// Optional second sort key: a placeholder text such as `%myplugin_level%` that resolves
    /// to a number per player. Applied after the group and before the name. Empty = off.
    pub by: String,
    /// With `by`: higher numbers first (`true`, the default) or lower numbers first.
    /// Players whose value is not a number are always last in their group.
    pub descending: bool,
}

impl Default for Sorting {
    fn default() -> Self {
        Self {
            mode: SortMode::default(),
            groups: Vec::new(),
            by: String::new(),
            descending: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Hide {
    /// Players with this permission are not listed for others (vanish).
    pub permission: String,
    /// Show no real players at all (only custom entries).
    pub unlist_all: bool,
}

impl Default for Hide {
    fn default() -> Self {
        Self {
            permission: "soulshale-simpletablist.hidden".into(),
            unlist_all: false,
        }
    }
}

/// A `[[tab]]` block. Empty condition lists match everything.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// Higher wins when several match; the file order breaks ties.
    pub priority: i32,
    pub worlds: Vec<String>,
    pub groups: Vec<String>,
    /// A permission the player needs (empty: none).
    pub permission: String,
    /// `survival`, `creative`, `adventure`, `spectator`.
    pub game_modes: Vec<String>,
    /// Header lines (joined with a newline).
    pub header: Vec<String>,
    pub footer: Vec<String>,
    /// Overrides `[names] format` for this profile (empty: no override).
    pub name_format: String,
}

/// An `[[entries]]` block: one extra line in the list (a fake player).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct CustomEntry {
    /// Unique id; also the base of the fake profile's name and UUID.
    pub id: String,
    /// The shown text (colors, placeholders, animations).
    pub text: String,
    /// Place in the list (higher first); use 1000000 to be on top.
    pub order: i32,
    /// Latency bars in ms (0 shows full bars).
    pub latency: i32,
    /// A real player's name whose skin the entry shows (empty: the default skin).
    pub skin: String,
    /// Only for these `[[tab]]` profile names (empty: everyone).
    pub profiles: Vec<String>,
}

// ---------------------------------------------------------------------------------------------
// Defaults, limits, parsing and validation (task C).
// ---------------------------------------------------------------------------------------------

/// The commented default `config.toml`, written on first start.
pub const DEFAULT_CONFIG: &str = include_str!("../config.toml");

/// `general.update_ticks` range; values outside are clamped (with a warning).
pub const UPDATE_TICKS: std::ops::RangeInclusive<u32> = 1..=200;
/// `animations.*.interval` range; values outside are clamped (with a warning).
pub const ANIM_INTERVAL: std::ops::RangeInclusive<u32> = 1..=1200;
/// `animations.*.width` range; values outside are clamped (with a warning).
pub const ANIM_WIDTH: std::ops::RangeInclusive<usize> = 1..=256;
/// At most this many animations (more is an error).
pub const MAX_ANIMATIONS: usize = 64;
/// At most this many `[[tab]]` profiles (more is an error).
pub const MAX_PROFILES: usize = 32;
/// At most this many `[[entries]]` (more is an error).
pub const MAX_ENTRIES: usize = 64;
/// At most this many header or footer lines per profile (more is an error).
pub const MAX_LINES: usize = 40;
/// At most this many bytes per text line (longer is an error).
pub const MAX_LINE_BYTES: usize = 1024;
/// At most this many items in any other list (frames, colors, conditions, groups).
pub const MAX_LIST: usize = 256;
/// The longest `sorting.by` text in bytes.
pub const MAX_SORT_BY_BYTES: usize = 256;
/// Config files larger than this many bytes are refused.
pub const MAX_FILE_BYTES: usize = 1024 * 1024;
/// Longest fake profile name (a Minecraft profile name).
pub const MAX_ENTRY_ID: usize = 16;

const GAME_MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const COLOR_NAMES: [&str; 18] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "grey",
    "dark_gray",
    "dark_grey",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];

impl Config {
    /// The built-in fallback tab, used when no `[[tab]]` is configured.
    pub fn default_tab() -> Profile {
        Profile {
            name: "default".into(),
            header: vec![
                String::new(),
                "<gradient:#7f5af0:#2cb1ff><bold>SOULSHALE</bold></gradient>".into(),
                String::new(),
            ],
            footer: vec![
                String::new(),
                "<gray>Online <white>{online}<dark_gray>/<white>{max}  <dark_gray>|  <gray>Ping <white>{ping}ms"
                    .into(),
                String::new(),
            ],
            ..Profile::default()
        }
    }
}

type Table = toml::map::Map<String, toml::Value>;

fn one_line(e: impl std::fmt::Display) -> String {
    e.to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Deserializes one table, reporting a type error per offending key (`path.key`).
fn section<T: DeserializeOwned + Default>(
    value: &toml::Value,
    path: &str,
    errors: &mut Vec<String>,
) -> T {
    let Some(table) = value.as_table() else {
        errors.push(format!("{path}: expected a table"));
        return T::default();
    };
    match value.clone().try_into::<T>() {
        Ok(v) => v,
        Err(whole) => {
            let before = errors.len();
            for (key, v) in table {
                let mut one = Table::new();
                one.insert(key.clone(), v.clone());
                if let Err(e) = toml::Value::Table(one).try_into::<T>() {
                    errors.push(format!("{path}.{key}: {}", one_line(e)));
                }
            }
            if errors.len() == before {
                errors.push(format!("{path}: {}", one_line(whole)));
            }
            T::default()
        }
    }
}

fn note_unknown(table: &Table, known: &[&str], path: &str, out: &mut Vec<String>) {
    for key in table.keys() {
        if !known.contains(&key.as_str()) {
            out.push(if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            });
        }
    }
}

fn clamp_u32(
    v: &mut u32,
    range: &std::ops::RangeInclusive<u32>,
    path: &str,
    out: &mut Vec<String>,
) {
    let c = (*v).clamp(*range.start(), *range.end());
    if c != *v {
        out.push(format!(
            "{path}: {v} is outside {}..={}, clamped to {c}",
            range.start(),
            range.end()
        ));
        *v = c;
    }
}

fn check_text(s: &str, path: &str, errors: &mut Vec<String>) {
    if s.len() > MAX_LINE_BYTES {
        errors.push(format!(
            "{path}: {} bytes is longer than {MAX_LINE_BYTES} bytes",
            s.len()
        ));
    }
}

fn check_list(len: usize, path: &str, max: usize, errors: &mut Vec<String>) {
    if len > max {
        errors.push(format!("{path}: {len} items, at most {max} allowed"));
    }
}

/// Parses `config.toml`. Every problem is reported (with a path such as `tab[1].header`);
/// unknown keys and out-of-range numbers do not fail: see `Config::unknown_keys` and
/// `Config::clamped`. An empty file is the all-defaults config. A leading BOM is ignored.
pub fn parse(text: &str) -> Result<Config, Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() > MAX_FILE_BYTES {
        return Err(vec![format!(
            "file is {} bytes, at most {MAX_FILE_BYTES} allowed",
            text.len()
        )]);
    }
    let root: Table = match text.parse::<Table>() {
        Ok(t) => t,
        Err(e) => return Err(vec![format!("syntax: {}", one_line(e))]),
    };
    let mut errors = Vec::new();
    let mut cfg = Config::default();
    let mut unknown = Vec::new();
    note_unknown(
        &root,
        &[
            "general",
            "animations",
            "names",
            "sorting",
            "hide",
            "tab",
            "entries",
        ],
        "",
        &mut unknown,
    );

    if let Some(v) = root.get("general") {
        if let Some(t) = v.as_table() {
            note_unknown(
                t,
                &[
                    "update_ticks",
                    "placeholders",
                    "language",
                    "fallback_language",
                ],
                "general",
                &mut unknown,
            );
        }
        cfg.general = section(v, "general", &mut errors);
    }
    if let Some(v) = root.get("names") {
        if let Some(t) = v.as_table() {
            note_unknown(t, &["format", "groups"], "names", &mut unknown);
        }
        cfg.names = section(v, "names", &mut errors);
    }
    if let Some(v) = root.get("sorting") {
        if let Some(t) = v.as_table() {
            note_unknown(
                t,
                &["mode", "groups", "by", "descending"],
                "sorting",
                &mut unknown,
            );
        }
        cfg.sorting = section(v, "sorting", &mut errors);
    }
    if let Some(v) = root.get("hide") {
        if let Some(t) = v.as_table() {
            note_unknown(t, &["permission", "unlist_all"], "hide", &mut unknown);
        }
        cfg.hide = section(v, "hide", &mut errors);
    }
    if let Some(v) = root.get("animations") {
        match v.as_table() {
            None => errors.push("animations: expected a table of animations".into()),
            Some(t) => {
                for (name, def) in t {
                    let path = format!("animations.{name}");
                    if let Some(d) = def.as_table() {
                        note_unknown(
                            d,
                            &[
                                "type", "interval", "frames", "text", "width", "colors", "bounce",
                                "hold",
                            ],
                            &path,
                            &mut unknown,
                        );
                    }
                    let parsed: AnimationDef = section(def, &path, &mut errors);
                    cfg.animations.insert(name.clone(), parsed);
                }
            }
        }
    }
    if let Some(v) = root.get("tab") {
        match v.as_array() {
            None => errors.push("tab: expected an array of tables ([[tab]])".into()),
            Some(items) => {
                for (i, item) in items.iter().enumerate() {
                    let path = format!("tab[{i}]");
                    if let Some(t) = item.as_table() {
                        note_unknown(
                            t,
                            &[
                                "name",
                                "priority",
                                "worlds",
                                "groups",
                                "permission",
                                "game_modes",
                                "header",
                                "footer",
                                "name_format",
                            ],
                            &path,
                            &mut unknown,
                        );
                    }
                    cfg.tab.push(section(item, &path, &mut errors));
                }
            }
        }
    }
    if let Some(v) = root.get("entries") {
        match v.as_array() {
            None => errors.push("entries: expected an array of tables ([[entries]])".into()),
            Some(items) => {
                for (i, item) in items.iter().enumerate() {
                    let path = format!("entries[{i}]");
                    if let Some(t) = item.as_table() {
                        note_unknown(
                            t,
                            &["id", "text", "order", "latency", "skin", "profiles"],
                            &path,
                            &mut unknown,
                        );
                    }
                    cfg.entries.push(section(item, &path, &mut errors));
                }
            }
        }
    }

    check_limits(&cfg, &mut errors);
    cfg.unknown_keys = unknown;
    let mut clamped = Vec::new();
    clamp_u32(
        &mut cfg.general.update_ticks,
        &UPDATE_TICKS,
        "general.update_ticks",
        &mut clamped,
    );
    for (name, def) in &mut cfg.animations {
        let p = format!("animations.{name}");
        clamp_u32(
            &mut def.interval,
            &ANIM_INTERVAL,
            &format!("{p}.interval"),
            &mut clamped,
        );
        let w = def.width.clamp(*ANIM_WIDTH.start(), *ANIM_WIDTH.end());
        if w != def.width {
            clamped.push(format!(
                "{p}.width: {} is outside 1..=256, clamped to {w}",
                def.width
            ));
            def.width = w;
        }
    }
    cfg.clamped = clamped;

    if errors.is_empty() {
        Ok(cfg)
    } else {
        Err(errors)
    }
}

/// Hard limits: violations are errors (the config is rejected).
fn check_limits(cfg: &Config, errors: &mut Vec<String>) {
    check_list(cfg.animations.len(), "animations", MAX_ANIMATIONS, errors);
    check_list(cfg.tab.len(), "tab", MAX_PROFILES, errors);
    check_list(cfg.entries.len(), "entries", MAX_ENTRIES, errors);
    check_list(cfg.sorting.groups.len(), "sorting.groups", MAX_LIST, errors);
    if cfg.sorting.by.len() > MAX_SORT_BY_BYTES {
        errors.push(format!(
            "sorting.by: {} bytes is longer than {MAX_SORT_BY_BYTES} bytes",
            cfg.sorting.by.len()
        ));
    }
    check_list(cfg.names.groups.len(), "names.groups", MAX_LIST, errors);
    check_text(&cfg.names.format, "names.format", errors);
    for (g, f) in &cfg.names.groups {
        check_text(f, &format!("names.groups.{g}"), errors);
    }
    for (name, def) in &cfg.animations {
        let p = format!("animations.{name}");
        check_list(def.frames.len(), &format!("{p}.frames"), MAX_LIST, errors);
        check_list(def.colors.len(), &format!("{p}.colors"), MAX_LIST, errors);
        for (i, f) in def.frames.iter().enumerate() {
            check_text(f, &format!("{p}.frames[{i}]"), errors);
        }
        check_text(&def.text, &format!("{p}.text"), errors);
    }
    for (i, t) in cfg.tab.iter().enumerate() {
        let p = format!("tab[{i}]");
        check_list(t.header.len(), &format!("{p}.header"), MAX_LINES, errors);
        check_list(t.footer.len(), &format!("{p}.footer"), MAX_LINES, errors);
        for (field, list) in [
            ("worlds", &t.worlds),
            ("groups", &t.groups),
            ("game_modes", &t.game_modes),
        ] {
            check_list(list.len(), &format!("{p}.{field}"), MAX_LIST, errors);
        }
        for (field, lines) in [("header", &t.header), ("footer", &t.footer)] {
            for (j, l) in lines.iter().enumerate() {
                check_text(l, &format!("{p}.{field}[{j}]"), errors);
            }
        }
        check_text(&t.name_format, &format!("{p}.name_format"), errors);
    }
    for (i, e) in cfg.entries.iter().enumerate() {
        let p = format!("entries[{i}]");
        check_text(&e.text, &format!("{p}.text"), errors);
        check_list(e.profiles.len(), &format!("{p}.profiles"), MAX_LIST, errors);
    }
}

/// The names in every `{anim:name}` of `text` (unterminated references are ignored).
fn anim_refs(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("{anim:") {
        let after = &rest[i + "{anim:".len()..];
        match after.find('}') {
            Some(j) => {
                out.push(&after[..j]);
                rest = &after[j + 1..];
            }
            None => break,
        }
    }
    out
}

/// Whether `start` reaches itself through `{anim:..}` references in its text or frames.
fn reaches_itself(cfg: &Config, start: &str) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    let mut todo: Vec<&str> = vec![start];
    while let Some(n) = todo.pop() {
        let Some(def) = cfg.animations.get(n) else {
            continue;
        };
        for t in std::iter::once(&def.text).chain(&def.frames) {
            for r in anim_refs(t) {
                if r == start {
                    return true;
                }
                if !seen.contains(&r) {
                    seen.push(r);
                    todo.push(r);
                }
            }
        }
    }
    false
}

fn valid_color(s: &str) -> bool {
    let s = s.trim();
    match s.strip_prefix('#') {
        Some(h) => matches!(h.len(), 3 | 6) && h.bytes().all(|b| b.is_ascii_hexdigit()),
        None => COLOR_NAMES.contains(&s.to_ascii_lowercase().as_str()),
    }
}

/// Colors darker than this (relative luminance, 0 to 1) vanish on the dark tab list.
const MIN_LUMINANCE: f64 = 0.05;

/// The relative luminance of a valid color (`#rgb`, `#rrggbb` or a name); `None` otherwise.
fn luminance(s: &str) -> Option<f64> {
    let s = s.trim();
    let (r, g, b) = match s.strip_prefix('#') {
        Some(h) if valid_color(s) => {
            let v = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
            if h.len() == 3 {
                (v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)
            } else {
                (v(0, 2)?, v(2, 2)?, v(4, 2)?)
            }
        }
        Some(_) => return None,
        None => match s.to_ascii_lowercase().as_str() {
            "black" => (0x00, 0x00, 0x00),
            "dark_blue" => (0x00, 0x00, 0xaa),
            "dark_green" => (0x00, 0xaa, 0x00),
            "dark_aqua" => (0x00, 0xaa, 0xaa),
            "dark_red" => (0xaa, 0x00, 0x00),
            "dark_purple" => (0xaa, 0x00, 0xaa),
            "gold" => (0xff, 0xaa, 0x00),
            "gray" | "grey" => (0xaa, 0xaa, 0xaa),
            "dark_gray" | "dark_grey" => (0x55, 0x55, 0x55),
            "blue" => (0x55, 0x55, 0xff),
            "green" => (0x55, 0xff, 0x55),
            "aqua" => (0x55, 0xff, 0xff),
            "red" => (0xff, 0x55, 0x55),
            "light_purple" => (0xff, 0x55, 0xff),
            "yellow" => (0xff, 0xff, 0x55),
            "white" => (0xff, 0xff, 0xff),
            _ => return None,
        },
    };
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b))
}

fn blank_list(list: &[String]) -> bool {
    !list.is_empty() && list.iter().all(|s| s.trim().is_empty())
}

fn valid_mode(m: &str) -> bool {
    GAME_MODES.contains(&m.trim().to_ascii_lowercase().as_str())
}

/// Warnings about `sorting.by`.
fn validate_sort_by(cfg: &Config, w: &mut Vec<String>) {
    let by = &cfg.sorting.by;
    if by.is_empty() {
        return;
    }
    if by.trim().is_empty() {
        w.push("sorting.by: is blank, no second sort key is used".to_string());
        return;
    }
    if !has_placeholder(by) {
        w.push(format!(
            "sorting.by: \"{by}\" contains no placeholder such as %plugin_value%, \
             every player gets the same value"
        ));
    }
    if cfg.sorting.mode == SortMode::None {
        w.push("sorting.by: has no effect with mode = \"none\"".to_string());
    }
    if !cfg.general.placeholders {
        w.push(
            "sorting.by: general.placeholders is off, the value is never read and nobody \
             has a number"
                .to_string(),
        );
    }
}

/// Whether the text has a `%name%` or `{name}` placeholder.
fn has_placeholder(text: &str) -> bool {
    let pct = text
        .match_indices('%')
        .map(|(i, _)| i)
        .collect::<Vec<_>>()
        .windows(2)
        .any(|w| w[1] > w[0] + 1);
    pct || text
        .find('{')
        .is_some_and(|i| text[i..].find('}').is_some_and(|j| j > 1))
}

/// Soft problems that do not stop the plugin: it works, but the config is probably wrong.
pub fn validate(cfg: &Config) -> Vec<String> {
    let mut w: Vec<String> = Vec::new();
    for k in &cfg.unknown_keys {
        w.push(format!("{k}: unknown key (ignored)"));
    }
    w.extend(cfg.clamped.iter().cloned());
    if !UPDATE_TICKS.contains(&cfg.general.update_ticks) {
        w.push(format!(
            "general.update_ticks: {} is outside 1..=200 (will be clamped)",
            cfg.general.update_ticks
        ));
    }
    if !matches!(cfg.general.language.as_str(), "en" | "de" | "auto") {
        w.push(format!(
            "general.language: \"{}\" is not \"en\", \"de\" or \"auto\"",
            cfg.general.language
        ));
    }
    if !matches!(cfg.general.fallback_language.as_str(), "en" | "de") {
        w.push(format!(
            "general.fallback_language: \"{}\" is not \"en\" or \"de\"",
            cfg.general.fallback_language
        ));
    }

    validate_sort_by(cfg, &mut w);

    // Animation references everywhere in text.
    let mut texts: Vec<(String, &str)> = vec![("names.format".into(), &cfg.names.format)];
    for (g, f) in &cfg.names.groups {
        texts.push((format!("names.groups.{g}"), f));
    }
    for (name, def) in &cfg.animations {
        texts.push((format!("animations.{name}.text"), &def.text));
        for (i, f) in def.frames.iter().enumerate() {
            texts.push((format!("animations.{name}.frames[{i}]"), f));
        }
    }
    for (i, t) in cfg.tab.iter().enumerate() {
        for (j, l) in t.header.iter().enumerate() {
            texts.push((format!("tab[{i}].header[{j}]"), l));
        }
        for (j, l) in t.footer.iter().enumerate() {
            texts.push((format!("tab[{i}].footer[{j}]"), l));
        }
        texts.push((format!("tab[{i}].name_format"), &t.name_format));
    }
    for (i, e) in cfg.entries.iter().enumerate() {
        texts.push((format!("entries[{i}].text"), &e.text));
    }
    for (path, text) in &texts {
        for r in anim_refs(text) {
            if !cfg.animations.contains_key(r) {
                w.push(format!("{path}: unknown animation {{anim:{r}}}"));
            }
        }
    }

    // Animations that reach themselves: the text pipeline cuts such a cycle.
    for name in cfg.animations.keys() {
        if reaches_itself(cfg, name) {
            w.push(format!(
                "animations.{name}: refers to itself through {{anim:..}}, the cycle is cut"
            ));
        }
    }

    // Animation definitions.
    for (name, def) in &cfg.animations {
        let p = format!("animations.{name}");
        match def.kind {
            AnimKind::Frames => {
                if def.frames.is_empty() {
                    w.push(format!(
                        "{p}: type \"frames\" needs a non-empty `frames` list"
                    ));
                }
            }
            _ => {
                if def.text.trim().is_empty() {
                    w.push(format!("{p}: this animation type needs `text`"));
                }
            }
        }
        for (i, c) in def.colors.iter().enumerate() {
            if !valid_color(c) {
                w.push(format!(
                    "{p}.colors[{i}]: \"{c}\" is not #rrggbb or a color name"
                ));
            } else if luminance(c).is_some_and(|l| l < MIN_LUMINANCE) {
                w.push(format!(
                    "{p}.colors[{i}]: \"{c}\" is very dark and hard to see on the tab list"
                ));
            }
        }
        if !ANIM_INTERVAL.contains(&def.interval) {
            w.push(format!(
                "{p}.interval: {} is outside 1..=1200",
                def.interval
            ));
        }
        if matches!(def.kind, AnimKind::Gradient | AnimKind::Pulse) && def.colors.is_empty() {
            w.push(format!("{p}: colors is empty, the default colors are used"));
        }
    }

    // Profiles.
    let mut seen: Vec<String> = Vec::new();
    for (i, t) in cfg.tab.iter().enumerate() {
        let p = format!("tab[{i}]");
        let lname = t.name.trim().to_ascii_lowercase();
        if !lname.is_empty() {
            if seen.contains(&lname) {
                w.push(format!("{p}.name: duplicate profile name \"{}\"", t.name));
            }
            seen.push(lname);
        }
        let empty = |l: &[String]| l.iter().all(|s| s.trim().is_empty());
        if empty(&t.header) && empty(&t.footer) {
            w.push(format!("{p}: header and footer are both empty"));
        }
        for (field, list) in [("worlds", &t.worlds), ("groups", &t.groups)] {
            if blank_list(list) {
                w.push(format!(
                    "{p}.{field}: only blank entries, this tab can never match"
                ));
            }
        }
        for (j, m) in t.game_modes.iter().enumerate() {
            if !valid_mode(m) {
                w.push(format!(
                    "{p}.game_modes[{j}]: \"{m}\" is not survival, creative, adventure or spectator"
                ));
            }
        }
        if !t.game_modes.is_empty() && !t.game_modes.iter().any(|m| valid_mode(m)) {
            w.push(format!(
                "{p}.game_modes: no valid game mode, this tab can never match"
            ));
        }
    }

    // Entries.
    let mut ids: Vec<String> = Vec::new();
    for (i, e) in cfg.entries.iter().enumerate() {
        let p = format!("entries[{i}]");
        if e.id.trim().is_empty() {
            w.push(format!("{p}.id: empty id"));
        } else {
            let lid = e.id.to_lowercase();
            if ids.contains(&lid) {
                w.push(format!(
                    "{p}.id: duplicate id \"{}\" (ids clash without case)",
                    e.id
                ));
            }
            ids.push(lid);
            if e.id.chars().count() > MAX_ENTRY_ID {
                w.push(format!(
                    "{p}.id: \"{}\" is longer than {MAX_ENTRY_ID} characters, the fake profile name would not fit",
                    e.id
                ));
            } else if !e.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                w.push(format!(
                    "{p}.id: \"{}\" should only use letters, digits and _",
                    e.id
                ));
            }
        }
        if e.text.trim().is_empty() {
            w.push(format!("{p}.text: empty text"));
        }
        for (j, name) in e.profiles.iter().enumerate() {
            if !cfg.tab.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
                w.push(format!("{p}.profiles[{j}]: no [[tab]] named \"{name}\""));
            }
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> Config {
        parse(s).unwrap_or_else(|e| panic!("{e:?}"))
    }
    fn err(s: &str) -> Vec<String> {
        parse(s).expect_err("should fail")
    }
    fn warns(s: &str) -> Vec<String> {
        validate(&ok(s))
    }
    fn has(list: &[String], needle: &str) -> bool {
        list.iter().any(|x| x.contains(needle))
    }

    #[test]
    fn default_config_parses_clean() {
        let c = ok(DEFAULT_CONFIG);
        assert!(validate(&c).is_empty(), "{:?}", validate(&c));
        assert!(c.unknown_keys.is_empty() && c.clamped.is_empty());
    }

    #[test]
    fn default_config_content() {
        let c = ok(DEFAULT_CONFIG);
        assert_eq!(c.tab.len(), 1);
        assert_eq!(c.tab[0].name, "default");
        assert!(c.animations.len() >= 2);
        assert_eq!(c.names.format, "{prefix}{player}{suffix}");
        assert_eq!(c.sorting.groups, ["owner", "admin", "mod", "default"]);
        assert_eq!(c.sorting.mode, SortMode::Groups);
        assert_eq!(c.hide.permission, "soulshale-simpletablist.hidden");
        assert!(c.entries.is_empty());
        assert!(c.tab[0].header.iter().any(|l| l.contains("{anim:title}")));
        assert!(
            c.tab[0]
                .footer
                .iter()
                .any(|l| l.contains("{online}") && l.contains("{ping}"))
        );
    }

    #[test]
    fn default_config_matches_struct_defaults() {
        let c = ok(DEFAULT_CONFIG);
        assert_eq!(c.general, General::default());
        assert_eq!(c.hide, Hide::default());
        assert_eq!(c.names, Names::default());
    }

    #[test]
    fn default_config_is_deterministic() {
        assert_eq!(ok(DEFAULT_CONFIG), ok(DEFAULT_CONFIG));
    }

    #[test]
    fn empty_file_is_defaults() {
        assert_eq!(ok(""), Config::default());
        assert_eq!(ok("   \n\n# only a comment\n"), Config::default());
    }

    #[test]
    fn bom_is_ignored() {
        let c = ok("\u{feff}[general]\nupdate_ticks = 7\n");
        assert_eq!(c.general.update_ticks, 7);
        assert_eq!(ok("\u{feff}"), Config::default());
    }

    #[test]
    fn crlf_is_fine() {
        let c = ok("[general]\r\nupdate_ticks = 9\r\n[[tab]]\r\nname = \"a\"\r\n");
        assert_eq!(c.general.update_ticks, 9);
        assert_eq!(c.tab[0].name, "a");
    }

    #[test]
    fn syntax_error_is_reported() {
        let e = err("[general\nupdate_ticks = 1");
        assert_eq!(e.len(), 1);
        assert!(e[0].starts_with("syntax:"));
        assert!(!e[0].contains('\n'));
    }

    #[test]
    fn duplicate_key_is_a_syntax_error() {
        assert!(err("[general]\nupdate_ticks = 1\nupdate_ticks = 2\n")[0].starts_with("syntax:"));
    }

    #[test]
    fn wrong_type_has_path() {
        let e = err("[general]\nupdate_ticks = \"fast\"\n");
        assert!(e[0].starts_with("general.update_ticks:"), "{e:?}");
    }

    #[test]
    fn all_errors_are_reported_at_once() {
        let e = err(
            "[general]\nupdate_ticks = \"x\"\nplaceholders = 3\n[hide]\nunlist_all = \"no\"\n[[tab]]\nheader = \"one line\"\n",
        );
        assert!(has(&e, "general.update_ticks"));
        assert!(has(&e, "general.placeholders"));
        assert!(has(&e, "hide.unlist_all"));
        assert!(has(&e, "tab[0].header"));
        assert_eq!(e.len(), 4, "{e:?}");
    }

    #[test]
    fn tab_index_in_path() {
        let e = err("[[tab]]\nname = \"a\"\n[[tab]]\nheader = 5\n");
        assert!(e[0].starts_with("tab[1].header:"), "{e:?}");
    }

    #[test]
    fn entries_index_in_path() {
        let e = err("[[entries]]\nid = \"a\"\n[[entries]]\norder = \"top\"\n");
        assert!(e[0].starts_with("entries[1].order:"), "{e:?}");
    }

    #[test]
    fn animation_path() {
        let e = err("[animations.x]\ntype = \"spin\"\n");
        assert!(e[0].starts_with("animations.x.type:"), "{e:?}");
        let e = err("[animations.x]\ninterval = -3\n");
        assert!(e[0].starts_with("animations.x.interval:"), "{e:?}");
    }

    #[test]
    fn sorting_mode_invalid() {
        let e = err("[sorting]\nmode = \"random\"\n");
        assert!(e[0].starts_with("sorting.mode:"), "{e:?}");
    }

    #[test]
    fn section_must_be_a_table() {
        assert!(has(&err("general = 5\n"), "general: expected a table"));
        assert!(has(&err("hide = []\n"), "hide: expected a table"));
        assert!(has(&err("animations = 1\n"), "animations:"));
        assert!(has(&err("tab = 1\n"), "tab: expected an array"));
        assert!(has(&err("entries = \"x\"\n"), "entries: expected an array"));
        assert!(has(&err("tab = [1, 2]\n"), "tab[0]: expected a table"));
        assert!(has(
            &err("[animations]\nx = 1\n"),
            "animations.x: expected a table"
        ));
    }

    #[test]
    fn names_groups_must_be_strings() {
        let e = err("[names.groups]\nadmin = 5\n");
        assert!(e[0].starts_with("names."), "{e:?}");
    }

    #[test]
    fn unknown_keys_warn_and_are_kept() {
        let c = ok(
            "foo = 1\n[general]\nspeed = 2\n[[tab]]\nbar = 3\n[animations.a]\nbaz = 1\n[[entries]]\nqux = 1\n[hide]\nz = 1\n[names]\nz=1\n[sorting]\nz=1\n",
        );
        for k in [
            "foo",
            "general.speed",
            "tab[0].bar",
            "animations.a.baz",
            "entries[0].qux",
            "hide.z",
            "names.z",
            "sorting.z",
        ] {
            assert!(
                c.unknown_keys.contains(&k.to_string()),
                "{k} in {:?}",
                c.unknown_keys
            );
        }
        assert!(has(&validate(&c), "general.speed: unknown key"));
    }

    #[test]
    fn names_groups_keys_are_free() {
        let c = ok("[names.groups]\nowner = \"x\"\nanything = \"y\"\n");
        assert!(c.unknown_keys.is_empty());
        assert_eq!(c.names.groups.len(), 2);
    }

    #[test]
    fn update_ticks_clamped_low_and_high() {
        let c = ok("[general]\nupdate_ticks = 0\n");
        assert_eq!(c.general.update_ticks, 1);
        assert!(has(&validate(&c), "general.update_ticks"));
        let c = ok("[general]\nupdate_ticks = 5000\n");
        assert_eq!(c.general.update_ticks, 200);
        assert!(has(&validate(&c), "clamped to 200"));
        assert_eq!(
            ok("[general]\nupdate_ticks = 200\n").general.update_ticks,
            200
        );
        assert!(warns("[general]\nupdate_ticks = 1\n").is_empty());
    }

    #[test]
    fn update_ticks_out_of_u32_is_an_error() {
        assert!(has(
            &err("[general]\nupdate_ticks = 99999999999\n"),
            "general.update_ticks"
        ));
        assert!(has(
            &err("[general]\nupdate_ticks = -1\n"),
            "general.update_ticks"
        ));
    }

    #[test]
    fn validate_flags_hand_built_bad_ticks() {
        let mut c = Config::default();
        c.general.update_ticks = 0;
        assert!(has(&validate(&c), "update_ticks"));
    }

    #[test]
    fn interval_and_width_clamped() {
        let c = ok(
            "[animations.a]\ntype=\"scroll\"\ntext=\"x\"\ninterval = 0\nwidth = 0\n[animations.b]\ntype=\"scroll\"\ntext=\"x\"\ninterval = 9999\nwidth = 99999\n",
        );
        assert_eq!(c.animations["a"].interval, 1);
        assert_eq!(c.animations["a"].width, 1);
        assert_eq!(c.animations["b"].interval, 1200);
        assert_eq!(c.animations["b"].width, 256);
        assert_eq!(c.clamped.len(), 4);
    }

    #[test]
    fn unknown_animation_reference_everywhere() {
        let c = ok(r#"
[names]
format = "{anim:n1}{player}"
[names.groups]
a = "{anim:n2}"
[animations.f]
frames = ["{anim:n3}"]
[animations.t]
type = "blink"
text = "{anim:n4}"
[[tab]]
name = "p"
name_format = "{anim:n5}"
header = ["{anim:n6}"]
footer = ["{anim:n7} {anim:f}"]
[[entries]]
id = "e"
text = "{anim:n8}"
"#);
        let w = validate(&c);
        for n in 1..=8 {
            assert!(has(&w, &format!("{{anim:n{n}}}")), "n{n}: {w:?}");
        }
        assert!(!has(&w, "{anim:f}"));
    }

    #[test]
    fn known_animation_reference_is_fine() {
        let w = warns("[animations.a]\nframes=[\"x\"]\n[[tab]]\nheader=[\"{anim:a}\"]\n");
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn unterminated_anim_reference_is_ignored() {
        let w = warns("[[tab]]\nheader=[\"{anim:oops\"]\n");
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn anim_refs_helper() {
        assert_eq!(anim_refs("{anim:a}{anim:b} {anim:}"), vec!["a", "b", ""]);
        assert!(anim_refs("ä{anim").is_empty());
        assert_eq!(anim_refs("{anim:ü}"), vec!["ü"]);
    }

    #[test]
    fn duplicate_profile_names() {
        let w = warns("[[tab]]\nname=\"A\"\nheader=[\"x\"]\n[[tab]]\nname=\"a\"\nheader=[\"y\"]\n");
        assert!(has(&w, "tab[1].name: duplicate"), "{w:?}");
    }

    #[test]
    fn unnamed_profiles_are_not_duplicates() {
        let w = warns("[[tab]]\nheader=[\"x\"]\n[[tab]]\nheader=[\"y\"]\n");
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn duplicate_entry_ids() {
        let w =
            warns("[[entries]]\nid=\"Spot\"\ntext=\"a\"\n[[entries]]\nid=\"spot\"\ntext=\"b\"\n");
        assert!(has(&w, "entries[1].id: duplicate"), "{w:?}");
    }

    #[test]
    fn entry_id_too_long_or_odd() {
        let w = warns("[[entries]]\nid=\"abcdefghijklmnopq\"\ntext=\"a\"\n");
        assert!(has(&w, "longer than 16"), "{w:?}");
        assert!(warns("[[entries]]\nid=\"abcdefghijklmnop\"\ntext=\"a\"\n").is_empty());
        let w = warns("[[entries]]\nid=\"a b\"\ntext=\"a\"\n");
        assert!(has(&w, "letters, digits"), "{w:?}");
        assert!(has(&warns("[[entries]]\ntext=\"a\"\n"), "empty id"));
    }

    #[test]
    fn entry_empty_text_and_unknown_profile() {
        let w = warns(
            "[[tab]]\nname=\"a\"\nheader=[\"x\"]\n[[entries]]\nid=\"e\"\ntext=\" \"\nprofiles=[\"A\",\"zzz\"]\n",
        );
        assert!(has(&w, "entries[0].text: empty"));
        assert!(has(&w, "profiles[1]"));
        assert!(!has(&w, "profiles[0]"));
    }

    #[test]
    fn bad_animation_colors() {
        let w = warns(
            "[animations.g]\ntype=\"gradient\"\ntext=\"x\"\ncolors=[\"#12345\",\"gold\",\"#GGGGGG\",\"nope\",\"#ABCDEF\",\" Dark_Gray \"]\n",
        );
        assert!(has(&w, "colors[0]"));
        assert!(has(&w, "colors[2]"));
        assert!(has(&w, "colors[3]"));
        assert!(!has(&w, "colors[1]") && !has(&w, "colors[4]") && !has(&w, "colors[5]"));
    }

    #[test]
    fn dark_animation_colors_are_reported() {
        let w = warns(
            "[animations.g]\ntype=\"gradient\"\ntext=\"x\"\ncolors=[\"black\",\"#000\",\"dark_blue\",\"#101010\",\"dark_gray\",\"#7f5af0\",\"gold\"]\n",
        );
        for i in 0..4 {
            assert!(has(&w, &format!("colors[{i}]")), "{i}: {w:?}");
        }
        for i in 4..7 {
            assert!(!has(&w, &format!("colors[{i}]")), "{i}: {w:?}");
        }
    }

    #[test]
    fn animation_cycles_are_reported() {
        let w = warns(
            "[animations.a]\nframes=[\"{anim:b}\"]\n[animations.b]\nframes=[\"x {anim:a}\"]\n[animations.c]\nframes=[\"{anim:c}\"]\n[animations.d]\nframes=[\"{anim:a}\"]\n",
        );
        for n in ["a", "b", "c"] {
            assert!(
                has(&w, &format!("animations.{n}: refers to itself")),
                "{w:?}"
            );
        }
        assert!(!has(&w, "animations.d: refers"), "{w:?}");
        assert!(warns(DEFAULT_CONFIG).is_empty());
    }

    #[test]
    fn short_hex_colors_are_valid() {
        assert!(valid_color("#abc"));
        assert!(valid_color(" #ABC "));
        assert!(!valid_color("#ab"));
    }

    #[test]
    fn shipped_presets_have_readable_colors() {
        for (name, src) in [
            ("config.toml", DEFAULT_CONFIG),
            ("german", include_str!("../examples/german.toml")),
            ("lobby", include_str!("../examples/lobby.toml")),
            ("minimal", include_str!("../examples/minimal.toml")),
            ("modern", include_str!("../examples/modern.toml")),
            ("staff", include_str!("../examples/staff.toml")),
            ("survival", include_str!("../examples/survival.toml")),
        ] {
            let c = ok(src);
            assert!(validate(&c).is_empty(), "{name}: {:?}", validate(&c));
        }
    }

    #[test]
    fn valid_color_edge_cases() {
        assert!(valid_color("#aBc123"));
        assert!(!valid_color("#"));
        assert!(!valid_color(""));
        assert!(!valid_color("#ééé"));
        assert!(!valid_color("#1234567"));
    }

    #[test]
    fn profile_never_matches() {
        let w = warns(
            "[[tab]]\nheader=[\"x\"]\nworlds=[\"\", \" \"]\ngroups=[\" \"]\ngame_modes=[\"flying\"]\n",
        );
        assert!(has(&w, "tab[0].worlds"));
        assert!(has(&w, "tab[0].groups"));
        assert!(has(&w, "no valid game mode"));
        assert!(has(&w, "game_modes[0]"));
    }

    #[test]
    fn game_modes_case_insensitive() {
        let w = warns("[[tab]]\nheader=[\"x\"]\ngame_modes=[\"Creative\", \"SPECTATOR\"]\n");
        assert!(w.is_empty(), "{w:?}");
    }

    #[test]
    fn empty_header_and_footer() {
        assert!(has(&warns("[[tab]]\nname=\"a\"\n"), "both empty"));
        assert!(has(
            &warns("[[tab]]\nheader=[\" \"]\nfooter=[\"\"]\n"),
            "both empty"
        ));
        assert!(warns("[[tab]]\nfooter=[\"x\"]\n").is_empty());
    }

    #[test]
    fn animation_without_content() {
        assert!(has(&warns("[animations.a]\n"), "non-empty `frames`"));
        assert!(has(
            &warns("[animations.a]\ntype=\"rainbow\"\n"),
            "needs `text`"
        ));
        assert!(has(
            &warns("[animations.a]\ntype=\"typewriter\"\ntext=\"  \"\n"),
            "needs `text`"
        ));
        assert!(warns("[animations.a]\ntype=\"rainbow\"\ntext=\"x\"\n").is_empty());
    }

    #[test]
    fn gradient_without_colors_warns() {
        assert!(has(
            &warns("[animations.a]\ntype=\"gradient\"\ntext=\"x\"\n"),
            "colors is empty"
        ));
    }

    #[test]
    fn bad_language() {
        assert!(has(
            &warns("[general]\nlanguage=\"fr\"\n"),
            "general.language"
        ));
        assert!(warns("[general]\nlanguage=\"de\"\n").is_empty());
    }

    #[test]
    fn auto_language_and_fallback() {
        assert!(warns("[general]\nlanguage=\"auto\"\n").is_empty());
        assert!(warns("[general]\nlanguage=\"auto\"\nfallback_language=\"de\"\n").is_empty());
        for bad in ["fr", "auto", "", "DE"] {
            let w = warns(&format!("[general]\nfallback_language=\"{bad}\"\n"));
            assert!(has(&w, "general.fallback_language"));
        }
        let cfg = parse("[general]\nlanguage=\"auto\"\n").unwrap();
        assert_eq!(cfg.general.fallback_language, "en");
        assert!(parse("[general]\nfallback_language=3\n").is_err());
        let cfg = parse("[general]\nfallback_langauge=\"de\"\n").unwrap();
        assert!(
            cfg.unknown_keys
                .iter()
                .any(|k| k.contains("fallback_langauge"))
        );
        let cfg = parse("[general]\nfallback_language=\"de\"\n").unwrap();
        assert!(cfg.unknown_keys.is_empty());
    }

    #[test]
    fn limit_animations() {
        let make = |n: usize| -> String {
            (0..n)
                .map(|i| format!("[animations.a{i}]\nframes=[\"x\"]\n"))
                .collect()
        };
        assert!(has(&err(&make(MAX_ANIMATIONS + 1)), "animations: 65 items"));
        assert!(parse(&make(MAX_ANIMATIONS)).is_ok());
    }

    #[test]
    fn limit_profiles_and_entries() {
        let s = "[[tab]]\nheader=[\"x\"]\n".repeat(MAX_PROFILES + 1);
        assert!(has(&err(&s), "tab: 33 items"));
        assert!(parse(&"[[tab]]\nheader=[\"x\"]\n".repeat(MAX_PROFILES)).is_ok());
        let s = "[[entries]]\nid=\"a\"\ntext=\"x\"\n".repeat(MAX_ENTRIES + 1);
        assert!(has(&err(&s), "entries: 65 items"));
        assert!(parse(&"[[entries]]\nid=\"a\"\ntext=\"x\"\n".repeat(MAX_ENTRIES)).is_ok());
    }

    #[test]
    fn limit_lines() {
        let lines = vec!["\"x\""; MAX_LINES + 1].join(",");
        let e = err(&format!("[[tab]]\nheader=[{lines}]\nfooter=[{lines}]\n"));
        assert!(has(&e, "tab[0].header: 41 items"));
        assert!(has(&e, "tab[0].footer: 41 items"));
        let lines = vec!["\"x\""; MAX_LINES].join(",");
        assert!(parse(&format!("[[tab]]\nheader=[{lines}]\n")).is_ok());
    }

    #[test]
    fn limit_line_bytes() {
        let long = "a".repeat(MAX_LINE_BYTES + 1);
        let e = err(&format!(
            "[names]\nformat=\"{long}\"\n[[tab]]\nheader=[\"{long}\"]\n[[entries]]\ntext=\"{long}\"\n[animations.a]\nframes=[\"{long}\"]\n"
        ));
        assert!(has(&e, "names.format"));
        assert!(has(&e, "tab[0].header[0]"));
        assert!(has(&e, "entries[0].text"));
        assert!(has(&e, "animations.a.frames[0]"));
        let exact = "a".repeat(MAX_LINE_BYTES);
        assert!(parse(&format!("[[tab]]\nheader=[\"{exact}\"]\n")).is_ok());
    }

    #[test]
    fn limit_multibyte_counts_bytes() {
        let long = "ü".repeat(MAX_LINE_BYTES / 2 + 1);
        assert!(has(
            &err(&format!("[[tab]]\nheader=[\"{long}\"]\n")),
            "tab[0].header[0]"
        ));
    }

    #[test]
    fn hostile_huge_array() {
        let items = vec!["\"x\""; 100_000].join(",");
        let e = err(&format!("[[tab]]\nworlds=[{items}]\nheader=[\"x\"]\n"));
        assert!(has(&e, "tab[0].worlds"));
    }

    #[test]
    fn hostile_file_too_big() {
        let s = format!("# {}\n", "x".repeat(MAX_FILE_BYTES));
        assert!(has(&err(&s), "bytes"));
    }

    #[test]
    fn hostile_deep_nesting_does_not_panic() {
        let s = format!("a = {}{}\n", "[".repeat(5000), "]".repeat(5000));
        let _ = parse(&s);
        let s = format!("a = {}1{}\n", "{a=".repeat(2000), "}".repeat(2000));
        let _ = parse(&s);
    }

    #[test]
    fn hostile_wrong_types() {
        for s in [
            "tab = {}\n",
            "[[tab]]\nworlds = 5\n",
            "[[tab]]\npriority = 1.5\n",
            "[[tab]]\npriority = 99999999999\n",
            "[[entries]]\nprofiles = \"x\"\n",
            "[animations.a]\ncolors = [1, 2]\n",
            "[animations.a]\nhold = -1\n",
            "[animations.a]\nbounce = \"yes\"\n",
            "[sorting]\ngroups = 3\n",
            "[names]\nformat = 3\n",
            "[general]\nlanguage = 3\n",
            "[hide]\npermission = []\n",
        ] {
            let e = err(s);
            assert!(!e.is_empty(), "{s}");
            assert!(e.iter().all(|m| !m.contains('\n')), "{e:?}");
        }
    }

    #[test]
    fn hostile_odd_strings_do_not_panic() {
        for s in [
            "\0",
            "[[[[",
            "]]]]",
            "\"",
            "'''",
            "a=",
            "=",
            "\u{202e}",
            "[general]\nupdate_ticks=\u{0}",
            "[[tab]]\nheader=[\"\\u0000\"]\n",
            "[animations.\"\"]\nframes=[\"x\"]\n",
            "[animations.\"é\"]\nframes=[\"{anim:é}\"]\n",
            "🦀",
        ] {
            let _ = parse(s).map(|c| validate(&c));
        }
    }

    #[test]
    fn nul_in_value_is_data() {
        let c = ok("[[tab]]\nheader=[\"a\\u0000b\"]\n");
        assert_eq!(c.tab[0].header[0], "a\u{0}b");
    }

    #[test]
    fn full_example_parses() {
        let c = ok(r##"
[general]
update_ticks = 10
placeholders = false
language = "de"
[animations.a]
type = "typewriter"
text = "Hi"
interval = 3
hold = 4
bounce = true
colors = ["#7f5af0", "red"]
width = 8
[names]
format = "{player}"
[names.groups]
Admin = "<red>{player}"
[sorting]
mode = "alphabetical"
groups = ["a"]
[hide]
permission = "x.y"
unlist_all = true
[[tab]]
name = "n"
priority = -5
worlds = ["w"]
groups = ["g"]
permission = "p"
game_modes = ["survival"]
header = ["h"]
footer = ["f"]
name_format = "nf"
[[entries]]
id = "e"
text = "t"
order = 1000000
latency = 55
skin = "Notch"
profiles = ["n"]
"##);
        assert_eq!(c.general.update_ticks, 10);
        assert!(!c.general.placeholders);
        assert_eq!(c.animations["a"].kind, AnimKind::Typewriter);
        assert!(c.animations["a"].bounce);
        assert_eq!(c.sorting.mode, SortMode::Alphabetical);
        assert!(c.hide.unlist_all);
        assert_eq!(c.tab[0].priority, -5);
        assert_eq!(c.entries[0].order, 1_000_000);
        assert_eq!(c.entries[0].skin, "Notch");
        assert!(validate(&c).is_empty(), "{:?}", validate(&c));
    }

    #[test]
    fn partial_sections_keep_other_defaults() {
        let c = ok("[general]\nupdate_ticks = 3\n");
        assert!(c.general.placeholders);
        assert_eq!(c.general.language, "en");
        let c = ok("[[tab]]\nname = \"x\"\n");
        assert_eq!(c.tab[0].priority, 0);
    }

    #[test]
    fn round_trip_default_config() {
        let c = ok(DEFAULT_CONFIG);
        let text = toml::to_string(&c).expect("serialize");
        assert_eq!(c, ok(&text));
    }

    #[test]
    fn round_trip_full() {
        let c = ok(
            "[[tab]]\nname=\"a\"\nheader=[\"x\"]\n[[entries]]\nid=\"e\"\ntext=\"t\"\n[animations.z]\ntype=\"pulse\"\ntext=\"p\"\ncolors=[\"red\",\"#ffffff\"]\n[names.groups]\nowner=\"o\"\n",
        );
        assert_eq!(c, ok(&toml::to_string(&c).expect("serialize")));
        assert_eq!(c, ok(&toml::to_string_pretty(&c).expect("serialize")));
    }

    #[test]
    fn default_tab_is_usable() {
        let t = Config::default_tab();
        assert_eq!(t.name, "default");
        assert!(!t.header.is_empty() && !t.footer.is_empty());
        assert!(t.worlds.is_empty() && t.groups.is_empty() && t.permission.is_empty());
        let c = Config {
            tab: vec![t],
            ..Config::default()
        };
        assert!(validate(&c).is_empty(), "{:?}", validate(&c));
    }

    #[test]
    fn errors_have_no_newlines_and_are_non_empty() {
        for s in ["[", "x = ", "[general]\nupdate_ticks = [1]\n"] {
            for m in err(s) {
                assert!(!m.is_empty() && !m.contains('\n'));
            }
        }
    }

    #[test]
    fn validate_default_struct_is_clean() {
        assert!(validate(&Config::default()).is_empty());
    }

    #[test]
    fn sorting_by_defaults_to_off_and_descending() {
        let c = ok("");
        assert_eq!(c.sorting.by, "");
        assert!(c.sorting.descending);
        assert!(warns("").is_empty());
    }

    #[test]
    fn sorting_by_is_parsed() {
        let c = ok("[sorting]\nby = \"%myplugin_level%\"\ndescending = false\n");
        assert_eq!(c.sorting.by, "%myplugin_level%");
        assert!(!c.sorting.descending);
        assert!(c.unknown_keys.is_empty(), "{:?}", c.unknown_keys);
        assert!(validate(&c).is_empty());
    }

    #[test]
    fn sorting_by_wrong_types_are_errors() {
        assert!(err("[sorting]\nby = 5\n")[0].starts_with("sorting.by:"));
        assert!(err("[sorting]\ndescending = \"yes\"\n")[0].starts_with("sorting.descending:"));
    }

    #[test]
    fn sorting_by_too_long_is_an_error() {
        let long = format!("[sorting]\nby = \"%{}%\"\n", "a".repeat(300));
        assert!(has(&err(&long), "sorting.by"));
        let max = format!("[sorting]\nby = \"%{}%\"\n", "a".repeat(250));
        assert!(parse(&max).is_ok());
    }

    #[test]
    fn sorting_by_warnings() {
        assert!(has(&warns("[sorting]\nby = \"   \"\n"), "blank"));
        assert!(has(&warns("[sorting]\nby = \"12\"\n"), "no placeholder"));
        assert!(has(&warns("[sorting]\nby = \"%%\"\n"), "no placeholder"));
        assert!(has(
            &warns("[sorting]\nmode = \"none\"\nby = \"%a_b%\"\n"),
            "mode"
        ));
        assert!(has(
            &warns("[general]\nplaceholders = false\n[sorting]\nby = \"%a_b%\"\n"),
            "general.placeholders"
        ));
        assert!(warns("[sorting]\nby = \"{level}\"\n").is_empty());
        assert!(warns("[sorting]\nby = \"  %a_b%\"\n").is_empty());
    }

    #[test]
    fn sorting_unknown_keys_still_found() {
        let c = ok("[sorting]\nby = \"%a_b%\"\nbuy = 1\n");
        assert!(c.unknown_keys.iter().any(|k| k == "sorting.buy"));
    }
}
