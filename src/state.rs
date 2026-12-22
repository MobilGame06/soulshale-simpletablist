//! The plugin's shared state ([`Core`]) and the plugin type [`Tab`], which implements
//! [`Control`].
//!
//! `Core` holds only plain data and atomics (no SDK handles but a task id), so the render pass
//! in `sender.rs` is tested without a server. No lock is ever held across an SDK call.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use soulshale_plugin::Text;
use soulshale_plugin::abi::Uuid;
use soulshale_plugin::scheduler::TaskId;

use crate::control::{Control, Info, ReloadReport};
use crate::facts::{SkinStore, Slow, WorldNames};
use crate::model::Config;

/// Locks a mutex and keeps going if another thread panicked while holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds since the Unix epoch (0 when the clock is before it).
pub fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The most parsed texts kept; the cache is cleared when it is full.
pub const TEXT_CACHE_CAP: usize = 2048;
/// A kind of error is logged at most once per this many milliseconds.
pub const ERROR_LOG_INTERVAL_MS: i64 = 60_000;
/// The longest preview, in seconds.
pub const MAX_PREVIEW_SECONDS: u32 = 86_400;
/// Groups, prefix and permissions are read again after this many ticks.
pub const SLOW_TTL_TICKS: u64 = 100;
/// The same while a player has no groups.
pub const SHORT_SLOW_TTL_TICKS: u64 = 20;
/// The default cap on SDK sends per pass; the rest follows in the next pass.
pub const DEFAULT_MAX_SENDS: usize = 2000;

/// What an entry of the list looked like when it was last sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryView {
    /// The rendered MiniMessage text.
    pub text: String,
    pub order: i32,
    pub latency: i32,
    /// The skin properties JSON, if any.
    pub skin: Option<String>,
}

/// What was last sent to (and for) one player.
#[derive(Clone, Debug, Default)]
pub struct PlayerCache {
    pub header: Option<String>,
    pub footer: Option<String>,
    /// The list name last set for the player (`None`: never set).
    pub list_name: Option<String>,
    /// The sort order last set (the server starts at 0).
    pub order: i32,
    /// The per-viewer fake entries this player sees, by entry id.
    pub entries: HashMap<String, EntryView>,
    /// The players unlisted for this viewer.
    pub unlisted: HashSet<u128>,
    /// The name of the profile used at the last pass.
    pub profile: Option<String>,
}

/// A preview of another profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub profile: String,
    pub until_ms: i64,
}

/// A bounded cache of parsed texts keyed by their MiniMessage source.
#[derive(Debug)]
pub struct TextCache {
    map: Mutex<HashMap<String, Text>>,
    cap: usize,
}

impl TextCache {
    pub fn new(cap: usize) -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            cap: cap.max(1),
        }
    }

    /// The parsed text of `mini` (parsed once while it stays in the cache).
    pub fn get(&self, mini: &str) -> Text {
        let mut map = lock(&self.map);
        if let Some(t) = map.get(mini) {
            return t.clone();
        }
        let text = Text::mini(mini);
        if map.len() >= self.cap {
            map.clear();
        }
        map.insert(mini.to_string(), text.clone());
        text
    }

    pub fn len(&self) -> usize {
        lock(&self.map).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        lock(&self.map).clear();
    }
}

/// Decides when an error of some kind may be logged again.
#[derive(Debug, Default)]
pub struct ErrorLog {
    last: Mutex<HashMap<String, i64>>,
}

impl ErrorLog {
    /// `true` when `kind` was not logged in the last minute (and records it now).
    pub fn should_log(&self, kind: &str, now_ms: i64) -> bool {
        let mut last = lock(&self.last);
        if let Some(at) = last.get(kind)
            && now_ms.saturating_sub(*at) < ERROR_LOG_INTERVAL_MS
            && now_ms >= *at
        {
            return false;
        }
        if last.len() >= 64 && !last.contains_key(kind) {
            last.clear();
        }
        last.insert(kind.to_string(), now_ms);
        true
    }
}

/// Packets sent and avoided, and how long passes take.
#[derive(Debug, Default)]
pub struct Counters {
    pub sent: AtomicU64,
    pub skipped: AtomicU64,
    /// A moving average of the pass time in microseconds.
    pub pass_micros: AtomicU64,
    pub passes: AtomicU64,
}

impl Counters {
    pub fn record_pass(&self, micros: u64) {
        let old = self.pass_micros.load(Ordering::Relaxed);
        let new = if self.passes.fetch_add(1, Ordering::Relaxed) == 0 {
            micros
        } else {
            (old * 7 + micros) / 8
        };
        self.pass_micros.store(new, Ordering::Relaxed);
    }
}

/// Everything the handlers, the pass and the commands share.
pub struct Core {
    config: RwLock<Arc<Config>>,
    /// What was last sent, by player.
    pub sent: Mutex<HashMap<u128, PlayerCache>>,
    /// Groups, prefix, suffix and permissions with the tick they were read at.
    pub slow: Mutex<HashMap<u128, (Slow, u64)>>,
    /// The custom entries shown to everyone, as last sent.
    pub global_entries: Mutex<HashMap<String, EntryView>>,
    disabled: Mutex<HashSet<u128>>,
    previews: Mutex<HashMap<u128, Preview>>,
    dirty: Mutex<HashSet<u128>>,
    dirty_all: AtomicBool,
    resend: Mutex<HashSet<u128>>,
    left: Mutex<HashSet<u128>>,
    pub texts: TextCache,
    pub skins: Arc<SkinStore>,
    pub worlds: Arc<WorldNames>,
    pub errors: ErrorLog,
    pub counters: Counters,
    /// The running pass task.
    pub task: Mutex<Option<TaskId>>,
    /// The period of the running task.
    pub task_ticks: AtomicU32,
    /// A first render for joiners is already scheduled.
    pub join_pending: AtomicBool,
    /// A render after a world, respawn or game mode change is already scheduled.
    pub change_pending: AtomicBool,
    /// Where the next pass starts in the player list (after a capped pass).
    pub cursor: AtomicUsize,
    pub max_sends: AtomicUsize,
    /// Online players at the last pass.
    pub online: AtomicUsize,
    pub placeholders_seen: AtomicBool,
    pub groups_seen: AtomicBool,
    /// Ticks to use when the server gives none.
    pub fallback_tick: AtomicU64,
}

impl Core {
    pub fn new(config: Config) -> Self {
        Self {
            config: RwLock::new(Arc::new(config)),
            sent: Mutex::default(),
            slow: Mutex::default(),
            global_entries: Mutex::default(),
            disabled: Mutex::default(),
            previews: Mutex::default(),
            dirty: Mutex::default(),
            dirty_all: AtomicBool::new(false),
            resend: Mutex::default(),
            left: Mutex::default(),
            texts: TextCache::new(TEXT_CACHE_CAP),
            skins: Arc::new(SkinStore::new()),
            worlds: Arc::new(WorldNames::new()),
            errors: ErrorLog::default(),
            counters: Counters::default(),
            task: Mutex::new(None),
            task_ticks: AtomicU32::new(0),
            join_pending: AtomicBool::new(false),
            change_pending: AtomicBool::new(false),
            cursor: AtomicUsize::new(0),
            max_sends: AtomicUsize::new(DEFAULT_MAX_SENDS),
            online: AtomicUsize::new(0),
            placeholders_seen: AtomicBool::new(false),
            groups_seen: AtomicBool::new(false),
            fallback_tick: AtomicU64::new(0),
        }
    }

    /// The current settings (a cheap clone of an `Arc`).
    pub fn config(&self) -> Arc<Config> {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Swaps the settings; the next pass renders everything again and drops what is stale.
    pub fn apply_config(&self, config: Config) {
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(config);
        self.texts.clear();
        self.worlds.clear_guesses();
        self.mark_dirty_all();
    }

    /// Re-reads the facts of a player at the next pass.
    pub fn mark_dirty(&self, player: u128) {
        lock(&self.dirty).insert(player);
    }

    /// Re-reads the facts of everybody at the next pass.
    pub fn mark_dirty_all(&self) {
        self.dirty_all.store(true, Ordering::Relaxed);
    }

    /// Takes the dirty marks: `(everybody, single players)`.
    pub fn take_dirty(&self) -> (bool, HashSet<u128>) {
        (
            self.dirty_all.swap(false, Ordering::Relaxed),
            std::mem::take(&mut *lock(&self.dirty)),
        )
    }

    /// Sends header and footer to a player again at the next pass (world change, respawn).
    pub fn mark_resend(&self, player: u128) {
        lock(&self.resend).insert(player);
        self.mark_dirty(player);
    }

    pub fn take_resend(&self) -> HashSet<u128> {
        std::mem::take(&mut *lock(&self.resend))
    }

    /// A player joined: it starts with nothing sent.
    pub fn joined(&self, player: u128) {
        lock(&self.left).remove(&player);
        lock(&self.sent).remove(&player);
        lock(&self.slow).remove(&player);
        self.mark_dirty(player);
    }

    /// A player left: everything about it is dropped.
    pub fn forget(&self, player: u128) {
        lock(&self.sent).remove(&player);
        lock(&self.slow).remove(&player);
        lock(&self.previews).remove(&player);
        lock(&self.disabled).remove(&player);
        lock(&self.dirty).remove(&player);
        lock(&self.resend).remove(&player);
        lock(&self.left).insert(player);
    }

    /// Whether the player left since the pass began (its cache must not come back).
    pub fn has_left(&self, player: u128) -> bool {
        lock(&self.left).contains(&player)
    }

    /// Starts a pass: forgets who left before it.
    pub fn begin_pass(&self) {
        lock(&self.left).clear();
    }

    pub fn is_disabled(&self, player: u128) -> bool {
        lock(&self.disabled).contains(&player)
    }

    pub fn disabled_count(&self) -> usize {
        lock(&self.disabled).len()
    }

    /// Flips the tab list of a player; `true` = on.
    pub fn toggle_player(&self, player: u128) -> bool {
        let on = {
            let mut d = lock(&self.disabled);
            if d.remove(&player) {
                true
            } else {
                d.insert(player);
                false
            }
        };
        self.mark_resend(player);
        on
    }

    /// Shows `player` another profile until `now_ms + seconds`.
    pub fn set_preview(
        &self,
        player: u128,
        profile: &str,
        seconds: u32,
        now_ms: i64,
    ) -> Result<(), String> {
        let cfg = self.config();
        let Some(found) = cfg
            .tab
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(profile))
        else {
            return Err(format!("unknown profile `{profile}`"));
        };
        let seconds = seconds.clamp(1, MAX_PREVIEW_SECONDS);
        lock(&self.previews).insert(
            player,
            Preview {
                profile: found.name.clone(),
                until_ms: now_ms.saturating_add(i64::from(seconds) * 1000),
            },
        );
        self.mark_dirty(player);
        Ok(())
    }

    /// The profile name of a running preview; an expired one is dropped (and the player is
    /// marked dirty so the normal tab comes back).
    pub fn active_preview(&self, player: u128, now_ms: i64) -> Option<String> {
        let mut previews = lock(&self.previews);
        match previews.get(&player) {
            Some(p) if now_ms < p.until_ms => Some(p.profile.clone()),
            Some(_) => {
                previews.remove(&player);
                None
            }
            None => None,
        }
    }

    pub fn preview_count(&self) -> usize {
        lock(&self.previews).len()
    }

    /// The profile name a player saw at the last pass.
    pub fn profile_of(&self, player: u128) -> Option<String> {
        lock(&self.sent)
            .get(&player)
            .and_then(|c| c.profile.clone())
    }

    pub fn info(&self) -> Info {
        let cfg = self.config();
        Info {
            version: env!("CARGO_PKG_VERSION").to_string(),
            profiles: cfg.tab.len(),
            animations: cfg.animations.len(),
            entries: cfg.entries.len(),
            update_ticks: cfg.general.update_ticks,
            online: self.online.load(Ordering::Relaxed),
            disabled: self.disabled_count(),
            placeholders: cfg.general.placeholders,
            groups_provider: if self.groups_seen.load(Ordering::Relaxed) {
                "active".to_string()
            } else {
                String::new()
            },
            placeholder_provider: self.placeholders_seen.load(Ordering::Relaxed),
            pass_micros: self.counters.pass_micros.load(Ordering::Relaxed),
            skipped: self.counters.skipped.load(Ordering::Relaxed),
            sent: self.counters.sent.load(Ordering::Relaxed),
        }
    }
}

/// The plugin type. Cheap to clone the core out of for tasks.
pub struct Tab {
    pub core: Arc<Core>,
}

impl Tab {
    pub fn new(config: Config) -> Self {
        Self {
            core: Arc::new(Core::new(config)),
        }
    }
}

impl Control for Tab {
    fn reload(&self) -> Result<ReloadReport, Vec<String>> {
        crate::lifecycle::reload(&self.core)
    }

    fn refresh_all(&self) {
        self.core.mark_dirty_all();
    }

    fn toggle(&self, player: Uuid) -> bool {
        self.core.toggle_player(player.to_u128())
    }

    fn preview(&self, player: Uuid, profile: &str, seconds: u32) -> Result<(), String> {
        self.core
            .set_preview(player.to_u128(), profile, seconds, unix_ms())
    }

    fn profile_of(&self, player: Uuid) -> Option<String> {
        self.core.profile_of(player.to_u128())
    }

    fn profile_names(&self) -> Vec<String> {
        self.core
            .config()
            .tab
            .iter()
            .map(|t| t.name.clone())
            .collect()
    }

    fn animation_names(&self) -> Vec<String> {
        self.core.config().animations.keys().cloned().collect()
    }

    fn info(&self) -> Info {
        self.core.info()
    }

    fn language(&self) -> String {
        self.core.config().general.language.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AnimationDef, Profile};

    fn cfg_with_tabs(names: &[&str]) -> Config {
        Config {
            tab: names
                .iter()
                .map(|n| Profile {
                    name: (*n).to_string(),
                    ..Profile::default()
                })
                .collect(),
            ..Config::default()
        }
    }

    #[test]
    fn text_cache_parses_once_and_returns_equal_texts() {
        let c = TextCache::new(8);
        let a = c.get("<red>hi");
        let b = c.get("<red>hi");
        assert_eq!(a, b);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn text_cache_is_bounded() {
        let c = TextCache::new(4);
        for i in 0..100 {
            let _ = c.get(&format!("<red>{i}"));
            assert!(c.len() <= 4);
        }
        assert!(!c.is_empty());
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn text_cache_survives_odd_input() {
        let c = TextCache::new(0);
        for s in ["", "<", "<<<>>>", "\u{0}", "&", "<gradient:", "\u{1F600}"] {
            let _ = c.get(s);
        }
        assert!(c.len() <= 1);
    }

    #[test]
    fn error_log_allows_one_message_per_minute_per_kind() {
        let e = ErrorLog::default();
        assert!(e.should_log("a", 1000));
        assert!(!e.should_log("a", 1001));
        assert!(!e.should_log("a", 1000 + ERROR_LOG_INTERVAL_MS - 1));
        assert!(e.should_log("b", 1002));
        assert!(e.should_log("a", 1000 + ERROR_LOG_INTERVAL_MS));
    }

    #[test]
    fn error_log_handles_a_clock_that_goes_back_and_many_kinds() {
        let e = ErrorLog::default();
        assert!(e.should_log("a", 5000));
        assert!(e.should_log("a", 10));
        for i in 0..200 {
            let _ = e.should_log(&format!("k{i}"), 1);
        }
        assert!(lock(&e.last).len() <= 65);
    }

    #[test]
    fn counters_average_the_pass_time() {
        let c = Counters::default();
        c.record_pass(800);
        assert_eq!(c.pass_micros.load(Ordering::Relaxed), 800);
        c.record_pass(0);
        assert_eq!(c.pass_micros.load(Ordering::Relaxed), 700);
    }

    #[test]
    fn preview_runs_until_it_expires() {
        let core = Core::new(cfg_with_tabs(&["Lobby", "Staff"]));
        assert!(core.set_preview(1, "staff", 10, 1000).is_ok());
        assert_eq!(core.active_preview(1, 1000).as_deref(), Some("Staff"));
        assert_eq!(core.active_preview(1, 10_999).as_deref(), Some("Staff"));
        assert_eq!(core.active_preview(1, 11_000), None);
        assert_eq!(core.preview_count(), 0, "an expired preview is dropped");
    }

    #[test]
    fn preview_of_an_unknown_profile_is_an_error() {
        let core = Core::new(cfg_with_tabs(&["Lobby"]));
        assert!(core.set_preview(1, "nope", 10, 0).is_err());
        assert_eq!(core.preview_count(), 0);
    }

    #[test]
    fn preview_seconds_are_clamped_and_never_overflow() {
        let core = Core::new(cfg_with_tabs(&["A"]));
        assert!(core.set_preview(1, "a", 0, 0).is_ok());
        assert!(core.active_preview(1, 500).is_some());
        assert!(core.set_preview(2, "a", u32::MAX, i64::MAX).is_ok());
        assert!(core.active_preview(2, 0).is_some());
    }

    #[test]
    fn toggle_flips_and_marks_the_player() {
        let core = Core::new(Config::default());
        assert!(!core.toggle_player(7));
        assert!(core.is_disabled(7));
        assert_eq!(core.disabled_count(), 1);
        assert!(core.toggle_player(7));
        assert!(!core.is_disabled(7));
        let (all, dirty) = core.take_dirty();
        assert!(!all);
        assert!(dirty.contains(&7));
        assert!(core.take_resend().contains(&7));
    }

    #[test]
    fn dirty_marks_are_taken_once() {
        let core = Core::new(Config::default());
        core.mark_dirty(1);
        core.mark_dirty_all();
        let (all, d) = core.take_dirty();
        assert!(all);
        assert_eq!(d.len(), 1);
        let (all, d) = core.take_dirty();
        assert!(!all);
        assert!(d.is_empty());
    }

    #[test]
    fn forget_drops_everything_about_a_player() {
        let core = Core::new(cfg_with_tabs(&["A"]));
        lock(&core.sent).insert(5, PlayerCache::default());
        lock(&core.slow).insert(5, (Slow::default(), 0));
        let _ = core.set_preview(5, "A", 5, 0);
        core.toggle_player(5);
        core.forget(5);
        assert!(lock(&core.sent).is_empty());
        assert!(lock(&core.slow).is_empty());
        assert_eq!(core.preview_count(), 0);
        assert!(!core.is_disabled(5));
        assert!(core.has_left(5));
        core.joined(5);
        assert!(!core.has_left(5));
    }

    #[test]
    fn begin_pass_forgets_old_leavers() {
        let core = Core::new(Config::default());
        core.forget(3);
        core.begin_pass();
        assert!(!core.has_left(3));
    }

    #[test]
    fn apply_config_swaps_and_clears_caches() {
        let core = Core::new(Config::default());
        let _ = core.texts.get("<red>x");
        core.worlds.resolve((1, 0), &|| vec![], &|_| None);
        core.apply_config(cfg_with_tabs(&["New"]));
        assert_eq!(core.config().tab.len(), 1);
        assert!(core.texts.is_empty());
        assert!(core.worlds.is_empty(), "guesses are cleared");
        assert!(core.take_dirty().0);
    }

    #[test]
    fn profile_of_reads_the_last_pass() {
        let core = Core::new(Config::default());
        assert_eq!(core.profile_of(1), None);
        lock(&core.sent).insert(
            1,
            PlayerCache {
                profile: Some("Lobby".into()),
                ..PlayerCache::default()
            },
        );
        assert_eq!(core.profile_of(1).as_deref(), Some("Lobby"));
    }

    #[test]
    fn info_reports_the_config_and_counters() {
        let mut cfg = cfg_with_tabs(&["A", "B"]);
        cfg.animations.insert("x".into(), AnimationDef::default());
        let core = Core::new(cfg);
        core.counters.sent.store(9, Ordering::Relaxed);
        core.counters.skipped.store(4, Ordering::Relaxed);
        core.toggle_player(1);
        let info = core.info();
        assert_eq!(info.profiles, 2);
        assert_eq!(info.animations, 1);
        assert_eq!(info.sent, 9);
        assert_eq!(info.skipped, 4);
        assert_eq!(info.disabled, 1);
        assert!(!info.version.is_empty());
        assert!(!info.placeholder_provider);
    }

    #[test]
    fn tab_implements_control_over_the_core() {
        let tab = Tab::new(cfg_with_tabs(&["A", "B"]));
        let id = Uuid::from_u128(77);
        assert_eq!(tab.profile_names(), ["A", "B"]);
        assert!(tab.animation_names().is_empty());
        assert_eq!(tab.language(), "en");
        assert!(!tab.toggle(id));
        assert!(tab.toggle(id));
        assert!(tab.preview(id, "b", 5,).is_ok());
        assert!(tab.preview(id, "zzz", 5).is_err());
        tab.refresh_all();
        assert!(tab.core.take_dirty().0);
        assert_eq!(Control::profile_of(&tab, id), None);
        assert_eq!(Control::info(&tab).profiles, 2);
    }
}
