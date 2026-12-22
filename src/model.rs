//! The configuration model (`config.toml`). Seed: the shape other modules rely on. The owner of
//! this file (task C) implements parsing, validation and defaults and may ADD fields, but must
//! not rename or remove anything that is here.

use std::collections::BTreeMap;

use serde::Deserialize;

/// The whole `config.toml`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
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
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct General {
    /// How often the tab list is rendered and sent, in ticks (1 to 200).
    pub update_ticks: u32,
    /// Resolve `%ns_params%` / `{ns_params}` through the host's placeholder service.
    pub placeholders: bool,
    /// Language of the plugin's own messages: `en` or `de`.
    pub language: String,
}

impl Default for General {
    fn default() -> Self {
        Self {
            update_ticks: 5,
            placeholders: true,
            language: "en".into(),
        }
    }
}

/// How an animation produces its text.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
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

#[derive(Clone, Debug, Deserialize, PartialEq)]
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
#[derive(Clone, Debug, Deserialize, PartialEq)]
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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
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

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sorting {
    pub mode: SortMode,
    /// Group names, the first is shown on top. Groups not listed come last.
    pub groups: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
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
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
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
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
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
