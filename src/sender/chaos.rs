//! Fault injection and concurrency: a host model that can fail, panic and run out of room, and
//! sources that panic. Every test ends by comparing what the model holds with a fault-free
//! reference run, so "recovered" means "the host looks like it never failed".

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::facts::{Fast, Slow};
use crate::model;
use crate::state::exclusive_uuid;

const T0: i64 = 1_000_000;

// ---------------------------------------------------------------------------------------------
// The host model
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Fault {
    Err(SinkError),
    Panic,
}

#[derive(Default)]
struct HostState {
    lists: HashMap<u128, (Text, Text)>,
    names: HashMap<u128, Text>,
    orders: HashMap<u128, i32>,
    unlisted: BTreeSet<(u128, u128)>,
    /// `(viewer, uuid)`; viewer 0 means everybody.
    entries: BTreeMap<(u128, u128), EntrySpec>,
    gone: HashSet<u128>,
    warns: Vec<String>,
    skins: Vec<String>,
}

type Hook = Arc<dyn Fn(&'static str) + Send + Sync>;

#[derive(Default)]
struct Host {
    st: Mutex<HostState>,
    faults: Mutex<HashMap<&'static str, Fault>>,
    all: Mutex<Option<Fault>>,
    counts: Mutex<HashMap<&'static str, usize>>,
    /// The most distinct host entries (0: no limit).
    cap: AtomicUsize,
    hook: Mutex<Option<Hook>>,
}

#[derive(Debug, PartialEq)]
struct Snap {
    lists: Vec<(u128, Text, Text)>,
    names: Vec<(u128, Text)>,
    orders: Vec<(u128, i32)>,
    unlisted: Vec<(u128, u128)>,
    entries: Vec<((u128, u128), EntrySpec)>,
}

const KINDS: [&str; 8] = [
    "tab_list",
    "list_name",
    "order",
    "list_player",
    "entry_all",
    "entry_viewer",
    "remove_all",
    "remove_viewer",
];

fn is_empty_text(t: &Text) -> bool {
    *t == Text::plain("") || *t == Text::mini("")
}

impl Host {
    fn enter(&self, kind: &'static str) -> SinkResult {
        *lock(&self.counts).entry(kind).or_default() += 1;
        let hook = lock(&self.hook).clone();
        if let Some(h) = hook {
            h(kind);
        }
        let own = lock(&self.faults).get(kind).cloned();
        let fault = own.or_else(|| lock(&self.all).clone());
        match fault {
            Some(Fault::Panic) => panic!("injected sink panic in {kind}"),
            Some(Fault::Err(e)) => Err(e),
            None => Ok(()),
        }
    }

    fn fail(&self, kind: &'static str, err: SinkError) {
        lock(&self.faults).insert(kind, Fault::Err(err));
    }
    fn panic_in(&self, kind: &'static str) {
        lock(&self.faults).insert(kind, Fault::Panic);
    }
    fn fail_all(&self, f: Fault) {
        *lock(&self.all) = Some(f);
    }
    fn heal(&self) {
        lock(&self.faults).clear();
        *lock(&self.all) = None;
    }
    fn count(&self, kind: &str) -> usize {
        lock(&self.counts).get(kind).copied().unwrap_or(0)
    }
    fn total(&self) -> usize {
        lock(&self.counts).values().sum()
    }
    fn warns(&self) -> Vec<String> {
        lock(&self.st).warns.clone()
    }
    fn live_entry_ids(&self) -> usize {
        let st = lock(&self.st);
        st.entries
            .keys()
            .map(|(_, u)| *u)
            .collect::<HashSet<_>>()
            .len()
    }

    fn viewer_call(&self, kind: &'static str, viewer: u128) -> Result<(), SinkError> {
        self.enter(kind)?;
        if lock(&self.st).gone.contains(&viewer) {
            return Err(SinkError::NotFound);
        }
        Ok(())
    }

    fn add_entry(&self, kind: &'static str, viewer: u128, e: &EntrySpec, key: u128) -> SinkResult {
        self.enter(kind)?;
        let mut st = lock(&self.st);
        if viewer != 0 && st.gone.contains(&viewer) {
            return Err(SinkError::NotFound);
        }
        let cap = self.cap.load(Ordering::Relaxed);
        if cap > 0 {
            let known = st.entries.keys().any(|(_, u)| *u == e.uuid);
            let live = st
                .entries
                .keys()
                .map(|(_, u)| *u)
                .collect::<HashSet<_>>()
                .len();
            if !known && live >= cap {
                return Err(SinkError::Limit);
            }
        }
        st.entries.insert((key, e.uuid), e.clone());
        Ok(())
    }

    /// The viewer left the server: what the host holds about it goes. Entries it created stay
    /// (they only go when the plugin removes them), except those shared with others.
    fn drop_viewer(&self, viewer: u128, ids: &[String]) {
        let mut st = lock(&self.st);
        st.gone.insert(viewer);
        st.lists.remove(&viewer);
        st.names.remove(&viewer);
        st.orders.remove(&viewer);
        st.unlisted.retain(|(v, t)| *v != viewer && *t != viewer);
        st.entries.retain(|(v, u), _| {
            *v != viewer || ids.iter().any(|id| exclusive_uuid(id, viewer) == *u)
        });
    }

    fn arrive(&self, viewer: u128) {
        lock(&self.st).gone.remove(&viewer);
    }

    fn snap(&self) -> Snap {
        let st = lock(&self.st);
        let mut lists: Vec<_> = st
            .lists
            .iter()
            .filter(|(_, (h, f))| !(is_empty_text(h) && is_empty_text(f)))
            .map(|(k, (h, f))| (*k, h.clone(), f.clone()))
            .collect();
        lists.sort_by_key(|x| x.0);
        let mut names: Vec<_> = st
            .names
            .iter()
            .filter(|(_, t)| !is_empty_text(t))
            .map(|(k, t)| (*k, t.clone()))
            .collect();
        names.sort_by_key(|x| x.0);
        let mut orders: Vec<_> = st
            .orders
            .iter()
            .filter(|(_, o)| **o != 0)
            .map(|(k, o)| (*k, *o))
            .collect();
        orders.sort_unstable();
        Snap {
            lists,
            names,
            orders,
            unlisted: st.unlisted.iter().copied().collect(),
            entries: st.entries.iter().map(|(k, v)| (*k, v.clone())).collect(),
        }
    }
}

impl Sink for Host {
    fn tab_list(&self, player: u128, header: &Text, footer: &Text) -> SinkResult {
        self.viewer_call("tab_list", player)?;
        lock(&self.st)
            .lists
            .insert(player, (header.clone(), footer.clone()));
        Ok(())
    }
    fn set_list_name(&self, player: u128, name: &Text) -> SinkResult {
        self.viewer_call("list_name", player)?;
        lock(&self.st).names.insert(player, name.clone());
        Ok(())
    }
    fn set_list_order(&self, player: u128, order: i32) -> SinkResult {
        self.viewer_call("order", player)?;
        lock(&self.st).orders.insert(player, order);
        Ok(())
    }
    fn list_player(&self, viewer: u128, target: u128, listed: bool) -> SinkResult {
        self.viewer_call("list_player", viewer)?;
        let mut st = lock(&self.st);
        if listed {
            st.unlisted.remove(&(viewer, target));
        } else {
            st.unlisted.insert((viewer, target));
        }
        Ok(())
    }
    fn entry_everyone(&self, entry: &EntrySpec) -> SinkResult {
        self.add_entry("entry_all", 0, entry, 0)
    }
    fn entry_viewer(&self, viewer: u128, entry: &EntrySpec) -> SinkResult {
        self.add_entry("entry_viewer", viewer, entry, viewer)
    }
    fn remove_everyone(&self, uuid: u128) -> SinkResult {
        self.enter("remove_all")?;
        lock(&self.st).entries.retain(|(_, u), _| *u != uuid);
        Ok(())
    }
    fn remove_viewer(&self, viewer: u128, uuid: u128) -> SinkResult {
        self.viewer_call("remove_viewer", viewer)?;
        lock(&self.st).entries.remove(&(viewer, uuid));
        Ok(())
    }
    fn request_skin(&self, name: &str) {
        lock(&self.st).skins.push(name.to_string());
    }
    fn warn(&self, message: &str) {
        lock(&self.st).warns.push(message.to_string());
    }
}

// ---------------------------------------------------------------------------------------------
// The server model
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct P {
    uuid: u128,
    name: String,
    world: String,
    groups: Vec<String>,
    prefix: String,
    perms: Vec<String>,
}

#[derive(Default)]
struct Src {
    players: Mutex<Vec<P>>,
    tick: Mutex<Option<u64>>,
    /// The method that panics: `online`, `stats`, `fast`, `slow` or `resolve`.
    boom: Mutex<Option<&'static str>>,
    blank: AtomicBool,
}

impl Src {
    fn trip(&self, what: &str) {
        if *lock(&self.boom) == Some(what) {
            panic!("injected source panic in {what}");
        }
    }
    fn add(&self, uuid: u128, name: &str) {
        lock(&self.players).push(P {
            uuid,
            name: name.into(),
            world: "world".into(),
            groups: Vec::new(),
            prefix: String::new(),
            perms: Vec::new(),
        });
    }
    fn remove(&self, uuid: u128) {
        lock(&self.players).retain(|p| p.uuid != uuid);
    }
    fn edit(&self, uuid: u128, f: impl FnOnce(&mut P)) {
        if let Some(p) = lock(&self.players).iter_mut().find(|p| p.uuid == uuid) {
            f(p);
        }
    }
    fn set_tick(&self, t: u64) {
        *lock(&self.tick) = Some(t);
    }
}

impl Source for Src {
    fn online(&self) -> Vec<u128> {
        self.trip("online");
        if self.blank.load(Ordering::Relaxed) {
            return Vec::new();
        }
        lock(&self.players).iter().map(|p| p.uuid).collect()
    }
    fn stats(&self) -> Option<ServerNumbers> {
        self.trip("stats");
        let n = lock(&self.players).len();
        (*lock(&self.tick)).map(|tick| ServerNumbers {
            tick,
            online: n,
            max: 100,
            tps: Some(20.0),
            mspt: Some(1.0),
        })
    }
    fn fast(&self, player: u128) -> Option<Fast> {
        self.trip("fast");
        lock(&self.players)
            .iter()
            .find(|p| p.uuid == player)
            .map(|p| Fast {
                name: p.name.clone(),
                game_mode: "survival".into(),
                ping: 10,
                world: p.world.clone(),
            })
    }
    fn slow(&self, player: u128, permissions: &[String]) -> Slow {
        self.trip("slow");
        lock(&self.players)
            .iter()
            .find(|p| p.uuid == player)
            .map(|p| Slow {
                groups: p.groups.clone(),
                prefix: p.prefix.clone(),
                suffix: String::new(),
                sort_value: None,
                permissions: p
                    .perms
                    .iter()
                    .filter(|n| permissions.contains(n))
                    .cloned()
                    .collect(),
            })
            .unwrap_or_default()
    }
    fn resolve(&self, _player: Option<u128>, text: &str) -> String {
        self.trip("resolve");
        text.replace("%x%", "X")
    }
}

// ---------------------------------------------------------------------------------------------
// The rig
// ---------------------------------------------------------------------------------------------

const SCEN: &str = r#"
[sorting]
mode = "alphabetical"
[names]
format = "{prefix}{player}"
[hide]
permission = "tab.hidden"
[[tab]]
name = "main"
header = ["Hello {player} %x%", "{online}"]
footer = ["Bye"]
[[tab]]
name = "nether"
worlds = ["world_nether"]
header = ["Nether"]
footer = ["Hot"]
[[entries]]
id = "everyone"
text = "Hi"
[[entries]]
id = "mine"
text = "Hello {player}"
profiles = ["main"]
[[entries]]
id = "shared"
text = "Same for all"
profiles = ["main"]
[[entries]]
id = "face"
text = "x"
skin = "Notch"
"#;

/// A config that only has settings: no profile, no entry, no animation.
const EMPTY: &str = "[general]\nupdate_ticks = 5\n";

const NAMED: &str = r#"
[sorting]
mode = "none"
[names]
format = "[x] {player}"
[[tab]]
name = "main"
header = ["Hello"]
footer = ["Bye"]
"#;

fn entry_ids() -> Vec<String> {
    let mut v: Vec<String> = ["everyone", "mine", "shared", "face"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    v.extend((0..64).map(|i| format!("e{i}")));
    v
}

fn many_entries(n: usize, per_viewer: bool) -> String {
    let mut s = String::from(
        "[sorting]\nmode = \"none\"\n[[tab]]\nname = \"main\"\nheader = [\"H {player}\"]\nfooter = [\"F\"]\n",
    );
    for i in 0..n {
        let text = if per_viewer { "L{player} " } else { "L " };
        s.push_str(&format!(
            "[[entries]]\nid = \"e{i}\"\ntext = \"{text}{i}\"\nprofiles = [\"main\"]\n"
        ));
    }
    s
}

struct Rig {
    core: Arc<Core>,
    src: Arc<Src>,
    sink: Arc<Host>,
}

impl Rig {
    fn new(toml: &str, n: u128) -> Self {
        let cfg = model::parse(toml).expect("test config parses");
        let r = Rig {
            core: Arc::new(Core::new(cfg)),
            src: Arc::new(Src::default()),
            sink: Arc::new(Host::default()),
        };
        r.src.set_tick(0);
        r.core.skins.set_ready("notch", "[]".into());
        for i in 1..=n {
            r.join(i, &format!("P{i}"));
        }
        r.src.edit(1, |p| p.prefix = "&c[A] ".into());
        r.src.edit(2, |p| p.perms.push("tab.hidden".into()));
        for i in (4..=n).step_by(2) {
            r.src.edit(i, |p| p.world = "world_nether".into());
        }
        r
    }

    fn join(&self, uuid: u128, name: &str) {
        self.sink.arrive(uuid);
        self.src.add(uuid, name);
    }

    fn leave(&self, uuid: u128) {
        self.src.remove(uuid);
        self.sink.drop_viewer(uuid, &entry_ids());
    }

    fn pass_at(&self, now: i64) -> PassReport {
        run_pass(&self.core, &*self.src, &*self.sink, now)
    }

    fn pass(&self) -> PassReport {
        self.pass_at(T0)
    }

    /// Passes until one sends nothing and is complete; returns how many it took.
    fn settle(&self) -> usize {
        for i in 1..=400 {
            let r = self.pass();
            if r.complete && r.sent == 0 && i > 1 {
                return i;
            }
        }
        panic!("the passes never settled");
    }

    fn apply(&self, toml: &str) {
        self.core
            .apply_config(model::parse(toml).expect("test config parses"));
    }
}

fn brief(s: &Snap) -> String {
    let lists: Vec<u128> = s.lists.iter().map(|l| l.0).collect();
    let names: Vec<u128> = s.names.iter().map(|l| l.0).collect();
    let entries: Vec<(u128, u128)> = s.entries.iter().map(|e| e.0).collect();
    format!(
        "lists {lists:?} names {names:?} orders {:?} unlisted {:?} entries {entries:?}",
        s.orders, s.unlisted
    )
}

fn assert_snap(got: &Snap, want: &Snap, ctx: &str) {
    if got != want {
        let mut first = String::new();
        for (a, b) in got.lists.iter().zip(&want.lists) {
            if a != b {
                first = format!("list {a:?} vs {b:?}");
            }
        }
        for (a, b) in got.entries.iter().zip(&want.entries) {
            if a != b {
                first = format!("entry {a:?} vs {b:?}");
            }
        }
        panic!(
            "{ctx}\n got: {}\nwant: {}\n{first}",
            brief(got),
            brief(want)
        );
    }
}

fn reference(toml: &str, n: u128) -> Snap {
    let r = Rig::new(toml, n);
    r.settle();
    r.sink.snap()
}

fn assert_cache_consistent(r: &Rig) {
    let online: HashSet<u128> = lock(&r.src.players).iter().map(|p| p.uuid).collect();
    for k in lock(&r.core.sent).keys() {
        assert!(online.contains(k), "a cache of {k} outlived the player");
    }
    for k in lock(&r.core.slow).keys() {
        assert!(online.contains(k), "slow facts of {k} outlived the player");
    }
}

/// Runs the jobs on threads and fails when one panics or does not finish in time (a deadlock).
fn within(secs: u64, jobs: Vec<Box<dyn FnOnce() + Send>>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let n = jobs.len();
    for job in jobs {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let ok = catch_unwind(AssertUnwindSafe(job)).is_ok();
            let _ = tx.send(ok);
        });
    }
    for _ in 0..n {
        match rx.recv_timeout(Duration::from_secs(secs)) {
            Ok(true) => {}
            Ok(false) => panic!("a worker thread panicked"),
            Err(_) => panic!("deadlock: the workers did not finish in {secs} s"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 1. Every error in every position
// ---------------------------------------------------------------------------------------------

fn error_kinds() -> Vec<SinkError> {
    vec![
        SinkError::NotFound,
        SinkError::Unsupported,
        SinkError::Limit,
        SinkError::Other("boom".into()),
    ]
}

#[test]
fn every_error_in_every_position_is_survived_without_hot_loops_or_log_spam_and_recovers() {
    let want = reference(SCEN, 6);
    let mut positions: Vec<Option<&'static str>> = KINDS.iter().map(|k| Some(*k)).collect();
    positions.push(None);
    for pos in positions {
        for err in error_kinds() {
            let r = Rig::new(SCEN, 6);
            match pos {
                Some(kind) => r.sink.fail(kind, err.clone()),
                None => r.sink.fail_all(Fault::Err(err.clone())),
            }
            let mut per_pass = Vec::new();
            for i in 0..4 {
                let before = r.sink.total();
                let rep = r.pass_at(T0 + i);
                per_pass.push(r.sink.total() - before);
                assert!(rep.players <= 6);
                assert_cache_consistent(&r);
            }
            let ctx = format!("{pos:?} {err:?}: calls per pass {per_pass:?}");
            assert!(per_pass.iter().all(|n| *n <= 150), "{ctx}");
            let warns = r.sink.warns();
            assert!(warns.len() <= 8, "{ctx}: log spam {warns:?}");
            if err == SinkError::NotFound {
                assert!(warns.is_empty(), "{ctx}: not found is silent {warns:?}");
            }
            // Past the first pass a refused kind is not tried again.
            if err == SinkError::Unsupported
                && let Some(kind) = pos
            {
                let before = r.sink.count(kind);
                r.pass_at(T0 + 10);
                if matches!(
                    kind,
                    "tab_list" | "list_name" | "order" | "list_player" | "entry_viewer"
                ) {
                    assert_eq!(r.sink.count(kind), before, "{ctx}: {kind} is retried");
                }
                continue;
            }
            if err == SinkError::Unsupported {
                continue;
            }
            r.sink.heal();
            r.settle();
            assert_eq!(r.sink.snap(), want, "{ctx}: did not recover");
        }
    }
}

#[test]
fn a_persistent_failure_at_scale_costs_a_handful_of_calls_per_pass() {
    let r = Rig::new(NAMED, 300);
    r.sink.fail("tab_list", SinkError::Other("down".into()));
    for i in 0..3 {
        let before = r.sink.count("tab_list");
        let rep = r.pass_at(T0 + i);
        let calls = r.sink.count("tab_list") - before;
        assert!(calls <= 16, "pass {i}: {calls} failing tab_list calls");
        assert!(rep.complete, "the other writes still go through");
    }
    assert_eq!(r.sink.warns().len(), 1, "{:?}", r.sink.warns());
    assert_eq!(r.sink.count("list_name"), 300, "names were not blocked");
    r.sink.heal();
    r.settle();
    assert_eq!(r.sink.snap().lists.len(), 300);
}

#[test]
fn a_gone_server_side_player_costs_one_call_per_pass_not_one_per_entry() {
    let r = Rig::new(&many_entries(20, true), 3);
    r.settle();
    // The viewer is gone for the host but still listed by the source.
    lock(&r.sink.st).gone.insert(2);
    r.src.edit(2, |p| p.prefix = "x".into());
    r.core.mark_dirty(2);
    r.core.mark_resend(2);
    let before = r.sink.total();
    r.pass();
    assert!(r.sink.total() - before <= 4, "{}", r.sink.total() - before);
    assert!(!lock(&r.core.sent).contains_key(&2));
}

#[test]
fn removals_that_fail_are_kept_and_retried_without_a_hot_loop() {
    let r = Rig::new(&many_entries(10, true), 5);
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 50);
    r.sink.fail("remove_all", SinkError::Other("down".into()));
    for i in [1u128, 2, 3] {
        r.leave(i);
        r.core.forget(i);
    }
    for k in 0..3 {
        let before = r.sink.count("remove_all");
        r.pass_at(T0 + k);
        let calls = r.sink.count("remove_all") - before;
        assert!(calls <= 16, "{calls} failing removals in one pass");
    }
    assert_eq!(r.sink.live_entry_ids(), 50, "nothing was removed yet");
    r.sink.heal();
    r.settle();
    assert_eq!(
        r.sink.live_entry_ids(),
        20,
        "the leavers' entries are freed"
    );
    assert!(r.core.take_orphans().is_empty());
}

#[test]
fn the_same_kind_failing_with_a_panic_is_counted_like_an_error() {
    let r = Rig::new(NAMED, 300);
    r.sink.panic_in("tab_list");
    for i in 0..3 {
        let before = r.sink.count("tab_list");
        r.pass_at(T0 + i);
        assert!(r.sink.count("tab_list") - before <= 16);
    }
    assert!(!r.core.running.load(Ordering::SeqCst));
    r.sink.heal();
    r.settle();
    assert_eq!(r.sink.snap().lists.len(), 300);
}

#[test]
fn an_unreadable_world_of_failures_never_marks_players_gone_forever() {
    // NotFound for one pass (the host is still loading the players), then fine.
    let r = Rig::new(NAMED, 5);
    r.sink.fail_all(Fault::Err(SinkError::NotFound));
    r.pass();
    r.pass_at(T0 + 1);
    assert!(lock(&r.core.sent).is_empty());
    r.sink.heal();
    r.settle();
    assert_eq!(r.sink.snap().lists.len(), 5);
}

#[test]
fn skin_requests_are_not_repeated_while_a_lookup_is_pending() {
    let r = Rig::new(SCEN, 3);
    r.core.skins.retain(&HashSet::new());
    for i in 0..5 {
        r.pass_at(T0 + i);
    }
    assert_eq!(lock(&r.sink.st).skins.len(), 1);
    r.core.skins.set_failed("notch", T0 + 10);
    for i in 0..5 {
        r.pass_at(T0 + 100 + i);
    }
    assert_eq!(
        lock(&r.sink.st).skins.len(),
        1,
        "a failed skin waits ten minutes"
    );
}

// ---------------------------------------------------------------------------------------------
// 2. Panics
// ---------------------------------------------------------------------------------------------

#[test]
fn a_panic_in_any_source_method_keeps_the_plugin_alive_and_recovers() {
    let want = reference(SCEN, 6);
    for what in ["online", "stats", "fast", "slow", "resolve"] {
        let r = Rig::new(SCEN, 6);
        r.src.set_tick(0);
        *lock(&r.src.boom) = Some(what);
        for i in 0..3 {
            let rep = r.pass_at(T0 + i);
            assert!(!r.core.running.load(Ordering::SeqCst), "{what}: flag held");
            let _ = rep;
        }
        assert!(
            r.sink.warns().len() <= 2,
            "{what}: log spam {:?}",
            r.sink.warns()
        );
        *lock(&r.src.boom) = None;
        r.settle();
        assert_eq!(r.sink.snap(), want, "{what}: did not recover");
        assert_cache_consistent(&r);
    }
}

#[test]
fn a_panic_in_any_sink_call_keeps_the_plugin_alive_and_recovers() {
    let want = reference(SCEN, 6);
    for kind in KINDS {
        let r = Rig::new(SCEN, 6);
        r.sink.panic_in(kind);
        for i in 0..3 {
            r.pass_at(T0 + i);
            assert!(!r.core.running.load(Ordering::SeqCst), "{kind}: flag held");
        }
        assert!(r.sink.warns().len() <= 8, "{kind}: {:?}", r.sink.warns());
        r.sink.heal();
        r.settle();
        assert_eq!(r.sink.snap(), want, "{kind}: did not recover");
    }
}

#[test]
fn a_panicking_player_does_not_take_the_others_down() {
    let r = Rig::new(NAMED, 5);
    // The placeholder resolver panics for everybody: nobody gets a header, nobody a crash.
    let toml = "[sorting]\nmode = \"none\"\n[[tab]]\nname = \"main\"\nheader = [\"%x%\"]\n";
    r.apply(toml);
    *lock(&r.src.boom) = Some("resolve");
    r.pass();
    *lock(&r.src.boom) = None;
    r.settle();
    assert_eq!(r.sink.snap().lists.len(), 5);
}

#[test]
fn a_panic_while_syncing_global_entries_does_not_lose_the_bookkeeping() {
    let two = "[[tab]]\nname = \"m\"\n[[entries]]\nid = \"g1\"\ntext = \"a\"\n[[entries]]\nid = \"g2\"\ntext = \"b\"\n";
    let one = "[[tab]]\nname = \"m\"\n[[entries]]\nid = \"g2\"\ntext = \"b\"\n";
    let r = Rig::new(two, 2);
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 2);
    r.apply(one);
    r.sink.panic_in("remove_all");
    r.pass();
    r.pass_at(T0 + 1);
    r.sink.heal();
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 1, "g1 is removed in the end");
}

#[test]
fn a_panic_in_a_pass_keeps_resend_and_dirty_marks() {
    let r = Rig::new(NAMED, 2);
    r.settle();
    r.core.mark_resend(1);
    *lock(&r.src.boom) = Some("stats");
    r.pass();
    *lock(&r.src.boom) = None;
    let before = r.sink.count("tab_list");
    r.pass();
    assert_eq!(
        r.sink.count("tab_list") - before,
        1,
        "the resend mark survived the aborted pass"
    );
}

// ---------------------------------------------------------------------------------------------
// 3. Concurrency
// ---------------------------------------------------------------------------------------------

#[test]
fn everything_at_once_does_not_deadlock_loses_nothing_and_ends_like_a_fresh_run() {
    let rig = Arc::new(Rig::new(SCEN, 8));
    let big = many_entries(64, true) + "\n[hide]\npermission = \"tab.hidden\"\n";
    let configs: Vec<String> = vec![SCEN.to_string(), EMPTY.to_string(), big, NAMED.to_string()];
    let mut jobs: Vec<Box<dyn FnOnce() + Send>> = Vec::new();

    let r = rig.clone();
    jobs.push(Box::new(move || {
        for i in 0..300 {
            r.src.set_tick(i / 3);
            r.pass_at(T0 + i as i64);
        }
    }));
    let r = rig.clone();
    jobs.push(Box::new(move || {
        for i in 0..3000u128 {
            r.core.mark_dirty(1 + i % 8);
            if i % 50 == 0 {
                r.core.mark_dirty_all();
            }
            if i % 7 == 0 {
                r.core.mark_resend(1 + i % 8);
            }
        }
    }));
    let r = rig.clone();
    jobs.push(Box::new(move || {
        for i in 0..200u128 {
            let u = 1000 + i;
            r.join(u, &format!("C{i}"));
            r.core.joined(u);
            first_render(&r.core, &*r.src, &*r.sink, u, &format!("C{i}"), T0);
            if i % 3 == 0 {
                std::thread::yield_now();
            }
            r.leave(u);
            r.core.forget(u);
        }
    }));
    let r = rig.clone();
    jobs.push(Box::new(move || {
        for i in 0..200u128 {
            r.core.toggle_player(1 + i % 8);
            let _ = r.core.set_preview(1 + i % 8, "nether", 5, T0);
            let info = r.core.info();
            assert!(info.disabled <= 8 + 1);
            let _ = r.core.profile_of(1);
        }
        // An even number of toggles per player: all are on again.
        for u in 1..=8 {
            if r.core.is_disabled(u) {
                r.core.toggle_player(u);
            }
        }
    }));
    let r = rig.clone();
    jobs.push(Box::new(move || {
        for i in 0..40 {
            r.apply(&configs[i % configs.len()]);
        }
        r.apply(SCEN);
    }));
    within(120, jobs);

    // Quiet again: a few passes with time moved far on (previews and slow facts expire).
    rig.src.set_tick(1_000_000);
    // The skin lookup the host would have answered by now.
    rig.core.skins.set_ready("notch", "[]".into());
    let late = T0 + 100_000_000;
    for _ in 0..400 {
        let rep = rig.pass_at(late);
        if rep.complete && rep.sent == 0 {
            break;
        }
    }
    let rep = rig.pass_at(late);
    assert!(rep.complete && rep.sent == 0, "{rep:?}");
    assert_cache_consistent(&rig);
    assert_eq!(rig.core.preview_count(), 0);
    let want = {
        let f = Rig::new(SCEN, 8);
        f.src.set_tick(1_000_000);
        for _ in 0..400 {
            let rep = f.pass_at(late);
            if rep.complete && rep.sent == 0 {
                break;
            }
        }
        f.sink.snap()
    };
    assert_snap(&rig.sink.snap(), &want, "lost update");
    assert!(lock(&rig.core.sent).len() <= 8);
    assert!(rig.core.texts.len() <= crate::state::TEXT_CACHE_CAP);
}

#[test]
fn a_reload_that_removes_everything_while_a_pass_runs_leaves_nothing_behind() {
    let r = Rig::new(SCEN, 6);
    r.settle();
    assert!(r.sink.live_entry_ids() > 0);
    let core = r.core.clone();
    let fired = Arc::new(AtomicBool::new(false));
    let f = fired.clone();
    *lock(&r.sink.hook) = Some(Arc::new(move |_| {
        if !f.swap(true, Ordering::SeqCst) {
            core.apply_config(model::parse(EMPTY).expect("parses"));
        }
    }));
    r.core.mark_resend(1);
    r.pass();
    *lock(&r.sink.hook) = None;
    assert!(fired.load(Ordering::SeqCst));
    r.settle();
    let want = reference(EMPTY, 6);
    assert_snap(&r.sink.snap(), &want, "reload");
}

#[test]
fn a_reload_to_sixty_four_entries_for_a_thousand_players_respects_the_host_limit() {
    let r = Rig::new(&many_entries(64, true), 1000);
    r.sink.cap.store(4096, Ordering::Relaxed);
    r.core.max_sends.store(2000, Ordering::Relaxed);
    let mut passes = 0;
    let mut late_calls = Vec::new();
    for i in 0..12 {
        let before = r.sink.total();
        let rep = r.pass_at(T0 + i);
        passes += 1;
        if i >= 6 {
            late_calls.push(r.sink.total() - before);
        }
        assert!(r.sink.live_entry_ids() <= 4096);
        let _ = rep;
    }
    assert!(passes > 0);
    // Once the host is full a pass does not hammer it: header, name and order writes are
    // done, entries cost a few refused calls per pass at most.
    assert!(
        late_calls.iter().all(|n| *n <= 60),
        "hot loop against a full host: {late_calls:?}"
    );
    let limit_warns = r
        .sink
        .warns()
        .iter()
        .filter(|w| w.contains("limit"))
        .count();
    assert_eq!(limit_warns, 1, "{:?}", r.sink.warns());
    // Players leave: the freed room serves the others.
    for i in 1..=900u128 {
        r.leave(i);
        r.core.forget(i);
    }
    for k in 0..10 {
        r.pass_at(T0 + 100 + k);
    }
    assert!(r.sink.live_entry_ids() <= 6400);
    assert_cache_consistent(&r);
}

// ---------------------------------------------------------------------------------------------
// 4. Lifecycle
// ---------------------------------------------------------------------------------------------

fn stop(r: &Rig) {
    r.core.stopped.store(true, Ordering::Release);
    shutdown(&r.core, &*r.sink);
}

#[test]
fn disable_then_enable_puts_everything_back_and_a_pass_in_between_sends_nothing() {
    let want = reference(SCEN, 6);
    let r = Rig::new(SCEN, 6);
    r.settle();
    stop(&r);
    assert_eq!(
        r.sink.snap(),
        Snap {
            lists: vec![],
            names: vec![],
            orders: vec![],
            unlisted: vec![],
            entries: vec![]
        }
    );
    let before = r.sink.total();
    let rep = r.pass();
    assert_eq!(
        r.sink.total(),
        before,
        "a pass after shutdown sends nothing: {rep:?}"
    );
    // A second shutdown is harmless.
    stop(&r);
    r.core.stopped.store(false, Ordering::Release);
    r.core.mark_dirty_all();
    r.settle();
    assert_eq!(r.sink.snap(), want);
}

#[test]
fn a_disable_while_a_pass_runs_still_ends_clean() {
    let r = Rig::new(SCEN, 6);
    let core = r.core.clone();
    let sink = r.sink.clone();
    let fired = Arc::new(AtomicBool::new(false));
    let f = fired.clone();
    *lock(&r.sink.hook) = Some(Arc::new(move |kind| {
        if kind == "list_name" && !f.swap(true, Ordering::SeqCst) {
            // What `disable` does, from another thread, in the middle of the pass.
            core.stopped.store(true, Ordering::Release);
            shutdown(&core, &*sink);
        }
    }));
    r.pass();
    *lock(&r.sink.hook) = None;
    assert!(fired.load(Ordering::SeqCst));
    assert!(
        lock(&r.core.sent).is_empty(),
        "the pass put its caches back"
    );
    assert!(lock(&r.core.global_entries).is_empty());
    assert_eq!(r.sink.live_entry_ids(), 0);
    let snap = r.sink.snap();
    assert!(
        snap.unlisted.is_empty() && snap.entries.is_empty(),
        "{snap:?}"
    );
}

#[test]
fn events_after_disable_do_not_grow_the_state() {
    let r = Rig::new(SCEN, 2);
    r.settle();
    stop(&r);
    for i in 0..5000u128 {
        let u = 10_000 + i;
        r.core.joined(u);
        r.core.mark_dirty(u);
        r.core.mark_resend(u);
        r.core.forget(u);
    }
    assert!(r.core.churned().len() <= 4096, "{}", r.core.churned().len());
    let (_, dirty) = r.core.take_dirty();
    assert!(dirty.len() <= 4096, "{}", dirty.len());
    assert!(r.core.take_resend().len() <= 4096);
}

#[test]
fn players_online_at_enable_are_served_and_a_quick_rejoin_is_clean() {
    let r = Rig::new(NAMED, 3);
    r.core.mark_dirty_all();
    r.pass();
    assert_eq!(r.sink.snap().lists.len(), 3);
    // Leaves and returns inside one tick (no pass between).
    r.leave(2);
    r.core.forget(2);
    r.join(2, "P2");
    r.core.joined(2);
    r.pass();
    assert_eq!(r.sink.snap().lists.len(), 3);
    assert_eq!(r.sink.snap().names.len(), 3);
}

#[test]
fn the_same_name_with_a_new_uuid_and_a_reused_uuid_with_a_new_name_are_separate_players() {
    let r = Rig::new(NAMED, 2);
    r.settle();
    // Same name, other uuid: the old one is gone.
    r.leave(2);
    r.core.forget(2);
    r.join(22, "P2");
    r.core.joined(22);
    r.settle();
    let snap = r.sink.snap();
    assert!(snap.lists.iter().any(|l| l.0 == 22));
    assert!(!snap.lists.iter().any(|l| l.0 == 2));
    // The uuid comes back with another name: its name text follows the new name.
    r.leave(22);
    r.core.forget(22);
    r.join(22, "Other");
    r.core.joined(22);
    r.settle();
    let snap = r.sink.snap();
    let name = snap
        .names
        .iter()
        .find(|n| n.0 == 22)
        .expect("named")
        .1
        .clone();
    assert_eq!(name, Text::mini("[x] Other"));
}

#[test]
fn a_player_listed_twice_by_the_source_is_served_once() {
    struct Twice(Src);
    impl Source for Twice {
        fn online(&self) -> Vec<u128> {
            let mut v = self.0.online();
            v.extend(self.0.online());
            v
        }
        fn stats(&self) -> Option<ServerNumbers> {
            self.0.stats()
        }
        fn fast(&self, p: u128) -> Option<Fast> {
            self.0.fast(p)
        }
        fn slow(&self, p: u128, n: &[String]) -> Slow {
            self.0.slow(p, n)
        }
        fn resolve(&self, p: Option<u128>, t: &str) -> String {
            self.0.resolve(p, t)
        }
    }
    let r = Rig::new(NAMED, 3);
    let twice = Twice(Src::default());
    for i in 1..=3u128 {
        twice.0.add(i, &format!("P{i}"));
    }
    twice.0.set_tick(0);
    let rep = run_pass(&r.core, &twice, &*r.sink, T0);
    assert_eq!(rep.players, 3);
    assert_eq!(r.sink.count("tab_list"), 3);
}

#[test]
fn the_online_source_glitching_to_empty_does_not_leak_host_entries() {
    let r = Rig::new(&many_entries(5, true), 4);
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 20);
    r.src.blank.store(true, Ordering::Relaxed);
    r.pass();
    r.src.blank.store(false, Ordering::Relaxed);
    // Two players left during the glitch.
    r.leave(1);
    r.leave(2);
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 10, "entries of leavers are freed");
}

#[test]
fn players_that_vanish_without_an_event_free_their_host_entries() {
    let r = Rig::new(&many_entries(5, true), 4);
    r.settle();
    r.leave(3);
    r.settle();
    assert_eq!(r.sink.live_entry_ids(), 15);
}

// ---------------------------------------------------------------------------------------------
// 5. Scale
// ---------------------------------------------------------------------------------------------

#[test]
fn a_thousand_join_leave_cycles_leave_every_cache_empty() {
    let r = Rig::new(many_entries(6, true).as_str(), 3);
    r.settle();
    for i in 0..1000u128 {
        let u = 5000 + i;
        r.join(u, &format!("J{i}"));
        r.core.joined(u);
        if i % 5 == 0 {
            r.pass_at(T0 + i as i64);
        }
        r.core.toggle_player(u);
        let _ = r.core.set_preview(u, "main", 5, T0);
        r.leave(u);
        r.core.forget(u);
    }
    r.settle();
    assert_eq!(lock(&r.core.sent).len(), 3);
    assert_eq!(lock(&r.core.slow).len(), 3);
    assert_eq!(r.core.take_orphans().len(), 0);
    assert_eq!(r.core.preview_count(), 0);
    assert_eq!(r.core.disabled_count(), 0);
    assert!(r.core.churned().len() <= 1000);
    r.core.begin_pass();
    assert!(r.core.churned().is_empty());
    assert_eq!(
        r.sink.live_entry_ids(),
        18,
        "3 players x 6 entries, no leaks"
    );
}

#[test]
fn two_thousand_players_with_per_viewer_entries_are_served_fairly_and_fast() {
    let r = Rig::new(&many_entries(8, true), 2000);
    r.core.max_sends.store(2000, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let mut first_served: HashMap<u128, usize> = HashMap::new();
    let mut passes = 0usize;
    loop {
        let before: HashSet<u128> = lock(&r.core.sent).keys().copied().collect();
        let rep = r.pass_at(T0 + passes as i64);
        passes += 1;
        for (k, c) in lock(&r.core.sent).iter() {
            if !before.contains(k) && c.header.is_some() {
                first_served.entry(*k).or_insert(passes);
            }
        }
        assert!(rep.sent <= 2000 + 80, "the cap holds: {}", rep.sent);
        if rep.complete && rep.sent == 0 {
            break;
        }
        assert!(passes < 100, "never settled");
    }
    let elapsed = started.elapsed();
    assert_eq!(first_served.len(), 2000, "everybody was served");
    // 2000 x (header + 8 entries) = 18000 packets at 2000 per pass: about 9 passes plus the
    // closing one; nobody waits for more than one full cycle.
    assert!(passes <= 14, "{passes} passes");
    let last = first_served.values().copied().max().unwrap_or(0);
    let firsts = first_served.values().copied().min().unwrap_or(0);
    assert!(last - firsts <= 12);
    assert!(elapsed < Duration::from_secs(120), "{elapsed:?}");
    assert_eq!(r.sink.live_entry_ids(), 2000 * 8);
}

#[test]
fn the_send_cap_serves_players_in_a_rotating_order() {
    let r = Rig::new(NAMED, 40);
    r.core.max_sends.store(10, Ordering::Relaxed);
    let mut order: Vec<u128> = Vec::new();
    for i in 0..20 {
        let before: HashSet<u128> = lock(&r.core.sent).keys().copied().collect();
        r.pass_at(T0 + i);
        let mut newly: Vec<u128> = lock(&r.core.sent)
            .keys()
            .copied()
            .filter(|k| !before.contains(k))
            .collect();
        newly.sort_unstable();
        order.extend(newly);
    }
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 40, "nobody starves");
    assert_eq!(order.len(), 40, "nobody is served twice for the first time");
}

// ---------------------------------------------------------------------------------------------
// 6. Time
// ---------------------------------------------------------------------------------------------

#[test]
fn a_preview_does_not_outlive_a_clock_that_jumped_back() {
    let core = Core::new(model::parse("[[tab]]\nname = \"A\"\n").expect("parses"));
    core.set_preview(1, "a", 60, 10_000_000_000).expect("known");
    assert!(core.active_preview(1, 10_000_000_000).is_some());
    // The clock went back by a year: the preview must not last a year.
    let back = 10_000_000_000 - 365 * 86_400_000;
    assert_eq!(core.active_preview(1, back), None);
    assert_eq!(core.preview_count(), 0);
}

#[test]
fn preview_arithmetic_survives_extreme_clocks() {
    let core = Core::new(model::parse("[[tab]]\nname = \"A\"\n").expect("parses"));
    for now in [i64::MIN, -1, 0, i64::MAX - 1, i64::MAX] {
        core.set_preview(1, "a", u32::MAX, now).expect("known");
        let _ = core.active_preview(1, now);
        let _ = core.active_preview(1, i64::MIN);
        let _ = core.active_preview(1, i64::MAX);
        core.sweep_previews(now);
    }
}

#[test]
fn counters_survive_extreme_values() {
    let c = crate::state::Counters::default();
    c.record_pass(u64::MAX);
    c.record_pass(u64::MAX);
    c.record_pass(u64::MAX);
    c.sent.store(u64::MAX, Ordering::Relaxed);
    let r = Rig::new(NAMED, 1);
    r.core
        .counters
        .pass_micros
        .store(u64::MAX, Ordering::Relaxed);
    r.core.counters.passes.store(5, Ordering::Relaxed);
    r.pass();
    let _ = r.core.info();
}

#[test]
fn ticks_near_the_end_of_the_range_render_and_wrap() {
    let toml = r##"
[animations.a]
type = "frames"
frames = ["one", "two", "three"]
interval = 1
[animations.g]
type = "gradient"
text = "hello"
colors = ["#ff0000", "#0000ff"]
interval = 1
bounce = true
[[tab]]
name = "main"
header = ["{anim:a} {anim:g}"]
footer = ["x"]
"##;
    let r = Rig::new(toml, 2);
    for t in [u64::MAX - 2, u64::MAX - 1, u64::MAX, 0, 1] {
        r.src.set_tick(t);
        r.pass();
    }
    assert!(r.sink.count("tab_list") >= 2);
    // No server numbers: the fallback counter wraps instead of overflowing.
    *lock(&r.src.tick) = None;
    r.core.fallback_tick.store(u64::MAX - 3, Ordering::Relaxed);
    for i in 0..8 {
        r.pass_at(T0 + i);
    }
}

#[test]
fn a_server_tick_that_goes_back_refreshes_slow_facts() {
    let r = Rig::new(NAMED, 1);
    r.src.set_tick(10_000);
    r.pass();
    r.src.edit(1, |p| p.prefix = "&c[New] ".into());
    let toml = "[sorting]\nmode = \"none\"\n[names]\nformat = \"{prefix}{player}\"\n[[tab]]\nname = \"main\"\nheader = [\"H\"]\n";
    r.apply(toml);
    r.src.set_tick(10_000);
    r.pass();
    r.src.edit(1, |p| p.prefix = "&a[Back] ".into());
    // The tick counter restarted (server restart behind a proxy, or the stats source changed).
    r.src.set_tick(3);
    r.pass();
    r.pass();
    let snap = r.sink.snap();
    let name = &snap.names.iter().find(|n| n.0 == 1).expect("named").1;
    assert!(format!("{name:?}").contains("[Back] P1"), "{name:?}");
}

#[test]
fn an_error_log_with_a_clock_that_jumps_both_ways_stays_bounded() {
    let r = Rig::new(NAMED, 1);
    r.sink.fail("tab_list", SinkError::Other("down".into()));
    for now in [T0, T0 - 5_000_000, T0 + 5_000_000, i64::MIN, i64::MAX, 0] {
        r.pass_at(now);
    }
    assert!(r.sink.warns().len() <= 6);
}

// ---------------------------------------------------------------------------------------------
// 7. The config file
// ---------------------------------------------------------------------------------------------

mod files {
    use super::*;
    use crate::lifecycle::{
        MAX_CONFIG_BYTES, apply_text, config_or_default, config_or_default_from, decode_config,
        embedded_default, evaluate, read_config_file, warnings_of,
    };

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("stab-chaos-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn missing_directory_and_special_names_fall_back_with_a_reason() {
        let dir = scratch("names");
        let missing = read_config_file(&dir.join("config.toml"));
        let why = missing.expect_err("missing");
        assert!(why.starts_with("config.toml"), "{why}");
        let sub = dir.join("config.toml");
        std::fs::create_dir(&sub).expect("dir");
        let why = read_config_file(&sub).expect_err("directory");
        assert!(why.contains("not a regular file"), "{why}");
        let (cfg, msgs) = config_or_default_from(read_config_file(&sub));
        assert_eq!(cfg, embedded_default());
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].ends_with("using the built-in default"), "{msgs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn links_to_files_work_and_links_to_directories_do_not() {
        let dir = scratch("links");
        let real = dir.join("real.toml");
        std::fs::write(&real, b"[general]\nupdate_ticks = 9\n").expect("write");
        let link = dir.join("config.toml");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&real, &link).is_ok();
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&real, &link).is_ok();
        if made {
            let text = read_config_file(&link).expect("a link to a file reads");
            assert!(text.contains("update_ticks = 9"));
            let _ = std::fs::remove_file(&link);
            #[cfg(unix)]
            let made_dir = std::os::unix::fs::symlink(&dir, &link).is_ok();
            #[cfg(windows)]
            let made_dir = std::os::windows::fs::symlink_dir(&dir, &link).is_ok();
            if made_dir {
                assert!(read_config_file(&link).is_err());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_open_is_an_error_not_a_panic() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = scratch("locked");
        let file = dir.join("config.toml");
        std::fs::write(&file, b"[general]\n").expect("write");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&file)
            .expect("lock");
        let result = read_config_file(&file);
        drop(held);
        assert!(result.is_err());
        let (cfg, msgs) = config_or_default_from(result);
        assert_eq!(cfg, embedded_default());
        assert!(!msgs.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_an_error_not_a_panic() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("unreadable");
        let file = dir.join("config.toml");
        std::fs::write(&file, b"[general]\n").expect("write");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let result = read_config_file(&file);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        // A superuser can read it anyway.
        if let Err(why) = result {
            assert!(why.starts_with("config.toml"), "{why}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes_boundaries_and_bad_encodings() {
        let dir = scratch("sizes");
        let file = dir.join("config.toml");
        let mut exactly = vec![b'#'; MAX_CONFIG_BYTES as usize - 1];
        exactly.push(b'\n');
        std::fs::write(&file, &exactly).expect("write");
        assert!(read_config_file(&file).is_ok(), "exactly the cap");
        exactly.push(b'\n');
        std::fs::write(&file, &exactly).expect("write");
        assert!(read_config_file(&file).is_err(), "one byte more");
        std::fs::write(&file, b"").expect("write");
        let text = read_config_file(&file).expect("an empty file reads");
        let (cfg, msgs) = config_or_default(Some(&text));
        assert!(!cfg.tab.is_empty() || msgs.iter().any(|m| m.contains("tab")));
        for bytes in [
            &b"\xFF\xFE[general]"[..],
            b"\xC0\xAF",
            b"[general]\n\xED\xA0\x80",
            b"\xEF\xBB",
        ] {
            std::fs::write(&file, bytes).expect("write");
            let why = read_config_file(&file).expect_err("not UTF-8");
            assert!(why.contains("UTF-8"), "{why}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn byte_order_marks_in_any_number_are_dropped() {
        let one = decode_config(b"\xEF\xBB\xBF[general]\n").expect("one");
        assert!(one.starts_with("[general]"));
        let two = decode_config(b"\xEF\xBB\xBF\xEF\xBB\xBF[general]\n").expect("two");
        assert!(two.starts_with("[general]"), "{two:?}");
        let inside = decode_config("[general]\n\u{feff}update_ticks = 5\n".as_bytes());
        assert!(inside.is_ok());
        assert!(apply_text(&Core::new(Config::default()), "\u{feff}\u{feff}[general]\n").is_ok());
    }

    #[test]
    fn hostile_text_never_panics_and_always_leaves_a_working_config() {
        let mut texts: Vec<String> = vec![
            String::new(),
            "\0".into(),
            "[[tab]]\n".repeat(10_000),
            "[general]\nupdate_ticks = 99999999999999999999\n".into(),
            "[general]\nupdate_ticks = -1\n".into(),
            "[[entries]]\nid = \"a\"\n".repeat(100),
            "a = [".repeat(5000),
            "\r\n\r\n[general]\r\nupdate_ticks = 4\r\n".into(),
            "[general]\nupdate_ticks = 4\n\u{202e}\u{1F600}".into(),
            format!("[[tab]]\nname = \"{}\"\n", "x".repeat(100_000)),
        ];
        texts.push("x".repeat(500_000));
        for t in &texts {
            let (cfg, _msgs) = config_or_default(Some(t));
            let r = Rig::new(NAMED, 2);
            r.core.apply_config(cfg);
            r.settle();
            assert!(r.sink.snap().lists.len() <= 2);
        }
    }

    #[test]
    fn a_config_with_zero_profiles_parses_warns_and_still_shows_the_built_in_tab() {
        for text in ["", "[general]\nupdate_ticks = 5\n", "# only a comment\n"] {
            let (cfg, warnings) = evaluate(text).expect("parses");
            assert!(cfg.tab.is_empty());
            assert!(
                warnings_of(&cfg).iter().any(|w| w.contains("[[tab]]")),
                "{text:?}: {warnings:?}"
            );
            assert!(
                warnings.iter().any(|w| w.contains("[[tab]]")),
                "{text:?}: {warnings:?}"
            );
            let r = Rig::new(EMPTY, 2);
            r.core.apply_config(cfg);
            r.settle();
            let snap = r.sink.snap();
            assert_eq!(snap.lists.len(), 2, "the built-in tab is shown");
        }
    }

    #[test]
    fn a_reload_to_a_broken_file_keeps_the_running_config_and_says_why() {
        let core = Core::new(model::parse(SCEN).expect("parses"));
        let err = apply_text(&core, "[general]\nupdate_ticks = \"x\"\n").expect_err("broken");
        assert!(!err.is_empty());
        assert_eq!(core.config().tab.len(), 2);
        let err = apply_text(&core, "\0\0\0").expect_err("junk");
        assert!(!err.is_empty());
        assert_eq!(core.config().entries.len(), 4);
    }
}

#[test]
fn reload_warnings_list_every_message_once() {
    let text = "[general]\nupdate_ticks = 500\nmystery = 1\n[[tab]]\nname = \"a\"\n";
    let (cfg, _) = crate::lifecycle::evaluate(text).expect("parses");
    let w = crate::lifecycle::warnings_of(&cfg);
    let unique: HashSet<&String> = w.iter().collect();
    assert_eq!(unique.len(), w.len(), "{w:?}");
    assert!(w.iter().any(|m| m.contains("mystery")));
}

#[test]
fn toggle_off_removes_own_lines_and_per_viewer_entries_but_keeps_global_ones() {
    let r = Rig::new(SCEN, 3);
    r.settle();
    assert!(r.sink.snap().entries.iter().any(|((v, _), _)| *v == 1));
    r.core.toggle_player(1);
    r.settle();
    let snap = r.sink.snap();
    assert!(
        !snap.lists.iter().any(|l| l.0 == 1),
        "header and footer are empty"
    );
    assert!(
        !snap.entries.iter().any(|((v, _), _)| *v == 1),
        "no per-viewer entry"
    );
    assert!(
        snap.entries.iter().any(|((v, _), _)| *v == 0),
        "global entries stay"
    );
    assert!(snap.lists.iter().any(|l| l.0 == 3));
    r.core.toggle_player(1);
    r.settle();
    assert_eq!(r.sink.snap(), reference(SCEN, 3));
}

#[test]
fn a_toggle_or_preview_that_arrives_after_the_leave_does_not_haunt_the_next_session() {
    let r = Rig::new(many_entries(1, false).as_str(), 1);
    r.settle();
    r.leave(9);
    r.core.forget(9);
    r.core.toggle_player(9);
    let _ = r.core.set_preview(9, "main", 60, T0);
    r.join(9, "P9");
    r.core.joined(9);
    assert!(!r.core.is_disabled(9));
    assert_eq!(r.core.active_preview(9, T0), None);
}
