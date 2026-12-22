//! Facts about players and the server: the plain data a render pass works on, the [`Source`]
//! trait that reads it, and the real reader ([`SdkSource`]) built on the plugin SDK.
//!
//! Everything but [`SdkSource`] is pure and unit tested without a server.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use soulshale_plugin::abi::Uuid;
use soulshale_plugin::{Player, World, WorldHandle, server, services};

use crate::model::Config;
use crate::select::PlayerFacts;
use crate::state::{Core, lock};
use crate::template::{Facts, Resolver};

/// What changes quickly and is read on every pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fast {
    pub name: String,
    /// `survival`, `creative`, `adventure` or `spectator`.
    pub game_mode: String,
    pub ping: i32,
    pub world: String,
}

/// What changes rarely (groups, prefix, suffix, permissions) and is cached for a few seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slow {
    /// Primary group first.
    pub groups: Vec<String>,
    pub prefix: String,
    pub suffix: String,
    /// The permissions of `select::needed_permissions` the player has.
    pub permissions: HashSet<String>,
    /// The number `sorting.by` resolved to (`None`: off, or not a number). Read together with
    /// the groups, so at the same interval.
    pub sort_value: Option<f64>,
}

/// One online player with everything a pass needs about it.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub uuid: u128,
    pub pf: PlayerFacts,
    pub tf: Facts,
    pub hidden: bool,
}

/// Numbers of the server for one pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ServerNumbers {
    pub tick: u64,
    pub online: usize,
    pub max: usize,
    pub tps: Option<f64>,
    pub mspt: Option<f64>,
}

/// The name of a game mode number (`abi::game_mode`).
pub fn game_mode_name(mode: u32) -> &'static str {
    match mode {
        0 => "survival",
        1 => "creative",
        2 => "adventure",
        3 => "spectator",
        _ => "survival",
    }
}

/// Builds the facts of the selection and of the templates from what was read.
pub fn assemble(
    fast: &Fast,
    slow: &Slow,
    srv: &ServerNumbers,
    now_ms: i64,
) -> (PlayerFacts, Facts) {
    let pf = PlayerFacts {
        name: fast.name.clone(),
        world: fast.world.clone(),
        game_mode: fast.game_mode.clone(),
        groups: slow.groups.clone(),
        permissions: slow.permissions.clone(),
        sort_value: slow.sort_value,
    };
    let tf = Facts {
        player: fast.name.clone(),
        display: fast.name.clone(),
        world: fast.world.clone(),
        online: srv.online,
        max: srv.max,
        ping: fast.ping,
        group: slow.groups.first().cloned().unwrap_or_default(),
        prefix: slow.prefix.clone(),
        suffix: slow.suffix.clone(),
        game_mode: fast.game_mode.clone(),
        mspt: srv.mspt,
        tps: srv.tps,
        unix_ms: now_ms,
    };
    (pf, tf)
}

/// The facts for text that belongs to nobody (custom entries shown to everyone).
pub fn neutral_facts(srv: &ServerNumbers, now_ms: i64) -> Facts {
    Facts {
        online: srv.online,
        max: srv.max,
        mspt: srv.mspt,
        tps: srv.tps,
        unix_ms: now_ms,
        ..Facts::default()
    }
}

/// Reads players and the server, and resolves placeholders. The real one is [`SdkSource`].
pub trait Source {
    fn online(&self) -> Vec<u128>;
    fn stats(&self) -> Option<ServerNumbers>;
    /// `None` when the player is gone.
    fn fast(&self, player: u128) -> Option<Fast>;
    fn slow(&self, player: u128, permissions: &[String]) -> Slow;
    /// Host placeholders for one player (or for nobody).
    fn resolve(&self, player: Option<u128>, text: &str) -> String;
}

/// The template resolver of one player over a [`Source`]. Skips strings without `%` and `{`.
pub struct PlayerResolver<'a> {
    pub source: &'a dyn Source,
    pub player: Option<u128>,
}

impl Resolver for PlayerResolver<'_> {
    fn resolve(&self, text: &str) -> String {
        if !text.contains('%') && !text.contains('{') {
            return text.to_string();
        }
        self.source.resolve(self.player, text)
    }

    fn per_player(&self, text: &str) -> bool {
        text.contains('%') || text.contains('{')
    }
}

// ---------------------------------------------------------------------------------------------
// World names
// ---------------------------------------------------------------------------------------------

/// World names by handle. The SDK has no safe way to read a name from a handle, so the names
/// are learned from `WorldLoad` events or found by asking `World::find` for likely names.
#[derive(Debug, Default)]
pub struct WorldNames {
    /// `(index, generation)` to the name and whether it is certain (learned or found).
    map: Mutex<HashMap<(u32, u32), (String, bool)>>,
}

impl WorldNames {
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers the name of a world (certain).
    pub fn learn(&self, handle: (u32, u32), name: &str) {
        if !name.is_empty() {
            lock(&self.map).insert(handle, (name.to_string(), true));
        }
    }

    /// Forgets the guesses (stand-in names) so they are looked for again.
    pub fn clear_guesses(&self) {
        lock(&self.map).retain(|_, (_, certain)| *certain);
    }

    pub fn len(&self) -> usize {
        lock(&self.map).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The name of a world: remembered, else the first of `candidates` for which `find` returns
    /// this handle, else a stand-in `world-<index>` (remembered as a guess).
    pub fn resolve(
        &self,
        handle: (u32, u32),
        candidates: &dyn Fn() -> Vec<String>,
        find: &dyn Fn(&str) -> Option<(u32, u32)>,
    ) -> String {
        if let Some((name, _)) = lock(&self.map).get(&handle) {
            return name.clone();
        }
        // No lock is held while asking the host.
        let found = candidates()
            .into_iter()
            .find(|c| !c.is_empty() && find(c) == Some(handle));
        let (name, certain) = match found {
            Some(n) => (n, true),
            None => (format!("world-{}", handle.0), false),
        };
        lock(&self.map).insert(handle, (name.clone(), certain));
        name
    }
}

// ---------------------------------------------------------------------------------------------
// Skins of fake entries
// ---------------------------------------------------------------------------------------------

/// Skin lookups take a while (network): their state per lower-case player name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SkinState {
    /// Requested at this time (ms); asked for again when no answer ever came.
    Pending(i64),
    Ready(String),
    /// Failed at this time (ms); tried again later.
    Failed(i64),
}

/// What a render pass learns from the skin store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skin {
    /// The properties JSON to put on the entry.
    Ready(String),
    /// Nothing yet (or no skin): the default skin.
    Default,
    /// Nothing yet and nobody is looking it up: the caller must request it.
    Request,
}

/// The most skins kept (a config holds at most 64 entries; this only guards against bugs).
const MAX_SKINS: usize = 256;
/// The longest skin properties JSON accepted (real ones are about 2 KiB).
const MAX_PROPERTIES_BYTES: usize = 32 * 1024;

/// Retry a failed skin lookup after this long.
pub const SKIN_RETRY_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Default)]
pub struct SkinStore {
    map: Mutex<HashMap<String, SkinState>>,
}

impl SkinStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lookup(&self, name: &str, now_ms: i64) -> Skin {
        let key = name.to_ascii_lowercase();
        let mut map = lock(&self.map);
        match map.get(&key) {
            None => {
                Self::make_room(&mut map);
                map.insert(key, SkinState::Pending(now_ms));
                Skin::Request
            }
            Some(SkinState::Pending(at)) => {
                if now_ms.saturating_sub(*at) >= SKIN_RETRY_MS {
                    map.insert(key, SkinState::Pending(now_ms));
                    Skin::Request
                } else {
                    Skin::Default
                }
            }
            Some(SkinState::Ready(p)) => Skin::Ready(p.clone()),
            Some(SkinState::Failed(at)) => {
                if now_ms.saturating_sub(*at) >= SKIN_RETRY_MS {
                    map.insert(key, SkinState::Pending(now_ms));
                    Skin::Request
                } else {
                    Skin::Default
                }
            }
        }
    }

    pub fn set_ready(&self, name: &str, properties: String) {
        let mut map = lock(&self.map);
        Self::make_room(&mut map);
        map.insert(name.to_ascii_lowercase(), SkinState::Ready(properties));
    }

    pub fn set_failed(&self, name: &str, now_ms: i64) {
        let mut map = lock(&self.map);
        Self::make_room(&mut map);
        map.insert(name.to_ascii_lowercase(), SkinState::Failed(now_ms));
    }

    /// Keeps only the skins of these (lower-case) names: names that left the config go.
    pub fn retain(&self, names: &HashSet<String>) {
        lock(&self.map).retain(|k, _| names.contains(k));
    }

    fn make_room(map: &mut HashMap<String, SkinState>) {
        if map.len() >= MAX_SKINS {
            map.clear();
        }
    }

    pub fn len(&self) -> usize {
        lock(&self.map).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Pulls the `properties` array (as JSON text) out of a session server profile
/// `{"id":..,"name":..,"properties":[..]}`. `None` when there is none or it is empty.
pub fn extract_properties(json: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let key = json.find("\"properties\"")?;
    let mut i = key + "\"properties\"".len();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let start = i;
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        let array = &json[start..=i];
                        let inner = array[1..array.len() - 1].trim();
                        return if inner.is_empty() || array.len() > MAX_PROPERTIES_BYTES {
                            None
                        } else {
                            Some(array.to_string())
                        };
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The real source
// ---------------------------------------------------------------------------------------------

/// Reads from the plugin SDK. All calls are `[global]` or `[host]`: any thread, no world.
pub struct SdkSource<'a> {
    core: &'a Core,
    cfg: Arc<Config>,
    level: OnceLock<String>,
}

impl<'a> SdkSource<'a> {
    pub fn new(core: &'a Core, cfg: Arc<Config>) -> Self {
        Self {
            core,
            cfg,
            level: OnceLock::new(),
        }
    }

    fn level(&self) -> &str {
        self.level.get_or_init(|| {
            soulshale_plugin::server_rule("level-name")
                .ok()
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "world".to_string())
        })
    }

    fn world_name(&self, handle: WorldHandle) -> String {
        let key = (handle.index, handle.generation);
        let candidates = || {
            let level = self.level().to_string();
            let mut v = vec![
                level.clone(),
                format!("{level}_nether"),
                format!("{level}_the_end"),
            ];
            for p in &self.cfg.tab {
                v.extend(p.worlds.iter().cloned());
            }
            v
        };
        let find = |name: &str| World::find(name).ok().map(|w| (w.0.index, w.0.generation));
        self.core.worlds.resolve(key, &candidates, &find)
    }
}

impl Source for SdkSource<'_> {
    fn online(&self) -> Vec<u128> {
        Player::online()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.uuid().to_u128())
            .collect()
    }

    fn stats(&self) -> Option<ServerNumbers> {
        let s = server::stats().ok()?;
        Some(ServerNumbers {
            tick: s.tick,
            online: s.online as usize,
            max: s.max_players as usize,
            tps: s.tps.is_finite().then_some(s.tps),
            mspt: s.mspt.is_finite().then_some(s.mspt),
        })
    }

    fn fast(&self, player: u128) -> Option<Fast> {
        let p = Player::new(Uuid::from_u128(player));
        let info = p.info().ok()?;
        let name = p.name().ok()?;
        Some(Fast {
            name,
            game_mode: game_mode_name(info.game_mode).to_string(),
            ping: info.ping,
            world: self.world_name(info.world),
        })
    }

    fn slow(&self, player: u128, permissions: &[String]) -> Slow {
        let uuid = Uuid::from_u128(player);
        let groups = services::Groups::of(uuid, "").unwrap_or_default();
        let prefix = services::Groups::prefix(uuid)
            .ok()
            .flatten()
            .unwrap_or_default();
        let suffix = services::Groups::suffix(uuid)
            .ok()
            .flatten()
            .unwrap_or_default();
        let p = Player::new(uuid);
        let permissions = permissions
            .iter()
            .filter(|node| p.has_permission(node).unwrap_or(false))
            .cloned()
            .collect();
        Slow {
            groups,
            prefix,
            suffix,
            permissions,
            sort_value: None,
        }
    }

    fn resolve(&self, player: Option<u128>, text: &str) -> String {
        let uuid = player.map(Uuid::from_u128);
        let first = services::resolve_placeholders(uuid, text).unwrap_or_else(|_| text.to_string());
        if first.contains('{') {
            services::resolve_bracket_placeholders(uuid, &first).unwrap_or(first)
        } else {
            first
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> Fast {
        Fast {
            name: "Steve".into(),
            game_mode: "creative".into(),
            ping: 42,
            world: "world_nether".into(),
        }
    }

    fn slow() -> Slow {
        Slow {
            groups: vec!["admin".into(), "default".into()],
            prefix: "&c[Admin] ".into(),
            suffix: "&7*".into(),
            permissions: ["a.b".to_string()].into_iter().collect(),
            sort_value: None,
        }
    }

    #[test]
    fn game_mode_names_cover_all_modes_and_unknown() {
        assert_eq!(game_mode_name(0), "survival");
        assert_eq!(game_mode_name(1), "creative");
        assert_eq!(game_mode_name(2), "adventure");
        assert_eq!(game_mode_name(3), "spectator");
        assert_eq!(game_mode_name(u32::MAX), "survival");
    }

    #[test]
    fn assemble_builds_selection_and_template_facts() {
        let srv = ServerNumbers {
            tick: 7,
            online: 3,
            max: 50,
            tps: Some(19.9),
            mspt: Some(4.0),
        };
        let (pf, tf) = assemble(&fast(), &slow(), &srv, 1234);
        assert_eq!(pf.name, "Steve");
        assert_eq!(pf.world, "world_nether");
        assert_eq!(pf.game_mode, "creative");
        assert_eq!(pf.groups, ["admin", "default"]);
        assert!(pf.permissions.contains("a.b"));
        assert_eq!(tf.player, "Steve");
        assert_eq!(tf.display, "Steve");
        assert_eq!(tf.group, "admin");
        assert_eq!(tf.prefix, "&c[Admin] ");
        assert_eq!(tf.online, 3);
        assert_eq!(tf.max, 50);
        assert_eq!(tf.ping, 42);
        assert_eq!(tf.tps, Some(19.9));
        assert_eq!(tf.unix_ms, 1234);
    }

    #[test]
    fn assemble_carries_the_sort_value() {
        let mut slow = slow();
        slow.sort_value = Some(4.5);
        let (pf, _) = assemble(&fast(), &slow, &ServerNumbers::default(), 0);
        assert_eq!(pf.sort_value, Some(4.5));
        let (pf, _) = assemble(&fast(), &Slow::default(), &ServerNumbers::default(), 0);
        assert_eq!(pf.sort_value, None);
    }

    #[test]
    fn assemble_without_groups_has_an_empty_group() {
        let (pf, tf) = assemble(&fast(), &Slow::default(), &ServerNumbers::default(), 0);
        assert!(pf.groups.is_empty());
        assert_eq!(tf.group, "");
        assert_eq!(tf.tps, None);
    }

    #[test]
    fn neutral_facts_have_no_player() {
        let srv = ServerNumbers {
            online: 2,
            max: 9,
            ..ServerNumbers::default()
        };
        let tf = neutral_facts(&srv, 5);
        assert_eq!(tf.player, "");
        assert_eq!(tf.online, 2);
        assert_eq!(tf.max, 9);
        assert_eq!(tf.unix_ms, 5);
    }

    struct Counting(Mutex<usize>);

    impl Source for Counting {
        fn online(&self) -> Vec<u128> {
            Vec::new()
        }
        fn stats(&self) -> Option<ServerNumbers> {
            None
        }
        fn fast(&self, _: u128) -> Option<Fast> {
            None
        }
        fn slow(&self, _: u128, _: &[String]) -> Slow {
            Slow::default()
        }
        fn resolve(&self, _: Option<u128>, text: &str) -> String {
            *lock(&self.0) += 1;
            text.replace("%x%", "X")
        }
    }

    #[test]
    fn resolver_skips_plain_text() {
        let src = Counting(Mutex::new(0));
        let r = PlayerResolver {
            source: &src,
            player: Some(1),
        };
        assert_eq!(r.resolve("plain text"), "plain text");
        assert_eq!(*lock(&src.0), 0);
    }

    #[test]
    fn resolver_calls_the_source_for_placeholders() {
        let src = Counting(Mutex::new(0));
        let r = PlayerResolver {
            source: &src,
            player: None,
        };
        assert_eq!(r.resolve("a %x% b"), "a X b");
        assert_eq!(r.resolve("{brace}"), "{brace}");
        assert_eq!(*lock(&src.0), 2);
    }

    #[test]
    fn world_names_use_learned_names_first() {
        let w = WorldNames::new();
        w.learn((1, 0), "lobby");
        let name = w.resolve((1, 0), &|| vec!["x".into()], &|_| Some((1, 0)));
        assert_eq!(name, "lobby");
    }

    #[test]
    fn world_names_find_by_candidates_and_cache() {
        let w = WorldNames::new();
        let calls = Mutex::new(0usize);
        let find = |n: &str| {
            *lock(&calls) += 1;
            (n == "world_nether").then_some((2, 0))
        };
        let c = || vec!["world".to_string(), "world_nether".to_string()];
        assert_eq!(w.resolve((2, 0), &c, &find), "world_nether");
        let before = *lock(&calls);
        assert_eq!(w.resolve((2, 0), &c, &find), "world_nether");
        assert_eq!(*lock(&calls), before, "the second lookup is cached");
    }

    #[test]
    fn world_names_fall_back_and_guesses_are_cleared() {
        let w = WorldNames::new();
        assert_eq!(w.resolve((5, 1), &|| vec![], &|_| None), "world-5");
        assert_eq!(w.len(), 1);
        w.clear_guesses();
        assert!(w.is_empty());
        w.learn((5, 1), "real");
        w.clear_guesses();
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn world_names_ignore_empty_candidates_and_names() {
        let w = WorldNames::new();
        w.learn((1, 1), "");
        assert!(w.is_empty());
        let name = w.resolve((9, 0), &|| vec![String::new()], &|_| Some((9, 0)));
        assert_eq!(name, "world-9");
    }

    #[test]
    fn skin_store_requests_once_then_waits() {
        let s = SkinStore::new();
        assert_eq!(s.lookup("Notch", 0), Skin::Request);
        assert_eq!(s.lookup("notch", 1), Skin::Default);
        s.set_ready("NOTCH", "[{\"name\":\"textures\"}]".into());
        assert_eq!(
            s.lookup("Notch", 2),
            Skin::Ready("[{\"name\":\"textures\"}]".into())
        );
    }

    #[test]
    fn skin_store_retries_failures_later() {
        let s = SkinStore::new();
        assert_eq!(s.lookup("a", 0), Skin::Request);
        s.set_failed("a", 100);
        assert_eq!(s.lookup("a", 200), Skin::Default);
        assert_eq!(s.lookup("a", 100 + SKIN_RETRY_MS), Skin::Request);
        assert_eq!(s.lookup("a", 100 + SKIN_RETRY_MS + 1), Skin::Default);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn a_pending_skin_lookup_that_never_answers_is_asked_again() {
        let s = SkinStore::new();
        assert_eq!(s.lookup("a", 0), Skin::Request);
        assert_eq!(s.lookup("a", SKIN_RETRY_MS - 1), Skin::Default);
        assert_eq!(s.lookup("a", SKIN_RETRY_MS), Skin::Request);
    }

    #[test]
    fn the_skin_store_is_bounded_and_can_be_trimmed() {
        let s = SkinStore::new();
        for i in 0..1000 {
            let _ = s.lookup(&format!("n{i}"), 0);
            assert!(s.len() <= MAX_SKINS);
        }
        s.set_ready("keep", "[1]".into());
        let keep: HashSet<String> = ["keep".to_string()].into_iter().collect();
        s.retain(&keep);
        assert_eq!(s.len(), 1);
        assert_eq!(s.lookup("KEEP", 0), Skin::Ready("[1]".into()));
    }

    #[test]
    fn huge_property_lists_are_refused() {
        let big = format!(r#"{{"properties":[{{"value":"{}"}}]}}"#, "a".repeat(40_000));
        assert_eq!(extract_properties(&big), None);
    }

    #[test]
    fn properties_are_extracted_from_a_profile() {
        let json = r#"{"id":"abc","name":"Notch","properties":[{"name":"textures","value":"Zm9v","signature":"c2ln"}]}"#;
        assert_eq!(
            extract_properties(json).as_deref(),
            Some(r#"[{"name":"textures","value":"Zm9v","signature":"c2ln"}]"#)
        );
    }

    #[test]
    fn properties_with_brackets_in_strings_and_spaces() {
        let json = r#"{"properties" : [ {"name":"a]","value":"[\"x\"]"} ], "z":1}"#;
        let got = extract_properties(json).unwrap_or_default();
        assert!(got.starts_with('[') && got.ends_with(']'));
        assert!(got.contains(r#""a]""#));
    }

    #[test]
    fn missing_empty_or_broken_properties_give_none() {
        assert_eq!(extract_properties(""), None);
        assert_eq!(extract_properties("{}"), None);
        assert_eq!(extract_properties(r#"{"properties":[]}"#), None);
        assert_eq!(extract_properties(r#"{"properties":[ ]}"#), None);
        assert_eq!(extract_properties(r#"{"properties":"x"}"#), None);
        assert_eq!(extract_properties(r#"{"properties":[{"a":1}"#), None);
        assert_eq!(extract_properties(r#"{"properties""#), None);
        assert_eq!(
            extract_properties("\u{1F600}\"properties\":[\u{1F600}"),
            None
        );
    }
}
