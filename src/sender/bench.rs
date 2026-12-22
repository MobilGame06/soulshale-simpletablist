//! A release-mode benchmark and an output-equivalence check of the render pass.
//!
//! Run the benchmark with `cargo test --release -- --ignored --nocapture bench`. The golden
//! digests pin the exact bytes the pass sends for every preset, so an optimization that changes
//! the output is caught by an ordinary `cargo test`.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::facts::{Fast, Slow};
use crate::model;

const SHOWCASE: &str = include_str!("../../examples/showcase.toml");

/// Stands in for the server: a number of players spread over the three showcase profiles.
struct Crowd {
    n: u128,
    tick: Mutex<u64>,
    resolves: Mutex<usize>,
    /// Pings change every pass (a worst case for caching); otherwise they are constant.
    wobble: bool,
}

impl Crowd {
    fn new(n: u128, wobble: bool) -> Self {
        Self {
            n,
            tick: Mutex::new(0),
            resolves: Mutex::new(0),
            wobble,
        }
    }
    fn advance(&self, by: u64) {
        *lock(&self.tick) += by;
    }
}

impl Source for Crowd {
    fn online(&self) -> Vec<u128> {
        (1..=self.n).collect()
    }
    fn stats(&self) -> Option<ServerNumbers> {
        Some(ServerNumbers {
            tick: *lock(&self.tick),
            online: self.n as usize,
            max: 200,
            tps: Some(20.0),
            mspt: Some(3.4),
        })
    }
    fn fast(&self, p: u128) -> Option<Fast> {
        let tick = *lock(&self.tick);
        Some(Fast {
            name: format!("Player{p}"),
            game_mode: if p.is_multiple_of(5) {
                "creative"
            } else {
                "survival"
            }
            .into(),
            ping: if self.wobble {
                ((p as u64 * 7 + tick) % 90) as i32 + 5
            } else {
                (p as i32 % 90) + 5
            },
            world: if p.is_multiple_of(3) {
                "world_nether"
            } else {
                "world"
            }
            .into(),
        })
    }
    fn slow(&self, p: u128, permissions: &[String]) -> Slow {
        let groups = match p % 4 {
            0 => vec!["admin".to_string()],
            1 => vec!["test".to_string()],
            _ => vec!["default".to_string()],
        };
        let mut perms = std::collections::HashSet::new();
        if p.is_multiple_of(4) {
            for n in permissions {
                if n.ends_with(".staff") {
                    perms.insert(n.clone());
                }
            }
        }
        Slow {
            groups,
            prefix: if p.is_multiple_of(4) { "&c[A] " } else { "" }.into(),
            suffix: String::new(),
            permissions: perms,
            sort_value: None,
        }
    }
    fn resolve(&self, player: Option<u128>, text: &str) -> String {
        *lock(&self.resolves) += 1;
        let p = player.unwrap_or(0);
        let mut out = text.to_string();
        for (k, v) in [
            ("%server_tps_colored%", "&a20.0".to_string()),
            ("%server_mspt_colored%", "&a3.4".to_string()),
            ("%server_uptime%", "3h 2m".to_string()),
            ("%server_version%", "26.4.1".to_string()),
            ("%server_online%", self.n.to_string()),
            ("%player_ping%", format!("{}", p % 90 + 5)),
            ("%perms_primary_group_name%", "default".to_string()),
            ("%player_health%", "20.0".to_string()),
            ("%player_food_level%", "20".to_string()),
            ("%player_level%", format!("{}", p % 50)),
            ("%player_playtime_formatted%", "1h 4m".to_string()),
        ] {
            out = out.replace(k, &v);
        }
        out
    }
}

/// Records everything that is sent as text, in order, and the time spent inside the sink.
#[derive(Default)]
struct Rec {
    log: Mutex<Vec<String>>,
    keep: bool,
    count: Mutex<usize>,
    spent: Mutex<Duration>,
}

impl Rec {
    fn put(&self, f: impl FnOnce() -> String) -> SinkResult {
        let t = Instant::now();
        *lock(&self.count) += 1;
        if self.keep {
            lock(&self.log).push(f());
        }
        *lock(&self.spent) += t.elapsed();
        Ok(())
    }
}

impl Sink for Rec {
    fn tab_list(&self, p: u128, h: &Text, f: &Text) -> SinkResult {
        self.put(|| format!("tab {p} {h:?} {f:?}"))
    }
    fn set_list_name(&self, p: u128, n: &Text) -> SinkResult {
        self.put(|| format!("name {p} {n:?}"))
    }
    fn set_list_order(&self, p: u128, o: i32) -> SinkResult {
        self.put(|| format!("order {p} {o}"))
    }
    fn list_player(&self, v: u128, t: u128, l: bool) -> SinkResult {
        self.put(|| format!("list {v} {t} {l}"))
    }
    fn entry_everyone(&self, e: &EntrySpec) -> SinkResult {
        self.put(|| format!("all {e:?}"))
    }
    fn entry_viewer(&self, v: u128, e: &EntrySpec) -> SinkResult {
        self.put(|| format!("viewer {v} {e:?}"))
    }
    fn remove_everyone(&self, u: u128) -> SinkResult {
        self.put(|| format!("rmall {u}"))
    }
    fn remove_viewer(&self, v: u128, u: u128) -> SinkResult {
        self.put(|| format!("rmviewer {v} {u}"))
    }
    fn request_skin(&self, name: &str) {
        let _ = self.put(|| format!("skin {name}"));
    }
    fn warn(&self, m: &str) {
        let _ = self.put(|| format!("warn {m}"));
    }
}

fn fnv(h: &mut u64, s: &str) {
    for b in s.bytes() {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    *h ^= 0xff;
    *h = h.wrapping_mul(0x0000_0100_0000_01b3);
}

/// Runs `passes` passes of `players` players on `toml`, and digests everything that was sent.
fn digest(toml: &str, players: u128, passes: u32, step: u64) -> (u64, usize) {
    let cfg = model::parse(toml).expect("parses");
    let core = Core::new(cfg);
    let src = Crowd::new(players, true);
    let sink = Rec {
        keep: true,
        ..Rec::default()
    };
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut total = 0;
    for i in 0..passes {
        src.advance(step);
        let now = 1_700_000_000_000 + i64::from(i) * 150;
        let _ = run_pass(&core, &src, &sink, now);
        for line in std::mem::take(&mut *lock(&sink.log)) {
            fnv(&mut h, &line);
            total += 1;
        }
    }
    (h, total)
}

const PRESETS: &[(&str, &str)] = &[
    ("modern", include_str!("../../examples/modern.toml")),
    ("minimal", include_str!("../../examples/minimal.toml")),
    ("survival", include_str!("../../examples/survival.toml")),
    ("lobby", include_str!("../../examples/lobby.toml")),
    ("staff", include_str!("../../examples/staff.toml")),
    ("german", include_str!("../../examples/german.toml")),
    ("showcase", SHOWCASE),
    ("default", model::DEFAULT_CONFIG),
];

/// What the pass sent for every preset with the unoptimized code (golden digests).
const GOLDEN: &[(&str, u64, usize)] = &[
    ("modern", 7945255960972807757, 1470),
    ("minimal", 17242998397599792813, 1446),
    ("survival", 3492167275751533537, 1470),
    ("lobby", 11906926400442020814, 1472),
    ("staff", 16972338278064377255, 1470),
    ("german", 17574550666804685913, 1470),
    ("showcase", 14865002048600933732, 1498),
    ("default", 12356882756628313047, 1470),
];

#[test]
fn output_is_identical_to_the_unoptimized_pass() {
    let mut actual = Vec::new();
    for (name, toml) in PRESETS {
        let (h, n) = digest(toml, 24, 60, 3);
        actual.push((*name, h, n));
    }
    if GOLDEN.is_empty() {
        for a in &actual {
            eprintln!("GOLDEN {:?}", a);
        }
        return;
    }
    assert_eq!(GOLDEN.len(), actual.len());
    for (g, a) in GOLDEN.iter().zip(&actual) {
        assert_eq!(*g, *a, "output of preset {} changed", g.0);
    }
}

/// Milliseconds per pass in the steady state, writes per pass.
fn measure(toml: &str, players: u128, step: u64, wobble: bool) -> (f64, f64) {
    let cfg = model::parse(toml).expect("parses");
    let core = Core::new(cfg);
    let src = Crowd::new(players, wobble);
    let sink = Rec::default();
    // The first passes send everything; measure the steady state.
    for i in 0..20 {
        src.advance(step);
        let _ = run_pass(&core, &src, &sink, 1_700_000_000_000 + i * 50);
    }
    *lock(&sink.count) = 0;
    let passes = 300;
    let t = Instant::now();
    for i in 0..passes {
        src.advance(step);
        let _ = run_pass(&core, &src, &sink, 1_700_000_100_000 + i * 50);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / passes as f64;
    (ms, *lock(&sink.count) as f64 / passes as f64)
}

#[test]
#[ignore]
fn bench_showcase_100_players() {
    for (label, step) in [("update_ticks = 3", 3_u64), ("update_ticks = 1", 1)] {
        for wobble in [false, true] {
            let (ms, writes) = measure(SHOWCASE, 100, step, wobble);
            println!(
                "showcase, 100 players, {label}, pings {}: {ms:.2} ms per pass ({writes:.0} writes/pass)",
                if wobble { "change" } else { "stable" }
            );
        }
    }
    let by = SHOWCASE.replace("# by = ", "by = ");
    for (label, toml) in [("showcase", SHOWCASE), ("showcase with sorting.by", &by)] {
        for wobble in [false, true] {
            let (ms, writes) = measure(toml, 100, 3, wobble);
            println!(
                "{label}, 100 players, pings {}: {ms:.3} ms per pass ({writes:.0} writes/pass)",
                if wobble { "change" } else { "stable" }
            );
        }
    }
    for (name, toml) in PRESETS {
        let step = u64::from(
            model::parse(toml)
                .expect("parses")
                .general
                .update_ticks
                .max(1),
        );
        let (ms, writes) = measure(toml, 100, step, false);
        println!(
            "{name}, 100 players, own update_ticks: {ms:.2} ms per pass ({writes:.0} writes/pass)"
        );
    }
}
