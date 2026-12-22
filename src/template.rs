//! The text pipeline: built-in tokens, `{anim:name}`, host placeholders, then markup.
//!
//! Everything runs in one left-to-right pass: a value inserted by a token is never scanned for
//! tokens again. The only exception is an animation frame, which is expanded by design (depth
//! limit [`MAX_DEPTH`], cycles are cut). Output growth is bounded by [`MAX_OUTPUT`].

use std::fmt::Write;

use crate::markup;
use crate::model::Config;

/// The longest text `render` returns, in bytes.
pub const MAX_OUTPUT: usize = 4096;
/// How many `{anim:..}` levels may be nested.
const MAX_DEPTH: usize = 4;

/// What is known about a player at render time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub player: String,
    pub display: String,
    pub world: String,
    pub online: usize,
    pub max: usize,
    pub ping: i32,
    pub group: String,
    pub prefix: String,
    pub suffix: String,
    pub game_mode: String,
    pub mspt: Option<f64>,
    pub tps: Option<f64>,
    pub unix_ms: i64,
}

/// Host placeholders (for example PlaceholderAPI), resolved per player.
pub trait Resolver {
    fn resolve(&self, text: &str) -> String;
}

/// A resolver that changes nothing.
pub struct NoResolver;

impl Resolver for NoResolver {
    fn resolve(&self, text: &str) -> String {
        text.to_string()
    }
}

/// Renders `text` for one player: tokens, animations, placeholders, then MiniMessage.
pub fn render(cfg: &Config, text: &str, facts: &Facts, tick: u64, r: &dyn Resolver) -> String {
    let mut ctx = Ctx {
        cfg,
        facts,
        tick,
        // Untrusted values must not be able to form placeholders for the host resolver.
        neutralize: cfg.general.placeholders,
        active: Vec::new(),
    };
    let mut out = String::with_capacity(text.len().min(MAX_OUTPUT) + 16);
    ctx.expand(text, &mut out);
    let mut text = if cfg.general.placeholders {
        r.resolve(&out)
    } else {
        out
    };
    cap(&mut text, MAX_OUTPUT);
    let mut result = markup::to_minimessage(&text);
    cap(&mut result, MAX_OUTPUT);
    result
}

fn cap(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
}

struct Ctx<'a> {
    cfg: &'a Config,
    facts: &'a Facts,
    tick: u64,
    neutralize: bool,
    /// Names of the animations being expanded (cycle detection and depth).
    active: Vec<&'a str>,
}

impl<'a> Ctx<'a> {
    fn expand(&mut self, text: &str, out: &mut String) {
        let mut pos = 0;
        while pos < text.len() {
            if out.len() >= MAX_OUTPUT {
                return;
            }
            let rest = &text[pos..];
            let Some(open) = rest.find('{') else {
                out.push_str(rest);
                return;
            };
            out.push_str(&rest[..open]);
            let body_start = pos + open + 1;
            // The token ends at the next brace; another `{` first means this one is literal.
            let tail = &text[body_start..];
            match tail.find(['{', '}']) {
                Some(i) if tail.as_bytes()[i] == b'}' => {
                    let body = &tail[..i];
                    if !self.token(body, out) {
                        out.push('{');
                        out.push_str(body);
                        out.push('}');
                    }
                    pos = body_start + i + 1;
                }
                Some(i) => {
                    out.push('{');
                    out.push_str(&tail[..i]);
                    pos = body_start + i;
                }
                None => {
                    out.push('{');
                    out.push_str(tail);
                    return;
                }
            }
        }
    }

    /// Appends the value of `body` (the text between the braces); false when unknown.
    fn token(&mut self, body: &str, out: &mut String) -> bool {
        let f = self.facts;
        match body {
            "player" => self.untrusted(&f.player, out),
            "display" => self.untrusted(&f.display, out),
            "world" => out.push_str(&f.world),
            "online" => push_num(out, f.online),
            "max" => push_num(out, f.max),
            "ping" => push_num(out, f.ping),
            "group" => out.push_str(&f.group),
            "prefix" => out.push_str(&f.prefix),
            "suffix" => out.push_str(&f.suffix),
            "gamemode" => out.push_str(&f.game_mode),
            "mspt" => push_decimal(out, f.mspt),
            "tps" => push_decimal(out, f.tps),
            _ => {
                if let Some(pattern) = body.strip_prefix("time:") {
                    format_time(out, f.unix_ms, pattern);
                    return true;
                }
                if let Some(name) = body.strip_prefix("anim:") {
                    return self.anim(name, out);
                }
                return false;
            }
        }
        true
    }

    fn untrusted(&self, value: &str, out: &mut String) {
        let escaped = markup::escape(value);
        if !self.neutralize {
            out.push_str(&escaped);
            return;
        }
        for c in escaped.chars() {
            out.push(match c {
                '%' => '\u{FF05}',
                '{' => '\u{FF5B}',
                '}' => '\u{FF5D}',
                c => c,
            });
        }
    }

    fn anim(&mut self, name: &str, out: &mut String) -> bool {
        let cfg = self.cfg;
        let Some((key, def)) = cfg.animations.get_key_value(name) else {
            return false;
        };
        // Cycles and too deep nesting are cut: the reference renders as nothing.
        if self.active.len() >= MAX_DEPTH || self.active.contains(&key.as_str()) {
            return true;
        }
        let frame = crate::anim::render(def, self.tick);
        self.active.push(key.as_str());
        self.expand(&frame, out);
        self.active.pop();
        true
    }
}

fn push_num<T: std::fmt::Display>(out: &mut String, n: T) {
    let _ = write!(out, "{n}");
}

fn push_decimal(out: &mut String, v: Option<f64>) {
    if let Some(v) = v.filter(|v| v.is_finite()) {
        let _ = write!(out, "{v:.1}");
    }
}

/// Formats `unix_ms` (UTC) with `yyyy MM dd HH mm ss`; everything else is literal.
fn format_time(out: &mut String, unix_ms: i64, pattern: &str) {
    let secs = unix_ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    let (h, mi, s) = (sod / 3600, sod % 3600 / 60, sod % 60);
    let mut rest = pattern;
    while !rest.is_empty() {
        let (consumed, value) = if rest.starts_with("yyyy") {
            (4, Some(format!("{y:04}")))
        } else if rest.starts_with("MM") {
            (2, Some(format!("{mo:02}")))
        } else if rest.starts_with("dd") {
            (2, Some(format!("{d:02}")))
        } else if rest.starts_with("HH") {
            (2, Some(format!("{h:02}")))
        } else if rest.starts_with("mm") {
            (2, Some(format!("{mi:02}")))
        } else if rest.starts_with("ss") {
            (2, Some(format!("{s:02}")))
        } else {
            (rest.chars().next().map_or(1, char::len_utf8), None)
        };
        match value {
            Some(v) => out.push_str(&v),
            None => out.push_str(&rest[..consumed]),
        }
        rest = &rest[consumed..];
    }
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AnimationDef, Config};
    use std::time::Instant;

    fn facts() -> Facts {
        Facts {
            player: "Steve".into(),
            display: "Steve D".into(),
            world: "world_nether".into(),
            online: 7,
            max: 100,
            ping: 42,
            group: "admin".into(),
            prefix: "&c[A] ".into(),
            suffix: "&7!".into(),
            game_mode: "survival".into(),
            mspt: Some(12.345),
            tps: Some(19.98),
            // 2024-03-05 07:08:09 UTC
            unix_ms: 1_709_622_489_000,
        }
    }

    fn cfg_with(anims: &[(&str, AnimationDef)]) -> Config {
        let mut c = Config::default();
        for (n, d) in anims {
            c.animations.insert((*n).to_string(), d.clone());
        }
        c
    }

    fn frames(f: &[&str]) -> AnimationDef {
        AnimationDef {
            frames: f.iter().map(|s| (*s).to_string()).collect(),
            interval: 10,
            ..AnimationDef::default()
        }
    }

    fn r(text: &str) -> String {
        render(&Config::default(), text, &facts(), 0, &NoResolver)
    }

    struct Upper;
    impl Resolver for Upper {
        fn resolve(&self, t: &str) -> String {
            t.replace("%x%", "XVAL")
        }
    }
    struct Huge;
    impl Resolver for Huge {
        fn resolve(&self, _: &str) -> String {
            "é".repeat(2_000_000)
        }
    }

    #[test]
    fn plain_text() {
        assert_eq!(r("hello"), "hello");
        assert_eq!(r(""), "");
    }

    #[test]
    fn simple_tokens() {
        assert_eq!(r("{player}"), "Steve");
        assert_eq!(r("{display}"), "Steve D");
        assert_eq!(r("{world}"), "world_nether");
        assert_eq!(r("{online}/{max}"), "7/100");
        assert_eq!(r("{ping}ms"), "42ms");
        assert_eq!(r("{group}"), "admin");
        assert_eq!(r("{prefix}{player}{suffix}"), "<red>[A] Steve<gray>!");
        assert_eq!(r("{gamemode}"), "survival");
    }

    #[test]
    fn mspt_tps() {
        assert_eq!(r("{mspt}"), "12.3");
        assert_eq!(r("{tps}"), "20.0");
        let mut f = facts();
        f.mspt = None;
        f.tps = None;
        let c = Config::default();
        assert_eq!(render(&c, "[{mspt}][{tps}]", &f, 0, &NoResolver), "[][]");
        f.mspt = Some(f64::NAN);
        f.tps = Some(f64::INFINITY);
        assert_eq!(render(&c, "[{mspt}][{tps}]", &f, 0, &NoResolver), "[][]");
    }

    #[test]
    fn negative_ping() {
        let mut f = facts();
        f.ping = -1;
        assert_eq!(
            render(&Config::default(), "{ping}", &f, 0, &NoResolver),
            "-1"
        );
    }

    #[test]
    fn time_patterns() {
        assert_eq!(r("{time:yyyy-MM-dd HH:mm:ss}"), "2024-03-05 07:08:09");
        assert_eq!(r("{time:HH:mm}"), "07:08");
        assert_eq!(r("{time:dd.MM.yyyy}"), "05.03.2024");
        assert_eq!(r("{time:ss}"), "09");
    }

    #[test]
    fn time_case_sensitive_and_literal() {
        assert_eq!(r("{time:hh:MM}"), "hh:03");
        assert_eq!(r("{time:YYYY}"), "YYYY");
        assert_eq!(r("{time:yyy}"), "yyy");
        assert_eq!(r("{time:}"), "");
        assert_eq!(r("{time:äöü yyyy}"), "äöü 2024");
    }

    #[test]
    fn time_edges() {
        let c = Config::default();
        let mut f = facts();
        f.unix_ms = 0;
        assert_eq!(
            render(&c, "{time:yyyy-MM-dd HH:mm:ss}", &f, 0, &NoResolver),
            "1970-01-01 00:00:00"
        );
        f.unix_ms = -1;
        assert_eq!(
            render(&c, "{time:yyyy-MM-dd HH:mm:ss}", &f, 0, &NoResolver),
            "1969-12-31 23:59:59"
        );
        // 2000-02-29 12:00:00
        f.unix_ms = 951_825_600_000;
        assert_eq!(
            render(&c, "{time:yyyy-MM-dd HH}", &f, 0, &NoResolver),
            "2000-02-29 12"
        );
        f.unix_ms = i64::MAX;
        let _ = render(&c, "{time:yyyy}", &f, 0, &NoResolver);
        f.unix_ms = i64::MIN;
        let _ = render(&c, "{time:yyyy MM dd}", &f, 0, &NoResolver);
    }

    #[test]
    fn unknown_tokens_literal() {
        assert_eq!(r("{foo}"), "{foo}");
        assert_eq!(r("{Player}"), "{Player}");
        assert_eq!(r("{ player }"), "{ player }");
        assert_eq!(r("{}"), "{}");
        assert_eq!(r("{anim:nope}"), "{anim:nope}");
        assert_eq!(r("{anim:}"), "{anim:}");
        assert_eq!(r("%player%"), "%player%");
    }

    #[test]
    fn unbalanced_braces() {
        assert_eq!(r("{"), "{");
        assert_eq!(r("}"), "}");
        assert_eq!(r("{player"), "{player");
        assert_eq!(r("player}"), "player}");
        assert_eq!(r("{{player}"), "{Steve");
        assert_eq!(r("{player}}"), "Steve}");
        assert_eq!(r("{{{{"), "{{{{");
        assert_eq!(r("{a{player}b}"), "{aSteveb}");
    }

    #[test]
    fn adjacent_tokens() {
        assert_eq!(r("{player}{player}"), "SteveSteve");
        assert_eq!(r("a{online}b{max}c"), "a7b100c");
    }

    #[test]
    fn utf8_text() {
        assert_eq!(r("ü{player}ß€😀"), "üSteveß€😀");
        assert_eq!(r("{ü}"), "{ü}");
    }

    #[test]
    fn injection_player_anim() {
        let c = cfg_with(&[("x", frames(&["PWNED"]))]);
        let mut f = facts();
        f.player = "{anim:x}".into();
        let out = render(&c, "{player}", &f, 0, &NoResolver);
        assert!(!out.contains("PWNED"));
    }

    #[test]
    fn injection_player_tokens_not_rescanned() {
        let mut f = facts();
        f.player = "{world}".into();
        f.display = "{online}".into();
        let out = render(&Config::default(), "{player}{display}", &f, 0, &NoResolver);
        assert!(!out.contains("world_nether"));
        assert!(!out.contains('7'));
    }

    #[test]
    fn injection_markup_goes_through_escape() {
        let mut f = facts();
        f.player = "<click:run_command:/op x>".into();
        let out = render(&Config::default(), "{player}", &f, 0, &NoResolver);
        // the stand-in escape prefixes '<' with a backslash
        assert!(out.contains("\\<click"));
        f.display = "<click:run_command:/op x>".into();
        let out = render(&Config::default(), "{display}", &f, 0, &NoResolver);
        assert!(out.contains("\\<click"));
    }

    #[test]
    fn prefix_is_trusted() {
        let mut f = facts();
        f.prefix = "<red>".into();
        assert_eq!(
            render(&Config::default(), "{prefix}x", &f, 0, &NoResolver),
            "<red>x"
        );
    }

    #[test]
    fn percent_in_player_cannot_reach_resolver() {
        let mut f = facts();
        f.player = "%x%".into();
        let out = render(&Config::default(), "{player} %x%", &f, 0, &Upper);
        assert!(out.contains("XVAL"));
        assert_eq!(out.matches("XVAL").count(), 1);
        assert!(!out.contains("%x%"));
    }

    #[test]
    fn braces_in_display_neutralized_with_placeholders() {
        let mut f = facts();
        f.display = "{player}".into();
        let out = render(&Config::default(), "{display}", &f, 0, &NoResolver);
        assert!(!out.contains('{'));
        let mut c = Config::default();
        c.general.placeholders = false;
        let out = render(&c, "{display}", &f, 0, &NoResolver);
        assert_eq!(out, "{player}");
    }

    #[test]
    fn anim_basic() {
        let c = cfg_with(&[("a", frames(&["one", "two"]))]);
        let f = facts();
        assert_eq!(render(&c, "[{anim:a}]", &f, 0, &NoResolver), "[one]");
        assert_eq!(render(&c, "[{anim:a}]", &f, 10, &NoResolver), "[two]");
        assert_eq!(render(&c, "[{anim:a}]", &f, 20, &NoResolver), "[one]");
    }

    #[test]
    fn anim_frames_expand_tokens() {
        let c = cfg_with(&[("a", frames(&["Hi {player} on {world}"]))]);
        assert_eq!(
            render(&c, "{anim:a}", &facts(), 0, &NoResolver),
            "Hi Steve on world_nether"
        );
    }

    #[test]
    fn anim_nested() {
        let c = cfg_with(&[
            ("a", frames(&["<{anim:b}>"])),
            ("b", frames(&["({anim:c})"])),
            ("c", frames(&["{online}"])),
        ]);
        assert_eq!(render(&c, "{anim:a}", &facts(), 0, &NoResolver), "<(7)>");
    }

    #[test]
    fn anim_self_cycle() {
        let c = cfg_with(&[("a", frames(&["x{anim:a}y"]))]);
        assert_eq!(render(&c, "{anim:a}", &facts(), 0, &NoResolver), "xy");
    }

    #[test]
    fn anim_mutual_cycle() {
        let c = cfg_with(&[("a", frames(&["a{anim:b}"])), ("b", frames(&["b{anim:a}"]))]);
        assert_eq!(render(&c, "{anim:a}", &facts(), 0, &NoResolver), "ab");
    }

    #[test]
    fn anim_same_twice_is_not_a_cycle() {
        let c = cfg_with(&[("a", frames(&["z"]))]);
        assert_eq!(
            render(&c, "{anim:a}{anim:a}", &facts(), 0, &NoResolver),
            "zz"
        );
    }

    #[test]
    fn anim_depth_limit() {
        // chain a1 -> a2 -> ... -> a6: levels beyond 4 are cut
        let mut list = Vec::new();
        for i in 1..=6 {
            let next = if i < 6 {
                format!("{{anim:a{}}}", i + 1)
            } else {
                String::new()
            };
            list.push((format!("a{i}"), frames(&[&format!("{i}{next}")])));
        }
        let mut c = Config::default();
        for (n, d) in list {
            c.animations.insert(n, d);
        }
        assert_eq!(render(&c, "{anim:a1}", &facts(), 0, &NoResolver), "1234");
    }

    #[test]
    fn anim_explosion_bounded() {
        let big = "{anim:b}".repeat(50);
        let c = cfg_with(&[
            ("a", frames(&[&big])),
            ("b", frames(&["{anim:c}".repeat(50).as_str()])),
            ("c", frames(&["{anim:d}".repeat(50).as_str()])),
            ("d", frames(&["xxxxxxxxxx"])),
        ]);
        let t = Instant::now();
        let out = render(&c, "{anim:a}", &facts(), 0, &NoResolver);
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 2);
    }

    #[test]
    fn anim_empty_def() {
        let c = cfg_with(&[("a", AnimationDef::default())]);
        assert_eq!(render(&c, "[{anim:a}]", &facts(), 0, &NoResolver), "[]");
    }

    #[test]
    fn anim_value_not_rescanned_after_resolver_free() {
        // a player token inside a frame stays escaped
        let c = cfg_with(&[("a", frames(&["{player}"]))]);
        let mut f = facts();
        f.player = "{anim:a}".into();
        let out = render(&c, "{anim:a}", &f, 0, &NoResolver);
        assert!(!out.contains("{anim"));
    }

    #[test]
    fn anim_name_case_sensitive() {
        let c = cfg_with(&[("a", frames(&["x"]))]);
        assert_eq!(render(&c, "{anim:A}", &facts(), 0, &NoResolver), "{anim:A}");
    }

    #[test]
    fn resolver_used_when_enabled() {
        assert_eq!(
            render(&Config::default(), "%x%!", &facts(), 0, &Upper),
            "XVAL!"
        );
    }

    #[test]
    fn resolver_skipped_when_disabled() {
        let mut c = Config::default();
        c.general.placeholders = false;
        assert_eq!(render(&c, "%x%!", &facts(), 0, &Upper), "%x%!");
    }

    #[test]
    fn resolver_sees_expanded_tokens() {
        let c = Config::default();
        assert_eq!(render(&c, "{online}%x%", &facts(), 0, &Upper), "7XVAL");
    }

    #[test]
    fn resolver_huge_output_capped() {
        let out = render(&Config::default(), "a", &facts(), 0, &Huge);
        assert!(out.len() <= MAX_OUTPUT);
        assert!(out.len() >= MAX_OUTPUT - 1);
        assert!(out.chars().all(|c| c == 'é'));
    }

    #[test]
    fn no_resolver_identity() {
        assert_eq!(NoResolver.resolve("a%b%{c}"), "a%b%{c}");
        assert_eq!(r("%luckperms_prefix%"), "%luckperms_prefix%");
    }

    #[test]
    fn output_cap_ascii() {
        let out = r(&"a".repeat(10_000));
        assert_eq!(out.len(), MAX_OUTPUT);
    }

    #[test]
    fn output_cap_char_boundary() {
        let out = r(&"€".repeat(5_000)); // 3 bytes each; 4096 is not a multiple
        assert!(out.len() <= MAX_OUTPUT);
        assert!(out.len() > MAX_OUTPUT - 3);
        assert!(out.chars().all(|c| c == '€'));
        let out = r(&"😀".repeat(5_000));
        assert!(out.len() <= MAX_OUTPUT && out.len() > MAX_OUTPUT - 4);
    }

    #[test]
    fn huge_player_name_capped() {
        let mut f = facts();
        f.player = "p".repeat(100_000);
        let out = render(&Config::default(), "{player}{player}", &f, 0, &NoResolver);
        assert!(out.len() <= MAX_OUTPUT);
    }

    #[test]
    fn huge_input_linear_unclosed() {
        let t = Instant::now();
        let text = "{".repeat(2_000_000);
        let out = r(&text);
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 3, "too slow: {:?}", t.elapsed());
    }

    #[test]
    fn huge_input_linear_open_then_close() {
        let t = Instant::now();
        let text = format!("{}{}", "{a".repeat(1_000_000), "}".repeat(1_000_000));
        let out = r(&text);
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 3, "too slow: {:?}", t.elapsed());
    }

    #[test]
    fn huge_input_many_tokens() {
        let t = Instant::now();
        let out = r(&"{player}".repeat(500_000));
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 3);
    }

    #[test]
    fn huge_input_many_unknown_tokens() {
        let t = Instant::now();
        let out = r(&"{zz}".repeat(500_000));
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 3);
    }

    #[test]
    fn huge_time_pattern() {
        let t = Instant::now();
        let out = r(&format!("{{time:{}}}", "yyyy".repeat(500_000)));
        assert!(out.len() <= MAX_OUTPUT);
        assert!(t.elapsed().as_secs() < 3);
    }

    #[test]
    fn odd_strings_do_not_panic() {
        let weird = [
            "\0",
            "{\0}",
            "{anim:",
            "{time:",
            "}{",
            "{{}}",
            "{anim:{player}}",
            "{time:{player}}",
            "%",
            "%%",
            "\u{FF5B}",
            "{😀}",
            "{anim:😀}",
            "\n{\n}\n",
            "{player}{",
        ];
        for w in weird {
            let _ = r(w);
            let _ = render(&Config::default(), w, &facts(), u64::MAX, &Upper);
        }
        let mut f = facts();
        f.player = String::new();
        f.display = String::new();
        let _ = render(&Config::default(), "{player}{display}", &f, 0, &NoResolver);
    }

    #[test]
    fn nested_token_in_token_literal() {
        assert_eq!(r("{anim:{player}}"), "{anim:Steve}");
        assert_eq!(r("{time:{player}}"), "{time:Steve}");
    }

    #[test]
    fn max_tick_does_not_panic() {
        let c = cfg_with(&[("a", frames(&["x", "y"]))]);
        let _ = render(&c, "{anim:a}", &facts(), u64::MAX, &NoResolver);
    }

    #[test]
    fn civil_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
    }

    #[test]
    fn facts_default_renders_empty_tokens() {
        let out = render(
            &Config::default(),
            "[{player}{world}{prefix}]",
            &Facts::default(),
            0,
            &NoResolver,
        );
        assert_eq!(out, "[]");
    }

    #[test]
    fn world_value_not_rescanned() {
        let mut f = facts();
        f.world = "{player}".into();
        assert_eq!(
            render(&Config::default(), "{world}", &f, 0, &NoResolver),
            "{player}"
        );
    }

    #[test]
    fn group_and_gamemode_empty() {
        let mut f = facts();
        f.group = String::new();
        f.game_mode = String::new();
        assert_eq!(
            render(
                &Config::default(),
                "[{group}{gamemode}]",
                &f,
                0,
                &NoResolver
            ),
            "[]"
        );
    }

    #[test]
    fn tokens_inside_markup_tags() {
        assert_eq!(
            r("<gradient:red:blue>{player}</gradient>"),
            "<gradient:red:blue>Steve</gradient>"
        );
    }

    #[test]
    fn anim_in_anim_with_surrounding_text() {
        let c = cfg_with(&[("a", frames(&["[{anim:b}]"])), ("b", frames(&["{max}"]))]);
        assert_eq!(
            render(&c, "<{anim:a}>", &facts(), 0, &NoResolver),
            "<[100]>"
        );
    }

    #[test]
    fn time_with_markup_literal() {
        assert_eq!(r("{time:HH<b>mm}"), "07<b>08");
    }

    #[test]
    fn online_max_extremes() {
        let mut f = facts();
        f.online = usize::MAX;
        f.max = 0;
        let out = render(&Config::default(), "{online}/{max}", &f, 0, &NoResolver);
        assert!(out.ends_with("/0"));
    }
}
