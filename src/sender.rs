//! The render pass: reads the players, renders their tab lists and sends only what changed.
//!
//! The pass talks to the server through two traits, [`Source`] (reads) and [`Sink`] (writes), so
//! all of its decisions are unit tested with recording fakes. [`SdkSink`] is the real sink.
//!
//! What is compared before anything is sent, per player: the rendered header and footer, the
//! list name, the sort order, the set of unlisted players and every custom entry. A pass over
//! unchanged state sends nothing.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use soulshale_plugin::abi::Uuid;
use soulshale_plugin::{ErrorCode, OfflinePlayer, Player, PlayerView, TabEntry, Text, scheduler};

use crate::facts::{
    Fast, PlayerResolver, Prepared, ServerNumbers, Skin, SkinStore, Slow, Source, assemble,
    extract_properties, game_mode_name, neutral_facts,
};
use crate::markup;
use crate::model::{Config, CustomEntry, Profile, SortMode};
use crate::select;
use crate::state::{
    Core, EntryView, PlayerCache, SHORT_SLOW_TTL_TICKS, SLOW_TTL_TICKS, exclusive_uuid, lock,
    shared_uuid, unix_ms,
};
use crate::template::{self, Facts};

/// The most players a viewer may keep unlisted (players that left stay in it).
const MAX_UNLISTED: usize = 8192;

/// A failed write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// The player (or entry) is not there (any more).
    NotFound,
    /// The server does not support this write (an old host): it is not tried again.
    Unsupported,
    /// The plugin holds too many tab entries (the server's limit).
    Limit,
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

/// After this many failures in a row (not counting "not found") of one kind of write, the pass
/// stops trying that kind: a host that is down costs a handful of calls, not one per player.
const TRIP_AFTER: u32 = 8;

#[derive(Default)]
struct KindState {
    fails: u32,
    last: Option<SinkError>,
}

/// The sink a pass writes through. It turns a panic of the real sink into an error, counts the
/// failures of every kind of write, and gives the last error back without calling the host once a
/// kind failed [`TRIP_AFTER`] times in a row. A new guard is made for every pass, so the host is
/// tried again in the next one.
struct Guard<'a> {
    inner: &'a dyn Sink,
    trip: bool,
    state: RefCell<HashMap<&'static str, KindState>>,
    refused: Cell<usize>,
}

impl<'a> Guard<'a> {
    fn new(inner: &'a dyn Sink, trip: bool) -> Self {
        Self {
            inner,
            trip,
            state: RefCell::new(HashMap::new()),
            refused: Cell::new(0),
        }
    }

    /// Calls skipped because their kind is tripped.
    fn refused(&self) -> usize {
        self.refused.get()
    }

    fn run(&self, group: &'static str, f: impl FnOnce() -> SinkResult) -> SinkResult {
        if self.trip
            && let Some(k) = self.state.borrow().get(group)
            && k.fails >= TRIP_AFTER
            && let Some(e) = &k.last
        {
            self.refused.set(self.refused.get() + 1);
            return Err(e.clone());
        }
        let result = catch_unwind(AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err(SinkError::Other("the write panicked".to_string())));
        let mut state = self.state.borrow_mut();
        let k = state.entry(group).or_default();
        match &result {
            Ok(()) => k.fails = 0,
            Err(SinkError::NotFound) => {}
            Err(e) => {
                k.fails = k.fails.saturating_add(1);
                k.last = Some(e.clone());
            }
        }
        result
    }
}

impl Sink for Guard<'_> {
    fn tab_list(&self, player: u128, header: &Text, footer: &Text) -> SinkResult {
        self.run("tab_list", || self.inner.tab_list(player, header, footer))
    }
    fn set_list_name(&self, player: u128, name: &Text) -> SinkResult {
        self.run("set_list_name", || self.inner.set_list_name(player, name))
    }
    fn set_list_order(&self, player: u128, order: i32) -> SinkResult {
        self.run("set_list_order", || {
            self.inner.set_list_order(player, order)
        })
    }
    fn list_player(&self, viewer: u128, target: u128, listed: bool) -> SinkResult {
        self.run("list_player", || {
            self.inner.list_player(viewer, target, listed)
        })
    }
    fn entry_everyone(&self, entry: &EntrySpec) -> SinkResult {
        self.run("entry", || self.inner.entry_everyone(entry))
    }
    fn entry_viewer(&self, viewer: u128, entry: &EntrySpec) -> SinkResult {
        self.run("entry", || self.inner.entry_viewer(viewer, entry))
    }
    fn remove_everyone(&self, uuid: u128) -> SinkResult {
        self.run("entry", || self.inner.remove_everyone(uuid))
    }
    fn remove_viewer(&self, viewer: u128, uuid: u128) -> SinkResult {
        self.run("entry", || self.inner.remove_viewer(viewer, uuid))
    }
    fn request_skin(&self, name: &str) {
        let _ = catch_unwind(AssertUnwindSafe(|| self.inner.request_skin(name)));
    }
    fn warn(&self, message: &str) {
        let _ = catch_unwind(AssertUnwindSafe(|| self.inner.warn(message)));
    }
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
    sink: &'a Guard<'a>,
    now: i64,
    tick: u64,
    sent: usize,
    /// Writes that failed (not counting players that are gone): they cost as much as sends.
    failed: usize,
    skipped: usize,
    max: usize,
    truncated: bool,
    default_tab: &'a Option<Profile>,
    hidden: Vec<u128>,
    hidden_set: HashSet<u128>,
    online: HashSet<u128>,
    /// The server's entry limit was hit in this pass: no new entries until the next one.
    entries_blocked: bool,
    /// Whether the text of an entry depends on the viewer, by entry id.
    dependent: HashMap<String, bool>,
    /// What this pass has rendered for everybody already.
    memo: RefCell<template::Memo>,
}

/// Facts that differ in every field a viewer can change (to tell viewer-bound text apart).
fn probe_facts(base: &Facts, tag: &str) -> Facts {
    Facts {
        player: format!("player{tag}"),
        display: format!("display{tag}"),
        world: format!("world{tag}"),
        ping: if tag == "a" { 11 } else { 22 },
        group: format!("group{tag}"),
        prefix: format!("prefix{tag}"),
        suffix: format!("suffix{tag}"),
        game_mode: format!("mode{tag}"),
        ..base.clone()
    }
}

struct Probe(&'static str);

impl template::Resolver for Probe {
    fn resolve(&self, text: &str) -> String {
        if text.contains('%') || text.contains('{') {
            format!("{text}\u{1}{}", self.0)
        } else {
            text.to_string()
        }
    }
}

/// Whether the rendered text of `e` differs from viewer to viewer. Such an entry needs a host
/// entry (UUID) of its own per viewer: one host entry has one text for all its viewers.
pub fn viewer_dependent(cfg: &Config, e: &CustomEntry, base: &Facts, tick: u64) -> bool {
    let a = template::render(cfg, &e.text, &probe_facts(base, "a"), tick, &Probe("a"));
    let b = template::render(cfg, &e.text, &probe_facts(base, "b"), tick, &Probe("b"));
    a != b
}

fn render_lines(
    cfg: &Config,
    lines: &[String],
    facts: &Facts,
    tick: u64,
    r: &dyn template::Resolver,
) -> String {
    render_lines_with(cfg, lines, facts, tick, r, None)
}

/// [`render_lines`] that renders a line which is the same for every player once, when it is
/// given the memo of the pass.
fn render_lines_with(
    cfg: &Config,
    lines: &[String],
    facts: &Facts,
    tick: u64,
    r: &dyn template::Resolver,
    mut memo: Option<&mut template::Memo>,
) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let rendered = match memo.as_deref_mut() {
            Some(m) => template::render_memo(cfg, line, facts, tick, r, m),
            None => template::render(cfg, line, facts, tick, r),
        };
        out.push_str(&rendered);
        // A color or format left open in one line must not run into the next.
        if i + 1 < lines.len() && rendered.contains('<') {
            out.push_str("<reset>");
        }
    }
    out
}

fn uuid_of(id: &str) -> (String, u128) {
    let (name, bytes) = select::fake_identity(id);
    (name, u128::from_be_bytes(bytes))
}

/// Clears the "a pass is running" flag when the pass ends, also by a panic.
struct PassGuard<'a>(&'a Core);

impl Drop for PassGuard<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

impl Run<'_> {
    fn call(&mut self, kind: &str, result: SinkResult) -> Outcome {
        match result {
            Ok(()) => {
                self.sent += 1;
                Outcome::Done
            }
            Err(SinkError::NotFound) => Outcome::Gone,
            Err(SinkError::Unsupported) => {
                self.failed += 1;
                self.core.set_unsupported(kind);
                if self.core.errors.should_log(kind, self.now) {
                    self.sink
                        .warn(&format!("{kind} is not supported by this server; skipped"));
                }
                Outcome::Failed
            }
            Err(SinkError::Limit) => {
                self.failed += 1;
                self.entries_blocked = true;
                if self.core.errors.should_log("limit", self.now) {
                    self.sink.warn(
                        "the server's limit of tab list entries is reached; \
                         fewer profile-bound entries with per-player text will be shown",
                    );
                }
                Outcome::Failed
            }
            Err(SinkError::Other(message)) => {
                self.failed += 1;
                if self.core.errors.should_log(kind, self.now) {
                    self.sink.warn(&format!("{kind} failed: {message}"));
                }
                Outcome::Failed
            }
        }
    }

    /// What counts against the cap of a pass: sends and failed writes (but not the calls a
    /// tripped kind refused without asking the host).
    fn work(&self) -> usize {
        (self.sent + self.failed).saturating_sub(self.sink.refused())
    }

    fn over_budget(&mut self) -> bool {
        if self.work() >= self.max {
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
        let text = template::render_memo(
            self.cfg,
            &e.text,
            facts,
            self.tick,
            &resolver,
            &mut self.memo.borrow_mut(),
        );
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

    fn spec(&self, id: &str, uuid: u128, view: &EntryView) -> EntrySpec {
        let (name, _) = uuid_of(id);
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
        // A copy: a panic in the middle keeps what was known before (stale entries are
        // removed in the next pass).
        let mut map = lock(&self.core.global_entries).clone();
        let facts = neutral_facts(srv, self.now);
        let mut seen: HashSet<&str> = HashSet::new();
        if !self.core.is_unsupported("entry") {
            for e in cfg.entries.iter().filter(|e| e.profiles.is_empty()) {
                if !seen.insert(e.id.as_str()) {
                    continue;
                }
                let view = self.entry_view(e, &facts, None);
                if map.get(&e.id) == Some(&view) {
                    self.skipped += 1;
                    continue;
                }
                if self.over_budget() || (self.entries_blocked && !map.contains_key(&e.id)) {
                    continue;
                }
                let spec = self.spec(&e.id, shared_uuid(&e.id), &view);
                if let Outcome::Done = self.call("entry", self.sink.entry_everyone(&spec)) {
                    map.insert(e.id.clone(), view);
                }
            }
        } else {
            seen.extend(cfg.entries.iter().map(|e| e.id.as_str()));
        }
        let stale: Vec<String> = map
            .keys()
            .filter(|id| !seen.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            // A failed removal is tried again in the next pass.
            if let Outcome::Done | Outcome::Gone =
                self.call("entry", self.sink.remove_everyone(shared_uuid(&id)))
            {
                map.remove(&id);
            }
        }
        *lock(&self.core.global_entries) = map;
    }

    /// Whether the text of the entry differs from viewer to viewer (decided once per pass).
    fn is_dependent(&mut self, e: &CustomEntry, facts: &Facts) -> bool {
        if let Some(d) = self.dependent.get(&e.id) {
            return *d;
        }
        let d = viewer_dependent(self.cfg, e, facts, self.tick);
        self.dependent.insert(e.id.clone(), d);
        d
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
        let disabled = self.core.is_disabled(uuid);

        // Header and footer.
        let (header, footer) = match profile {
            Some(pr) if !disabled => {
                let mut memo = self.memo.borrow_mut();
                (
                    render_lines_with(
                        cfg,
                        &pr.header,
                        &p.tf,
                        self.tick,
                        &resolver,
                        Some(&mut memo),
                    ),
                    render_lines_with(
                        cfg,
                        &pr.footer,
                        &p.tf,
                        self.tick,
                        &resolver,
                        Some(&mut memo),
                    ),
                )
            }
            _ => (String::new(), String::new()),
        };
        if self.core.is_unsupported("tab_list") {
            // An old host without header and footer: not asked again.
        } else if cache.header.as_deref() == Some(header.as_str())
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

        // The name in the list. A name that is just the player's own name is no custom name:
        // the list name is reset, which keeps the server's own look (team colors).
        if !self.core.is_unsupported("set_list_name") {
            let fmt = select::name_format(cfg, profile, &p.pf);
            let rendered = template::render_memo(
                cfg,
                fmt,
                &p.tf,
                self.tick,
                &resolver,
                &mut self.memo.borrow_mut(),
            );
            let want = if rendered == p.tf.player || rendered == markup::escape(&p.tf.player) {
                String::new()
            } else {
                rendered
            };
            // `None`: nothing was set in this session, which is the same as a reset.
            if cache.list_name.as_deref().unwrap_or("") == want.as_str() {
                self.skipped += 1;
            } else {
                let text = if want.is_empty() {
                    Text::plain("")
                } else {
                    self.core.texts.get(&want)
                };
                match self.call("set_list_name", sink.set_list_name(uuid, &text)) {
                    Outcome::Done => cache.list_name = Some(want),
                    Outcome::Gone => return false,
                    Outcome::Failed => {}
                }
            }
        }

        // The place in the list.
        // Without listed groups every player would get the same value: send nothing then.
        if !self.core.is_unsupported("set_list_order") {
            let order = if cfg.sorting.mode == SortMode::Groups
                && cfg.sorting.groups.is_empty()
                && cfg.sorting.by.trim().is_empty()
            {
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
        }

        if !self.core.is_unsupported("list_player") {
            self.sync_hidden(cache, uuid);
        }
        let profile_for_entries = if disabled { None } else { profile };
        if !self.core.is_unsupported("entry") {
            return self.sync_viewer_entries(cache, p, profile_for_entries, disabled);
        }
        true
    }

    /// Unlists hidden players for this viewer and lists them again when they are not hidden.
    fn sync_hidden(&mut self, cache: &mut PlayerCache, viewer: u128) {
        if self.hidden.is_empty() && cache.unlisted.is_empty() {
            return;
        }
        let sink = self.sink;
        let hidden = std::mem::take(&mut self.hidden);
        for h in hidden.iter().copied().filter(|h| *h != viewer) {
            if cache.unlisted.contains(&h) {
                continue;
            }
            if self.over_budget() {
                break;
            }
            match self.call("list_player", sink.list_player(viewer, h, false)) {
                Outcome::Done => {
                    cache.unlisted.insert(h);
                }
                Outcome::Gone => {}
                Outcome::Failed => {}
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
        // The host keeps the flag of players that left and join again, so they stay in the
        // set; only an absurd number of them is cut.
        if cache.unlisted.len() > MAX_UNLISTED {
            let online = &self.online;
            cache.unlisted.retain(|h| online.contains(h));
        }
    }

    /// Forgets an entry of this viewer that is not wanted (any more).
    fn drop_entry(&mut self, cache: &mut PlayerCache, viewer: u128, id: &str) -> bool {
        let sink = self.sink;
        let outcome = match cache.exclusive.get(id) {
            Some(uuid) => self.call("entry", sink.remove_everyone(*uuid)),
            // Now a global entry: its audience is everybody and must not lose this viewer.
            None if self
                .cfg
                .entries
                .iter()
                .any(|e| e.id == id && e.profiles.is_empty()) =>
            {
                Outcome::Done
            }
            None => self.call("entry", sink.remove_viewer(viewer, shared_uuid(id))),
        };
        if let Outcome::Failed = outcome {
            return false;
        }
        cache.entries.remove(id);
        cache.exclusive.remove(id);
        true
    }

    /// The entries with profile conditions, sent to this viewer only.
    fn sync_viewer_entries(
        &mut self,
        cache: &mut PlayerCache,
        p: &Prepared,
        profile: Option<&Profile>,
        disabled: bool,
    ) -> bool {
        let sink = self.sink;
        let cfg = self.cfg;
        let mut wanted: HashSet<&str> = HashSet::new();
        let entries = if disabled {
            Vec::new()
        } else {
            select::entries_for(cfg, profile)
        };
        for e in entries.into_iter().filter(|e| !e.profiles.is_empty()) {
            if !wanted.insert(e.id.as_str()) {
                continue;
            }
            let own = self.is_dependent(e, &p.tf);
            if cache.entries.contains_key(&e.id) && cache.exclusive.contains_key(&e.id) != own {
                // The entry changed its kind (a new config): start over with it.
                if !self.drop_entry(cache, p.uuid, &e.id) {
                    continue;
                }
            }
            let view = self.entry_view(e, &p.tf, Some(p.uuid));
            if cache.entries.get(&e.id) == Some(&view) {
                self.skipped += 1;
                continue;
            }
            let uuid = if own {
                exclusive_uuid(&e.id, p.uuid)
            } else {
                shared_uuid(&e.id)
            };
            if !own && cache.entries.contains_key(&e.id) {
                // The host entry is shared and its audience got the current view when somebody
                // else changed it: this viewer only needs to know.
                let current = lock(&self.core.shared_entries).get(&e.id) == Some(&view);
                if current {
                    cache.entries.insert(e.id.clone(), view);
                    self.skipped += 1;
                    continue;
                }
            }
            if self.over_budget() || (self.entries_blocked && !cache.entries.contains_key(&e.id)) {
                continue;
            }
            let spec = self.spec(&e.id, uuid, &view);
            match self.call("entry", sink.entry_viewer(p.uuid, &spec)) {
                Outcome::Done => {
                    if own {
                        cache.exclusive.insert(e.id.clone(), uuid);
                    } else {
                        lock(&self.core.shared_entries).insert(e.id.clone(), view.clone());
                    }
                    cache.entries.insert(e.id.clone(), view);
                }
                // The viewer is gone: nothing else can be written for it.
                Outcome::Gone => return false,
                Outcome::Failed => {}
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
            self.drop_entry(cache, p.uuid, &id);
        }
        true
    }
}

/// Reads `sorting.by` for one player through the host placeholders. Without `by`, with
/// placeholders switched off, or without a provider (the text stays as it is) the answer is
/// `None`, which sorts last.
pub(crate) fn read_sort_value(src: &dyn Source, cfg: &Config, player: u128) -> Option<f64> {
    let by = cfg.sorting.by.trim();
    if by.is_empty() || !cfg.general.placeholders || cfg.sorting.mode == SortMode::None {
        return None;
    }
    let resolved = catch_unwind(AssertUnwindSafe(|| src.resolve(Some(player), by))).ok()?;
    select::parse_sort_value(&resolved)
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

/// What a pass took from the shared marks; given back when the pass dies on a panic.
#[derive(Default)]
struct Taken {
    all: bool,
    dirty: HashSet<u128>,
    resend: HashSet<u128>,
}

/// Logs a panic of the pass (at most once a minute) without panicking again.
fn log_panic(core: &Core, sink: &dyn Sink, now_ms: i64, what: &str) {
    if core.errors.should_log("panic", now_ms) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            sink.warn(&format!("{what} panicked; it is skipped"));
        }));
    }
}

/// One render pass. Cheap when nobody is online. Passes never overlap: one that starts while
/// another runs does nothing (the next one picks everything up). A panic anywhere (the source,
/// the sink, a template) is caught: the pass ends, its marks are given back and the next pass
/// starts clean.
pub fn run_pass(core: &Core, src: &dyn Source, sink: &dyn Sink, now_ms: i64) -> PassReport {
    let started = Instant::now();
    if core.stopped.load(Ordering::Acquire) || core.running.swap(true, Ordering::AcqRel) {
        return PassReport {
            complete: true,
            ..PassReport::default()
        };
    }
    let _guard = PassGuard(core);
    let mut taken = Taken::default();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        pass_inner(core, src, sink, now_ms, &mut taken)
    }));
    let report = match outcome {
        Ok(report) => report,
        Err(_) => {
            if taken.all {
                core.mark_dirty_all();
            }
            for d in &taken.dirty {
                core.mark_dirty(*d);
            }
            core.restore_resend(std::mem::take(&mut taken.resend));
            log_panic(core, sink, now_ms, "a tab list pass");
            PassReport {
                micros: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
                ..PassReport::default()
            }
        }
    };
    if core.stopped.load(Ordering::Acquire) {
        // `disable` ran while the pass did: what the pass put back or sent after the cleanup
        // is taken out again (the cleanup is safe to run twice).
        shutdown(core, sink);
    }
    report
}

fn pass_inner(
    core: &Core,
    src: &dyn Source,
    raw_sink: &dyn Sink,
    now_ms: i64,
    taken: &mut Taken,
) -> PassReport {
    let started = Instant::now();
    let guard = Guard::new(raw_sink, true);
    // Join and leave events from here on are noticed (see `Core::has_left`). The dirty marks
    // and the config are taken in this order: a config swap marks everything dirty after it
    // stored the config, so a pass never mixes the old config with a consumed mark.
    core.begin_pass();
    let (all, dirty) = core.take_dirty();
    let resend = core.take_resend();
    taken.all = all;
    taken.dirty = dirty.clone();
    taken.resend = resend.clone();
    let cfg = core.config();
    core.sweep_previews(now_ms);
    // The host entry is gone for everybody. A failed removal is tried again in the next pass
    // (the guard stops after a few failures); "not found" and "unsupported" end it.
    let mut again = Vec::new();
    // An entry that left the file and came back before this pass is not an orphan any more.
    let wanted: HashSet<u128> = cfg.entries.iter().map(|e| shared_uuid(&e.id)).collect();
    for uuid in core.take_orphans() {
        if wanted.contains(&uuid) {
            continue;
        }
        match guard.remove_everyone(uuid) {
            Ok(()) | Err(SinkError::NotFound | SinkError::Unsupported) => {}
            Err(_) => again.push(uuid),
        }
    }
    core.add_orphans(again);
    let mut online = src.online();
    online.sort_unstable();
    online.dedup();
    core.online.store(online.len(), Ordering::Relaxed);
    if online.is_empty() {
        core.cursor.store(0, Ordering::Relaxed);
        let dropped = std::mem::take(&mut *lock(&core.sent));
        core.add_orphans(dropped.values().flat_map(|c| c.exclusive.values().copied()));
        lock(&core.slow).clear();
        return PassReport {
            complete: true,
            ..PassReport::default()
        };
    }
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

    // Forget what the server no longer has (and free the host entries it had of its own).
    let vanished: Vec<PlayerCache> = {
        let mut sent = lock(&core.sent);
        let gone: Vec<u128> = sent
            .keys()
            .filter(|k| !online_set.contains(k))
            .copied()
            .collect();
        gone.iter().filter_map(|k| sent.remove(k)).collect()
    };
    core.add_orphans(vanished.iter().flat_map(|c| c.exclusive.values().copied()));
    {
        let mut slow = lock(&core.slow);
        slow.retain(|k, _| online_set.contains(k));
        if all {
            slow.clear();
        } else {
            for d in &dirty {
                slow.remove(d);
            }
        }
    }

    // Phase 1: the facts of everybody. A player whose facts cannot be read (a panic) is left
    // out and tried again in the next pass.
    let needed = select::needed_permissions(&cfg);
    let mut prepared: Vec<Prepared> = Vec::with_capacity(online.len());
    for uuid in &online {
        let read = catch_unwind(AssertUnwindSafe(|| {
            let fast = src.fast(*uuid)?;
            let cached = lock(&core.slow)
                .get(uuid)
                // A tick that went back (a restarted counter) counts as old.
                .filter(|(s, at)| srv.tick.checked_sub(*at).is_some_and(|d| d < slow_ttl(s)))
                .map(|(s, _)| s.clone());
            let slow = match cached {
                Some(s) => s,
                None => {
                    let mut s = src.slow(*uuid, &needed);
                    s.sort_value = read_sort_value(src, &cfg, *uuid);
                    lock(&core.slow).insert(*uuid, (s.clone(), srv.tick));
                    s
                }
            };
            Some((fast, slow))
        }));
        let (fast, slow) = match read {
            Ok(Some(both)) => both,
            Ok(None) => continue,
            Err(_) => {
                core.mark_dirty(*uuid);
                log_panic(core, raw_sink, now_ms, "reading a player");
                continue;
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
        sink: &guard,
        now: now_ms,
        tick: srv.tick,
        sent: 0,
        failed: 0,
        skipped: 0,
        max: core.max_sends.load(Ordering::Relaxed).max(1),
        truncated: false,
        default_tab: &default_tab,
        hidden_set: hidden.iter().copied().collect(),
        hidden,
        online: online_set,
        entries_blocked: false,
        dependent: HashMap::new(),
        memo: RefCell::new(template::Memo::new()),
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
    let mut unserved: Vec<u128> = Vec::new();
    for k in 0..n {
        let idx = (start + k) % n;
        if k > 0 && (run.work() >= run.max || core.stopped.load(Ordering::Acquire)) {
            visited_all = false;
            next_cursor = idx;
            unserved.extend(
                (k..n)
                    .map(|j| prepared[(start + j) % n].uuid)
                    .filter(|u| resend.contains(u)),
            );
            break;
        }
        let p = &prepared[idx];
        let mut cache = lock(&core.sent).remove(&p.uuid).unwrap_or_default();
        let served = catch_unwind(AssertUnwindSafe(|| {
            run.serve(&mut cache, p, resend.contains(&p.uuid))
        }));
        let alive = match served {
            Ok(alive) => alive,
            Err(_) => {
                // What was written is in the cache; the rest follows in the next pass.
                core.mark_dirty(p.uuid);
                log_panic(core, raw_sink, now_ms, "serving a player");
                true
            }
        };
        if alive && !core.has_left(p.uuid) {
            lock(&core.sent).insert(p.uuid, cache);
        } else {
            // Gone, or left (and maybe joined again) during the pass: the cache is dropped, so
            // the host entries it knew of are freed.
            core.add_orphans(cache.exclusive.values().copied());
        }
    }
    core.restore_resend(unserved);
    // Players that joined or left while the pass ran: nothing of the old session stays.
    for churned in core.churned() {
        lock(&core.sent).remove(&churned);
        lock(&core.slow).remove(&churned);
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

/// The first header and footer of a player who just joined, rendered right away from what is
/// known at that moment: no groups, prefix or suffix (the groups provider has not loaded the
/// player yet) and no permissions. The world may be unknown too; the profile is then chosen as
/// for a player in no world, so a profile limited to worlds, groups or a permission does not
/// match and the default rules apply. The later pass sends only what differs.
///
/// Only header and footer are touched (never names, order, hiding or fake entries), through the
/// same sink and the same diff cache. Nothing is sent for a player who toggled the list off,
/// while a pass runs (that pass serves the player) or after `disable`. Returns whether a packet
/// was sent. No lock is held across a sink call.
pub fn first_render(
    core: &Core,
    src: &dyn Source,
    sink: &dyn Sink,
    player: u128,
    name: &str,
    now_ms: i64,
) -> bool {
    if core.stopped.load(Ordering::Acquire)
        || core.is_disabled(player)
        || core.is_unsupported("tab_list")
    {
        return false;
    }
    if core.running.swap(true, Ordering::AcqRel) {
        return false;
    }
    let _guard = PassGuard(core);
    let sink = &Guard::new(sink, false);
    catch_unwind(AssertUnwindSafe(|| {
        first_render_inner(core, src, sink, player, name, now_ms)
    }))
    .unwrap_or_else(|_| {
        log_panic(core, sink, now_ms, "the first render");
        false
    })
}

fn first_render_inner(
    core: &Core,
    src: &dyn Source,
    sink: &dyn Sink,
    player: u128,
    name: &str,
    now_ms: i64,
) -> bool {
    let cfg = core.config();
    let fast = src.fast(player).unwrap_or_else(|| Fast {
        name: name.to_string(),
        game_mode: game_mode_name(0).to_string(),
        ping: 0,
        world: String::new(),
    });
    let srv = src.stats().unwrap_or(ServerNumbers {
        tick: core.fallback_tick.load(Ordering::Relaxed),
        online: 1,
        max: 1,
        tps: None,
        mspt: None,
    });
    let (pf, tf) = assemble(&fast, &Slow::default(), &srv, now_ms);
    let default_tab = cfg.tab.is_empty().then(Config::default_tab);
    let preview = core.active_preview(player, now_ms);
    let profile: Option<&Profile> = preview
        .as_deref()
        .and_then(|n| cfg.tab.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
        .or_else(|| select::pick_profile(&cfg, &pf))
        .or(default_tab.as_ref());
    let Some(pr) = profile else {
        return false;
    };
    let resolver = PlayerResolver {
        source: src,
        player: Some(player),
    };
    let header = render_lines(&cfg, &pr.header, &tf, srv.tick, &resolver);
    let footer = render_lines(&cfg, &pr.footer, &tf, srv.tick, &resolver);
    let h = core.texts.get(&header);
    let f = core.texts.get(&footer);
    match sink.tab_list(player, &h, &f) {
        Ok(()) => {
            let mut sent = lock(&core.sent);
            let cache = sent.entry(player).or_default();
            cache.header = Some(header);
            cache.footer = Some(footer);
            cache.profile = Some(pr.name.clone());
            true
        }
        Err(SinkError::NotFound | SinkError::Unsupported | SinkError::Limit) => false,
        Err(SinkError::Other(message)) => {
            if core.errors.should_log("tab_list", now_ms) {
                sink.warn(&format!("tab_list failed: {message}"));
            }
            false
        }
    }
}

/// Undoes everything the plugin put into the lists: custom entries, names, orders, unlisted
/// players, header and footer. Errors are ignored (players may be gone).
pub fn shutdown(core: &Core, sink: &dyn Sink) {
    // A write that panics must not stop the rest of the cleanup.
    let sink = &Guard::new(sink, false);
    let globals: Vec<String> = std::mem::take(&mut *lock(&core.global_entries))
        .into_keys()
        .collect();
    for id in globals {
        let _ = sink.remove_everyone(shared_uuid(&id));
    }
    for uuid in core.take_orphans() {
        let _ = sink.remove_everyone(uuid);
    }
    let mut shared: HashSet<String> = std::mem::take(&mut *lock(&core.shared_entries))
        .into_keys()
        .collect();
    let caches = std::mem::take(&mut *lock(&core.sent));
    for (viewer, cache) in caches {
        for id in cache.entries.keys() {
            match cache.exclusive.get(id) {
                Some(uuid) => {
                    let _ = sink.remove_everyone(*uuid);
                }
                None => {
                    shared.insert(id.clone());
                    let _ = sink.remove_viewer(viewer, shared_uuid(id));
                }
            }
        }
        for target in &cache.unlisted {
            let _ = sink.list_player(viewer, *target, true);
        }
        if cache.list_name.as_deref().is_some_and(|n| !n.is_empty()) {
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
    // The shared host entries have no viewers left: free them.
    for id in shared {
        let _ = sink.remove_everyone(shared_uuid(&id));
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
    match e.code() {
        ErrorCode::NotFound => SinkError::NotFound,
        ErrorCode::Unsupported => SinkError::Unsupported,
        ErrorCode::Limit => SinkError::Limit,
        _ => SinkError::Other(e.to_string()),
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
mod bench;
#[cfg(test)]
mod chaos;
#[cfg(test)]
mod tests;
