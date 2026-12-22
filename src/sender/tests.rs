//! The pass against a recording sink and a fake source: no server needed.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use super::*;
use crate::facts::{Fast, Slow};
use crate::model;

const T0: i64 = 1_000_000;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    TabList(u128, Text, Text),
    Name(u128, Text),
    Order(u128, i32),
    List(u128, u128, bool),
    EntryAll(EntrySpec),
    EntryViewer(u128, EntrySpec),
    RemoveAll(u128),
    RemoveViewer(u128, u128),
    Skin(String),
    Warn(String),
}

#[derive(Default)]
struct RecordingSink {
    calls: Mutex<Vec<Call>>,
    /// Players for which `tab_list` answers "not found".
    gone: Mutex<HashSet<u128>>,
    /// `tab_list` fails with an error.
    fail_tab_list: Mutex<bool>,
}

impl RecordingSink {
    fn push(&self, c: Call) -> SinkResult {
        lock(&self.calls).push(c);
        Ok(())
    }
    fn take(&self) -> Vec<Call> {
        std::mem::take(&mut *lock(&self.calls))
    }
}

impl Sink for RecordingSink {
    fn tab_list(&self, player: u128, header: &Text, footer: &Text) -> SinkResult {
        if lock(&self.gone).contains(&player) {
            return Err(SinkError::NotFound);
        }
        if *lock(&self.fail_tab_list) {
            return Err(SinkError::Other("boom".into()));
        }
        self.push(Call::TabList(player, header.clone(), footer.clone()))
    }
    fn set_list_name(&self, player: u128, name: &Text) -> SinkResult {
        self.push(Call::Name(player, name.clone()))
    }
    fn set_list_order(&self, player: u128, order: i32) -> SinkResult {
        self.push(Call::Order(player, order))
    }
    fn list_player(&self, viewer: u128, target: u128, listed: bool) -> SinkResult {
        self.push(Call::List(viewer, target, listed))
    }
    fn entry_everyone(&self, entry: &EntrySpec) -> SinkResult {
        self.push(Call::EntryAll(entry.clone()))
    }
    fn entry_viewer(&self, viewer: u128, entry: &EntrySpec) -> SinkResult {
        self.push(Call::EntryViewer(viewer, entry.clone()))
    }
    fn remove_everyone(&self, uuid: u128) -> SinkResult {
        self.push(Call::RemoveAll(uuid))
    }
    fn remove_viewer(&self, viewer: u128, uuid: u128) -> SinkResult {
        self.push(Call::RemoveViewer(viewer, uuid))
    }
    fn request_skin(&self, name: &str) {
        let _ = self.push(Call::Skin(name.to_string()));
    }
    fn warn(&self, message: &str) {
        let _ = self.push(Call::Warn(message.to_string()));
    }
}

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
struct FakeSource {
    players: Mutex<Vec<P>>,
    tick: Mutex<Option<u64>>,
    resolves: Mutex<Vec<String>>,
}

impl FakeSource {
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

impl Source for FakeSource {
    fn online(&self) -> Vec<u128> {
        lock(&self.players).iter().map(|p| p.uuid).collect()
    }
    fn stats(&self) -> Option<ServerNumbers> {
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
        lock(&self.players)
            .iter()
            .find(|p| p.uuid == player)
            .map(|p| Slow {
                groups: p.groups.clone(),
                prefix: p.prefix.clone(),
                suffix: String::new(),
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
        lock(&self.resolves).push(text.to_string());
        text.replace("%x%", "X")
    }
}

struct H {
    core: Core,
    src: FakeSource,
    sink: RecordingSink,
}

impl H {
    fn new(toml: &str) -> Self {
        let cfg = model::parse(toml).expect("test config parses");
        let h = H {
            core: Core::new(cfg),
            src: FakeSource::default(),
            sink: RecordingSink::default(),
        };
        h.src.set_tick(0);
        h
    }

    fn with_players(toml: &str, n: u128) -> Self {
        let h = Self::new(toml);
        for i in 1..=n {
            h.src.add(i, &format!("P{i}"));
        }
        h
    }

    fn pass(&self) -> PassReport {
        run_pass(&self.core, &self.src, &self.sink, T0)
    }

    fn pass_at(&self, now: i64) -> PassReport {
        run_pass(&self.core, &self.src, &self.sink, now)
    }

    /// Passes until one is complete; returns the calls of all of them.
    fn settle(&self) -> Vec<Call> {
        let mut all = Vec::new();
        for _ in 0..200 {
            let r = self.pass();
            all.extend(self.sink.take());
            if r.complete {
                return all;
            }
        }
        panic!("the pass never completed");
    }

    fn calls(&self) -> Vec<Call> {
        self.sink.take()
    }

    fn apply(&self, toml: &str) {
        self.core
            .apply_config(model::parse(toml).expect("test config parses"));
    }
}

const BASE: &str = r#"
[sorting]
mode = "none"
[[tab]]
name = "main"
header = ["Hello"]
footer = ["Bye"]
"#;

const ANIMATED: &str = r#"
[sorting]
mode = "none"
[animations.a]
type = "frames"
frames = ["one", "two"]
interval = 1
[[tab]]
name = "main"
header = ["{anim:a}"]
footer = ["foot"]
"#;

fn tab_lists(calls: &[Call]) -> Vec<(u128, Text, Text)> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::TabList(p, h, f) => Some((*p, h.clone(), f.clone())),
            _ => None,
        })
        .collect()
}

fn count(calls: &[Call], f: impl Fn(&Call) -> bool) -> usize {
    calls.iter().filter(|c| f(c)).count()
}

fn id(entry: &str) -> u128 {
    uuid_of(entry).1
}

#[test]
fn nobody_online_does_nothing_and_is_complete() {
    let h = H::new(BASE);
    let r = h.pass();
    assert!(r.complete);
    assert_eq!(r.players, 0);
    assert!(h.calls().is_empty());
    assert_eq!(h.core.online.load(Ordering::Relaxed), 0);
}

#[test]
fn the_first_pass_sends_header_footer_and_name() {
    let h = H::with_players(BASE, 1);
    let r = h.pass();
    let calls = h.calls();
    assert!(r.complete);
    assert_eq!(
        calls[0],
        Call::TabList(1, Text::mini("Hello"), Text::mini("Bye"))
    );
    assert_eq!(calls[1], Call::Name(1, Text::mini("P1")));
    assert_eq!(calls.len(), 2, "order 0 is the default and is not sent");
    assert_eq!(r.sent, 2);
}

#[test]
fn an_unchanged_second_pass_sends_nothing() {
    let h = H::with_players(BASE, 3);
    h.pass();
    h.calls();
    let r = h.pass();
    assert_eq!(r.sent, 0);
    assert!(r.skipped > 0);
    assert!(h.calls().is_empty());
}

#[test]
fn counters_follow_the_passes() {
    let h = H::with_players(BASE, 2);
    h.pass();
    h.pass();
    assert_eq!(h.core.counters.sent.load(Ordering::Relaxed), 4);
    assert!(h.core.counters.skipped.load(Ordering::Relaxed) > 0);
    assert_eq!(h.core.counters.passes.load(Ordering::Relaxed), 2);
}

#[test]
fn an_animation_step_sends_one_tab_list_per_player() {
    let h = H::with_players(ANIMATED, 4);
    h.pass();
    h.calls();
    h.src.set_tick(1);
    h.pass();
    let calls = h.calls();
    assert_eq!(calls.len(), 4);
    for (_, header, _) in tab_lists(&calls) {
        assert_eq!(header, Text::mini("two"));
    }
    h.pass();
    assert!(h.calls().is_empty(), "same tick again: nothing");
}

#[test]
fn a_thousand_unchanged_players_send_zero_packets() {
    let h = H::with_players(ANIMATED, 1000);
    let first = h.settle();
    assert_eq!(count(&first, |c| matches!(c, Call::TabList(..))), 1000);
    let r = h.pass();
    assert_eq!(r.sent, 0);
    assert!(r.complete);
    assert!(h.calls().is_empty());
    assert_eq!(r.players, 1000);
}

#[test]
fn a_thousand_players_get_exactly_one_packet_per_animation_change() {
    let h = H::with_players(ANIMATED, 1000);
    h.settle();
    for tick in 1..=4 {
        h.src.set_tick(tick);
        let calls = h.settle();
        assert_eq!(calls.len(), 1000, "tick {tick}");
        let mut players: Vec<u128> = tab_lists(&calls).iter().map(|c| c.0).collect();
        players.sort_unstable();
        players.dedup();
        assert_eq!(players.len(), 1000);
    }
}

#[test]
fn joining_and_leaving_players_only_cost_their_own_packets() {
    let h = H::with_players(BASE, 5);
    h.pass();
    h.calls();
    h.src.add(6, "P6");
    h.core.joined(6);
    h.pass();
    let calls = h.calls();
    assert_eq!(calls.len(), 2);
    assert!(
        calls
            .iter()
            .all(|c| matches!(c, Call::TabList(6, ..) | Call::Name(6, _)))
    );
    h.src.remove(3);
    h.core.forget(3);
    h.pass();
    assert!(h.calls().is_empty());
    assert!(!lock(&h.core.sent).contains_key(&3));
    h.src.add(3, "P3");
    h.core.joined(3);
    h.pass();
    assert_eq!(
        h.calls().len(),
        2,
        "a rejoining player gets everything again"
    );
}

#[test]
fn caches_of_players_that_vanished_without_an_event_are_dropped() {
    let h = H::with_players(BASE, 3);
    h.pass();
    h.src.remove(2);
    h.pass();
    assert!(!lock(&h.core.sent).contains_key(&2));
    assert_eq!(lock(&h.core.sent).len(), 2);
}

#[test]
fn heavy_join_leave_churn_stays_consistent() {
    let h = H::with_players(BASE, 20);
    h.pass();
    h.calls();
    for round in 0..30u128 {
        let who = 1 + round % 20;
        h.src.remove(who);
        h.core.forget(who);
        h.pass();
        assert!(h.calls().is_empty(), "a leave sends nothing");
        h.src.add(who, &format!("P{who}"));
        h.core.joined(who);
        h.pass();
        let calls = h.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| match c {
            Call::TabList(p, ..) | Call::Name(p, _) => *p == who,
            _ => false,
        }));
    }
    assert_eq!(lock(&h.core.sent).len(), 20);
}

#[test]
fn hidden_players_are_unlisted_for_others_and_listed_again() {
    let h = H::with_players(BASE, 3);
    h.pass();
    h.calls();
    h.src
        .edit(2, |p| p.perms.push("soulshale-simpletablist.hidden".into()));
    h.core.mark_dirty(2);
    h.pass();
    let calls = h.calls();
    assert_eq!(count(&calls, |c| matches!(c, Call::List(_, 2, false))), 2);
    assert!(calls.contains(&Call::List(1, 2, false)));
    assert!(calls.contains(&Call::List(3, 2, false)));
    assert!(
        !calls.contains(&Call::List(2, 2, false)),
        "never its own entry"
    );
    h.pass();
    assert!(h.calls().is_empty(), "tracked: no repeated unlisting");
    h.src.edit(2, |p| p.perms.clear());
    h.core.mark_dirty(2);
    h.pass();
    let calls = h.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls.contains(&Call::List(1, 2, true)));
    assert!(calls.contains(&Call::List(3, 2, true)));
}

#[test]
fn a_new_viewer_unlists_the_already_hidden() {
    let h = H::with_players(BASE, 2);
    h.src
        .edit(1, |p| p.perms.push("soulshale-simpletablist.hidden".into()));
    h.pass();
    h.calls();
    h.src.add(9, "New");
    h.core.joined(9);
    h.pass();
    assert!(h.calls().contains(&Call::List(9, 1, false)));
}

#[test]
fn a_hidden_player_that_returns_visible_is_listed_again() {
    let h = H::with_players(BASE, 2);
    h.src
        .edit(2, |p| p.perms.push("soulshale-simpletablist.hidden".into()));
    h.pass();
    h.calls();
    h.src.remove(2);
    h.core.forget(2);
    h.pass();
    assert!(h.calls().iter().all(|c| !matches!(c, Call::List(..))));
    h.src.add(2, "P2");
    h.core.joined(2);
    h.pass();
    assert!(h.calls().contains(&Call::List(1, 2, true)));
}

#[test]
fn unlist_all_unlists_everybody_for_everybody_else() {
    let h = H::with_players("[hide]\nunlist_all = true\n[sorting]\nmode = \"none\"\n", 3);
    h.settle();
    h.pass();
    assert!(h.calls().is_empty());
    let sent = lock(&h.core.sent);
    assert!(sent.values().all(|c| c.unlisted.len() == 2));
}

#[test]
fn a_global_entry_is_sent_once_and_again_when_it_changes() {
    let toml = format!(
        "{BASE}\n[[entries]]\nid = \"title\"\ntext = \"<gold>Top\"\norder = 1000000\nlatency = 5\n"
    );
    let h = H::with_players(&toml, 2);
    h.pass();
    let calls = h.calls();
    let entry = calls
        .iter()
        .find_map(|c| match c {
            Call::EntryAll(e) => Some(e.clone()),
            _ => None,
        })
        .expect("a global entry");
    assert_eq!(entry.uuid, id("title"));
    assert!(entry.name.len() <= 16 && !entry.name.is_empty());
    assert_eq!(entry.order, 1_000_000);
    assert_eq!(entry.latency, 5);
    assert_eq!(entry.text, Text::mini("<gold>Top"));
    assert_eq!(count(&calls, |c| matches!(c, Call::EntryAll(_))), 1);
    h.pass();
    assert!(h.calls().is_empty());
    h.apply(&toml.replace("<gold>Top", "<red>Changed"));
    h.pass();
    let calls = h.calls();
    assert_eq!(count(&calls, |c| matches!(c, Call::EntryAll(_))), 1);
}

#[test]
fn a_blank_entry_text_becomes_a_space() {
    let toml = format!("{BASE}\n[[entries]]\nid = \"gap\"\ntext = \"\"\n");
    let h = H::with_players(&toml, 1);
    h.pass();
    let spec = h
        .calls()
        .into_iter()
        .find_map(|c| match c {
            Call::EntryAll(e) => Some(e),
            _ => None,
        })
        .expect("entry");
    assert_eq!(spec.text, Text::plain(" "));
}

#[test]
fn duplicate_entry_ids_are_sent_once() {
    let toml = format!(
        "{BASE}\n[[entries]]\nid = \"a\"\ntext = \"1\"\n[[entries]]\nid = \"a\"\ntext = \"2\"\n"
    );
    let h = H::with_players(&toml, 1);
    h.pass();
    assert_eq!(count(&h.calls(), |c| matches!(c, Call::EntryAll(_))), 1);
}

const PER_VIEWER: &str = r#"
[sorting]
mode = "none"
[[tab]]
name = "nether"
worlds = ["world_nether"]
header = ["N"]
[[tab]]
name = "main"
header = ["M"]
[[entries]]
id = "only_nether"
text = "Nether line"
profiles = ["nether"]
"#;

#[test]
fn profile_bound_entries_go_to_matching_viewers_and_leave_with_the_profile() {
    let h = H::with_players(PER_VIEWER, 2);
    h.src.edit(2, |p| p.world = "world_nether".into());
    h.pass();
    let calls = h.calls();
    assert_eq!(count(&calls, |c| matches!(c, Call::EntryViewer(2, _))), 1);
    assert_eq!(count(&calls, |c| matches!(c, Call::EntryViewer(1, _))), 0);
    assert_eq!(count(&calls, |c| matches!(c, Call::EntryAll(_))), 0);
    h.src.edit(2, |p| p.world = "world".into());
    h.core.mark_dirty(2);
    h.pass();
    let calls = h.calls();
    assert!(calls.contains(&Call::RemoveViewer(2, id("only_nether"))));
    assert!(lock(&h.core.sent)[&2].entries.is_empty());
}

#[test]
fn the_profile_follows_the_world() {
    let h = H::with_players(PER_VIEWER, 1);
    h.pass();
    h.calls();
    assert_eq!(h.core.profile_of(1).as_deref(), Some("main"));
    h.src.edit(1, |p| p.world = "world_nether".into());
    h.pass();
    let calls = h.calls();
    let lists = tab_lists(&calls);
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].1, Text::mini("N"));
    assert_eq!(h.core.profile_of(1).as_deref(), Some("nether"));
}

#[test]
fn reload_removes_stale_fake_entries_everywhere() {
    let toml = format!("{PER_VIEWER}\n[[entries]]\nid = \"everyone\"\ntext = \"Hi\"\n");
    let h = H::with_players(&toml, 2);
    h.src.edit(1, |p| p.world = "world_nether".into());
    h.pass();
    let first = h.calls();
    assert_eq!(count(&first, |c| matches!(c, Call::EntryAll(_))), 1);
    assert_eq!(count(&first, |c| matches!(c, Call::EntryViewer(1, _))), 1);
    h.apply(BASE);
    h.pass();
    let calls = h.calls();
    assert!(calls.contains(&Call::RemoveAll(id("everyone"))));
    assert!(calls.contains(&Call::RemoveViewer(1, id("only_nether"))));
    assert!(lock(&h.core.global_entries).is_empty());
    h.pass();
    assert!(
        h.calls()
            .iter()
            .all(|c| !matches!(c, Call::RemoveAll(_) | Call::RemoveViewer(..))),
        "removed once"
    );
}

#[test]
fn a_skin_is_requested_once_and_the_entry_is_updated_when_it_arrives() {
    let toml = format!("{BASE}\n[[entries]]\nid = \"face\"\ntext = \"x\"\nskin = \"Notch\"\n");
    let h = H::with_players(&toml, 1);
    h.pass();
    let calls = h.calls();
    assert_eq!(
        count(&calls, |c| matches!(c, Call::Skin(n) if n == "Notch")),
        1
    );
    h.pass();
    assert!(
        h.calls().is_empty(),
        "still waiting: no new request, no resend"
    );
    h.core
        .skins
        .set_ready("notch", "[{\"name\":\"textures\"}]".into());
    h.pass();
    let calls = h.calls();
    let spec = calls
        .iter()
        .find_map(|c| match c {
            Call::EntryAll(e) => Some(e.clone()),
            _ => None,
        })
        .expect("resent with the skin");
    assert_eq!(
        spec.properties.as_deref(),
        Some("[{\"name\":\"textures\"}]")
    );
}

#[test]
fn a_failed_skin_keeps_the_default_skin_and_retries_later() {
    let toml = format!("{BASE}\n[[entries]]\nid = \"face\"\ntext = \"x\"\nskin = \"Nobody\"\n");
    let h = H::with_players(&toml, 1);
    h.pass_at(T0);
    h.calls();
    h.core.skins.set_failed("nobody", T0);
    h.pass_at(T0 + 1000);
    assert!(h.calls().is_empty());
    h.pass_at(T0 + crate::facts::SKIN_RETRY_MS);
    assert_eq!(count(&h.calls(), |c| matches!(c, Call::Skin(_))), 1);
}

#[test]
fn a_disabled_player_gets_an_empty_tab_list_and_it_comes_back() {
    let h = H::with_players(BASE, 2);
    h.pass();
    h.calls();
    assert!(!h.core.toggle_player(1));
    h.pass();
    let calls = h.calls();
    assert_eq!(
        calls,
        vec![Call::TabList(1, Text::mini(""), Text::mini(""))]
    );
    h.pass();
    assert!(h.calls().is_empty());
    assert!(h.core.toggle_player(1));
    h.pass();
    let lists = tab_lists(&h.calls());
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].1, Text::mini("Hello"));
}

#[test]
fn a_preview_replaces_the_tab_until_it_expires() {
    let toml = format!("{BASE}\n[[tab]]\nname = \"staff\"\nheader = [\"S\"]\npriority = -1\n");
    let h = H::with_players(&toml, 1);
    h.pass_at(T0);
    h.calls();
    assert!(h.core.set_preview(1, "staff", 10, T0).is_ok());
    h.pass_at(T0 + 1000);
    let lists = tab_lists(&h.calls());
    assert_eq!(lists[0].1, Text::mini("S"));
    assert_eq!(h.core.profile_of(1).as_deref(), Some("staff"));
    h.pass_at(T0 + 5000);
    assert!(h.calls().is_empty());
    h.pass_at(T0 + 10_000);
    let lists = tab_lists(&h.calls());
    assert_eq!(lists[0].1, Text::mini("Hello"));
    assert_eq!(h.core.profile_of(1).as_deref(), Some("main"));
}

#[test]
fn without_any_tab_the_built_in_one_is_used() {
    let h = H::with_players("[sorting]\nmode = \"none\"\n", 1);
    h.pass();
    let lists = tab_lists(&h.calls());
    assert_eq!(lists.len(), 1);
    assert_eq!(h.core.profile_of(1).as_deref(), Some("default"));
    assert_ne!(lists[0].1, Text::mini(""));
}

#[test]
fn when_no_configured_tab_matches_the_lists_are_empty() {
    let toml = "[sorting]\nmode = \"none\"\n[[tab]]\nname = \"x\"\nworlds = [\"nowhere\"]\nheader = [\"H\"]\n";
    let h = H::with_players(toml, 1);
    h.pass();
    let lists = tab_lists(&h.calls());
    assert_eq!(lists, vec![(1, Text::mini(""), Text::mini(""))]);
    assert_eq!(h.core.profile_of(1), None);
}

#[test]
fn the_name_follows_prefix_changes_and_only_then() {
    let toml = format!("{BASE}\n[names]\nformat = \"{{prefix}}{{player}}\"\n");
    let h = H::with_players(&toml, 1);
    h.src.edit(1, |p| p.prefix = "&c[A] ".into());
    h.pass();
    let calls = h.calls();
    assert!(calls.contains(&Call::Name(1, Text::mini("<red>[A] P1"))));
    h.src.edit(1, |p| p.prefix = "&a[B] ".into());
    h.pass();
    assert!(h.calls().is_empty(), "the old prefix is cached for a while");
    h.core.mark_dirty(1);
    h.pass();
    let calls = h.calls();
    assert_eq!(calls, vec![Call::Name(1, Text::mini("<green>[B] P1"))]);
}

#[test]
fn an_empty_name_resets_the_list_name() {
    let toml = format!("{BASE}\n[names]\nformat = \"\"\n");
    let h = H::with_players(&toml, 1);
    h.pass();
    assert!(h.calls().contains(&Call::Name(1, Text::plain(""))));
}

#[test]
fn the_sort_order_is_sent_on_change_only() {
    let toml =
        "[sorting]\nmode = \"groups\"\ngroups = [\"admin\", \"mod\"]\n[[tab]]\nname = \"m\"\n";
    let h = H::with_players(toml, 1);
    h.pass();
    assert!(h.calls().contains(&Call::Order(1, 98_000)));
    h.pass();
    assert!(h.calls().is_empty());
    h.src.edit(1, |p| p.groups = vec!["admin".into()]);
    h.core.mark_dirty(1);
    h.pass();
    assert_eq!(h.calls(), vec![Call::Order(1, 100_000)]);
}

#[test]
fn groups_sorting_without_groups_sends_no_order_at_all() {
    let h = H::with_players("[[tab]]\nname = \"m\"\n", 3);
    h.pass();
    assert_eq!(count(&h.calls(), |c| matches!(c, Call::Order(..))), 0);
}

#[test]
fn a_resend_mark_sends_header_and_footer_again() {
    let h = H::with_players(BASE, 1);
    h.pass();
    h.calls();
    h.core.mark_resend(1);
    h.pass();
    assert_eq!(h.calls().len(), 1);
    h.pass();
    assert!(h.calls().is_empty());
}

#[test]
fn a_player_that_is_gone_is_skipped_without_a_cache() {
    let h = H::with_players(BASE, 2);
    lock(&h.sink.gone).insert(1);
    h.pass();
    assert!(!lock(&h.core.sent).contains_key(&1));
    assert!(lock(&h.core.sent).contains_key(&2));
    lock(&h.sink.gone).clear();
    h.pass();
    assert!(tab_lists(&h.calls()).iter().any(|c| c.0 == 1));
}

#[test]
fn an_error_is_logged_once_a_minute_and_retried_every_pass() {
    let h = H::with_players(BASE, 1);
    *lock(&h.sink.fail_tab_list) = true;
    h.pass_at(T0);
    h.pass_at(T0 + 1000);
    h.pass_at(T0 + 2000);
    let warns = count(&h.calls(), |c| matches!(c, Call::Warn(_)));
    assert_eq!(warns, 1);
    h.pass_at(T0 + 61_000);
    assert_eq!(count(&h.calls(), |c| matches!(c, Call::Warn(_))), 1);
    *lock(&h.sink.fail_tab_list) = false;
    h.pass_at(T0 + 62_000);
    assert_eq!(tab_lists(&h.calls()).len(), 1, "retried and sent");
}

#[test]
fn the_send_cap_spreads_work_over_passes_without_starving_anybody() {
    let h = H::with_players(BASE, 10);
    h.core.max_sends.store(3, Ordering::Relaxed);
    let first = h.pass();
    assert!(!first.complete);
    let mut all = h.calls();
    let mut passes = 1;
    while passes < 50 {
        let r = h.pass();
        all.extend(h.calls());
        passes += 1;
        if r.complete && r.sent == 0 {
            break;
        }
    }
    let mut players: Vec<u128> = tab_lists(&all).iter().map(|c| c.0).collect();
    players.sort_unstable();
    assert_eq!(
        players,
        (1..=10).collect::<Vec<u128>>(),
        "each exactly once"
    );
    assert_eq!(count(&all, |c| matches!(c, Call::Name(..))), 10);
}

#[test]
fn placeholders_are_resolved_only_for_text_that_has_them() {
    let toml = "[sorting]\nmode = \"none\"\n[[tab]]\nname = \"m\"\nheader = [\"Hello {player}\", \"%x%\"]\nfooter = [\"plain\"]\n";
    let h = H::with_players(toml, 1);
    h.pass();
    let lists = tab_lists(&h.calls());
    assert_eq!(lists[0].1, Text::mini("Hello P1\nX"));
    let resolves = lock(&h.src.resolves).clone();
    assert!(resolves.iter().all(|r| r.contains('%') || r.contains('{')));
    assert!(resolves.contains(&"%x%".to_string()));
    assert!(!resolves.contains(&"plain".to_string()));
}

#[test]
fn placeholders_can_be_switched_off() {
    let toml = "[general]\nplaceholders = false\n[sorting]\nmode = \"none\"\n[[tab]]\nname = \"m\"\nheader = [\"%x%\"]\n";
    let h = H::with_players(toml, 1);
    h.pass();
    assert!(lock(&h.src.resolves).is_empty());
    assert_eq!(tab_lists(&h.calls())[0].1, Text::mini("%x%"));
}

#[test]
fn without_server_stats_the_animation_still_advances() {
    let h = H::with_players(ANIMATED, 1);
    *lock(&h.src.tick) = None;
    h.pass();
    let first = tab_lists(&h.calls());
    h.pass();
    let second = tab_lists(&h.calls());
    assert_eq!(first.len(), 1);
    assert_eq!(
        second.len(),
        1,
        "the fallback tick moved by update_ticks (5) and flipped"
    );
}

#[test]
fn a_config_swap_with_a_new_header_resends_to_everybody() {
    let h = H::with_players(BASE, 3);
    h.pass();
    h.calls();
    h.apply(&BASE.replace("Hello", "Changed"));
    h.pass();
    assert_eq!(tab_lists(&h.calls()).len(), 3);
}

#[test]
fn a_leaver_during_a_pass_does_not_come_back_into_the_cache() {
    let h = H::with_players(BASE, 1);
    h.pass();
    h.core.forget(1);
    assert!(h.core.has_left(1));
    assert!(!lock(&h.core.sent).contains_key(&1));
}

#[test]
fn shutdown_takes_everything_back() {
    let toml = format!(
        "{PER_VIEWER}\n[[entries]]\nid = \"everyone\"\ntext = \"Hi\"\n[names]\nformat = \"{{player}}!\"\n"
    );
    let h = H::with_players(&toml, 2);
    h.src.edit(1, |p| p.world = "world_nether".into());
    h.src
        .edit(2, |p| p.perms.push("soulshale-simpletablist.hidden".into()));
    h.pass();
    h.calls();
    shutdown(&h.core, &h.sink);
    let calls = h.calls();
    assert!(calls.contains(&Call::RemoveAll(id("everyone"))));
    assert!(calls.contains(&Call::RemoveViewer(1, id("only_nether"))));
    assert!(calls.contains(&Call::List(1, 2, true)));
    assert!(calls.contains(&Call::Name(1, Text::plain(""))));
    assert!(calls.contains(&Call::Name(2, Text::plain(""))));
    assert_eq!(count(&calls, |c| matches!(c, Call::TabList(..))), 2);
    assert!(lock(&h.core.sent).is_empty());
    assert!(lock(&h.core.global_entries).is_empty());
}

#[test]
fn shutdown_of_an_empty_state_does_nothing() {
    let h = H::new(BASE);
    shutdown(&h.core, &h.sink);
    assert!(h.calls().is_empty());
}

#[test]
fn odd_player_names_and_texts_never_panic() {
    let toml = "[names]\nformat = \"{prefix}{player}<<{\"\n[[tab]]\nname = \"m\"\nheader = [\"<\", \"{\", \"%\", \"\\u0000\", \"{anim:nope}\"]\nfooter = [\"<gradient:\"]\n";
    let h = H::new(toml);
    for (i, n) in [
        "",
        "<red>",
        "{player}",
        "\u{1F600}",
        "%x%",
        &"x".repeat(5000),
    ]
    .iter()
    .enumerate()
    {
        h.src.add(i as u128 + 1, n);
    }
    h.src.edit(1, |p| p.prefix = "&#zz<".into());
    h.pass();
    h.pass();
    assert!(h.calls().len() >= 6);
}
