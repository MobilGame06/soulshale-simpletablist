//! The interface between the commands and the core. The core (`state.rs`) implements it; the
//! commands (`commands.rs`) only use it, so both can be written and tested apart.

use soulshale_plugin::abi::Uuid;

/// What `/stab reload` found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReloadReport {
    pub profiles: usize,
    pub animations: usize,
    pub entries: usize,
    /// Warnings of `model::validate` plus clamped values and unknown keys.
    pub warnings: Vec<String>,
}

/// A snapshot of the plugin for `/stab info`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub version: String,
    pub profiles: usize,
    pub animations: usize,
    pub entries: usize,
    pub update_ticks: u32,
    pub online: usize,
    /// Players that switched their tab list off with `/stab toggle`.
    pub disabled: usize,
    pub placeholders: bool,
    /// Names of the providers answering groups ("perms", ...) or empty.
    pub groups_provider: String,
    /// Whether any placeholder provider is installed.
    pub placeholder_provider: bool,
    /// Average render pass time in microseconds over the last passes.
    pub pass_micros: u64,
    /// Packets avoided because nothing changed, and packets sent, since start.
    pub skipped: u64,
    pub sent: u64,
    /// `general.language`: `en`, `de` or `auto`.
    pub language: String,
    /// `general.fallback_language`.
    pub fallback_language: String,
    /// For a player who runs `/stab info` with `auto`: `de`, `en` or empty when the client
    /// language is unknown. `None` when no line is shown (not `auto`, or not a player).
    pub detected_language: Option<String>,
    /// `sorting.by` (the second sort key) or empty.
    pub sort_by: String,
}

pub trait Control: Send + Sync + 'static {
    /// Reads `config.toml` again. An invalid file is an error and the old settings stay.
    fn reload(&self) -> Result<ReloadReport, Vec<String>>;
    /// Renders every player's tab list again at the next pass.
    fn refresh_all(&self);
    /// Switches the tab list of a player off or on (for them only): returns the new state,
    /// `true` = on.
    fn toggle(&self, player: Uuid) -> bool;
    /// Shows a player the tab list of another profile for `seconds` seconds.
    fn preview(&self, player: Uuid, profile: &str, seconds: u32) -> Result<(), String>;
    /// The profile a player sees now (its name), if any.
    fn profile_of(&self, player: Uuid) -> Option<String>;
    /// The names of all `[[tab]]` profiles, in file order.
    fn profile_names(&self) -> Vec<String>;
    /// The names of all animations.
    fn animation_names(&self) -> Vec<String>;
    fn info(&self) -> Info;
    /// `en`, `de` or `auto`: the configured mode.
    fn language(&self) -> String;
    /// The language (`en` or `de`) for the messages to one sender: `None` is the console or a
    /// command block. The default is the configured language, which is right for `en` and `de`.
    fn language_for(&self, _player: Option<Uuid>) -> String {
        self.language()
    }
    /// The language detected from the client of a player, `None` when it is not known.
    fn detected_language(&self, _player: Uuid) -> Option<String> {
        None
    }
}
