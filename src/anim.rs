//! Animations: turns an [`AnimationDef`] and a global tick into MiniMessage-ready text.
//!
//! Pure and deterministic. The step is `tick / interval`; every type loops (or bounces) after
//! [`steps`] steps. Frame texts pass through unchanged (the pipeline converts legacy codes later);
//! colors are emitted as `<#rrggbb>` tags. Nothing here panics, whatever the input.

use crate::model::{AnimKind, AnimationDef};

/// Steps of one gradient cycle.
const GRADIENT_STEPS: u64 = 24;
/// Steps of one rainbow cycle (`<rainbow:N>` takes N in tenths of a turn).
const RAINBOW_STEPS: u64 = 10;
/// Sub-steps of the fade between two pulse colors.
const PULSE_SUBSTEPS: u64 = 8;
/// Longest tag the scanner accepts.
const MAX_TAG: usize = 256;

type Rgb = (u8, u8, u8);

/// One element of a text: a tag/code (invisible) or a visible character.
enum Tok {
    Tag(String),
    Ch(char),
}

fn is_legacy_code(c: char) -> bool {
    matches!(c, '0'..='9' | 'a'..='f' | 'A'..='F' | 'k'..='o' | 'K'..='O' | 'r' | 'R')
}

/// Splits text into tags (MiniMessage tags, legacy codes, hex codes) and visible characters.
fn tokenize(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            let mut j = i + 1;
            let ok_start = chars
                .get(j)
                .is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '#' | '/' | '!'));
            if ok_start {
                while j < chars.len() && j - i <= MAX_TAG && chars[j] != '>' && chars[j] != '<' {
                    j += 1;
                }
                if j < chars.len() && chars[j] == '>' && j - i <= MAX_TAG {
                    out.push(Tok::Tag(chars[i..=j].iter().collect()));
                    i = j + 1;
                    continue;
                }
            }
        } else if c == '&' || c == '\u{a7}' {
            let next = chars.get(i + 1).copied();
            let len = match next {
                Some('#')
                    if chars.len() >= i + 8
                        && chars[i + 2..i + 8].iter().all(char::is_ascii_hexdigit) =>
                {
                    8
                }
                Some('x' | 'X')
                    if chars.len() >= i + 14
                        && (0..6).all(|k| {
                            chars[i + 2 + 2 * k] == c && chars[i + 3 + 2 * k].is_ascii_hexdigit()
                        }) =>
                {
                    14
                }
                Some(n) if is_legacy_code(n) => 2,
                _ => 0,
            };
            if len > 0 {
                out.push(Tok::Tag(chars[i..i + len].iter().collect()));
                i += len;
                continue;
            }
        }
        out.push(Tok::Ch(c));
        i += 1;
    }
    out
}

fn visible_count(toks: &[Tok]) -> usize {
    toks.iter().filter(|t| matches!(t, Tok::Ch(_))).count()
}

fn named_color(name: &str) -> Option<Rgb> {
    Some(match name {
        "black" => (0x00, 0x00, 0x00),
        "dark_blue" => (0x00, 0x00, 0xaa),
        "dark_green" => (0x00, 0xaa, 0x00),
        "dark_aqua" => (0x00, 0xaa, 0xaa),
        "dark_red" => (0xaa, 0x00, 0x00),
        "dark_purple" => (0xaa, 0x00, 0xaa),
        "gold" => (0xff, 0xaa, 0x00),
        "gray" | "grey" => (0xaa, 0xaa, 0xaa),
        "dark_gray" | "dark_grey" => (0x55, 0x55, 0x55),
        "blue" => (0x55, 0x55, 0xff),
        "green" => (0x55, 0xff, 0x55),
        "aqua" => (0x55, 0xff, 0xff),
        "red" => (0xff, 0x55, 0x55),
        "light_purple" => (0xff, 0x55, 0xff),
        "yellow" => (0xff, 0xff, 0x55),
        "white" => (0xff, 0xff, 0xff),
        _ => return None,
    })
}

/// Parses `#rrggbb`, `#rgb` or one of the 16 Minecraft color names (case-insensitive).
fn parse_color(s: &str) -> Option<Rgb> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = |i: usize, n: usize| u8::from_str_radix(hex.get(i..i + n)?, 16).ok();
        return match hex.len() {
            6 => Some((v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            3 => Some((v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)),
            _ => None,
        };
    }
    named_color(&s.to_ascii_lowercase())
}

/// The valid colors of a definition; the defaults (white, gold) when none are usable.
fn colors_of(def: &AnimationDef, fallback: bool) -> Vec<Rgb> {
    let mut v: Vec<Rgb> = def.colors.iter().filter_map(|c| parse_color(c)).collect();
    if v.is_empty() && fallback {
        v = vec![(0xff, 0xff, 0xff), (0xff, 0xaa, 0x00)];
    }
    v
}

fn tag(c: Rgb) -> String {
    format!("<#{:02x}{:02x}{:02x}>", c.0, c.1, c.2)
}

fn close_tag(c: Rgb) -> String {
    format!("</#{:02x}{:02x}{:02x}>", c.0, c.1, c.2)
}

fn lerp(a: Rgb, b: Rgb, f: f64) -> Rgb {
    let m = |x: u8, y: u8| {
        let r = f64::from(x) + (f64::from(y) - f64::from(x)) * f;
        r.round().clamp(0.0, 255.0) as u8
    };
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Color on the closed loop through `colors` at `t` in `[0, 1)`.
fn loop_color(colors: &[Rgb], t: f64) -> Rgb {
    let n = colors.len();
    match n {
        0 => (0xff, 0xff, 0xff),
        1 => colors[0],
        _ => {
            let pos = t.rem_euclid(1.0) * n as f64;
            let i = (pos.floor() as usize).min(n - 1);
            lerp(colors[i], colors[(i + 1) % n], pos - i as f64)
        }
    }
}

fn step_of(def: &AnimationDef, tick: u64) -> u64 {
    tick / u64::from(def.interval.max(1))
}

/// Index of the frame shown at `step`, with hold on the last frame and optional bounce.
fn frame_index(n: u64, hold: u64, bounce: bool, step: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let forward = n.saturating_add(hold);
    let back = if bounce { n.saturating_sub(2) } else { 0 };
    let pos = step % forward.saturating_add(back).max(1);
    if pos < forward {
        pos.min(n - 1)
    } else {
        n - 2 - (pos - forward)
    }
}

fn typewriter_period(len: u64, def: &AnimationDef) -> u64 {
    let forward = len.saturating_add(1).saturating_add(u64::from(def.hold));
    let back = if def.bounce { len.saturating_sub(1) } else { 0 };
    forward.saturating_add(back).max(1)
}

/// Offsets of a bouncing (non-wrapping) scroll: `0..=max`.
fn scroll_max(len: u64, width: u64) -> u64 {
    len.saturating_sub(width)
}

fn scroll_period(len: u64, def: &AnimationDef) -> u64 {
    let width = def.width as u64;
    if len == 0 || width == 0 {
        return 1;
    }
    if def.bounce {
        (scroll_max(len, width) * 2).max(1)
    } else {
        len.saturating_add(width).max(1)
    }
}

/// The length of one cycle in steps (at least 1).
pub fn steps(def: &AnimationDef) -> u64 {
    match def.kind {
        AnimKind::Frames => {
            let n = def.frames.len() as u64;
            let forward = n.saturating_add(u64::from(def.hold));
            let back = if def.bounce { n.saturating_sub(2) } else { 0 };
            forward.saturating_add(back).max(1)
        }
        AnimKind::Typewriter => typewriter_period(visible_count(&tokenize(&def.text)) as u64, def),
        AnimKind::Scroll => scroll_period(visible_count(&tokenize(&def.text)) as u64, def),
        AnimKind::Gradient => GRADIENT_STEPS,
        AnimKind::Rainbow => RAINBOW_STEPS,
        AnimKind::Pulse => PULSE_SUBSTEPS * colors_of(def, true).len() as u64,
        AnimKind::Blink => {
            let n = colors_of(def, false).len() as u64;
            if n >= 2 { n } else { 2 }
        }
    }
}

/// Renders the animation at the global `tick`.
pub fn render(def: &AnimationDef, tick: u64) -> String {
    let step = step_of(def, tick);
    match def.kind {
        AnimKind::Frames => render_frames(def, step),
        AnimKind::Typewriter => render_typewriter(def, step),
        AnimKind::Scroll => render_scroll(def, step),
        AnimKind::Gradient => render_gradient(def, step),
        AnimKind::Rainbow => render_rainbow(def, step),
        AnimKind::Pulse => render_pulse(def, step),
        AnimKind::Blink => render_blink(def, step),
    }
}

fn render_frames(def: &AnimationDef, step: u64) -> String {
    let i = frame_index(
        def.frames.len() as u64,
        u64::from(def.hold),
        def.bounce,
        step,
    );
    usize::try_from(i)
        .ok()
        .and_then(|i| def.frames.get(i))
        .cloned()
        .unwrap_or_default()
}

fn render_typewriter(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    let len = visible_count(&toks) as u64;
    if len == 0 {
        return String::new();
    }
    let forward = len + 1 + u64::from(def.hold);
    let pos = step % typewriter_period(len, def);
    let shown = if pos < forward {
        pos.min(len)
    } else {
        len - 1 - (pos - forward)
    };
    let mut out = String::new();
    let mut count = 0u64;
    for t in &toks {
        match t {
            Tok::Tag(s) => out.push_str(s),
            Tok::Ch(c) => {
                if count >= shown {
                    break;
                }
                out.push(*c);
                count += 1;
            }
        }
    }
    out
}

fn render_scroll(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    let len = visible_count(&toks);
    let width = def.width;
    if len == 0 || width == 0 {
        return String::new();
    }
    // Each visible char with the tags that precede it.
    let mut units: Vec<(String, char)> = Vec::with_capacity(len);
    let mut pending = String::new();
    for t in toks {
        match t {
            Tok::Tag(s) => pending.push_str(&s),
            Tok::Ch(c) => units.push((std::mem::take(&mut pending), c)),
        }
    }
    let period = scroll_period(len as u64, def);
    let pos = step % period;
    let (offset, total, wrap) = if def.bounce {
        let max = scroll_max(len as u64, width as u64);
        let off = if pos <= max { pos } else { 2 * max - pos };
        (off as usize, len, false)
    } else {
        (pos as usize, len.saturating_add(width), true)
    };
    let shown = width.min(len + if wrap { width } else { 0 });
    let mut out = String::new();
    for k in 0..shown {
        let idx = if wrap {
            (offset + k) % total
        } else {
            offset + k
        };
        match units.get(idx) {
            Some((pre, c)) => {
                out.push_str(pre);
                out.push(*c);
            }
            None if wrap => out.push(' '),
            None => break,
        }
    }
    out.push_str(&pending);
    out
}

fn render_gradient(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    let len = visible_count(&toks);
    if len == 0 {
        return String::new();
    }
    let colors = colors_of(def, true);
    let shift = (step % GRADIENT_STEPS) as f64 / GRADIENT_STEPS as f64;
    let mut out = String::new();
    let mut i = 0usize;
    let mut last = colors[0];
    for t in toks {
        match t {
            Tok::Tag(s) => out.push_str(&s),
            Tok::Ch(c) => {
                last = loop_color(&colors, i as f64 / len as f64 - shift);
                out.push_str(&tag(last));
                out.push(c);
                i += 1;
            }
        }
    }
    out.push_str(&close_tag(last));
    out
}

fn render_rainbow(def: &AnimationDef, step: u64) -> String {
    if visible_count(&tokenize(&def.text)) == 0 {
        return String::new();
    }
    format!("<rainbow:{}>{}</rainbow>", step % RAINBOW_STEPS, def.text)
}

fn render_pulse(def: &AnimationDef, step: u64) -> String {
    if visible_count(&tokenize(&def.text)) == 0 {
        return String::new();
    }
    let colors = colors_of(def, true);
    let n = colors.len() as u64;
    let pos = step % (PULSE_SUBSTEPS * n);
    let i = (pos / PULSE_SUBSTEPS) as usize;
    let f = (pos % PULSE_SUBSTEPS) as f64 / PULSE_SUBSTEPS as f64;
    let c = lerp(colors[i], colors[(i + 1) % colors.len()], f);
    format!("{}{}{}", tag(c), def.text, close_tag(c))
}

fn render_blink(def: &AnimationDef, step: u64) -> String {
    if visible_count(&tokenize(&def.text)) == 0 {
        return String::new();
    }
    let colors = colors_of(def, false);
    match colors.len() {
        0 => {
            if step.is_multiple_of(2) {
                def.text.clone()
            } else {
                String::new()
            }
        }
        1 => {
            if step.is_multiple_of(2) {
                format!("{}{}{}", tag(colors[0]), def.text, close_tag(colors[0]))
            } else {
                String::new()
            }
        }
        n => {
            let c = colors[(step % n as u64) as usize];
            format!("{}{}{}", tag(c), def.text, close_tag(c))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(kind: AnimKind) -> AnimationDef {
        AnimationDef {
            kind,
            interval: 1,
            ..AnimationDef::default()
        }
    }

    fn frames(list: &[&str]) -> AnimationDef {
        AnimationDef {
            frames: list.iter().map(|s| (*s).to_string()).collect(),
            ..def(AnimKind::Frames)
        }
    }

    fn text(kind: AnimKind, t: &str) -> AnimationDef {
        AnimationDef {
            text: t.into(),
            ..def(kind)
        }
    }

    fn seq(d: &AnimationDef, n: u64) -> Vec<String> {
        (0..n).map(|t| render(d, t)).collect()
    }

    fn plain(s: &str) -> String {
        tokenize(s)
            .into_iter()
            .filter_map(|t| match t {
                Tok::Ch(c) => Some(c),
                Tok::Tag(_) => None,
            })
            .collect()
    }

    #[test]
    fn frames_cycle() {
        let d = frames(&["a", "b", "c"]);
        assert_eq!(seq(&d, 7), ["a", "b", "c", "a", "b", "c", "a"]);
        assert_eq!(steps(&d), 3);
    }

    #[test]
    fn frames_interval() {
        let mut d = frames(&["a", "b"]);
        d.interval = 5;
        assert_eq!(render(&d, 0), "a");
        assert_eq!(render(&d, 4), "a");
        assert_eq!(render(&d, 5), "b");
        assert_eq!(render(&d, 10), "a");
    }

    #[test]
    fn interval_zero_is_one() {
        let mut d = frames(&["a", "b"]);
        d.interval = 0;
        assert_eq!(render(&d, 1), "b");
    }

    #[test]
    fn frames_hold() {
        let mut d = frames(&["a", "b"]);
        d.hold = 2;
        assert_eq!(seq(&d, 5), ["a", "b", "b", "b", "a"]);
        assert_eq!(steps(&d), 4);
    }

    #[test]
    fn frames_bounce() {
        let mut d = frames(&["a", "b", "c", "d"]);
        d.bounce = true;
        assert_eq!(seq(&d, 7), ["a", "b", "c", "d", "c", "b", "a"]);
        assert_eq!(steps(&d), 6);
    }

    #[test]
    fn frames_bounce_two_and_one() {
        let mut d = frames(&["a", "b"]);
        d.bounce = true;
        assert_eq!(seq(&d, 4), ["a", "b", "a", "b"]);
        assert_eq!(steps(&d), 2);
        let mut d = frames(&["a"]);
        d.bounce = true;
        assert_eq!(seq(&d, 3), ["a", "a", "a"]);
        assert_eq!(steps(&d), 1);
    }

    #[test]
    fn frames_bounce_with_hold() {
        let mut d = frames(&["a", "b", "c"]);
        d.bounce = true;
        d.hold = 1;
        assert_eq!(seq(&d, 6), ["a", "b", "c", "c", "b", "a"]);
        assert_eq!(steps(&d), 5);
    }

    #[test]
    fn frames_empty() {
        let d = frames(&[]);
        assert_eq!(render(&d, 3), "");
        assert_eq!(steps(&d), 1);
    }

    #[test]
    fn frames_pass_through_unchanged() {
        let d = frames(&["&6Hello <red>{player} \u{a7}a!"]);
        assert_eq!(render(&d, 0), "&6Hello <red>{player} \u{a7}a!");
    }

    #[test]
    fn typewriter_types_and_holds() {
        let mut d = text(AnimKind::Typewriter, "abc");
        d.hold = 2;
        assert_eq!(seq(&d, 8), ["", "a", "ab", "abc", "abc", "abc", "", "a"]);
        assert_eq!(steps(&d), 6);
    }

    #[test]
    fn typewriter_bounce_erases() {
        let mut d = text(AnimKind::Typewriter, "abc");
        d.bounce = true;
        assert_eq!(seq(&d, 7), ["", "a", "ab", "abc", "ab", "a", ""]);
        assert_eq!(steps(&d), 6);
    }

    #[test]
    fn typewriter_ignores_tags_when_counting() {
        let d = text(AnimKind::Typewriter, "<red>ab&lc</red>");
        assert_eq!(render(&d, 1), "<red>a");
        assert_eq!(render(&d, 2), "<red>ab&l");
        assert_eq!(render(&d, 3), "<red>ab&lc</red>");
        assert_eq!(steps(&d), 4);
    }

    #[test]
    fn typewriter_unicode() {
        let d = text(AnimKind::Typewriter, "h\u{e9}\u{1f600}\u{4e16}");
        assert_eq!(render(&d, 2), "h\u{e9}");
        assert_eq!(render(&d, 3), "h\u{e9}\u{1f600}");
        assert_eq!(steps(&d), 5);
    }

    #[test]
    fn typewriter_empty() {
        let d = text(AnimKind::Typewriter, "");
        assert_eq!(render(&d, 5), "");
        assert_eq!(steps(&d), 1);
        let d = text(AnimKind::Typewriter, "<red></red>");
        assert_eq!(render(&d, 5), "");
    }

    #[test]
    fn scroll_wraps_with_padding() {
        let mut d = text(AnimKind::Scroll, "abc");
        d.width = 3;
        assert_eq!(
            seq(&d, 7),
            ["abc", "bc ", "c  ", "   ", "  a", " ab", "abc"]
        );
        assert_eq!(steps(&d), 6);
    }

    #[test]
    fn scroll_wider_than_text() {
        let mut d = text(AnimKind::Scroll, "ab");
        d.width = 5;
        assert_eq!(render(&d, 0).chars().count(), 5);
        assert_eq!(render(&d, 0), "ab   ");
        assert_eq!(steps(&d), 7);
    }

    #[test]
    fn scroll_bounce() {
        let mut d = text(AnimKind::Scroll, "abcd");
        d.width = 2;
        d.bounce = true;
        assert_eq!(seq(&d, 5), ["ab", "bc", "cd", "bc", "ab"]);
        assert_eq!(steps(&d), 4);
    }

    #[test]
    fn scroll_bounce_text_fits() {
        let mut d = text(AnimKind::Scroll, "ab");
        d.width = 4;
        d.bounce = true;
        assert_eq!(seq(&d, 3), ["ab", "ab", "ab"]);
        assert_eq!(steps(&d), 1);
    }

    #[test]
    fn scroll_width_zero_and_empty() {
        let mut d = text(AnimKind::Scroll, "abc");
        d.width = 0;
        assert_eq!(render(&d, 1), "");
        assert_eq!(steps(&d), 1);
        let d = text(AnimKind::Scroll, "");
        assert_eq!(render(&d, 1), "");
    }

    #[test]
    fn scroll_keeps_tags_and_unicode() {
        let mut d = text(AnimKind::Scroll, "<gold>\u{e4}\u{f6}\u{fc}");
        d.width = 2;
        assert_eq!(render(&d, 0), "<gold>\u{e4}\u{f6}");
        assert_eq!(plain(&render(&d, 1)), "\u{f6}\u{fc}");
    }

    #[test]
    fn gradient_per_char_colors() {
        let mut d = text(AnimKind::Gradient, "abcd");
        d.colors = vec!["#ff0000".into(), "#0000ff".into()];
        let out = render(&d, 0);
        assert!(out.starts_with("<#ff0000>a"), "{out}");
        assert_eq!(plain(&out), "abcd");
        assert_eq!(steps(&d), GRADIENT_STEPS);
    }

    #[test]
    fn gradient_moves_and_loops() {
        let mut d = text(AnimKind::Gradient, "hello");
        d.colors = vec!["red".into(), "blue".into(), "green".into()];
        assert_ne!(render(&d, 0), render(&d, 1));
        assert_eq!(render(&d, 0), render(&d, steps(&d)));
    }

    #[test]
    fn gradient_defaults_without_colors() {
        let d = text(AnimKind::Gradient, "hi");
        let out = render(&d, 0);
        assert!(out.contains("<#ffffff>h"), "{out}");
        let mut d = text(AnimKind::Gradient, "hi");
        d.colors = vec!["nonsense".into(), "#12".into()];
        assert_eq!(render(&d, 0), out);
    }

    #[test]
    fn gradient_single_color_and_tags() {
        let mut d = text(AnimKind::Gradient, "<b>a&lb");
        d.colors = vec!["#abc".into()];
        let out = render(&d, 3);
        assert!(out.contains("<b><#aabbcc>a&l<#aabbcc>b"), "{out}");
        assert_eq!(plain(&out), "ab");
    }

    #[test]
    fn rainbow_phase() {
        let d = text(AnimKind::Rainbow, "Hi");
        assert_eq!(render(&d, 0), "<rainbow:0>Hi</rainbow>");
        assert_eq!(render(&d, 3), "<rainbow:3>Hi</rainbow>");
        assert_eq!(render(&d, 10), render(&d, 0));
        assert_eq!(steps(&d), 10);
        assert_eq!(render(&text(AnimKind::Rainbow, ""), 4), "");
    }

    #[test]
    fn pulse_fades_between_colors() {
        let mut d = text(AnimKind::Pulse, "x");
        d.colors = vec!["#000000".into(), "#ffffff".into()];
        assert_eq!(render(&d, 0), "<#000000>x</#000000>");
        assert_eq!(render(&d, 4), "<#808080>x</#808080>");
        assert_eq!(render(&d, 8), "<#ffffff>x</#ffffff>");
        assert_eq!(render(&d, 16), render(&d, 0));
        assert_eq!(steps(&d), 16);
    }

    #[test]
    fn pulse_single_and_default_colors() {
        let mut d = text(AnimKind::Pulse, "x");
        d.colors = vec!["gold".into()];
        assert_eq!(render(&d, 3), "<#ffaa00>x</#ffaa00>");
        let d = text(AnimKind::Pulse, "x");
        assert_eq!(render(&d, 0), "<#ffffff>x</#ffffff>");
        assert_eq!(steps(&d), 16);
    }

    #[test]
    fn blink_plain() {
        let d = text(AnimKind::Blink, "On");
        assert_eq!(seq(&d, 4), ["On", "", "On", ""]);
        assert_eq!(steps(&d), 2);
    }

    #[test]
    fn blink_one_color() {
        let mut d = text(AnimKind::Blink, "On");
        d.colors = vec!["red".into()];
        assert_eq!(render(&d, 0), "<#ff5555>On</#ff5555>");
        assert_eq!(render(&d, 1), "");
    }

    #[test]
    fn blink_between_colors() {
        let mut d = text(AnimKind::Blink, "On");
        d.colors = vec!["RED".into(), "Blue".into(), "#00ff00".into()];
        assert_eq!(render(&d, 0), "<#ff5555>On</#ff5555>");
        assert_eq!(render(&d, 1), "<#5555ff>On</#5555ff>");
        assert_eq!(render(&d, 2), "<#00ff00>On</#00ff00>");
        assert_eq!(render(&d, 3), render(&d, 0));
        assert_eq!(steps(&d), 3);
    }

    #[test]
    fn color_parsing() {
        assert_eq!(parse_color("#FF8000"), Some((255, 128, 0)));
        assert_eq!(parse_color("#f80"), Some((255, 136, 0)));
        assert_eq!(parse_color(" Dark_Red "), Some((0xaa, 0, 0)));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#gggggg"), None);
        assert_eq!(parse_color("#\u{e9}\u{e9}\u{e9}"), None);
        assert_eq!(parse_color("pink"), None);
        assert_eq!(parse_color(""), None);
        assert_eq!(parse_color("#"), None);
    }

    #[test]
    fn all_sixteen_names() {
        for n in [
            "black",
            "dark_blue",
            "dark_green",
            "dark_aqua",
            "dark_red",
            "dark_purple",
            "gold",
            "gray",
            "dark_gray",
            "blue",
            "green",
            "aqua",
            "red",
            "light_purple",
            "yellow",
            "white",
        ] {
            assert!(parse_color(n).is_some(), "{n}");
        }
    }

    #[test]
    fn deterministic() {
        for kind in [
            AnimKind::Frames,
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            let mut d = text(kind, "Soulshale");
            d.frames = vec!["x".into(), "y".into()];
            d.colors = vec!["red".into(), "#00f".into()];
            for t in 0..40 {
                assert_eq!(render(&d, t), render(&d, t));
            }
        }
    }

    #[test]
    fn every_type_loops_after_steps() {
        for kind in [
            AnimKind::Frames,
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            for bounce in [false, true] {
                let mut d = text(kind, "Soul <b>shale</b>");
                d.frames = vec!["x".into(), "y".into(), "z".into()];
                d.colors = vec!["red".into(), "#00f".into()];
                d.width = 5;
                d.hold = 2;
                d.bounce = bounce;
                let n = steps(&d);
                assert!(n >= 1);
                for t in 0..n * 2 {
                    assert_eq!(render(&d, t), render(&d, t + n), "{kind:?} {bounce} {t}");
                }
            }
        }
    }

    #[test]
    fn extreme_ticks_never_panic() {
        for kind in [
            AnimKind::Frames,
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            let mut d = text(kind, "abc");
            d.frames = vec!["x".into(), "y".into()];
            d.colors = vec!["red".into(), "blue".into()];
            for interval in [0, 1, 7, u32::MAX] {
                for hold in [0, u32::MAX] {
                    for bounce in [false, true] {
                        d.interval = interval;
                        d.hold = hold;
                        d.bounce = bounce;
                        for t in [0, 1, u64::MAX - 1, u64::MAX] {
                            let _ = render(&d, t);
                        }
                        assert!(steps(&d) >= 1);
                    }
                }
            }
        }
    }

    #[test]
    fn extreme_width_does_not_explode() {
        let mut d = text(AnimKind::Scroll, "abc");
        d.width = 8;
        d.interval = u32::MAX;
        assert_eq!(render(&d, u64::MAX).chars().count(), 8);
        d.bounce = true;
        let _ = render(&d, u64::MAX);
    }

    #[test]
    fn odd_text_never_panics() {
        let odd = [
            "",
            "<",
            ">",
            "<>",
            "<#",
            "<red",
            "&",
            "\u{a7}",
            "&#12",
            "&x&1&2",
            "&#ggg000",
            "\u{a7}x\u{a7}1\u{a7}2\u{a7}3\u{a7}4\u{a7}5\u{a7}6x",
            "\u{0}\u{1f600}\u{200d}",
            "<<<>>>",
            "<a<b>c>",
        ];
        for kind in [
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            for t in odd {
                let mut d = text(kind, t);
                d.width = 3;
                for tick in 0..30 {
                    let _ = render(&d, tick);
                }
            }
        }
    }

    #[test]
    fn long_tag_is_not_a_tag() {
        let long = format!("<{}>x", "a".repeat(400));
        let toks = tokenize(&long);
        assert!(toks.iter().any(|t| matches!(t, Tok::Ch('<'))));
    }

    #[test]
    fn hex_codes_are_invisible() {
        assert_eq!(
            plain("&#ff0000Red &x&f&f&0&0&0&0Z \u{a7}cA"),
            "Red ZA".replace("ZA", "Z A")
        );
    }

    #[test]
    fn empty_and_blank_definitions_render_empty() {
        for kind in [
            AnimKind::Frames,
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            let d = def(kind);
            assert_eq!(render(&d, 0), "", "{kind:?}");
            assert_eq!(render(&d, u64::MAX), "", "{kind:?}");
        }
    }

    #[test]
    fn default_interval_applies() {
        let d = AnimationDef {
            frames: vec!["a".into(), "b".into()],
            ..AnimationDef::default()
        };
        assert_eq!(render(&d, 9), "a");
        assert_eq!(render(&d, 10), "b");
    }
}
