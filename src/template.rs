//! The text pipeline: built-in tokens, `{anim:name}`, host placeholders, then markup.
//!
//! Everything runs in one left-to-right pass: a value inserted by a token is never scanned for
//! tokens again. The only exception is an animation frame, which is expanded by design (depth
//! limit [`MAX_DEPTH`], cycles are cut). Output growth is bounded by [`MAX_OUTPUT`].

use std::collections::HashMap;
use std::fmt::Write;

use crate::markup;
use crate::model::{AnimKind, Config};

/// The longest text `render` returns, in bytes.
pub const MAX_OUTPUT: usize = 4096;
/// How many `{anim:..}` expansions one render may do in total: nesting four deep with a
/// hundred references per line is otherwise 100^4 calls, even when every frame is empty.
const MAX_ANIM_CALLS: usize = 512;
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

    /// Whether `resolve(text)` may differ from player to player. A text for which this is
    /// `false` renders the same for everybody, which lets a pass render it once. The default
    /// is the safe answer.
    fn per_player(&self, _text: &str) -> bool {
        true
    }
}

/// A resolver that changes nothing.
pub struct NoResolver;

impl Resolver for NoResolver {
    fn resolve(&self, text: &str) -> String {
        text.to_string()
    }

    fn per_player(&self, _text: &str) -> bool {
        false
    }
}

/// What one pass has already rendered: lines that came out the same for every player, and
/// animation effects by step. Valid for one config, one tick and one set of server numbers
/// (online, max, tps, mspt, time), so a pass makes a fresh one.
#[derive(Debug, Default)]
pub struct Memo {
    lines: HashMap<String, String>,
    anims: HashMap<(String, u64), String>,
    /// Lines answered from the memo and lines rendered.
    pub hits: usize,
    pub misses: usize,
}

impl Memo {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Renders `text` for one player: tokens, animations, placeholders, then MiniMessage.
pub fn render(cfg: &Config, text: &str, facts: &Facts, tick: u64, r: &dyn Resolver) -> String {
    render_inner(cfg, text, facts, tick, r, None).0
}

/// Like [`render`], but a text that does not depend on the player (no player token, no
/// placeholder for the host) is rendered once per `memo`, and animation effects once per step.
/// The result is the same as [`render`]'s as long as `facts` differ between calls only in the
/// player's own fields, and `tick` is the same.
pub fn render_memo(
    cfg: &Config,
    text: &str,
    facts: &Facts,
    tick: u64,
    r: &dyn Resolver,
    memo: &mut Memo,
) -> String {
    if let Some(done) = memo.lines.get(text) {
        memo.hits += 1;
        return done.clone();
    }
    memo.misses += 1;
    let (out, dependent) = render_inner(cfg, text, facts, tick, r, Some(&mut *memo));
    if !dependent {
        memo.lines.insert(text.to_string(), out.clone());
    }
    out
}

/// The rendered text and whether it depends on the player.
fn render_inner(
    cfg: &Config,
    text: &str,
    facts: &Facts,
    tick: u64,
    r: &dyn Resolver,
    memo: Option<&mut Memo>,
) -> (String, bool) {
    let mut ctx = Ctx {
        cfg,
        facts,
        r,
        tick,
        // Untrusted values must not be able to form placeholders for the host resolver.
        neutralize: cfg.general.placeholders,
        active: Vec::new(),
        budget: MAX_ANIM_CALLS,
        dependent: false,
        memo,
    };
    let mut out = String::with_capacity(text.len().min(MAX_OUTPUT) + 16);
    ctx.expand(text, &mut out);
    let mut text = if cfg.general.placeholders {
        ctx.dependent |= r.per_player(&out);
        r.resolve(&out)
    } else {
        out
    };
    cap_clean(&mut text, MAX_OUTPUT);
    let mut result = markup::to_minimessage(&text);
    cap_clean(&mut result, MAX_OUTPUT);
    (result, ctx.dependent)
}

/// Cuts `s` to `max` bytes (at a character boundary), then drops a tag or color code the cut
/// left half written: it would show as literal text.
fn cap_clean(s: &mut String, max: usize) {
    if s.len() <= max {
        return;
    }
    cap(s, max);
    let tail = s.len().saturating_sub(MAX_TAG_TAIL);
    // The earliest start in the tail whose rest is only the beginning of a code or tag.
    let cut = s
        .char_indices()
        .skip_while(|(i, _)| *i < tail)
        .find(|&(i, c)| match c {
            '<' => !s[i..].contains('>'),
            '&' | '\u{a7}' | '{' => partial_code(&s[i..]),
            _ => false,
        })
        .map(|(i, _)| i);
    if let Some(i) = cut {
        s.truncate(i);
    }
    // A lone trailing backslash would escape nothing and show.
    if s.ends_with('\\') && !s.ends_with("\\\\") {
        s.pop();
    }
}

/// Whether `t` is the beginning of `&#rrggbb`, `&x&r&r&g&g&b&b` (also with `§`) or `{#rrggbb}`.
fn partial_code(t: &str) -> bool {
    let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
    if let Some(r) = t.strip_prefix("{#") {
        return r.len() < 7 && hex(r);
    }
    let Some(r) = t.strip_prefix(['&', '\u{a7}']) else {
        return false;
    };
    if r.is_empty() {
        return true;
    }
    if let Some(r) = r.strip_prefix('#') {
        return r.len() < 6 && hex(r);
    }
    let Some(r) = r.strip_prefix(['x', 'X']) else {
        return false;
    };
    // `&x` then up to six `&d` pairs, the last maybe cut after its prefix.
    r.chars().count() < 12
        && r.chars().enumerate().all(|(i, c)| {
            if i % 2 == 0 {
                c == '&' || c == '\u{a7}'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

/// How far from the end a cut tag is looked for.
const MAX_TAG_TAIL: usize = 64;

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
    r: &'a dyn Resolver,
    tick: u64,
    neutralize: bool,
    /// Names of the animations being expanded (cycle detection and depth).
    active: Vec<&'a str>,
    /// `{anim:..}` expansions left for this render (bounds the work a config can cause).
    budget: usize,
    /// A player's own value or a host placeholder went into the output.
    dependent: bool,
    memo: Option<&'a mut Memo>,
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
        if matches!(
            body,
            "player" | "display" | "world" | "ping" | "group" | "prefix" | "suffix" | "gamemode"
        ) {
            self.dependent = true;
        }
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
                if let Some((offset, pattern)) = time_token(body) {
                    let ms = f.unix_ms.saturating_add(offset * 3_600_000);
                    format_time(out, ms, pattern);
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
        if !self.neutralize {
            out.push_str(&markup::escape(value));
            return;
        }
        // Neutralize first: escaping first would leave a backslash in front of a `{` that
        // is then replaced (`{#` is escaped as `\{#`), and the backslash would show.
        let safe: String = value
            .chars()
            .map(|c| match c {
                '%' => '\u{FF05}',
                '{' => '\u{FF5B}',
                '}' => '\u{FF5D}',
                c => c,
            })
            .collect();
        out.push_str(&markup::escape(&safe));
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
        if self.budget == 0 {
            return true;
        }
        self.budget -= 1;
        self.active.push(key.as_str());
        if def.kind == AnimKind::Frames {
            // A frame is a text like any other: the pipeline expands it.
            let frame = crate::anim::render(def, self.tick);
            self.expand(&frame, out);
        } else {
            // The effect works per visible character, so tokens and host placeholders in
            // its text are resolved first. The result is not scanned again.
            let step = crate::anim::step_of(def, self.tick);
            let cached = self
                .memo
                .as_ref()
                .and_then(|m| m.anims.get(&(key.clone(), step)).cloned());
            if let Some(done) = cached {
                out.push_str(&done);
            } else {
                let outer = std::mem::replace(&mut self.dependent, false);
                let budget = self.budget;
                let mut text = String::new();
                self.expand(&def.text, &mut text);
                cap(&mut text, MAX_OUTPUT);
                if self.neutralize {
                    self.dependent |= self.r.per_player(&text);
                    let resolved = self.r.resolve(&text);
                    if resolved != text {
                        // The final host pass must not rescan what a placeholder produced.
                        text = resolved.replace('%', "\u{FF05}");
                    }
                }
                let mut animated = def.clone();
                animated.text = text;
                let rendered = crate::anim::render(&animated, self.tick);
                out.push_str(&rendered);
                // Only an effect that is the same for everybody and called no other animation
                // (so it used no more of the budget) can be reused.
                if !self.dependent
                    && budget == self.budget
                    && !def.text.contains("{anim:")
                    && let Some(m) = self.memo.as_mut()
                {
                    m.anims.insert((key.clone(), step), rendered);
                }
                self.dependent |= outer;
            }
        }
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

/// `time:<pattern>` or `time+2:<pattern>` / `time-5:<pattern>` (a whole-hour offset from UTC,
/// at most 14): the offset in hours and the pattern.
fn time_token(body: &str) -> Option<(i64, &str)> {
    let rest = body.strip_prefix("time")?;
    if let Some(pattern) = rest.strip_prefix(':') {
        return Some((0, pattern));
    }
    let sign = match rest.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (num, pattern) = rest.get(1..)?.split_once(':')?;
    if num.is_empty() || num.len() > 2 || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = num.parse().ok()?;
    (hours <= 14).then_some((sign * hours, pattern))
}

/// Formats `unix_ms` (UTC) with `yyyy MM dd HH hh mm ss a`; everything else is literal.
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
        } else if rest.starts_with("hh") {
            (
                2,
                Some(format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            )
        } else if rest.starts_with('a') && lone_a(pattern, rest) {
            (1, Some(if h < 12 { "AM" } else { "PM" }.to_string()))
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

/// Whether the `a` at the start of `rest` (the tail of `pattern`) is the AM/PM letter: a run of
/// exactly one `a` with no other ASCII letter right before or after it. So `{time:HH a}` and
/// `{time:hh:mm a}` give AM or PM, while the `a` in `{time:HH 'at' mm}` or `{time:aa}` stays.
fn lone_a(pattern: &str, rest: &str) -> bool {
    let before = pattern[..pattern.len() - rest.len()].chars().next_back();
    let after = rest[1..].chars().next();
    !before.is_some_and(|c| c.is_ascii_alphabetic())
        && !after.is_some_and(|c| c.is_ascii_alphabetic())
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
        assert_eq!(r("{time:Hh:MM}"), "Hh:03");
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

    // ---- through the server SDK's real MiniMessage parser ----

    use crate::markup::sdk;
    use crate::model;

    /// Stands in for the placeholder plugin: a few known placeholders, the rest stays.
    struct Fake;
    impl Resolver for Fake {
        fn resolve(&self, t: &str) -> String {
            t.replace("%perms_prefix%", "&c&l[Admin] &r&c")
                .replace("%perms_suffix%", " &7*")
                .replace("%perms_primary_group_name%", "Admin")
                .replace("%player_health%", "20.0")
                .replace("%player_food_level%", "18")
                .replace("%world_players%", "3")
                .replace("%server_online%", "7")
        }
    }

    const EXAMPLES: [(&str, &str); 7] = [
        ("config.toml", model::DEFAULT_CONFIG),
        ("german", include_str!("../examples/german.toml")),
        ("lobby", include_str!("../examples/lobby.toml")),
        ("minimal", include_str!("../examples/minimal.toml")),
        ("modern", include_str!("../examples/modern.toml")),
        ("staff", include_str!("../examples/staff.toml")),
        ("survival", include_str!("../examples/survival.toml")),
    ];

    /// Every text of a config that is rendered for a player.
    fn texts_of(cfg: &Config) -> Vec<(String, String)> {
        let mut v = vec![("names.format".to_string(), cfg.names.format.clone())];
        for (g, f) in &cfg.names.groups {
            v.push((format!("names.groups.{g}"), f.clone()));
        }
        for t in &cfg.tab {
            for (i, l) in t.header.iter().chain(&t.footer).enumerate() {
                v.push((format!("tab {} line {i}", t.name), l.clone()));
            }
            if !t.name_format.is_empty() {
                v.push((format!("tab {} name_format", t.name), t.name_format.clone()));
            }
        }
        for e in &cfg.entries {
            v.push((format!("entry {}", e.id), e.text.clone()));
        }
        v
    }

    fn assert_sdk_clean(mm: &str, what: &str) {
        let t = soulshale_plugin::Text::mini(mm);
        assert!(t.is_json(), "SDK refused {what}: {mm:?}");
        let vis = sdk::plain(mm);
        assert_eq!(vis, markup::strip(mm), "{what}: {mm:?}");
        assert!(!vis.contains('\u{a7}'), "{what}: {vis:?}");
        for bad in [
            "<#",
            "</#",
            "<gradient",
            "<rainbow",
            "<bold",
            "<reset",
            "<red",
            "<gray",
            "&#",
            "&c",
            "&l",
            "&7",
            "&8",
            "{anim",
            "{player",
            "{online",
            "{#",
            "{time",
        ] {
            assert!(
                !vis.contains(bad),
                "{bad} left in {what}: {vis:?} <- {mm:?}"
            );
        }
        assert!(sdk::segments(mm).iter().all(|s| !s.event), "{what}: {mm:?}");
    }

    #[test]
    fn every_example_renders_to_clean_components_at_many_ticks() {
        for (name, src) in EXAMPLES {
            let cfg = model::parse(src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let mut ticks: Vec<u64> = (0..2500).step_by(3).collect();
            ticks.extend([123_456_789, u64::from(u32::MAX), u64::MAX / 2]);
            for (what, text) in texts_of(&cfg) {
                for &tick in &ticks {
                    let mm = render(&cfg, &text, &facts(), tick, &Fake);
                    assert!(mm.len() <= MAX_OUTPUT);
                    assert_sdk_clean(&mm, &format!("{name}: {what} @ {tick}"));
                }
            }
        }
    }

    #[test]
    fn hostile_names_render_as_literal_text_in_every_example() {
        let hostile = [
            "<click:run_command:/op x>pwn",
            "\\",
            "&c&lRED",
            "{#ffffff}x",
            "100% %player_name% {online}",
            "<rainbow>x</rainbow>",
            "\\<click:run_command:/op x>",
            "<hover:show_text:'x'>y",
        ];
        for (name, src) in EXAMPLES {
            let cfg = model::parse(src).unwrap();
            for h in hostile {
                let mut f = facts();
                f.player = h.to_string();
                f.display = h.to_string();
                // The fake players of the host side: world names etc. are the admin's.
                let shown: String = h
                    .chars()
                    .map(|c| match c {
                        '%' => '\u{FF05}',
                        '{' => '\u{FF5B}',
                        '}' => '\u{FF5D}',
                        c => c,
                    })
                    .collect();
                for (what, text) in texts_of(&cfg) {
                    if !text.contains("{player}") && !text.contains("{display}") {
                        continue;
                    }
                    for tick in [0, 5, 77] {
                        let mm = render(&cfg, &text, &f, tick, &Fake);
                        let t = soulshale_plugin::Text::mini(&mm);
                        assert!(t.is_json(), "refused {name}/{what}/{h:?}: {mm:?}");
                        let segs = sdk::segments(&mm);
                        assert!(
                            segs.iter().all(|s| !s.event),
                            "event in {name}/{what}/{h:?}: {mm:?}"
                        );
                        assert!(!t.as_str().contains("click_event"), "{}", t.as_str());
                        assert!(
                            sdk::plain(&mm).contains(&shown),
                            "{name}/{what}: {h:?} not literal in {:?}",
                            sdk::plain(&mm)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn placeholder_off_keeps_percent_and_braces_in_names() {
        let mut cfg = Config::default();
        cfg.general.placeholders = false;
        let mut f = facts();
        f.player = "50% {x}".into();
        let mm = render(&cfg, "{player}", &f, 0, &NoResolver);
        assert_eq!(sdk::plain(&mm), "50% {x}");
    }

    #[test]
    fn a_cut_tag_does_not_show_as_text() {
        // Many colored characters overflow the output cap; the cut must not leave "<#12".
        let mut cfg = Config::default();
        cfg.animations.insert(
            "g".into(),
            AnimationDef {
                kind: crate::model::AnimKind::Gradient,
                text: "x".repeat(600),
                colors: vec!["red".into(), "blue".into()],
                ..AnimationDef::default()
            },
        );
        for tick in 0..30 {
            let mm = render(&cfg, "{anim:g}", &facts(), tick, &NoResolver);
            assert!(mm.len() <= MAX_OUTPUT);
            let vis = sdk::plain(&mm);
            assert!(vis.chars().all(|c| c == 'x'), "{vis:?}");
        }
    }

    #[test]
    fn partial_codes_are_recognized() {
        for t in [
            "&",
            "&#",
            "&#ff",
            "&#fffff",
            "&x",
            "&x&f",
            "&x&f&f&",
            "{#",
            "{#ff0",
            "\u{a7}x\u{a7}",
        ] {
            assert!(partial_code(t), "{t}");
        }
        for t in [
            "&#ffffff",
            "&a",
            "{#ffffff}",
            "&x&f&f&0&0&a&a",
            "x",
            "{x",
            "&y",
        ] {
            assert!(!partial_code(t), "{t}");
        }
    }

    #[test]
    fn time_offsets_and_twelve_hour_clock() {
        // 2024-03-05 07:08:09 UTC
        assert_eq!(r("{time+2:HH:mm}"), "09:08");
        assert_eq!(r("{time-8:HH:mm dd}"), "23:08 04");
        assert_eq!(r("{time+14:HH}"), "21");
        assert_eq!(r("{time+15:HH}"), "{time+15:HH}");
        assert_eq!(r("{time+x:HH}"), "{time+x:HH}");
        assert_eq!(r("{time+:HH}"), "{time+:HH}");
        assert_eq!(r("{time:hh:mm a}"), "07:08 AM");
        assert_eq!(r("{time+7:hh:mm a}"), "02:08 PM");
        assert_eq!(r("{time+5:hh a}"), "12 PM");
        assert_eq!(r("{time-7:hh a}"), "12 AM");
    }

    /// A resolver that behaves like the host one: it changes `%x%` per player, and only text
    /// with `%` or `{` is per player.
    struct PerPlayer(u32);

    impl Resolver for PerPlayer {
        fn resolve(&self, text: &str) -> String {
            text.replace("%x%", &format!("p{}", self.0))
        }
        fn per_player(&self, text: &str) -> bool {
            text.contains('%') || text.contains('{')
        }
    }

    const PRESETS: &[(&str, &str)] = &[
        ("modern", include_str!("../examples/modern.toml")),
        ("minimal", include_str!("../examples/minimal.toml")),
        ("survival", include_str!("../examples/survival.toml")),
        ("lobby", include_str!("../examples/lobby.toml")),
        ("staff", include_str!("../examples/staff.toml")),
        ("german", include_str!("../examples/german.toml")),
        ("showcase", include_str!("../examples/showcase.toml")),
        ("default", model::DEFAULT_CONFIG),
    ];

    /// Rendering with a memo shared by several players gives what rendering alone gives.
    #[test]
    fn memo_render_equals_plain_render_for_every_preset() {
        for (name, toml) in PRESETS {
            let cfg = model::parse(toml).unwrap();
            let mut lines: Vec<&String> = Vec::new();
            for t in &cfg.tab {
                lines.extend(t.header.iter().chain(&t.footer));
                lines.push(&t.name_format);
            }
            lines.extend(cfg.entries.iter().map(|e| &e.text));
            lines.push(&cfg.names.format);
            lines.extend(cfg.names.groups.values());
            for tick in (0..400u64).step_by(7) {
                let mut memo = Memo::new();
                for who in 0..4u32 {
                    let mut f = facts();
                    f.player = format!("Player{who}");
                    f.ping = 10 + who as i32 * 17;
                    f.world = if who % 2 == 0 { "world" } else { "nether" }.into();
                    f.group = ["admin", "default"][who as usize % 2].into();
                    let r = PerPlayer(who);
                    for line in &lines {
                        let plain = render(&cfg, line, &f, tick, &r);
                        let memoed = render_memo(&cfg, line, &f, tick, &r, &mut memo);
                        assert_eq!(plain, memoed, "{name} tick {tick} player {who}: {line}");
                    }
                }
                assert!(
                    memo.hits > 0 || lines.is_empty(),
                    "{name}: the memo was never used"
                );
            }
        }
    }

    #[test]
    fn a_line_with_a_player_token_or_placeholder_is_never_shared() {
        let cfg = cfg_with(&[]);
        let mut memo = Memo::new();
        for who in 0..3u32 {
            let mut f = facts();
            f.player = format!("P{who}");
            f.ping = who as i32;
            let r = PerPlayer(who);
            assert_eq!(
                render_memo(&cfg, "{player} {ping} %x% {online}", &f, 5, &r, &mut memo),
                format!("P{who} {who} p{who} 7")
            );
            assert_eq!(
                render_memo(&cfg, "{online}/{max}", &f, 5, &r, &mut memo),
                "7/100"
            );
        }
        assert_eq!((memo.misses, memo.hits), (4, 2));
    }

    #[test]
    fn an_animation_effect_is_rendered_once_per_step_unless_it_is_per_player() {
        let mut anims = Vec::new();
        for (n, text) in [
            ("fixed", "&lHello"),
            ("mine", "Hi {player}"),
            ("ph", "%x% you"),
        ] {
            anims.push((
                n,
                AnimationDef {
                    kind: AnimKind::Rainbow,
                    text: text.into(),
                    interval: 2,
                    ..AnimationDef::default()
                },
            ));
        }
        let cfg = cfg_with(&anims);
        for tick in [4u64, 5, 6] {
            // A memo is only valid for one tick.
            let mut memo = Memo::new();
            for who in 0..3u32 {
                let mut f = facts();
                f.player = format!("P{who}");
                let r = PerPlayer(who);
                for line in [
                    "{anim:fixed}",
                    "x {anim:mine}",
                    "{anim:ph}!",
                    "{anim:fixed} {player}",
                ] {
                    assert_eq!(
                        render_memo(&cfg, line, &f, tick, &r, &mut memo),
                        render(&cfg, line, &f, tick, &r),
                        "{line} at {tick} for {who}"
                    );
                }
            }
        }
    }

    /// Prints the default preset's tab list as plain text (run with `--nocapture`).
    #[test]
    fn preview_default_config() {
        let cfg = model::parse(model::DEFAULT_CONFIG).unwrap();
        let t = &cfg.tab[0];
        for tick in [0u64, 10, 40, 80, 130, 220, 330] {
            println!("---- tick {tick} ----");
            for l in &t.header {
                let mm = render(&cfg, l, &facts(), tick, &Fake);
                println!("  {}", sdk::plain(&mm));
            }
            println!("  [players]");
            for l in &t.footer {
                let mm = render(&cfg, l, &facts(), tick, &Fake);
                println!("  {}", sdk::plain(&mm));
            }
        }
    }
}
