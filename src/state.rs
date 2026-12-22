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
use soulshale_plugin::services::{self, Contract, ProviderInfo};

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
/// The most host entries queued for removal.
const MAX_ORPHANS: usize = 8192;
/// The most single-player marks (dirty, resend, left) kept between two passes; past it the marks
/// of everybody are used instead.
const MAX_MARKS: usize = 65_536;
/// The default cap on SDK sends per pass; the rest follows in the next pass.
pub const DEFAULT_MAX_SENDS: usize = 2000;

/// The UUID of the host entry shared by all viewers of an entry id.
pub fn shared_uuid(id: &str) -> u128 {
    u128::from_be_bytes(crate::select::fake_identity(id).1)
}

/// The UUID of an entry that only one viewer sees (its text depends on the viewer).
pub fn exclusive_uuid(id: &str, viewer: u128) -> u128 {
    u128::from_be_bytes(crate::select::fake_identity(&format!("{id}\u{1}{viewer:032x}")).1)
}

fn unsupported_bit(kind: &str) -> u32 {
    match kind {
        "set_list_name" => 1,
        "set_list_order" => 2,
        "list_player" => 4,
        "entry" => 8,
        _ => 16,
    }
}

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
    /// The entries of `entries` that have a UUID of their own for this viewer (their text
    /// depends on the viewer), by entry id.
    pub exclusive: HashMap<String, u128>,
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
    /// How many texts were parsed (cache misses) so far.
    parses: AtomicUsize,
}

impl TextCache {
    pub fn new(cap: usize) -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            cap: cap.max(1),
            parses: AtomicUsize::new(0),
        }
    }

    /// The parsed text of `mini` (parsed once while it stays in the cache).
    pub fn get(&self, mini: &str) -> Text {
        let mut map = lock(&self.map);
        if let Some(t) = map.get(mini) {
            return t.clone();
        }
        let text = Text::mini(mini);
        self.parses.fetch_add(1, Ordering::Relaxed);
        if map.len() >= self.cap {
            map.clear();
        }
        map.insert(mini.to_string(), text.clone());
        text
    }

    /// How many texts were parsed so far (every miss of [`TextCache::get`]).
    pub fn parses(&self) -> usize {
        self.parses.load(Ordering::Relaxed)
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
            (old.saturating_mul(7).saturating_add(micros)) / 8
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
    /// The client language of each online player (for `language = "auto"`).
    pub locales: crate::locale::LocaleStore,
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
    /// Set by `disable`, cleared by `enable`: a stopped plugin renders nothing.
    pub stopped: AtomicBool,
    /// A pass is running (passes never overlap).
    pub running: AtomicBool,
    /// UUIDs of entries to remove for everybody at the next pass (viewers that left, entries
    /// that vanished from the config).
    orphans: Mutex<Vec<u128>>,
    /// The view last sent for each shared per-viewer entry (one host entry for all viewers).
    pub shared_entries: Mutex<HashMap<String, EntryView>>,
    /// Bits of the writes the server does not support (see `unsupported_bit`).
    unsupported: AtomicU32,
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
            locales: crate::locale::LocaleStore::new(),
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
            stopped: AtomicBool::new(false),
            running: AtomicBool::new(false),
            orphans: Mutex::default(),
            shared_entries: Mutex::default(),
            unsupported: AtomicU32::new(0),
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
        let new = Arc::new(config);
        let old = std::mem::replace(
            &mut *self.config.write().unwrap_or_else(|e| e.into_inner()),
            new.clone(),
        );
        // Entries that are gone from the file: their host entries (shared by all viewers) are
        // removed for everybody, which also frees their handles.
        {
            let kept: HashSet<&str> = new.entries.iter().map(|e| e.id.as_str()).collect();
            let mut orphans = lock(&self.orphans);
            for e in old.entries.iter().filter(|e| !kept.contains(e.id.as_str())) {
                let uuid = shared_uuid(&e.id);
                if !orphans.contains(&uuid) && orphans.len() < MAX_ORPHANS {
                    orphans.push(uuid);
                }
            }
            lock(&self.shared_entries).retain(|id, _| kept.contains(id.as_str()));
        }
        let names: HashSet<String> = new
            .entries
            .iter()
            .filter(|e| !e.skin.is_empty())
            .map(|e| e.skin.to_ascii_lowercase())
            .collect();
        self.skins.retain(&names);
        self.texts.clear();
        self.worlds.clear_guesses();
        self.mark_dirty_all();
    }

    /// Re-reads the facts of a player at the next pass.
    pub fn mark_dirty(&self, player: u128) {
        // A stopped plugin renders nothing (and `enable` marks everybody again).
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let mut dirty = lock(&self.dirty);
        if dirty.len() >= MAX_MARKS {
            dirty.clear();
            self.dirty_all.store(true, Ordering::Relaxed);
        }
        dirty.insert(player);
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
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        {
            let mut resend = lock(&self.resend);
            if resend.len() >= MAX_MARKS {
                resend.clear();
            }
            resend.insert(player);
        }
        self.mark_dirty(player);
    }

    pub fn take_resend(&self) -> HashSet<u128> {
        std::mem::take(&mut *lock(&self.resend))
    }

    /// A player joined: it starts with nothing sent. A pass that is running must not put back
    /// what it holds of an earlier session of the same player.
    pub fn joined(&self, player: u128) {
        self.note_churn(player);
        // A toggle or preview that raced the leave must not follow into the new session.
        lock(&self.disabled).remove(&player);
        lock(&self.previews).remove(&player);
        lock(&self.sent).remove(&player);
        lock(&self.slow).remove(&player);
        self.mark_dirty(player);
    }

    /// A player left: everything about it is dropped (and the host entries only it had are
    /// removed at the next pass).
    pub fn forget(&self, player: u128) {
        if let Some(cache) = lock(&self.sent).remove(&player) {
            self.add_orphans(cache.exclusive.values().copied());
        }
        lock(&self.slow).remove(&player);
        lock(&self.previews).remove(&player);
        self.locales.remove(player);
        lock(&self.disabled).remove(&player);
        lock(&self.dirty).remove(&player);
        lock(&self.resend).remove(&player);
        self.note_churn(player);
    }

    /// Remembers that the player joined or left (for a pass that runs right now). Nothing is
    /// kept while no pass runs.
    fn note_churn(&self, player: u128) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let mut left = lock(&self.left);
        if left.len() < MAX_MARKS {
            left.insert(player);
        }
    }

    /// Queues host entries to be removed for everybody at the next pass.
    pub fn add_orphans(&self, uuids: impl IntoIterator<Item = u128>) {
        let mut orphans = lock(&self.orphans);
        for u in uuids {
            if orphans.len() >= MAX_ORPHANS {
                break;
            }
            orphans.push(u);
        }
    }

    pub fn take_orphans(&self) -> Vec<u128> {
        std::mem::take(&mut *lock(&self.orphans))
    }

    /// Whether the player left or joined since the pass began (its cache must not come back).
    pub fn has_left(&self, player: u128) -> bool {
        lock(&self.left).contains(&player)
    }

    /// Starts a pass: forgets who left before it.
    pub fn begin_pass(&self) {
        lock(&self.left).clear();
    }

    /// The players that left or joined since the pass began.
    pub fn churned(&self) -> Vec<u128> {
        lock(&self.left).iter().copied().collect()
    }

    /// Whether the server refused a kind of write as unsupported (it is not tried again).
    pub fn is_unsupported(&self, kind: &str) -> bool {
        self.unsupported.load(Ordering::Relaxed) & unsupported_bit(kind) != 0
    }

    pub fn set_unsupported(&self, kind: &str) {
        self.unsupported
            .fetch_or(unsupported_bit(kind), Ordering::Relaxed);
    }

    /// Drops previews that ran out.
    pub fn sweep_previews(&self, now_ms: i64) {
        lock(&self.previews).retain(|_, p| now_ms < p.until_ms);
    }

    /// Puts resend marks back (a capped pass did not serve the player).
    pub fn restore_resend(&self, players: impl IntoIterator<Item = u128>) {
        lock(&self.resend).extend(players);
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
            // A preview that would last longer than the longest possible one belongs to a clock
            // that jumped back: it is over.
            Some(p)
                if now_ms < p.until_ms
                    && p.until_ms.saturating_sub(now_ms)
                        <= i64::from(MAX_PREVIEW_SECONDS) * 1000 =>
            {
                Some(p.profile.clone())
            }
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

    /// The names of the installed placeholder providers, comma separated (empty: none).
    pub fn placeholder_providers(&self) -> String {
        describe_providers(&providers(Contract::Placeholders))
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
            groups_provider: describe_providers(&providers(Contract::Groups)),
            placeholder_provider: !providers(Contract::Placeholders).is_empty(),
            pass_micros: self.counters.pass_micros.load(Ordering::Relaxed),
            skipped: self.counters.skipped.load(Ordering::Relaxed),
            sent: self.counters.sent.load(Ordering::Relaxed),
            language: cfg.general.language.clone(),
            fallback_language: cfg.general.fallback_language.clone(),
            detected_language: None,
            sort_by: cfg.sorting.by.trim().to_string(),
        }
    }
}

/// The providers of a contract (none when the host cannot be asked).
fn providers(of: Contract) -> Vec<ProviderInfo> {
    services::providers(of).unwrap_or_default()
}

/// `name (plugin)` of each provider, or just the plugin when it has no name, comma separated.
pub fn describe_providers(list: &[ProviderInfo]) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in list {
        let text = match (p.name.is_empty(), p.plugin.is_empty()) {
            (false, false) if p.name != p.plugin => format!("{} ({})", p.name, p.plugin),
            (false, _) => p.name.clone(),
            (true, _) => p.plugin.clone(),
        };
        if !text.is_empty() && !out.contains(&text) {
            out.push(text);
        }
    }
    out.join(", ")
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

    fn language_for(&self, player: Option<Uuid>) -> String {
        let cfg = self.core.config();
        let locale = player.and_then(|p| self.core.locales.get(p.to_u128()));
        crate::locale::resolve(
            &cfg.general.language,
            &cfg.general.fallback_language,
            locale.as_deref(),
        )
    }

    fn detected_language(&self, player: Uuid) -> Option<String> {
        let locale = self.core.locales.get(player.to_u128());
        crate::locale::detect(locale.as_deref()).map(str::to_owned)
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
        assert!(core.set_preview(2, "a", u32::MAX, 0).is_ok());
        assert!(core.active_preview(2, 0).is_some());
        assert!(core.set_preview(3, "a", u32::MAX, i64::MAX).is_ok());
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
        core.begin_pass();
        core.joined(5);
        assert!(core.has_left(5), "a join during a pass counts as churn");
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
    fn a_leaver_queues_its_exclusive_host_entries_once() {
        let core = Core::new(Config::default());
        let mut cache = PlayerCache::default();
        cache.entries.insert(
            "x".into(),
            EntryView {
                text: String::new(),
                order: 0,
                latency: 0,
                skin: None,
            },
        );
        cache.exclusive.insert("x".into(), 77);
        lock(&core.sent).insert(5, cache);
        core.forget(5);
        assert_eq!(core.take_orphans(), vec![77]);
        core.forget(5);
        assert!(core.take_orphans().is_empty());
    }

    #[test]
    fn orphans_are_bounded() {
        let core = Core::new(Config::default());
        core.add_orphans(0..(MAX_ORPHANS as u128 + 100));
        assert_eq!(core.take_orphans().len(), MAX_ORPHANS);
    }

    #[test]
    fn a_config_swap_queues_entries_that_left_the_file_and_trims_skins() {
        let core = Core::new(
            crate::model::parse(
                "[[entries]]\nid = \"a\"\nskin = \"Notch\"\n[[entries]]\nid = \"b\"\n",
            )
            .expect("parses"),
        );
        core.skins.set_ready("notch", "[]".into());
        core.skins.set_ready("gone", "[]".into());
        lock(&core.shared_entries).insert(
            "b".into(),
            EntryView {
                text: String::new(),
                order: 0,
                latency: 0,
                skin: None,
            },
        );
        core.apply_config(
            crate::model::parse("[[entries]]\nid = \"a\"\nskin = \"Notch\"\n").expect("parses"),
        );
        assert_eq!(core.take_orphans(), vec![shared_uuid("b")]);
        assert_eq!(core.skins.len(), 1, "only the skin still in the file stays");
        assert!(lock(&core.shared_entries).is_empty());
    }

    #[test]
    fn exclusive_uuids_differ_per_viewer_and_from_the_shared_one() {
        let a = exclusive_uuid("x", 1);
        assert_ne!(a, exclusive_uuid("x", 2));
        assert_ne!(a, exclusive_uuid("y", 1));
        assert_ne!(a, shared_uuid("x"));
        assert_eq!(a, exclusive_uuid("x", 1));
    }

    #[test]
    fn previews_are_swept_by_time() {
        let core = Core::new(cfg_with_tabs(&["A"]));
        core.set_preview(1, "a", 1, 0).expect("known");
        core.set_preview(2, "a", 100, 0).expect("known");
        core.sweep_previews(5_000);
        assert_eq!(core.preview_count(), 1);
    }

    #[test]
    fn unsupported_kinds_are_remembered_one_by_one() {
        let core = Core::new(Config::default());
        assert!(!core.is_unsupported("set_list_name"));
        core.set_unsupported("set_list_name");
        assert!(core.is_unsupported("set_list_name"));
        assert!(!core.is_unsupported("set_list_order"));
        assert!(!core.is_unsupported("entry"));
    }

    #[test]
    fn provider_names_are_listed_without_duplicates() {
        use soulshale_plugin::services::ServicePriority;
        let p = |plugin: &str, name: &str| ProviderInfo {
            plugin: plugin.into(),
            priority: ServicePriority::Normal,
            name: name.into(),
        };
        assert_eq!(describe_providers(&[]), "");
        assert_eq!(
            describe_providers(&[p("soulshale-perms", "")]),
            "soulshale-perms"
        );
        assert_eq!(
            describe_providers(&[
                p("soulshale-placeholders", "player"),
                p("x", "x"),
                p("x", "x")
            ]),
            "player (soulshale-placeholders), x"
        );
        assert_eq!(describe_providers(&[p("", "")]), "");
    }

    #[test]
    fn info_without_a_host_has_no_providers() {
        let core = Core::new(Config::default());
        let info = core.info();
        assert_eq!(info.groups_provider, "");
        assert!(!info.placeholder_provider);
        assert_eq!(core.placeholder_providers(), "");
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
