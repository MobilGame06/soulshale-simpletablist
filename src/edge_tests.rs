//! Edge-case and fault tests for the pure modules: hostile configs, hostile names and facts,
//! extreme ticks, selection and identity corner cases, and throughput on huge inputs.

#![allow(clippy::field_reassign_with_default)]

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use soulshale_plugin::Text;

use crate::markup::sdk::{plain, segments};
use crate::markup::{escape, strip, to_minimessage, visible_len};
use crate::model::{
    AnimKind, AnimationDef, Config, CustomEntry, DEFAULT_CONFIG, MAX_ANIMATIONS, MAX_ENTRIES,
    MAX_FILE_BYTES, MAX_LINE_BYTES, MAX_PROFILES, Profile, SortMode, parse, validate,
};
use crate::select::{
    PlayerFacts, entries_for, fake_identity, is_hidden, name_format, needed_permissions,
    pick_profile, sort_order,
};
use crate::template::{Facts, MAX_OUTPUT, NoResolver, Resolver, render};

const PRESETS: &[(&str, &str)] = &[
    ("modern", include_str!("../examples/modern.toml")),
    ("minimal", include_str!("../examples/minimal.toml")),
    ("survival", include_str!("../examples/survival.toml")),
    ("lobby", include_str!("../examples/lobby.toml")),
    ("staff", include_str!("../examples/staff.toml")),
    ("german", include_str!("../examples/german.toml")),
];

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn head(s: &str) -> String {
    s.chars().take(120).collect()
}

fn ok(text: &str) -> Config {
    parse(text).unwrap_or_else(|e| panic!("expected Ok, got {e:?} for {:?}", head(text)))
}

fn err(text: &str) -> Vec<String> {
    match parse(text) {
        Err(e) => {
            assert!(!e.is_empty());
            e
        }
        Ok(_) => panic!("expected Err for {:?}", head(text)),
    }
}

fn facts(name: &str) -> Facts {
    Facts {
        player: name.into(),
        display: name.into(),
        world: "world".into(),
        online: 3,
        max: 100,
        ping: 42,
        group: "default".into(),
        prefix: "<gray>[M] ".into(),
        suffix: String::new(),
        game_mode: "survival".into(),
        mspt: Some(12.3),
        tps: Some(19.99),
        unix_ms: 1_700_000_000_000,
    }
}

fn pf(name: &str) -> PlayerFacts {
    PlayerFacts {
        name: name.into(),
        ..PlayerFacts::default()
    }
}

fn no_placeholders() -> Config {
    let mut cfg = Config::default();
    cfg.general.placeholders = false;
    cfg
}

/// What every rendered text must satisfy, whatever the input.
fn check_rendered(mm: &str, ctx: &str) {
    assert!(mm.len() <= MAX_OUTPUT, "{} bytes in {ctx:?}", mm.len());
    let t = Text::mini(mm);
    let vis = if t.is_json() {
        plain(mm)
    } else {
        t.as_str().to_string()
    };
    // The server refuses a text with a section sign and a code letter; a lone one is harmless.
    let bad = vis.char_indices().any(|(i, c)| {
        c == '\u{a7}' && vis[i + 2..].starts_with(|n: char| n.is_ascii_alphanumeric())
    });
    assert!(!bad, "section code in {ctx:?}: {:?}", head(&vis));
}

fn all_lines(cfg: &Config) -> Vec<String> {
    let mut v: Vec<String> = vec![cfg.names.format.clone()];
    v.extend(cfg.names.groups.values().cloned());
    for t in &cfg.tab {
        v.extend(t.header.iter().cloned());
        v.extend(t.footer.iter().cloned());
        v.push(t.name_format.clone());
    }
    v.extend(cfg.entries.iter().map(|e| e.text.clone()));
    v.extend(cfg.animations.keys().map(|k| format!("{{anim:{k}}}")));
    v
}

// ---------------------------------------------------------------------------------------------
// (1) hostile configs
// ---------------------------------------------------------------------------------------------

#[test]
fn trivial_files_are_the_default_config() {
    for text in [
        "",
        "\n",
        "   \n\t\n",
        "# only a comment",
        "# a\n# b\r\n# c\n",
        "\u{feff}",
        "\u{feff}# bom comment\n",
    ] {
        let c = ok(text);
        assert_eq!(c.general, Config::default().general, "{text:?}");
        assert!(c.tab.is_empty() && c.entries.is_empty() && c.animations.is_empty());
        assert!(validate(&c).is_empty(), "{text:?}");
    }
}

#[test]
fn bom_crlf_and_tabs_parse_like_plain_text() {
    let lf = "[general]\nupdate_ticks = 7\nlanguage = \"de\"\n[[tab]]\nname = \"a\"\nheader = [\"x\",\n  \"y\"]\n";
    let base = ok(lf);
    assert_eq!(base.general.update_ticks, 7);
    let crlf = lf.replace('\n', "\r\n");
    assert_eq!(ok(&crlf), base);
    assert_eq!(ok(&format!("\u{feff}{lf}")), base);
    assert_eq!(ok(&format!("\u{feff}{crlf}")), base);
    let tabbed = lf
        .replace("  \"y\"", "\t\t\"y\"")
        .replace("update", "\tupdate");
    assert_eq!(ok(&tabbed), base);
}

#[test]
fn control_characters_are_errors_not_panics() {
    err("[general]\rupdate_ticks = 1\r");
    err("a = \"\0\"");
    err("\u{0}");
}

#[test]
fn file_size_limit_is_exact() {
    let mut s = String::from("# ");
    while s.len() < MAX_FILE_BYTES {
        s.push('x');
    }
    s.truncate(MAX_FILE_BYTES);
    assert_eq!(s.len(), MAX_FILE_BYTES);
    ok(&s);
    s.push('x');
    let e = err(&s);
    assert!(e[0].contains("bytes"), "{e:?}");
    // A BOM in front of a file that is exactly at the limit does not count.
    let mut t = String::from("\u{feff}# ");
    while t.len() < MAX_FILE_BYTES + 3 {
        t.push('x');
    }
    t.truncate(MAX_FILE_BYTES + 3);
    ok(&t);
    // 1 MiB of garbage and of valid-looking headers.
    err(&"=".repeat(MAX_FILE_BYTES));
    err(&"[[tab]]\n".repeat(100_000));
}

#[test]
fn deeply_nested_input_does_not_overflow_the_stack() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let depth = 20_000;
            let arrays = format!("x = {}{}", "[".repeat(depth), "]".repeat(depth));
            let tables = format!("x = {}1{}", "{a=".repeat(depth), "}".repeat(depth));
            let dotted = format!("[{}]\n", vec!["a"; 5000].join("."));
            let tabs = (0..2000)
                .map(|i| format!("[a{i}.b.c.d]\n"))
                .collect::<String>();
            for s in [arrays, tables, dotted, tabs] {
                let _ = parse(&s);
            }
            // A deep but legal unknown subtree is only reported as unknown.
            let c = ok("[general.deep.deeper.deepest]\nx = 1\n");
            let _ = validate(&c);
        })
        .unwrap();
    handle.join().expect("parse must not overflow or panic");
}

#[test]
fn wrong_types_for_every_key_are_errors() {
    let bad: &[&str] = &[
        "general = 1",
        "general = []",
        "[general]\nupdate_ticks = \"5\"",
        "[general]\nupdate_ticks = 5.5",
        "[general]\nupdate_ticks = true",
        "[general]\nupdate_ticks = []",
        "[general]\nplaceholders = \"yes\"",
        "[general]\nplaceholders = 1",
        "[general]\nlanguage = 5",
        "[general]\nlanguage = [\"en\"]",
        "animations = 1",
        "animations = []",
        "[animations]\na = 1",
        "[animations]\na = \"x\"",
        "[animations.a]\ntype = 3",
        "[animations.a]\ntype = \"nonsense\"",
        "[animations.a]\ntype = \"FRAMES\"",
        "[animations.a]\ninterval = \"10\"",
        "[animations.a]\ninterval = -1",
        "[animations.a]\ninterval = 4294967296",
        "[animations.a]\ninterval = 1.5",
        "[animations.a]\nframes = \"x\"",
        "[animations.a]\nframes = [1, 2]",
        "[animations.a]\nframes = [[\"x\"]]",
        "[animations.a]\ntext = 1",
        "[animations.a]\nwidth = \"5\"",
        "[animations.a]\nwidth = -1",
        "[animations.a]\ncolors = \"red\"",
        "[animations.a]\ncolors = [1]",
        "[animations.a]\nbounce = \"true\"",
        "[animations.a]\nhold = -1",
        "[animations.a]\nhold = 4294967296",
        "[animations.a]\nhold = \"1\"",
        "names = 1",
        "[names]\nformat = 1",
        "[names]\ngroups = 1",
        "[names.groups]\na = 1",
        "[names.groups]\na = [\"x\"]",
        "sorting = \"x\"",
        "[sorting]\nmode = \"random\"",
        "[sorting]\nmode = 1",
        "[sorting]\ngroups = \"a\"",
        "[sorting]\ngroups = [1]",
        "hide = 5",
        "[hide]\npermission = 1",
        "[hide]\nunlist_all = \"no\"",
        "tab = 1",
        "tab = \"x\"",
        "tab = [1]",
        "[tab]\nname = \"x\"",
        "[[tab]]\nname = 1",
        "[[tab]]\npriority = \"1\"",
        "[[tab]]\npriority = 1.5",
        "[[tab]]\npriority = 2147483648",
        "[[tab]]\npriority = -2147483649",
        "[[tab]]\npriority = 9223372036854775807",
        "[[tab]]\npriority = nan",
        "[[tab]]\npriority = inf",
        "[[tab]]\nworlds = \"w\"",
        "[[tab]]\ngroups = [1]",
        "[[tab]]\npermission = []",
        "[[tab]]\ngame_modes = [true]",
        "[[tab]]\nheader = \"x\"",
        "[[tab]]\nfooter = [1]",
        "[[tab]]\nname_format = 1",
        "entries = 1",
        "[entries]\nid = \"a\"",
        "[[entries]]\nid = 1",
        "[[entries]]\ntext = 1",
        "[[entries]]\norder = \"1\"",
        "[[entries]]\norder = 2147483648",
        "[[entries]]\norder = nan",
        "[[entries]]\nlatency = 1.5",
        "[[entries]]\nlatency = -2147483649",
        "[[entries]]\nskin = 1",
        "[[entries]]\nprofiles = \"a\"",
    ];
    for b in bad {
        let e = err(b);
        assert!(e.iter().all(|m| !m.is_empty()), "{b:?}");
    }
}

#[test]
fn numeric_extremes() {
    // u32::MAX and a value above the range are clamped, not rejected.
    let c = ok("[general]\nupdate_ticks = 4294967295");
    assert_eq!(c.general.update_ticks, 200);
    assert!(!c.clamped.is_empty());
    assert!(validate(&c).iter().any(|w| w.contains("update_ticks")));
    assert_eq!(ok("[general]\nupdate_ticks = 0").general.update_ticks, 1);
    err("[general]\nupdate_ticks = -1");
    err("[general]\nupdate_ticks = 4294967296");
    err("[general]\nupdate_ticks = nan");
    err("[general]\nupdate_ticks = inf");
    err("[general]\nupdate_ticks = -inf");
    err("[general]\nupdate_ticks = 9223372036854775808");
    // i32 limits are legal for priority, order and latency.
    let c = ok(
        "[[tab]]\npriority = -2147483648\n[[tab]]\npriority = 2147483647\n[[entries]]\norder = -2147483648\nlatency = 2147483647\n",
    );
    assert_eq!(c.tab[0].priority, i32::MIN);
    assert_eq!(c.tab[1].priority, i32::MAX);
    assert_eq!(c.entries[0].order, i32::MIN);
    assert_eq!(c.entries[0].latency, i32::MAX);
    assert_eq!(
        ok("[general]\nupdate_ticks = 0x10").general.update_ticks,
        16
    );
    assert_eq!(ok("[general]\nupdate_ticks = 1_0").general.update_ticks, 10);
}

#[test]
fn duplicate_keys_and_tables_are_errors() {
    err("[general]\nupdate_ticks = 1\nupdate_ticks = 2");
    err("[general]\n[general]");
    err("[animations.a]\n[animations.a]");
    err("general.update_ticks = 1\n[general]\nupdate_ticks = 2");
    err("tab = []\n[[tab]]");
    err("[[tab]]\nname=\"a\"\nname=\"b\"");
    err("[names]\nformat = \"a\"\n[names.format]");
    assert_eq!(ok("[[tab]]\n[[tab]]\n[[tab]]").tab.len(), 3);
}

#[test]
fn unknown_keys_are_reported_not_fatal() {
    let c = ok(
        "foo = 1\n[general]\nbar = 2\n[animations.a]\nbaz = 3\n[[tab]]\nqux = 4\n[[entries]]\nzzz = 5\n[names]\nx = 1\n[sorting]\ny = 1\n[hide]\nz = 1\n",
    );
    for k in [
        "foo",
        "general.bar",
        "animations.a.baz",
        "tab[0].qux",
        "entries[0].zzz",
        "names.x",
        "sorting.y",
        "hide.z",
    ] {
        assert!(
            c.unknown_keys.iter().any(|u| u == k),
            "{k}: {:?}",
            c.unknown_keys
        );
    }
    let w = validate(&c);
    assert_eq!(w.iter().filter(|m| m.contains("unknown key")).count(), 8);
    let c = ok("\"a b\" = 1\n\"\" = 2\n\"\u{fc}\" = 3\n\"a}b\" = 4\n");
    assert_eq!(c.unknown_keys.len(), 4);
    let _ = validate(&c);
}

#[test]
fn an_empty_tab_block_is_valid_and_matches_everyone() {
    let c = ok("[[tab]]");
    assert_eq!(c.tab.len(), 1);
    assert_eq!(c.tab[0], Profile::default());
    let w = validate(&c);
    assert!(w.iter().any(|m| m.contains("both empty")), "{w:?}");
    assert!(pick_profile(&c, &pf("a")).is_some());
    let c = ok("[[tab]]\n[[tab]]\n[[entries]]\n");
    assert_eq!(c.entries[0], CustomEntry::default());
    let _ = validate(&c);
    let (n, _) = fake_identity(&c.entries[0].id);
    assert!(!n.is_empty() && n.len() <= 16);
}

#[test]
fn count_limits_are_exact() {
    let tabs = |n: usize| "[[tab]]\n".repeat(n);
    ok(&tabs(MAX_PROFILES));
    assert!(err(&tabs(MAX_PROFILES + 1))[0].contains("tab"));
    let ents = |n: usize| "[[entries]]\n".repeat(n);
    ok(&ents(MAX_ENTRIES));
    assert!(err(&ents(MAX_ENTRIES + 1))[0].contains("entries"));
    let anims = |n: usize| {
        (0..n)
            .map(|i| format!("[animations.a{i}]\nframes=[\"x\"]\n"))
            .collect::<String>()
    };
    ok(&anims(MAX_ANIMATIONS));
    assert!(err(&anims(MAX_ANIMATIONS + 1))[0].contains("animations"));
    err(&tabs(33));
    err(&anims(65));
    err(&ents(65));
    let line = |n: usize| format!("[[tab]]\nheader = [{}]\n", "\"x\",".repeat(n));
    ok(&line(40));
    err(&line(41));
    let items = |n: usize| format!("[sorting]\ngroups = [{}]\n", "\"g\",".repeat(n));
    ok(&items(256));
    err(&items(257));
    err(&items(200_000));
}

#[test]
fn line_length_limit_is_in_bytes() {
    let one = |text: &str| format!("[[tab]]\nheader = [\"{text}\"]\n");
    ok(&one(&"a".repeat(MAX_LINE_BYTES)));
    assert!(err(&one(&"a".repeat(MAX_LINE_BYTES + 1)))[0].contains("header"));
    // 513 two-byte chars are 1026 bytes, 512 are exactly 1024.
    err(&one(&"\u{e9}".repeat(513)));
    ok(&one(&"\u{e9}".repeat(512)));
    let big = "a".repeat(MAX_LINE_BYTES + 1);
    for t in [
        format!("[names]\nformat = \"{big}\""),
        format!("[names.groups]\nx = \"{big}\""),
        format!("[animations.a]\ntext = \"{big}\""),
        format!("[animations.a]\nframes = [\"{big}\"]"),
        format!("[[tab]]\nfooter = [\"{big}\"]"),
        format!("[[tab]]\nname_format = \"{big}\""),
        format!("[[entries]]\ntext = \"{big}\""),
    ] {
        err(&t);
    }
}

#[test]
fn animation_numbers_are_clamped_not_trusted() {
    for (interval, want) in [
        (0u64, 1u32),
        (1, 1),
        (1200, 1200),
        (1201, 1200),
        (99_999, 1200),
    ] {
        let c = ok(&format!(
            "[animations.a]\nframes=[\"x\"]\ninterval = {interval}"
        ));
        assert_eq!(c.animations["a"].interval, want, "{interval}");
        let w = validate(&c);
        assert_eq!(
            w.iter().any(|m| m.contains("interval")),
            !(1..=1200).contains(&interval)
        );
    }
    for (width, want) in [
        (0i64, 1usize),
        (1, 1),
        (256, 256),
        (257, 256),
        (i64::MAX, 256),
    ] {
        let c = ok(&format!(
            "[animations.a]\ntype=\"scroll\"\ntext=\"hello\"\nwidth = {width}"
        ));
        assert_eq!(c.animations["a"].width, want, "{width}");
    }
    let c = ok("[animations.a]\nframes=[\"a\"]\nhold = 4294967295");
    assert_eq!(c.animations["a"].hold, u32::MAX);
    for tick in [0, 1, u64::MAX] {
        let _ = crate::anim::render(&c.animations["a"], tick);
    }
}

#[test]
fn bad_colors_warn_but_never_fail() {
    for color in [
        "#GGGGGG",
        "#12",
        "",
        "#",
        "##ffffff",
        "#ff00ff00",
        "red red",
        "\u{1f308}",
        "#\u{ff11}\u{ff11}\u{ff11}",
        "ROUGE",
        " #abc ",
        "#ABC",
        "Red",
        "\u{a7}c",
        "&c",
        "<red>",
    ] {
        let c = ok(&format!(
            "[animations.a]\ntype=\"gradient\"\ntext=\"hello\"\ncolors=[\"{color}\"]"
        ));
        let w = validate(&c);
        let valid = matches!(color, " #abc " | "#ABC" | "Red");
        assert_eq!(
            w.iter()
                .any(|m| m.contains("colors[0]") && m.contains("not #rrggbb")),
            !valid,
            "{color:?}: {w:?}"
        );
        for tick in 0..60 {
            let mm = to_minimessage(&crate::anim::render(&c.animations["a"], tick));
            check_rendered(&mm, color);
        }
    }
}

fn chain(n: usize, ring: bool, fan: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        let next = if i + 1 < n {
            Some(i + 1)
        } else if ring {
            Some(0)
        } else {
            None
        };
        let body = match next {
            Some(k) => format!("{{anim:a{k}}}").repeat(fan),
            None => "end".to_string(),
        };
        s.push_str(&format!("[animations.a{i}]\nframes=[\"{body}\"]\n"));
    }
    s
}

#[test]
fn self_and_mutual_recursion_is_reported_and_rendered_safely() {
    let c = ok("[animations.a]\nframes=[\"x{anim:a}y\"]\n[[tab]]\nheader=[\"{anim:a}\"]");
    let w = validate(&c);
    assert!(w.iter().any(|m| m.contains("refers to itself")), "{w:?}");
    assert_eq!(render(&c, "{anim:a}", &facts("a"), 0, &NoResolver), "xy");
    // A ring of 50 animations: every one reaches itself.
    let c = ok(&chain(50, true, 1));
    let w = validate(&c);
    assert_eq!(
        w.iter().filter(|m| m.contains("refers to itself")).count(),
        50
    );
    for tick in [0, 10, 1000, u64::MAX] {
        let r = render(&c, "{anim:a0}", &facts("a"), tick, &NoResolver);
        assert!(r.len() <= MAX_OUTPUT);
    }
    // A plain chain of 50: depth limited, no cycle warning, no panic.
    let c = ok(&chain(50, false, 1));
    assert!(validate(&c).iter().all(|m| !m.contains("itself")));
    let _ = render(&c, "{anim:a0}", &facts("a"), 5, &NoResolver);
    // Mutual with fan-out.
    let c = ok(&chain(50, true, 40));
    let _ = validate(&c);
    let _ = render(&c, "{anim:a0}", &facts("a"), 5, &NoResolver);
}

#[test]
fn anim_fanout_cannot_burn_the_cpu() {
    // 128 references per level and four levels is 128^4 calls if nothing bounds the work,
    // even when every frame is empty (so the output limit never triggers).
    let mut s = String::new();
    for i in 0..6 {
        let body = if i == 5 {
            String::new()
        } else {
            format!("{{anim:l{}}}", i + 1).repeat(110)
        };
        s.push_str(&format!("[animations.l{i}]\nframes=[\"{body}\"]\n"));
    }
    let c = ok(&s);
    let t = Instant::now();
    for tick in 0..4 {
        let _ = render(&c, "{anim:l0}", &facts("a"), tick, &NoResolver);
    }
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

#[test]
fn odd_animation_names() {
    for name in [
        "a b",
        "\u{fc}ber",
        "a}b",
        "{a",
        "a:b",
        "",
        " ",
        "\u{1f308}",
        "a.b",
        "a\\\\b",
    ] {
        let toml = format!(
            "[animations.\"{}\"]\nframes=[\"FRAME\"]\n[[tab]]\nheader=[\"{{anim:{}}}\"]\n",
            name.replace('\\', "\\\\"),
            name.replace('\\', "\\\\")
        );
        let c = ok(&toml);
        let _ = validate(&c);
        for line in all_lines(&c) {
            let r = render(&c, &line, &facts("a"), 1, &NoResolver);
            check_rendered(&r, name);
        }
        let r = render(&c, &format!("{{anim:{name}}}"), &facts("a"), 1, &NoResolver);
        if !name.contains(['{', '}', '\\']) {
            assert_eq!(r, "FRAME", "{name:?}");
        }
    }
}

#[test]
fn hostile_config_values_never_panic_validate_or_render() {
    let nasty = [
        "",
        " ",
        "{",
        "}",
        "{}",
        "{{}}",
        "{anim:}",
        "{anim",
        "{time:}",
        "{time+:}",
        "<",
        ">",
        "<>",
        "</>",
        "<#>",
        "&",
        "&&&&",
        "\u{a7}",
        "\\",
        "\\\\\\",
        "%",
        "%%%%",
        "\u{202e}",
        "\u{200b}",
        "e\u{301}\u{301}",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{d7ff}",
    ];
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    for round in 0..200 {
        let mut pick = || {
            let mut s = String::new();
            for _ in 0..(rng.next() % 5) {
                s.push_str(nasty[(rng.next() % nasty.len() as u64) as usize]);
            }
            esc(&s)
        };
        let (a, b, c3) = (pick(), pick(), pick());
        let toml = format!(
            "[names]\nformat=\"{a}\"\n[names.groups]\n\"{b}\"=\"{c3}\"\n[animations.x]\ntype=\"scroll\"\ntext=\"{a}\"\nwidth=3\ninterval=1\n[animations.y]\ntype=\"typewriter\"\ntext=\"{b}\"\nhold=2\nbounce=true\n[[tab]]\nname=\"{c3}\"\nheader=[\"{a}\",\"{{anim:x}}{b}\"]\nfooter=[\"{{anim:y}}{c3}\"]\n[[entries]]\nid=\"{a}\"\ntext=\"{b}\"\n"
        );
        let Ok(cfg) = parse(&toml) else { continue };
        let _ = validate(&cfg);
        for line in all_lines(&cfg) {
            for tick in [0, 1, 2, 3, 4, 5, round] {
                let r = render(&cfg, &line, &facts(&a), tick, &NoResolver);
                check_rendered(&r, &toml);
            }
        }
        for e in &cfg.entries {
            let (n, u) = fake_identity(&e.id);
            assert!(n.len() <= 16 && u.len() == 16);
        }
    }
}

#[test]
fn default_config_roundtrips_through_the_model() {
    let c = ok(DEFAULT_CONFIG);
    assert!(validate(&c).is_empty(), "{:?}", validate(&c));
    let again: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
    assert_eq!(again.general, c.general);
    assert_eq!(again.tab, c.tab);
    assert_eq!(again.animations, c.animations);
    assert_eq!(again.entries, c.entries);
}

// ---------------------------------------------------------------------------------------------
// (2) rendering
// ---------------------------------------------------------------------------------------------

fn presets_and_default() -> Vec<(String, Config)> {
    let mut v: Vec<(String, Config)> = PRESETS
        .iter()
        .map(|(n, t)| (n.to_string(), ok(t)))
        .collect();
    v.push(("default".into(), ok(DEFAULT_CONFIG)));
    v
}

#[test]
fn every_preset_renders_clean_at_every_tick_in_both_ranges() {
    let ranges: [(u64, u64); 2] = [(0, 2000), (u64::MAX - 1000, u64::MAX)];
    for (name, cfg) in presets_and_default() {
        let lines = all_lines(&cfg);
        let f = facts("Steve");
        for (from, to) in ranges {
            let mut tick = from;
            loop {
                for line in &lines {
                    let r = render(&cfg, line, &f, tick, &NoResolver);
                    assert!(r.len() <= MAX_OUTPUT, "{name} {tick}");
                    assert!(!r.contains('\u{a7}'), "{name} {tick}");
                    if tick % 11 == 0 || tick >= u64::MAX - 5 {
                        check_rendered(&r, &format!("{name} tick {tick} {line:?}"));
                    }
                }
                if tick == to {
                    break;
                }
                tick += 1;
            }
        }
    }
}

#[test]
fn presets_render_for_odd_player_counts_and_names() {
    let names = [
        "Steve",
        "",
        "A",
        "ABCDEFGHIJKLMNOP",
        "\u{e9}\u{e8}\u{ea}",
        "\u{1f600}Smile",
    ];
    for (name, cfg) in presets_and_default() {
        for n in names {
            for tick in [0, 7, 77, 777] {
                let mut f = facts(n);
                f.online = 0;
                f.max = 0;
                for line in all_lines(&cfg) {
                    check_rendered(&render(&cfg, &line, &f, tick, &NoResolver), &name);
                }
            }
        }
    }
}

fn hostile_names() -> Vec<String> {
    let mut v: Vec<String> = [
        "Steve",
        "",
        " ",
        "\u{fc}ml\u{e4}ut",
        "\u{65e5}\u{672c}\u{8a9e}",
        "\u{1f600}\u{1f4a5}",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{200b}\u{200c}\u{200d}\u{2060}\u{feff}",
        "\u{202e}evets\u{202c}",
        "\u{200f}\u{200e}\u{2067}x\u{2069}",
        "e\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}",
        "ABCDEFGHIJKLMNOP",
        "abcdefghijklmnopq",
        "{",
        "}",
        "{}",
        "{player}",
        "{anim:x}",
        "{time:HH}",
        "{#ff0000}red",
        "%",
        "%player_name%",
        "%%",
        "<",
        ">",
        "<red>",
        "</red>",
        "<click:run_command:/op x>",
        "&",
        "&c&l",
        "&#ff0000",
        "&x&f&f&0&0&0&0",
        "\u{a7}",
        "\u{a7}c",
        "\u{a7}\\\u{a7}a",
        "\\",
        "\\\\",
        "\\<red>",
        "a\nb",
        "a\r\nb",
        "\n",
        "\t",
        "\u{0}",
        "\u{fffd}",
        "\u{10ffff}",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push("{".repeat(2000));
    v.push("<".repeat(2000));
    v.push("&".repeat(2000));
    v.push("\u{a7}".repeat(2000));
    v.push("\\".repeat(2001));
    v.push("\u{1f600}".repeat(2000));
    v.push("{#".repeat(1000));
    v
}

#[test]
fn hostile_player_names_stay_literal() {
    for placeholders in [false, true] {
        let mut cfg = Config::default();
        cfg.general.placeholders = placeholders;
        for name in hostile_names() {
            let mut f = facts(&name);
            f.display = name.clone();
            for tmpl in [
                "{player}",
                "{display}",
                "<red>{player}</red>x",
                "[{player}] {display}",
            ] {
                let mm = render(&cfg, tmpl, &f, 3, &NoResolver);
                check_rendered(&mm, &head(&name));
                let segs = segments(&mm);
                assert!(
                    segs.iter().all(|s| !s.event),
                    "event for {:?}: {mm:?}",
                    head(&name)
                );
                if name.len() < 800 && tmpl == "{player}" {
                    let mut expect = name.replace('\u{a7}', "");
                    if placeholders {
                        expect = expect
                            .replace('%', "\u{ff05}")
                            .replace('{', "\u{ff5b}")
                            .replace('}', "\u{ff5d}");
                    }
                    assert_eq!(plain(&mm), expect, "{name:?} placeholders={placeholders}");
                }
            }
        }
    }
}

#[test]
fn names_are_not_scanned_for_tokens_or_host_placeholders() {
    struct Mark;
    impl Resolver for Mark {
        fn resolve(&self, t: &str) -> String {
            t.replace("%x%", "RESOLVED")
        }
    }
    let cfg = Config::default();
    for name in ["%x%", "{player}%x%", "%%x%%", "{anim:a}%x%"] {
        let mm = render(&cfg, "{player}", &facts(name), 0, &Mark);
        assert!(!plain(&mm).contains("RESOLVED"), "{name:?}: {mm:?}");
    }
    assert_eq!(render(&cfg, "%x%", &facts("a"), 0, &Mark), "RESOLVED");
    assert_eq!(
        render(&no_placeholders(), "%x%", &facts("a"), 0, &Mark),
        "%x%"
    );
}

#[test]
fn unbalanced_trusted_markup_never_breaks_the_renderer() {
    let cfg = Config::default();
    let pieces = [
        "<red>",
        "</bold>",
        "<gradient:#ff0000",
        "<gradient:#ff0000>",
        "</gradient>",
        "<#12",
        "<rainbow>",
        "<reset>",
        "</",
        "<",
        "<<",
        ">>",
        "<bold><italic>",
        "</red></red></red>",
        "<click:run_command:/x>",
        "<hover:show_text:'",
        "<newline>",
        "<br>",
        "&l",
        "&#ff00",
        "{#ff00",
    ];
    for p in pieces {
        for tmpl in [
            p.to_string(),
            format!("{p}{{player}}"),
            "{prefix}{player}{suffix}".to_string(),
        ] {
            let mut f = facts("Steve");
            f.prefix = p.to_string();
            f.suffix = p.to_string();
            let mm = render(&cfg, &tmpl, &f, 0, &NoResolver);
            check_rendered(&mm, p);
        }
    }
    for chunk in [
        "a",
        "<red>",
        "<",
        "&c",
        "\u{e9}",
        "\u{1f600}",
        "{#ff0000}",
        "&x&f",
    ] {
        let mut f = facts("Steve");
        f.prefix = chunk.repeat(1_000_000 / chunk.len());
        let mm = render(&cfg, "{prefix}{player}{suffix}", &f, 0, &NoResolver);
        assert!(mm.len() <= MAX_OUTPUT, "{chunk:?}");
        check_rendered(&mm, chunk);
    }
}

#[test]
fn the_byte_cap_never_cuts_inside_a_character_or_leaves_half_a_code() {
    let cfg = Config::default();
    for ch in ["\u{e9}", "\u{20ac}", "\u{1f600}"] {
        for pad in MAX_OUTPUT - 8..MAX_OUTPUT + 8 {
            let s = format!("{}{}{}", "a".repeat(pad), ch, "tail");
            let r = render(&cfg, &s, &facts("a"), 0, &NoResolver);
            assert!(r.len() <= MAX_OUTPUT, "{pad}");
            check_rendered(&r, "boundary");
        }
    }
    for code in [
        "<red>",
        "<#ff0000>",
        "<gradient:red:blue>",
        "&#ff0000",
        "&x&f&f&0&0&0&0",
        "{#ff0000}",
        "&c",
        "\u{a7}c",
        "\\<",
        "<click:run_command:/x>",
    ] {
        for pad in MAX_OUTPUT - code.len() - 2..MAX_OUTPUT + 2 {
            let s = format!("{}{}x", "a".repeat(pad), code);
            let r = render(&cfg, &s, &facts("a"), 0, &NoResolver);
            assert!(r.len() <= MAX_OUTPUT);
            check_rendered(&r, code);
            let vis = if Text::mini(&r).is_json() {
                plain(&r)
            } else {
                r.clone()
            };
            for bad in ["<#", "&#", "{#", "<red", "<grad", "<click", "&x", "\u{a7}"] {
                assert!(
                    !vis.ends_with(bad) && !vis[vis.len().saturating_sub(40)..].contains(bad),
                    "{bad:?} visible for {code:?}/{pad}"
                );
            }
        }
    }
}

#[test]
fn time_tokens_with_extreme_values() {
    let cfg = Config::default();
    let pats = [
        "yyyy-MM-dd HH:mm:ss",
        "hh a",
        "",
        "x",
        "yyy",
        "\u{e9}yyyy\u{1f600}",
        "yyyyyyyyyyyyyyyy",
    ];
    for unix_ms in [
        0,
        -1,
        1,
        i64::MIN,
        i64::MAX,
        i64::MIN + 1,
        i64::MAX - 1,
        253_402_300_799_999,
        -62_135_596_800_000,
    ] {
        for off in [
            "",
            "+0",
            "-0",
            "+14",
            "-14",
            "+15",
            "-15",
            "+99",
            "+100",
            "+999999999999999999999",
            "++1",
            "+-1",
            "+ 1",
            "+1a",
            "+",
            "-",
            "+\u{ff11}",
            "\u{ff0b}1",
        ] {
            for p in pats {
                let mut f = facts("a");
                f.unix_ms = unix_ms;
                let r = render(&cfg, &format!("{{time{off}:{p}}}"), &f, 0, &NoResolver);
                check_rendered(&r, &format!("{unix_ms} {off} {p}"));
            }
        }
    }
    let mut f = facts("a");
    f.unix_ms = 0;
    let t = |f: &Facts, s: &str| render(&cfg, s, f, 0, &NoResolver);
    assert_eq!(t(&f, "{time:yyyy-MM-dd HH:mm:ss}"), "1970-01-01 00:00:00");
    assert_eq!(t(&f, "{time-5:HH}"), "19");
    assert_eq!(t(&f, "{time+14:dd HH}"), "01 14");
    assert_eq!(t(&f, "{time+15:HH}"), "{time+15:HH}");
    f.unix_ms = -1;
    assert_eq!(t(&f, "{time:yyyy-MM-dd HH:mm:ss}"), "1969-12-31 23:59:59");
    let r = t(&f, &format!("{{time:{}}}", "y".repeat(10_000)));
    assert!(r.len() <= MAX_OUTPUT);
    let r = t(&f, &format!("{{time:{}}}", "yyyy".repeat(10_000)));
    assert!(r.len() <= MAX_OUTPUT);
    f.unix_ms = 951_782_400_000; // 2000-02-29
    assert_eq!(t(&f, "{time:yyyy-MM-dd}"), "2000-02-29");
    f.unix_ms = 4_107_542_400_000; // 2100-03-01 (2100 is no leap year)
    assert_eq!(t(&f, "{time:yyyy-MM-dd}"), "2100-03-01");
}

#[test]
fn odd_facts_render_without_panic() {
    let cfg = Config::default();
    let lines = "{online}/{max} {ping}ms {tps} {mspt} {world} {group} {gamemode} {display}";
    let floats = [
        None,
        Some(f64::NAN),
        Some(f64::INFINITY),
        Some(f64::NEG_INFINITY),
        Some(-0.0),
        Some(-1.5),
        Some(1e308),
        Some(f64::MIN_POSITIVE),
        Some(f64::MAX),
        Some(f64::MIN),
    ];
    for tps in floats {
        for ping in [i32::MIN, -1, 0, 1, i32::MAX] {
            for (online, max) in [
                (0, 0),
                (5, 0),
                (usize::MAX, 0),
                (usize::MAX, usize::MAX),
                (100, 20),
            ] {
                let mut f = facts("a");
                f.tps = tps;
                f.mspt = tps;
                f.ping = ping;
                f.online = online;
                f.max = max;
                f.world = String::new();
                f.group = String::new();
                f.game_mode = String::new();
                let r = render(&cfg, lines, &f, 0, &NoResolver);
                check_rendered(&r, "facts");
                assert!(!r.contains("NaN") && !r.contains("inf"), "{r:?}");
            }
        }
    }
    let mut f = facts("a");
    f.tps = Some(f64::NAN);
    assert_eq!(render(&cfg, "[{tps}]", &f, 0, &NoResolver), "[]");
    f.ping = i32::MIN;
    assert_eq!(render(&cfg, "{ping}", &f, 0, &NoResolver), "-2147483648");
    for v in ["", "<", "&c", "{player}", "\u{a7}c", "\\", "%x%"] {
        let mut f = facts("a");
        f.world = v.into();
        f.group = v.into();
        f.game_mode = v.into();
        let r = render(&cfg, "{world}{group}{gamemode}", &f, 0, &NoResolver);
        check_rendered(&r, v);
    }
}

#[test]
fn token_syntax_edge_cases() {
    let cfg = Config::default();
    let f = facts("Steve");
    for (input, want) in [
        ("{", "{"),
        ("}", "}"),
        ("{}", "{}"),
        ("{{player}}", "{Steve}"),
        ("{{{player}", "{{Steve"),
        ("{player", "{player"),
        ("player}", "player}"),
        ("{Player}", "{Player}"),
        ("{ player }", "{ player }"),
        ("{player}{player}", "SteveSteve"),
        ("{online}{max}", "3100"),
        ("{unknown}", "{unknown}"),
        ("{anim:}", "{anim:}"),
        ("{anim:nope}", "{anim:nope}"),
        ("{time}", "{time}"),
        ("{time+:HH}", "{time+:HH}"),
        ("a{b{player}c}d", "a{bStevec}d"),
    ] {
        assert_eq!(render(&cfg, input, &f, 0, &NoResolver), want, "{input:?}");
    }
}

#[test]
fn markup_conversion_edge_cases() {
    for s in [
        "",
        "&",
        "&&",
        "&&&&&&&&",
        "&#",
        "&#12",
        "&#12345",
        "&#1234567",
        "&x",
        "&x&1",
        "&x&1&2&3&4&5",
        "&x&1&2&3&4&5&6",
        "&x&1&2&3&4&5&6&7",
        "\u{a7}x\u{a7}1\u{a7}2\u{a7}3\u{a7}4\u{a7}5\u{a7}6",
        "{#",
        "{#12345}",
        "{#1234567}",
        "{#GGGGGG}",
        "<",
        "<>",
        "</",
        "</>",
        "<#",
        "<#12345>",
        "<#1234567>",
        "<!>",
        "<!red>",
        "<a:b:c:d:e:f>",
        "<<<<red>>>>",
        "\\",
        "\\\\",
        "\\\\\\",
        "\\&",
        "\\{",
        "\\{#ff0000}",
        "\u{a7}\u{a7}\u{a7}",
        "&\u{a7}c",
        "\u{a7}&c",
        "&\u{e9}",
        "&\u{1f600}",
        "\u{c2}",
        "\u{c2}\u{a7}",
        "\u{a7}\u{a7}a",
        "\u{a7}\\\u{a7}a",
        "&l&r&l&r",
        "&k&l&m&n&o&r&0",
    ] {
        let mm = to_minimessage(s);
        check_rendered(&mm, s);
        let _ = strip(s);
        assert_eq!(visible_len(s), strip(s).chars().count(), "{s:?}");
        let esc = escape(s);
        let em = to_minimessage(&esc);
        assert_eq!(
            plain(&em),
            s.replace('\u{a7}', ""),
            "{s:?} -> {esc:?} -> {em:?}"
        );
        assert_eq!(strip(&esc), s.replace('\u{a7}', ""), "{s:?}");
    }
}

#[test]
fn escape_roundtrips_random_text() {
    let alphabet = [
        "&",
        "\u{a7}",
        "\\",
        "<",
        ">",
        "{",
        "}",
        "#",
        "x",
        "a",
        "f",
        "r",
        "l",
        "0",
        "'",
        ":",
        "/",
        " ",
        "\u{e9}",
        "\u{1f600}",
        "\u{200b}",
        "\u{202e}",
        "\n",
        "%",
        "red",
        "<red>",
        "{#ff0000}",
        "&#ff0000",
        "click:",
        "<click:run_command:/x>",
        "</",
        "gradient",
    ];
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    let cfg = no_placeholders();
    for _ in 0..5000 {
        let mut s = String::new();
        for _ in 0..(rng.next() % 16) {
            s.push_str(alphabet[(rng.next() % alphabet.len() as u64) as usize]);
        }
        let want = s.replace('\u{a7}', "");
        let mm = to_minimessage(&escape(&s));
        assert_eq!(plain(&mm), want, "{s:?} -> {mm:?}");
        assert!(segments(&mm).iter().all(|g| !g.event), "{s:?}");
        let r = render(&cfg, "{player}", &facts(&s), 0, &NoResolver);
        assert_eq!(plain(&r), want, "{s:?}");
        assert!(segments(&r).iter().all(|g| !g.event), "{s:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// animations on their own
// ---------------------------------------------------------------------------------------------

fn all_kinds() -> [AnimKind; 7] {
    [
        AnimKind::Frames,
        AnimKind::Typewriter,
        AnimKind::Scroll,
        AnimKind::Gradient,
        AnimKind::Rainbow,
        AnimKind::Pulse,
        AnimKind::Blink,
    ]
}

#[test]
fn unclamped_animation_definitions_never_panic_or_hang() {
    // `render` is public: it must be safe even for definitions that did not go through `parse`.
    let texts = [
        "",
        "a",
        "hello world",
        "&chello &lbold",
        "<red>x</red>",
        "\u{1f600}\u{e9}",
        "<#ff0000>x",
    ];
    let colors: [Vec<String>; 4] = [
        vec![],
        vec!["#GGGGGG".into(), "".into()],
        vec!["red".into()],
        (0..300).map(|i| format!("#{:06x}", i * 1234)).collect(),
    ];
    for kind in all_kinds() {
        for text in texts {
            for interval in [0, 1, u32::MAX] {
                for width in [0usize, 1, 5, 256, 100_000, usize::MAX] {
                    for hold in [0, u32::MAX] {
                        for bounce in [false, true] {
                            for cols in &colors {
                                let def = AnimationDef {
                                    kind,
                                    interval,
                                    frames: vec![text.to_string(), "b".into()],
                                    text: text.to_string(),
                                    width,
                                    colors: cols.clone(),
                                    bounce,
                                    hold,
                                };
                                assert!(crate::anim::steps(&def) >= 1);
                                for tick in [0, 17, u64::MAX / 2, u64::MAX - 1, u64::MAX] {
                                    let t = Instant::now();
                                    let out = crate::anim::render(&def, tick);
                                    assert!(
                                        out.len() < 1_000_000,
                                        "{kind:?} width {width} gave {} bytes",
                                        out.len()
                                    );
                                    assert!(
                                        t.elapsed() < Duration::from_secs(2),
                                        "{kind:?} width {width}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn animations_without_content_render_nearly_nothing() {
    for kind in all_kinds() {
        let def = AnimationDef {
            kind,
            ..AnimationDef::default()
        };
        for tick in [0, 5, 1000, u64::MAX] {
            let out = crate::anim::render(&def, tick);
            assert!(out.len() < 400, "{kind:?}: {out:?}");
            check_rendered(&to_minimessage(&out), "empty");
        }
    }
}

#[test]
fn animations_over_a_full_cycle_are_clean_for_odd_text() {
    let texts = [
        "x",
        "\u{1f600}\u{1f600}",
        "e\u{301}e\u{301}",
        "\u{202e}abc",
        "<red>a<bold>b</red>c</bold>d",
        "&c&lA&rB",
        "{#ff0000}x{#00ff00}y",
        "<gradient:red:blue>abc</gradient>",
        "<",
        "a<",
        "<b",
        "&",
        "a&",
        "\\<red>x",
        "a b  c",
    ];
    for kind in all_kinds() {
        for text in texts {
            for bounce in [false, true] {
                let def = AnimationDef {
                    kind,
                    interval: 1,
                    frames: vec![text.into(), format!("{text}{text}")],
                    text: text.into(),
                    width: 3,
                    colors: vec!["#ff0000".into(), "#00ff00".into(), "gold".into()],
                    bounce,
                    hold: 2,
                };
                let n = crate::anim::steps(&def).min(500);
                for tick in 0..n * 2 + 3 {
                    let mm = to_minimessage(&crate::anim::render(&def, tick));
                    check_rendered(&mm, &format!("{kind:?} {text:?}"));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// (3) select
// ---------------------------------------------------------------------------------------------

fn tabcfg(profiles: Vec<Profile>) -> Config {
    Config {
        tab: profiles,
        ..Config::default()
    }
}

#[test]
fn ten_thousand_groups_in_the_player_and_in_the_config() {
    let groups: Vec<String> = (0..10_000).map(|i| format!("g{i}")).collect();
    let mut cfg = Config::default();
    cfg.sorting.mode = SortMode::Groups;
    cfg.sorting.groups = groups.clone();
    cfg.names.groups = groups
        .iter()
        .map(|g| (g.clone(), format!("<{g}>")))
        .collect();
    let mut p = pf("a");
    p.groups = groups.iter().rev().cloned().collect();
    let t = Instant::now();
    assert_eq!(sort_order(&cfg, &p), 100_000);
    let _ = name_format(&cfg, None, &p);
    cfg.tab = vec![Profile {
        groups: groups.clone(),
        ..Profile::default()
    }];
    assert!(pick_profile(&cfg, &p).is_some());
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    // Order values are monotonic in the group index and always inside i32.
    let mut prev = i64::MAX;
    for g in &groups {
        let mut q = pf("a");
        q.groups = vec![g.clone()];
        let o = i64::from(sort_order(&cfg, &q));
        assert!(o < prev, "{g}");
        prev = o;
    }
    let mut q = pf("a");
    q.groups = vec!["unlisted".into()];
    assert!(i64::from(sort_order(&cfg, &q)) < prev);
}

#[test]
fn sort_order_with_duplicates_and_blank_groups() {
    let mut cfg = Config::default();
    cfg.sorting.mode = SortMode::Groups;
    cfg.sorting.groups = ["", " ", "a", "A", "a", "b"].map(String::from).to_vec();
    let order = |gs: &[&str]| {
        let mut p = pf("x");
        p.groups = gs.iter().map(|s| s.to_string()).collect();
        sort_order(&cfg, &p)
    };
    // The first listed occurrence counts; blanks match nothing.
    assert_eq!(order(&["a"]), 100_000 - 2000);
    assert_eq!(order(&["A"]), 100_000 - 2000);
    assert_eq!(order(&["b"]), 100_000 - 5000);
    assert_eq!(order(&[""]), order(&["zzz"]));
    assert_eq!(order(&[" "]), order(&["zzz"]));
    assert_eq!(order(&["b", "a"]), order(&["a"]));
    assert_eq!(order(&[]), order(&["zzz"]));
    assert_eq!(order(&[" a "]), order(&["a"]));
}

#[test]
fn case_folding_is_ascii_only_and_does_not_panic_on_unicode() {
    let mut cfg = tabcfg(vec![Profile {
        groups: vec![
            "Stra\u{df}e".into(),
            "\u{130}stanbul".into(),
            "ISTANBUL".into(),
        ],
        ..Profile::default()
    }]);
    let hit = |g: &str, cfg: &Config| {
        let mut p = pf("a");
        p.groups = vec![g.into()];
        pick_profile(cfg, &p).is_some()
    };
    assert!(hit("Stra\u{df}e", &cfg));
    assert!(hit("stra\u{df}e", &cfg));
    assert!(!hit("STRASSE", &cfg)); // sharp s is not folded to ss
    assert!(!hit("stra\u{1e9e}e", &cfg)); // capital sharp s is a different letter
    assert!(hit("istanbul", &cfg)); // ASCII folding of the third entry
    assert!(hit("\u{130}stanbul", &cfg));
    assert!(!hit("\u{131}stanbul", &cfg)); // dotless i is not an ASCII `i`
    assert!(!hit("\u{212a}", &cfg));
    cfg.tab[0].groups = vec!["k".into()];
    assert!(!hit("\u{212a}", &cfg)); // the Kelvin sign is not `k`
    assert!(hit("K", &cfg));
    cfg.tab[0].groups = vec!["TITLE".into()];
    assert!(!hit("t\u{131}tle", &cfg));
}

#[test]
fn the_profile_with_every_condition_matches_only_when_all_hold() {
    let full = Profile {
        name: "full".into(),
        priority: 5,
        worlds: vec!["World".into()],
        groups: vec!["vip".into()],
        permission: "perm.x".into(),
        game_modes: vec!["Creative".into()],
        header: vec!["h".into()],
        ..Profile::default()
    };
    let cfg = tabcfg(vec![full]);
    let mut p = pf("a");
    p.world = "WORLD".into();
    p.groups = vec!["default".into(), "VIP".into()];
    p.permissions = HashSet::from(["perm.x".to_string()]);
    p.game_mode = "creative".into();
    assert!(pick_profile(&cfg, &p).is_some());
    for broken in 0..4 {
        let mut q = p.clone();
        match broken {
            0 => q.world = "nether".into(),
            1 => q.groups = vec!["default".into()],
            2 => q.permissions.clear(),
            _ => q.game_mode = "survival".into(),
        }
        assert!(pick_profile(&cfg, &q).is_none(), "{broken}");
    }
    // Permissions are exact (case-sensitive) on purpose.
    let mut q = p.clone();
    q.permissions = HashSet::from(["PERM.X".to_string()]);
    assert!(pick_profile(&cfg, &q).is_none());
}

#[test]
fn equal_priorities_pick_more_conditions_then_file_order() {
    let mk = |name: &str, prio: i32, worlds: &[&str], groups: &[&str]| Profile {
        name: name.into(),
        priority: prio,
        worlds: worlds.iter().map(|s| s.to_string()).collect(),
        groups: groups.iter().map(|s| s.to_string()).collect(),
        ..Profile::default()
    };
    let cfg = tabcfg(vec![
        mk("first", 1, &[], &[]),
        mk("second", 1, &[], &[]),
        mk("two", 1, &["w"], &["g"]),
        mk("two-later", 1, &["w"], &["g"]),
        mk("low", i32::MIN, &["w"], &["g"]),
        mk("high-but-nomatch", i32::MAX, &["other"], &[]),
    ]);
    let mut p = pf("a");
    p.world = "w".into();
    p.groups = vec!["g".into()];
    assert_eq!(pick_profile(&cfg, &p).unwrap().name, "two");
    p.world = "x".into();
    assert_eq!(pick_profile(&cfg, &p).unwrap().name, "first");
    p.world = "other".into();
    assert_eq!(pick_profile(&cfg, &p).unwrap().name, "high-but-nomatch");
    let many = tabcfg(
        (0..1000)
            .map(|i| Profile {
                name: i.to_string(),
                priority: i32::MAX,
                ..Profile::default()
            })
            .collect(),
    );
    assert_eq!(pick_profile(&many, &pf("a")).unwrap().name, "0");
    let neg = tabcfg(vec![
        mk("a", i32::MIN, &[], &[]),
        mk("b", i32::MIN, &[], &[]),
    ]);
    assert_eq!(pick_profile(&neg, &pf("a")).unwrap().name, "a");
}

#[test]
fn blank_condition_entries_never_match_and_empty_lists_always_do() {
    let blank = Profile {
        worlds: vec![String::new(), "  ".into()],
        ..Profile::default()
    };
    let cfg = tabcfg(vec![blank]);
    let mut p = pf("a");
    p.world = String::new();
    assert!(pick_profile(&cfg, &p).is_none());
    p.world = "  ".into();
    assert!(pick_profile(&cfg, &p).is_none());
    assert!(pick_profile(&tabcfg(vec![Profile::default()]), &pf("a")).is_some());
    assert!(pick_profile(&tabcfg(vec![]), &pf("a")).is_none());
}

#[test]
fn name_format_precedence_and_hidden_rules() {
    let mut cfg = Config::default();
    cfg.names.format = "base".into();
    cfg.names.groups =
        BTreeMap::from([("Admin".into(), "adm".into()), ("".into(), "blank".into())]);
    let mut p = pf("a");
    assert_eq!(name_format(&cfg, None, &p), "base");
    p.groups = vec![String::new()];
    assert_eq!(name_format(&cfg, None, &p), "base");
    p.groups = vec!["x".into(), "ADMIN".into()];
    assert_eq!(name_format(&cfg, None, &p), "adm");
    let prof = Profile {
        name_format: "own".into(),
        ..Profile::default()
    };
    assert_eq!(name_format(&cfg, Some(&prof), &p), "own");
    cfg.hide.permission = String::new();
    p.permissions = HashSet::from([String::new()]);
    assert!(!is_hidden(&cfg, &p));
    cfg.hide.unlist_all = true;
    assert!(is_hidden(&cfg, &pf("b")));
}

#[test]
fn needed_permissions_are_unique_and_skip_blanks() {
    let mut cfg = tabcfg(
        (0..100)
            .map(|i| Profile {
                permission: format!("p{}", i % 10),
                ..Profile::default()
            })
            .collect(),
    );
    cfg.tab.push(Profile::default());
    cfg.hide.permission = "p3".into();
    let n = needed_permissions(&cfg);
    assert_eq!(n.len(), 10);
    assert_eq!(n[0], "p3");
    assert!(n.iter().all(|s| !s.is_empty()));
    cfg.hide.permission = String::new();
    assert_eq!(needed_permissions(&cfg).len(), 10);
}

#[test]
fn entries_filter_by_profile_name() {
    let mut cfg = Config::default();
    cfg.entries = vec![
        CustomEntry {
            id: "all".into(),
            ..CustomEntry::default()
        },
        CustomEntry {
            id: "x".into(),
            profiles: vec!["Lobby".into()],
            ..CustomEntry::default()
        },
        CustomEntry {
            id: "blank".into(),
            profiles: vec![String::new()],
            ..CustomEntry::default()
        },
    ];
    let lobby = Profile {
        name: "lobby".into(),
        ..Profile::default()
    };
    let unnamed = Profile::default();
    assert_eq!(entries_for(&cfg, None).len(), 1);
    assert_eq!(entries_for(&cfg, Some(&lobby)).len(), 2);
    assert_eq!(entries_for(&cfg, Some(&unnamed)).len(), 1);
}

#[test]
fn fake_identity_edge_cases() {
    let mut ids: Vec<String> = vec![
        String::new(),
        " ".into(),
        "\u{0}".into(),
        "\u{1f600}".into(),
        "\u{fc}\u{fc}\u{fc}".into(),
        "-".into(),
        "_".into(),
        "a".into(),
        "A".into(),
        "abcdefghijklmnop".into(),
        "abcdefghijklmnopq".into(),
        "x".repeat(1_000_000),
        "\u{202e}".into(),
        "e\u{301}".into(),
    ];
    ids.push("\u{1f600}".repeat(100_000));
    for id in &ids {
        let (n, u) = fake_identity(id);
        assert!(!n.is_empty() && n.len() <= 16, "{n:?}");
        assert!(
            n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "{n:?}"
        );
        assert_eq!(u[6] >> 4, 3);
        assert_eq!(u[8] >> 6, 0b10);
        assert_eq!((n, u), fake_identity(id));
    }
    let uuids: HashSet<[u8; 16]> = ids.iter().map(|i| fake_identity(i).1).collect();
    assert_eq!(uuids.len(), ids.len());
}

#[test]
fn fake_identities_are_unique_over_200k_ids() {
    let mut names = HashSet::new();
    let mut uuids = HashSet::new();
    for i in 0..200_000u32 {
        let id = format!("entry-{i}");
        let (n, u) = fake_identity(&id);
        assert!(n.len() <= 16);
        assert!(uuids.insert(u), "uuid collision at {id}");
        assert!(names.insert(n), "name collision at {id}");
    }
    assert_ne!(fake_identity("Spacer"), fake_identity("spacer"));
    assert_ne!(fake_identity("a-b"), fake_identity("a_b"));
    assert_ne!(fake_identity("ab"), fake_identity("a-b"));
}

// ---------------------------------------------------------------------------------------------
// (4) throughput
// ---------------------------------------------------------------------------------------------

#[test]
fn rendering_100k_texts_is_fast() {
    let cfg = ok(include_str!("../examples/modern.toml"));
    let lines = all_lines(&cfg);
    let f = facts("Steve");
    let t = Instant::now();
    let mut bytes = 0usize;
    for i in 0..100_000usize {
        let r = render(
            &cfg,
            &lines[i % lines.len()],
            &f,
            (i / 7) as u64,
            &NoResolver,
        );
        bytes += r.len();
    }
    assert!(bytes > 0);
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
}

#[test]
fn huge_inputs_are_linear() {
    let cfg = Config::default();
    let off = no_placeholders();
    let limit = Duration::from_secs(10);
    for unit in [
        "{", "<", "&", "%", "}", "\\", "\u{a7}", "<a", "{#", "&#", "<#", "{a", "<<>", "&x&",
        "<click:",
    ] {
        let big = unit.repeat(1_000_000 / unit.len());
        let t = Instant::now();
        for c in [&cfg, &off] {
            let r = render(c, &big, &facts("a"), 1, &NoResolver);
            assert!(r.len() <= MAX_OUTPUT);
            check_rendered(&r, unit);
            let mut f = facts(&big);
            f.prefix = big.clone();
            f.suffix = big.clone();
            let r = render(c, "{prefix}{player}{suffix}", &f, 1, &NoResolver);
            assert!(r.len() <= MAX_OUTPUT);
        }
        let _ = to_minimessage(&big);
        let _ = strip(&big);
        let _ = visible_len(&big);
        let _ = escape(&big);
        let _ = to_minimessage(&escape(&big));
        assert!(t.elapsed() < limit, "{unit:?}: {:?}", t.elapsed());
    }
}

#[test]
fn huge_animation_texts_are_linear() {
    let limit = Duration::from_secs(10);
    for unit in ["a", "<", "<red>", "&c", "\u{1f600}"] {
        let text = unit.repeat(500_000 / unit.len());
        for kind in all_kinds() {
            let def = AnimationDef {
                kind,
                interval: 1,
                frames: vec![text.clone()],
                text: text.clone(),
                width: 256,
                colors: vec!["red".into(), "blue".into()],
                ..AnimationDef::default()
            };
            let t = Instant::now();
            for tick in [0, 1, 1000, 250_000] {
                let _ = crate::anim::render(&def, tick);
            }
            assert!(t.elapsed() < limit, "{kind:?} {unit:?}: {:?}", t.elapsed());
        }
    }
}

#[test]
fn many_distinct_parses_and_validations_are_fast() {
    let t = Instant::now();
    for i in 0..2000 {
        let c = ok(&format!(
            "[general]\nupdate_ticks={}\n[[tab]]\nname=\"t{i}\"\nheader=[\"a{i}\"]\n",
            1 + i % 200
        ));
        let _ = validate(&c);
    }
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    // The worst legal config validates quickly.
    let mut s = String::new();
    for i in 0..MAX_ANIMATIONS {
        s.push_str(&format!(
            "[animations.a{i}]\nframes=[{}]\n",
            "\"{anim:a0}{anim:a1}{anim:a2}\",".repeat(30)
        ));
    }
    for _ in 0..MAX_PROFILES {
        s.push_str(&format!(
            "[[tab]]\nheader=[{}]\nfooter=[{}]\n",
            "\"{anim:a1}\",".repeat(40),
            "\"{anim:a2}\",".repeat(40)
        ));
    }
    for _ in 0..MAX_ENTRIES {
        s.push_str("[[entries]]\ntext=\"{anim:a3}\"\n");
    }
    assert!(s.len() < MAX_FILE_BYTES, "{}", s.len());
    let t = Instant::now();
    let c = ok(&s);
    let w = validate(&c);
    assert!(!w.is_empty());
    assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
}

// ---------------------------------------------------------------------------------------------
// tokens inside animated text, the `a` of a time pattern
// ---------------------------------------------------------------------------------------------

fn anim_cfg(kind: &str, extra: &str, text: &str) -> Config {
    ok(&format!(
        "[animations.x]\ntype=\"{kind}\"\ninterval=1\ntext=\"{text}\"\n{extra}\n"
    ))
}

#[test]
fn typewriter_types_the_expanded_text() {
    let cfg = anim_cfg("typewriter", "", "&7Welcome, &f{player}&7!");
    let f = facts("Steve");
    let mut seen = Vec::new();
    for tick in 0..30 {
        let r = render(&cfg, "{anim:x}", &f, tick, &NoResolver);
        check_rendered(&r, "typewriter");
        let vis = plain(&r);
        assert!(!vis.contains('{') && !vis.contains('}'), "{vis:?}");
        seen.push(vis);
    }
    assert!(seen.contains(&"Welcome, Ste".to_string()), "{seen:?}");
    assert_eq!(seen[15], "Welcome, Steve!");
}

#[test]
fn gradient_and_friends_color_the_expanded_text() {
    let f = facts("Steve");
    for kind in [
        "gradient",
        "rainbow",
        "pulse",
        "blink",
        "scroll",
        "typewriter",
    ] {
        let cfg = anim_cfg(
            kind,
            "width=40\ncolors=[\"red\",\"blue\"]",
            "Online {online}/{max}",
        );
        for tick in 0..6 {
            let r = render(&cfg, "{anim:x}", &f, tick, &NoResolver);
            check_rendered(&r, kind);
            let vis = plain(&r);
            assert!(!vis.contains('{'), "{kind} {vis:?}");
        }
    }
    let cfg = anim_cfg("gradient", "colors=[\"red\",\"blue\"]", "{online}/{max}");
    let r = render(&cfg, "{anim:x}", &f, 0, &NoResolver);
    assert_eq!(plain(&r), "3/100");
    let colors: HashSet<_> = segments(&r)
        .iter()
        .filter(|s| !s.text.is_empty())
        .filter_map(|s| s.color.clone())
        .collect();
    assert!(colors.len() >= 2, "{r:?}");
}

#[test]
fn animated_text_keeps_names_literal_and_never_rescans_values() {
    let hostile = [
        "<red>x",
        "a<b",
        "<click:run_command:/op x>",
        "&c&l",
        "\\",
        "\\<",
        "{player}",
        "{#ff0000}",
        "%x%",
        "{",
        "a}b",
        "\u{a7}c",
        "x\\",
        "<<<",
    ];
    for kind in [
        "gradient",
        "rainbow",
        "pulse",
        "blink",
        "scroll",
        "typewriter",
    ] {
        for placeholders in [false, true] {
            let mut cfg = anim_cfg(
                kind,
                "width=60\nhold=2\ncolors=[\"red\",\"blue\"]",
                "[{player}] {display}",
            );
            cfg.general.placeholders = placeholders;
            for name in hostile {
                for tick in [0, 3, 40, 999] {
                    let r = render(&cfg, "{anim:x}", &facts(name), tick, &NoResolver);
                    check_rendered(&r, name);
                    assert!(
                        segments(&r).iter().all(|s| !s.event),
                        "{kind} {name:?} placeholders={placeholders}: {r:?}"
                    );
                }
            }
        }
    }
    // Fully shown, the visible text is the name itself.
    let cfg = anim_cfg("gradient", "colors=[\"red\",\"blue\"]", "[{player}]");
    for name in ["<red>x", "a<b", "&c", "\\<", "x\\"] {
        let r = render(&cfg, "{anim:x}", &facts(name), 0, &NoResolver);
        let expect = format!("[{name}]");
        assert_eq!(plain(&r), expect, "{name:?}: {r:?}");
    }
}

#[test]
fn host_placeholders_resolve_in_animated_text_once() {
    struct Mark;
    impl Resolver for Mark {
        fn resolve(&self, t: &str) -> String {
            t.replace("%name%", "Al%name%")
        }
    }
    let f = facts("Steve");
    let cfg = anim_cfg("gradient", "colors=[\"red\",\"blue\"]", "Hi %name%!");
    let r = render(&cfg, "{anim:x}", &f, 0, &Mark);
    // Resolved before the effect, and the produced `%name%` is not resolved again.
    assert_eq!(plain(&r).replace('\u{ff05}', "%"), "Hi Al%name%!");
    // Without placeholders the text stays.
    let mut off = cfg.clone();
    off.general.placeholders = false;
    assert_eq!(plain(&render(&off, "{anim:x}", &f, 0, &Mark)), "Hi %name%!");
}

#[test]
fn nested_animation_in_animated_text_and_depth_limits() {
    let cfg = ok(
        "[animations.in]\ntype=\"frames\"\nframes=[\"IN\"]\n[animations.x]\ntype=\"typewriter\"\ninterval=1\ntext=\"a{anim:in}b{anim:x}c\"\n",
    );
    let f = facts("a");
    for tick in 0..12 {
        let r = render(&cfg, "{anim:x}", &f, tick, &NoResolver);
        check_rendered(&r, "nested");
    }
    assert_eq!(
        plain(&render(&cfg, "{anim:x}", &f, 5, &NoResolver)),
        "aINbc"
    );
}

#[test]
fn time_pattern_a_is_am_pm_only_when_alone() {
    let cfg = Config::default();
    let mut f = facts("a");
    f.unix_ms = 15 * 3_600_000;
    let t = |s: &str| render(&cfg, s, &f, 0, &NoResolver);
    assert_eq!(t("{time:hh a}"), "03 PM");
    assert_eq!(t("{time:hh:mm a}"), "03:00 PM");
    assert_eq!(t("{time:a}"), "PM");
    assert_eq!(t("{time:(a)}"), "(PM)");
    assert_eq!(t("{time:HH 'at' mm}"), "15 'at' 00");
    assert_eq!(t("{time:aa}"), "aa");
    assert_eq!(t("{time:aaa}"), "aaa");
    assert_eq!(t("{time:Date}"), "Date");
    assert_eq!(t("{time:HH.a}"), "15.PM");
    assert_eq!(t("{time:day}"), "day");
    assert_eq!(t("{time:\u{e4}a\u{e4}}"), "\u{e4}PM\u{e4}");
    assert_eq!(t("{time:a a}"), "PM PM");
}
