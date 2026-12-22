//! The render pass: reads the players, renders their tab lists and sends only what changed.
//!
//! The pass talks to the server through two traits, [`Source`] (reads) and [`Sink`] (writes), so
//! all of its decisions are unit tested with recording fakes. [`SdkSink`] is the real sink.
//!
//! What is compared before anything is sent, per player: the rendered header and footer, the
//! list name, the sort order, the set of unlisted players and every custom entry. A pass over
//! unchanged state sends nothing.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use soulshale_plugin::abi::Uuid;
use soulshale_plugin::{ErrorCode, OfflinePlayer, Player, PlayerView, TabEntry, Text, scheduler};

use crate::facts::{
    PlayerResolver, Prepared, ServerNumbers, Skin, SkinStore, Slow, Source, assemble,
    extract_properties, neutral_facts,
};
use crate::model::{Config, CustomEntry, Profile, SortMode};
use crate::select;
use crate::state::{
    Core, EntryView, PlayerCache, SHORT_SLOW_TTL_TICKS, SLOW_TTL_TICKS, lock, unix_ms,
};
use crate::template::{self, Facts};

/// A failed write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// The player (or entry) is not there (any more).
    NotFound,
    Other(String),
}

/// A fake player line, ready to send.
#[derive(Clone, Debug, PartialEq)]
pub struct EntrySpec {
    pub uuid: u128,
    /// The fake profile name (1 to 16 characters).
    pub name: String,
    pub text: Text,
    pub order: i32,
    pub latency: i32,
    /// The skin properties JSON.
    pub properties: Option<String>,
}

pub type SinkResult = Result<(), SinkError>;

/// Every SDK call that writes to the tab list.
pub trait Sink {
    fn tab_list(&self, player: u128, header: &Text, footer: &Text) -> SinkResult;
    fn set_list_name(&self, player: u128, name: &Text) -> SinkResult;
    fn set_list_order(&self, player: u128, order: i32) -> SinkResult;
    /// Lists or unlists `target` for `viewer`.
    fn list_player(&self, viewer: u128, target: u128, listed: bool) -> SinkResult;
    fn entry_everyone(&self, entry: &EntrySpec) -> SinkResult;
    fn entry_viewer(&self, viewer: u128, entry: &EntrySpec) -> SinkResult;
    fn remove_everyone(&self, uuid: u128) -> SinkResult;
    fn remove_viewer(&self, viewer: u128, uuid: u128) -> SinkResult;
    /// Starts a background skin lookup for a player name; the result lands in the skin store.
    fn request_skin(&self, name: &str);
    fn warn(&self, message: &str);
}

/// What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassReport {
    pub players: usize,
    pub sent: usize,
    pub skipped: usize,
    /// `false` when the send cap stopped the pass; the rest follows in the next one.
    pub complete: bool,
    pub micros: u64,
}

enum Outcome {
    Done,
    Gone,
    Failed,
}

struct Run<'a> {
    core: &'a Core,
    cfg: &'a Config,
    src: &'a dyn Source,
    sink: &'a dyn Sink,
    now: i64,
    tick: u64,
    sent: usize,
    skipped: usize,
    max: usize,
    truncated: bool,
    default_tab: &'a Option<Profile>,
    hidden: Vec<u128>,
    hidden_set: HashSet<u128>,
    online: HashSet<u128>,
}

fn render_lines(
    cfg: &Config,
    lines: &[String],
    facts: &Facts,
    tick: u64,
    r: &dyn template::Resolver,
) -> String {
    lines
        .iter()
        .map(|l| template::render(cfg, l, facts, tick, r))
        .collect::<Vec<_>>()
        .join("\n")
}

fn uuid_of(id: &str) -> (String, u128) {
    let (name, bytes) = select::fake_identity(id);
    (name, u128::from_be_bytes(bytes))
}

impl Run<'_> {
    fn call(&mut self, kind: &str, result: SinkResult) -> Outcome {
        match result {
            Ok(()) => {
                self.sent += 1;
                Outcome::Done
            }
            Err(SinkError::NotFound) => Outcome::Gone,
            Err(SinkError::Other(message)) => {
                if self.core.errors.should_log(kind, self.now) {
                    self.sink.warn(&format!("{kind} failed: {message}"));
                }
                Outcome::Failed
            }
        }
    }

    fn over_budget(&mut self) -> bool {
        if self.sent >= self.max {
            self.truncated = true;
            true
        } else {
            false
        }
    }

    fn entry_view(&self, e: &CustomEntry, facts: &Facts, player: Option<u128>) -> EntryView {
        let resolver = PlayerResolver {
            source: self.src,
            player,
        };
        let text = template::render(self.cfg, &e.text, facts, self.tick, &resolver);
        let skin = if e.skin.is_empty() {
            None
        } else {
            match self.core.skins.lookup(&e.skin, self.now) {
                Skin::Ready(p) => Some(p),
                Skin::Default => None,
                Skin::Request => {
                    self.sink.request_skin(&e.skin);
                    None
                }
            }
        };
        EntryView {
            text,
            order: e.order,
            latency: e.latency,
            skin,
        }
    }

    fn spec(&self, id: &str, view: &EntryView) -> EntrySpec {
        let (name, uuid) = uuid_of(id);
        let text = if view.text.trim().is_empty() {
            Text::plain(" ")
        } else {
            self.core.texts.get(&view.text)
        };
        EntrySpec {
            uuid,
            name,
            text,
            order: view.order,
            latency: view.latency,
            properties: view.skin.clone(),
        }
    }

    /// The entries that every player sees (no profile conditions).
    fn sync_global(&mut self, srv: &ServerNumbers) {
        let cfg = self.cfg;
        let mut map = std::mem::take(&mut *lock(&self.core.global_entries));
        let facts = neutral_facts(srv, self.now);
        let mut seen: HashSet<&str> = HashSet::new();
        for e in cfg.entries.iter().filter(|e| e.profiles.is_empty()) {
            if !seen.insert(e.id.as_str()) {
                continue;
            }
            let view = self.entry_view(e, &facts, None);
            if map.get(&e.id) == Some(&view) {
                self.skipped += 1;
                continue;
            }
            if self.over_budget() {
                continue;
            }
            let spec = self.spec(&e.id, &view);
            if let Outcome::Done = self.call("entry", self.sink.entry_everyone(&spec)) {
                map.insert(e.id.clone(), view);
            }
        }
        let stale: Vec<String> = map
            .keys()
            .filter(|id| !seen.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            let (_, uuid) = uuid_of(&id);
            let _ = self.call("entry", self.sink.remove_everyone(uuid));
            map.remove(&id);
        }
        *lock(&self.core.global_entries) = map;
    }

    /// Serves one viewer. `false` when the player is gone.
    fn serve(&mut self, cache: &mut PlayerCache, p: &Prepared, resend: bool) -> bool {
        let uuid = p.uuid;
        let sink = self.sink;
        let cfg = self.cfg;
        let default_tab = self.default_tab;
        if resend {
            cache.header = None;
            cache.footer = None;
        }
        let preview = self.core.active_preview(uuid, self.now);
        let profile: Option<&Profile> = preview
            .as_deref()
            .and_then(|n| cfg.tab.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
            .or_else(|| select::pick_profile(cfg, &p.pf))
            .or(default_tab.as_ref());
        cache.profile = profile.map(|pr| pr.name.clone());
        let resolver = PlayerResolver {
            source: self.src,
            player: Some(uuid),
        };

        // Header and footer.
        let (header, footer) = match profile {
            Some(pr) if !self.core.is_disabled(uuid) => (
                render_lines(cfg, &pr.header, &p.tf, self.tick, &resolver),
                render_lines(cfg, &pr.footer, &p.tf, self.tick, &resolver),
            ),
            _ => (String::new(), String::new()),
        };
        if cache.header.as_deref() == Some(header.as_str())
            && cache.footer.as_deref() == Some(footer.as_str())
        {
            self.skipped += 1;
        } else {
            let h = self.core.texts.get(&header);
            let f = self.core.texts.get(&footer);
            match self.call("tab_list", sink.tab_list(uuid, &h, &f)) {
                Outcome::Done => {
                    cache.header = Some(header);
                    cache.footer = Some(footer);
                }
                Outcome::Gone => return false,
                Outcome::Failed => {}
            }
        }

        // The name in the list.
        let fmt = select::name_format(cfg, profile, &p.pf);
        let name = template::render(cfg, fmt, &p.tf, self.tick, &resolver);
        if cache.list_name.as_deref() == Some(name.as_str()) {
            self.skipped += 1;
        } else {
            let text = if name.is_empty() {
                Text::plain("")
            } else {
                self.core.texts.get(&name)
            };
            match self.call("set_list_name", sink.set_list_name(uuid, &text)) {
                Outcome::Done => cache.list_name = Some(name),
                Outcome::Gone => return false,
                Outcome::Failed => {}
            }
        }

        // The place in the list.
        // Without listed groups every player would get the same value: send nothing then.
        let order = if cfg.sorting.mode == SortMode::Groups && cfg.sorting.groups.is_empty() {
            0
        } else {
            select::sort_order(cfg, &p.pf)
        };
        if order == cache.order {
            self.skipped += 1;
        } else {
            match self.call("set_list_order", sink.set_list_order(uuid, order)) {
                Outcome::Done => cache.order = order,
                Outcome::Gone => return false,
                Outcome::Failed => {}
            }
        }

        self.sync_hidden(cache, uuid);
        self.sync_viewer_entries(cache, p, profile);
        true
    }

    /// Unlists hidden players for this viewer and lists them again when they are not hidden.
    fn sync_hidden(&mut self, cache: &mut PlayerCache, viewer: u128) {
        let sink = self.sink;
        let hidden = std::mem::take(&mut self.hidden);
        for h in hidden.iter().copied().filter(|h| *h != viewer) {
            if cache.unlisted.contains(&h) {
                continue;
            }
            if self.over_budget() {
                break;
            }
            if let Outcome::Done = self.call("list_player", sink.list_player(viewer, h, false)) {
                cache.unlisted.insert(h);
            }
        }
        self.hidden = hidden;
        let mut back: Vec<u128> = cache
            .unlisted
            .iter()
            .copied()
            .filter(|h| (!self.hidden_set.contains(h) || *h == viewer) && self.online.contains(h))
            .collect();
        back.sort_unstable();
        for h in back {
            if self.over_budget() {
                break;
            }
            // Gone: the target left in the meantime; either way it is listed again.
            match self.call("list_player", sink.list_player(viewer, h, true)) {
                Outcome::Done | Outcome::Gone => {
                    cache.unlisted.remove(&h);
                }
                Outcome::Failed => {}
            }
        }
        // Players that left while unlisted stay in the set (the host keeps the flag when they
        // join again); only an absurd number of them is cut.
        if cache.unlisted.len() > 1024 {
            let online = &self.online;
            cache.unlisted.retain(|h| online.contains(h));
        }
    }

    /// The entries with profile conditions, sent to this viewer only.
    fn sync_viewer_entries(
        &mut self,
        cache: &mut PlayerCache,
        p: &Prepared,
        profile: Option<&Profile>,
    ) {
        let sink = self.sink;
        let cfg = self.cfg;
        let mut wanted: HashSet<&str> = HashSet::new();
        for e in select::entries_for(cfg, profile)
            .into_iter()
            .filter(|e| !e.profiles.is_empty())
        {
            if !wanted.insert(e.id.as_str()) {
                continue;
            }
            let view = self.entry_view(e, &p.tf, Some(p.uuid));
            if cache.entries.get(&e.id) == Some(&view) {
                self.skipped += 1;
                continue;
            }
            if self.over_budget() {
                continue;
            }
            let spec = self.spec(&e.id, &view);
            if let Outcome::Done = self.call("entry", sink.entry_viewer(p.uuid, &spec)) {
                cache.entries.insert(e.id.clone(), view);
            }
        }
        let stale: Vec<String> = cache
            .entries
            .keys()
            .filter(|id| !wanted.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            if self.over_budget() {
                break;
            }
            let (_, uuid) = uuid_of(&id);
            let _ = self.call("entry", sink.remove_viewer(p.uuid, uuid));
            cache.entries.remove(&id);
        }
    }
}

/// How long read groups, prefix and permissions are kept: briefly while no group was found (the
/// groups provider may not have loaded the player yet, or there is none).
fn slow_ttl(slow: &Slow) -> u64 {
    if slow.groups.is_empty() {
        SHORT_SLOW_TTL_TICKS
    } else {
        SLOW_TTL_TICKS
    }
}

/// One render pass. Cheap when nobody is online.
pub fn run_pass(core: &Core, src: &dyn Source, sink: &dyn Sink, now_ms: i64) -> PassReport {
    let started = Instant::now();
    let mut online = src.online();
    online.sort_unstable();
    online.dedup();
    core.online.store(online.len(), Ordering::Relaxed);
    core.begin_pass();
    if online.is_empty() {
        core.cursor.store(0, Ordering::Relaxed);
        return PassReport {
            complete: true,
            ..PassReport::default()
        };
    }
    let cfg = core.config();
    let online_set: HashSet<u128> = online.iter().copied().collect();
    let srv = match src.stats() {
        Some(s) => s,
        None => {
            let period = u64::from(cfg.general.update_ticks.max(1));
            ServerNumbers {
                tick: core.fallback_tick.fetch_add(period, Ordering::Relaxed),
                online: online.len(),
                max: online.len(),
                tps: None,
                mspt: None,
            }
        }
    };

    // Forget what the server no longer has.
    lock(&core.sent).retain(|k, _| online_set.contains(k));
    lock(&core.slow).retain(|k, _| online_set.contains(k));
    let (all, dirty) = core.take_dirty();
    {
        let mut slow = lock(&core.slow);
        if all {
            slow.clear();
        } else {
            for d in &dirty {
                slow.remove(d);
            }
        }
    }
    let resend = core.take_resend();

    // Phase 1: the facts of everybody.
    let needed = select::needed_permissions(&cfg);
    let mut prepared: Vec<Prepared> = Vec::with_capacity(online.len());
    for uuid in &online {
        let Some(fast) = src.fast(*uuid) else {
            continue;
        };
        let cached = lock(&core.slow)
            .get(uuid)
            .filter(|(s, at)| srv.tick.saturating_sub(*at) < slow_ttl(s))
            .map(|(s, _)| s.clone());
        let slow = match cached {
            Some(s) => s,
            None => {
                let s = src.slow(*uuid, &needed);
                lock(&core.slow).insert(*uuid, (s.clone(), srv.tick));
                s
            }
        };
        let (pf, tf) = assemble(&fast, &slow, &srv, now_ms);
        let hidden = select::is_hidden(&cfg, &pf);
        prepared.push(Prepared {
            uuid: *uuid,
            pf,
            tf,
            hidden,
        });
    }
    let hidden: Vec<u128> = prepared
        .iter()
        .filter(|p| p.hidden)
        .map(|p| p.uuid)
        .collect();

    let default_tab = cfg.tab.is_empty().then(Config::default_tab);
    let mut run = Run {
        core,
        cfg: &cfg,
        src,
        sink,
        now: now_ms,
        tick: srv.tick,
        sent: 0,
        skipped: 0,
        max: core.max_sends.load(Ordering::Relaxed).max(1),
        truncated: false,
        default_tab: &default_tab,
        hidden_set: hidden.iter().copied().collect(),
        hidden,
        online: online_set,
    };

    run.sync_global(&srv);

    // Phase 2: every viewer, starting where the last capped pass stopped.
    let n = prepared.len();
    let start = if n == 0 {
        0
    } else {
        core.cursor.load(Ordering::Relaxed) % n
    };
    let mut next_cursor = 0;
    let mut visited_all = true;
    for k in 0..n {
        let idx = (start + k) % n;
        if k > 0 && run.sent >= run.max {
            visited_all = false;
            next_cursor = idx;
            break;
        }
        let p = &prepared[idx];
        let mut cache = lock(&core.sent).remove(&p.uuid).unwrap_or_default();
        let alive = run.serve(&mut cache, p, resend.contains(&p.uuid));
        if alive && !core.has_left(p.uuid) {
            lock(&core.sent).insert(p.uuid, cache);
        }
    }
    let complete = visited_all && !run.truncated;
    core.cursor.store(
        if visited_all && run.truncated {
            // The capped viewer is the last one visited: start after the first.
            start
        } else {
            next_cursor
        },
        Ordering::Relaxed,
    );

    let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    core.counters
        .sent
        .fetch_add(run.sent as u64, Ordering::Relaxed);
    core.counters
        .skipped
        .fetch_add(run.skipped as u64, Ordering::Relaxed);
    core.counters.record_pass(micros);
    PassReport {
        players: n,
        sent: run.sent,
        skipped: run.skipped,
        complete,
        micros,
    }
}

/// Undoes everything the plugin put into the lists: custom entries, names, orders, unlisted
/// players, header and footer. Errors are ignored (players may be gone).
pub fn shutdown(core: &Core, sink: &dyn Sink) {
    let globals: Vec<String> = std::mem::take(&mut *lock(&core.global_entries))
        .into_keys()
        .collect();
    for id in globals {
        let (_, uuid) = uuid_of(&id);
        let _ = sink.remove_everyone(uuid);
    }
    let caches = std::mem::take(&mut *lock(&core.sent));
    for (viewer, cache) in caches {
        for id in cache.entries.keys() {
            let (_, uuid) = uuid_of(id);
            let _ = sink.remove_viewer(viewer, uuid);
        }
        for target in &cache.unlisted {
            let _ = sink.list_player(viewer, *target, true);
        }
        if cache.list_name.is_some() {
            let _ = sink.set_list_name(viewer, &Text::plain(""));
        }
        if cache.order != 0 {
            let _ = sink.set_list_order(viewer, 0);
        }
        if cache.header.as_deref().is_some_and(|h| !h.is_empty())
            || cache.footer.as_deref().is_some_and(|f| !f.is_empty())
        {
            let _ = sink.tab_list(viewer, &Text::plain(""), &Text::plain(""));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The real sink
// ---------------------------------------------------------------------------------------------

/// Writes through the plugin SDK. Every call is `[global]`, so it works on any thread.
pub struct SdkSink {
    skins: Arc<SkinStore>,
}

impl SdkSink {
    pub fn new(core: &Core) -> Self {
        Self {
            skins: core.skins.clone(),
        }
    }
}

fn map_error(e: soulshale_plugin::Error) -> SinkError {
    if e.code() == ErrorCode::NotFound {
        SinkError::NotFound
    } else {
        SinkError::Other(e.to_string())
    }
}

fn tab_entry(spec: &EntrySpec) -> TabEntry {
    let mut entry = TabEntry::new(Uuid::from_u128(spec.uuid), &spec.name)
        .display_name(spec.text.clone())
        .order(spec.order)
        .latency(spec.latency);
    if let Some(p) = &spec.properties {
        entry = entry.properties(p);
    }
    entry
}

impl Sink for SdkSink {
    fn tab_list(&self, player: u128, header: &Text, footer: &Text) -> SinkResult {
        Player::new(Uuid::from_u128(player))
            .tab_list(header, footer)
            .map_err(map_error)
    }

    fn set_list_name(&self, player: u128, name: &Text) -> SinkResult {
        Player::new(Uuid::from_u128(player))
            .set_list_name(name)
            .map_err(map_error)
    }

    fn set_list_order(&self, player: u128, order: i32) -> SinkResult {
        Player::new(Uuid::from_u128(player))
            .set_list_order(order)
            .map_err(map_error)
    }

    fn list_player(&self, viewer: u128, target: u128, listed: bool) -> SinkResult {
        PlayerView::of(Uuid::from_u128(viewer))
            .list_player(Uuid::from_u128(target), listed)
            .map_err(map_error)
    }

    fn entry_everyone(&self, entry: &EntrySpec) -> SinkResult {
        tab_entry(entry).show_everyone().map_err(map_error)
    }

    fn entry_viewer(&self, viewer: u128, entry: &EntrySpec) -> SinkResult {
        PlayerView::of(Uuid::from_u128(viewer))
            .tab_entry(&tab_entry(entry))
            .map_err(map_error)
    }

    fn remove_everyone(&self, uuid: u128) -> SinkResult {
        TabEntry::remove_everywhere(Uuid::from_u128(uuid)).map_err(map_error)
    }

    fn remove_viewer(&self, viewer: u128, uuid: u128) -> SinkResult {
        PlayerView::of(Uuid::from_u128(viewer))
            .remove_tab_entry(Uuid::from_u128(uuid))
            .map_err(map_error)
    }

    fn request_skin(&self, name: &str) {
        let store = self.skins.clone();
        let wanted = name.to_string();
        let for_task = wanted.clone();
        let scheduled = scheduler::run_async(move || {
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                let flags = soulshale_plugin::abi::players::profile_flag::TEXTURES;
                OfflinePlayer::lookup(&for_task, flags)
                    .ok()
                    .and_then(|json| extract_properties(&json))
            }));
            match outcome {
                Ok(Some(properties)) => store.set_ready(&for_task, properties),
                _ => store.set_failed(&for_task, unix_ms()),
            }
        });
        if scheduled.is_err() {
            self.skins.set_failed(&wanted, unix_ms());
        }
    }

    fn warn(&self, message: &str) {
        soulshale_plugin::warn!("{message}");
    }
}

#[cfg(test)]
mod tests;
