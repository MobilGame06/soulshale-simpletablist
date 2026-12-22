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
    /// A backslash-escaped character (`\<`, `\\`, `\&`, `\{`): one visible character that
    /// must keep its backslash, or the escape would be lost when the text is cut or colored.
    Esc(char),
}

impl Tok {
    /// The markup of a visible token.
    fn visible(&self) -> Option<String> {
        match self {
            Tok::Tag(_) => None,
            Tok::Ch(c) => Some(c.to_string()),
            Tok::Esc(c) => Some(format!("\\{c}")),
        }
    }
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
        if c == '\\' && matches!(chars.get(i + 1), Some('<' | '\\' | '&' | '{')) {
            out.push(Tok::Esc(chars[i + 1]));
            i += 2;
            continue;
        }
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
        } else if c == '{'
            && chars.get(i + 1) == Some(&'#')
            && chars.get(i + 8) == Some(&'}')
            && chars[i + 2..i + 8].iter().all(char::is_ascii_hexdigit)
        {
            out.push(Tok::Tag(chars[i..i + 9].iter().collect()));
            i += 9;
            continue;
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
    toks.iter().filter(|t| t.visible().is_some()).count()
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

pub(crate) fn step_of(def: &AnimationDef, tick: u64) -> u64 {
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

/// Widest scroll window rendered, whatever the definition says (`parse` allows 256).
const MAX_WINDOW: usize = 4096;

fn window(def: &AnimationDef) -> usize {
    def.width.min(MAX_WINDOW)
}

/// Offsets of a bouncing (non-wrapping) scroll: `0..=max`.
fn scroll_max(len: u64, width: u64) -> u64 {
    len.saturating_sub(width)
}

fn scroll_period(len: u64, def: &AnimationDef) -> u64 {
    let width = window(def) as u64;
    if len == 0 || width == 0 {
        return 1;
    }
    if def.bounce {
        (scroll_max(len, width) * 2).max(1)
    } else {
        len.saturating_add(width).max(1)
    }
}

/// The length of a closed color cycle of `n` steps: twice as long when it bounces.
fn cycle_len(n: u64, bounce: bool) -> u64 {
    if bounce { n * 2 } else { n }
}

/// The position in a closed cycle of `n` steps: `0..n`, or a triangle `0..=n..1` when it bounces.
fn cycle_pos(n: u64, bounce: bool, step: u64) -> u64 {
    let pos = step % cycle_len(n, bounce);
    if pos <= n { pos } else { 2 * n - pos }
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
        AnimKind::Gradient => cycle_len(GRADIENT_STEPS, def.bounce),
        AnimKind::Rainbow => cycle_len(RAINBOW_STEPS, def.bounce),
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
            vis => {
                if count >= shown {
                    break;
                }
                out.extend(vis.visible());
                count += 1;
            }
        }
    }
    out
}

/// What a tag does to the formatting state.
enum TagEffect {
    /// Starts a style that stays until closed or reset.
    Open(String),
    /// `</name>`: ends the last open tag of that name (and everything opened after it).
    Close(String),
    /// `<reset>` / `&r`: ends everything.
    Reset,
    /// Changes nothing (`<newline>`, self-closing tags).
    None,
}

fn tag_effect(tag: &str) -> TagEffect {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    if let Some(rest) = inner.strip_prefix('/') {
        return TagEffect::Close(tag_word(rest));
    }
    if tag.starts_with('<') {
        let word = tag_word(inner);
        return if word == "reset" {
            TagEffect::Reset
        } else if inner.ends_with('/') || matches!(word.as_str(), "newline" | "br") {
            TagEffect::None
        } else {
            TagEffect::Open(word)
        };
    }
    match tag.chars().nth(1) {
        Some('r' | 'R') => TagEffect::Reset,
        _ => TagEffect::Open(tag.to_string()),
    }
}

fn tag_word(inner: &str) -> String {
    inner.split(':').next().unwrap_or("").to_ascii_lowercase()
}

/// How many open styles a scroll window replays at most.
const MAX_OPEN: usize = 32;

fn render_scroll(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    let len = visible_count(&toks);
    let width = window(def);
    if len == 0 || width == 0 {
        return String::new();
    }
    // Each visible char with the tags that precede it.
    let mut units: Vec<(Vec<String>, String)> = Vec::with_capacity(len);
    let mut pending: Vec<String> = Vec::new();
    for t in toks {
        match t {
            Tok::Tag(s) => pending.push(s),
            vis => units.push((
                std::mem::take(&mut pending),
                vis.visible().unwrap_or_default(),
            )),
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
    // The styles still open where the window starts (the text before it is not shown, but
    // its tags must still apply, and its closing tags must not be left without an opener).
    let mut open: Vec<(String, String)> = Vec::new();
    for (tags, _) in units.iter().take(offset.min(len)) {
        for tag in tags {
            match tag_effect(tag) {
                TagEffect::Open(name) => {
                    if open.len() >= MAX_OPEN {
                        open.remove(0);
                    }
                    open.push((name, tag.clone()));
                }
                TagEffect::Close(name) => {
                    if let Some(i) = open.iter().rposition(|(n, _)| *n == name) {
                        open.truncate(i);
                    }
                }
                TagEffect::Reset => open.clear(),
                TagEffect::None => {}
            }
        }
    }
    let shown = width.min(len + if wrap { width } else { 0 });
    let mut out: String = open.iter().map(|(_, t)| t.as_str()).collect();
    let mut styled = !out.is_empty();
    for k in 0..shown {
        let idx = if wrap {
            (offset + k) % total
        } else {
            offset + k
        };
        match units.get(idx) {
            Some((pre, c)) => {
                // Wrapped around to the start of the text: its styles begin from scratch.
                if wrap && k > 0 && idx == 0 && styled {
                    out.push_str("<reset>");
                }
                styled |= !pre.is_empty();
                pre.iter().for_each(|t| out.push_str(t));
                out.push_str(c);
            }
            None if wrap => out.push(' '),
            None => break,
        }
    }
    pending.iter().for_each(|t| out.push_str(t));
    out
}

/// Whether markup conversion may emit `<reset>` for these tokens: a `&r` or `<reset>`, or a
/// color after a legacy format code. A reset leaves every tag opened before it, so a color tag
/// wrapped around such a text would not reach its closing tag.
fn may_reset(toks: &[Tok]) -> bool {
    let mut formats = false;
    for t in toks {
        let Tok::Tag(s) = t else { continue };
        if s.eq_ignore_ascii_case("<reset>") {
            return true;
        }
        if s.starts_with('<') {
            continue;
        }
        let code = s.chars().nth(1).map(|c| c.to_ascii_lowercase());
        match code {
            Some('r') => return true,
            Some('k'..='o') => formats = true,
            _ if formats => return true,
            _ => {}
        }
    }
    false
}

/// `toks` with every visible character in its own color tag (`color(index, visible_count)`),
/// each closed again right away: open color tags nest, and the parser stops nesting after 64
/// levels, which would freeze the colors of a longer text. Other tags pass through.
fn colored_chars(toks: Vec<Tok>, color: impl Fn(usize, usize) -> Rgb) -> String {
    let len = visible_count(&toks);
    let mut out = String::new();
    let mut i = 0usize;
    for t in toks {
        match t {
            Tok::Tag(s) => out.push_str(&s),
            vis => {
                let col = color(i, len);
                out.push_str(&tag(col));
                out.extend(vis.visible());
                out.push_str(&close_tag(col));
                i += 1;
            }
        }
    }
    out
}

/// The whole text in one color: a wrapper tag, or per character when a reset could break it.
fn colored_text(def: &AnimationDef, c: Rgb) -> String {
    let toks = tokenize(&def.text);
    if may_reset(&toks) {
        colored_chars(toks, |_, _| c)
    } else {
        format!("{}{}{}", tag(c), def.text, close_tag(c))
    }
}

fn render_gradient(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    if visible_count(&toks) == 0 {
        return String::new();
    }
    let colors = colors_of(def, true);
    let shift = cycle_pos(GRADIENT_STEPS, def.bounce, step) as f64 / GRADIENT_STEPS as f64;
    colored_chars(toks, |i, len| {
        loop_color(&colors, i as f64 / len as f64 - shift)
    })
}

/// HSV with full saturation and value, like the parser's `<rainbow>`.
fn hue_color(h: f64) -> Rgb {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let f = h6 - h6.floor();
    let (r, g, b) = match h6.floor() as u32 {
        0 => (1.0, f, 0.0),
        1 => (1.0 - f, 1.0, 0.0),
        2 => (0.0, 1.0, f),
        3 => (0.0, 1.0 - f, 1.0),
        4 => (f, 0.0, 1.0),
        _ => (1.0, 0.0, 1.0 - f),
    };
    let byte = |v: f64| (v * 255.0).floor().clamp(0.0, 255.0) as u8;
    (byte(r), byte(g), byte(b))
}

fn render_rainbow(def: &AnimationDef, step: u64) -> String {
    let toks = tokenize(&def.text);
    if visible_count(&toks) == 0 {
        return String::new();
    }
    let phase = cycle_pos(RAINBOW_STEPS, def.bounce, step) % RAINBOW_STEPS;
    if may_reset(&toks) {
        // Same colors as `<rainbow:phase>`, but not undone by a reset inside the text.
        return colored_chars(toks, |i, len| {
            hue_color(i as f64 / len as f64 + phase as f64 / 10.0)
        });
    }
    format!("<rainbow:{phase}>{}</rainbow>", def.text)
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
    colored_text(def, lerp(colors[i], colors[(i + 1) % colors.len()], f))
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
                colored_text(def, colors[0])
            } else {
                String::new()
            }
        }
        n => colored_text(def, colors[(step % n as u64) as usize]),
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
                Tok::Ch(c) | Tok::Esc(c) => Some(c),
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
        assert!(
            out.contains("<b><#aabbcc>a</#aabbcc>&l<#aabbcc>b</#aabbcc>"),
            "{out}"
        );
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

    // ---- through the server SDK's real MiniMessage parser ----

    use crate::markup::{self, sdk};

    fn every_kind() -> Vec<AnimationDef> {
        let colors: Vec<String> = ["#7f5af0", "#2cb1ff", "gold", "#00e0b8"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let mut v = Vec::new();
        for kind in [
            AnimKind::Typewriter,
            AnimKind::Scroll,
            AnimKind::Gradient,
            AnimKind::Rainbow,
            AnimKind::Pulse,
            AnimKind::Blink,
        ] {
            for text in [
                "SOULSHALE",
                "<bold>SOULSHALE</bold>",
                "&lBold &7gray &#ff8800hex",
                "<gradient:red:blue>nested</gradient> end",
                "\u{e4}\u{f6}\u{fc} \u{25cf} \u{1f600}",
                "x",
            ] {
                for bounce in [false, true] {
                    v.push(AnimationDef {
                        kind,
                        interval: 1,
                        text: text.into(),
                        width: 6,
                        colors: colors.clone(),
                        bounce,
                        hold: 2,
                        ..AnimationDef::default()
                    });
                }
            }
        }
        for bounce in [false, true] {
            v.push(AnimationDef {
                kind: AnimKind::Frames,
                interval: 1,
                frames: vec!["&aOne".into(), "<red>Two".into(), "{#00ff00}Three".into()],
                bounce,
                hold: 1,
                ..AnimationDef::default()
            });
        }
        v
    }

    #[test]
    fn every_type_parses_in_the_sdk_at_many_ticks() {
        for d in every_kind() {
            for tick in (0..300u64).chain([1_000_003, u64::from(u32::MAX), u64::MAX - 1]) {
                let out = render(&d, tick);
                let mm = markup::to_minimessage(&out);
                assert!(
                    soulshale_plugin::Text::mini(&mm).is_json(),
                    "{:?} tick {tick}: {mm:?}",
                    d.kind
                );
                let vis = sdk::plain(&mm);
                assert_eq!(vis, markup::strip(&out), "{:?} tick {tick}: {mm:?}", d.kind);
                assert!(!vis.contains('\u{a7}'), "{vis:?}");
                for bad in [
                    "<#",
                    "</#",
                    "<gradient",
                    "<rainbow",
                    "<bold",
                    "&#",
                    "&c",
                    "&l",
                ] {
                    assert!(
                        !vis.contains(bad),
                        "{bad} in {vis:?} ({:?} tick {tick})",
                        d.kind
                    );
                }
                assert!(
                    sdk::segments(&mm).iter().all(|s| !s.event),
                    "{:?}: {mm:?}",
                    d.kind
                );
            }
        }
    }

    #[test]
    fn gradient_colors_do_not_freeze_on_long_texts() {
        let mut d = text(AnimKind::Gradient, &"x".repeat(200));
        d.colors = vec!["#ff0000".into(), "#0000ff".into()];
        let mm = markup::to_minimessage(&render(&d, 0));
        let colors: Vec<_> = sdk::segments(&mm)
            .into_iter()
            .filter(|s| !s.text.is_empty())
            .map(|s| s.color)
            .collect();
        assert_eq!(colors.len(), 200);
        assert!(colors.iter().all(Option::is_some));
        // The last 100 characters keep moving through the loop (it was frozen after 64).
        let tail: std::collections::HashSet<_> = colors[100..].iter().collect();
        assert!(tail.len() > 20, "{} distinct colors", tail.len());
    }

    #[test]
    fn gradient_keeps_legacy_bold_on_every_char() {
        let mut d = text(AnimKind::Gradient, "&lSOUL");
        d.colors = vec!["#7f5af0".into(), "#2cb1ff".into()];
        let mm = markup::to_minimessage(&render(&d, 5));
        let segs: Vec<_> = sdk::segments(&mm)
            .into_iter()
            .filter(|s| !s.text.is_empty())
            .collect();
        assert_eq!(segs.len(), 4);
        assert!(segs.iter().all(|s| s.bold && s.color.is_some()), "{segs:?}");
    }

    #[test]
    fn rainbow_and_gradient_bounce_run_back_and_forth() {
        for kind in [AnimKind::Gradient, AnimKind::Rainbow] {
            let mut d = text(kind, "Hello");
            d.colors = vec!["red".into(), "blue".into(), "gold".into()];
            d.bounce = true;
            let n = steps(&d);
            let plain_steps = steps(&AnimationDef {
                bounce: false,
                ..d.clone()
            });
            assert_eq!(n, plain_steps * 2);
            // Out and back through the same frames, no jump at the turn.
            for k in 1..plain_steps {
                assert_eq!(render(&d, k), render(&d, n - k), "{kind:?} {k}");
            }
            assert_eq!(render(&d, 0), render(&d, n));
        }
    }

    #[test]
    fn rainbow_phase_changes_the_sdk_colors() {
        let d = text(AnimKind::Rainbow, "Rainbow");
        let colors = |t| -> Vec<Option<String>> {
            sdk::segments(&markup::to_minimessage(&render(&d, t)))
                .into_iter()
                .filter(|s| !s.text.is_empty())
                .map(|s| s.color)
                .collect()
        };
        assert_ne!(colors(0), colors(1));
        assert_eq!(colors(0), colors(10));
        assert_eq!(colors(0).len(), 7);
    }

    #[test]
    fn scroll_window_has_constant_width_when_wrapping() {
        let d = AnimationDef {
            width: 8,
            ..text(AnimKind::Scroll, "Hello World")
        };
        for t in 0..60 {
            assert_eq!(plain(&render(&d, t)).chars().count(), 8, "tick {t}");
        }
    }

    #[test]
    fn typewriter_shows_each_prefix_once_per_cycle() {
        let d = AnimationDef {
            hold: 3,
            ..text(AnimKind::Typewriter, "abc")
        };
        // Empty, a, ab, abc, then hold: the full text stays for 3 + 1 steps.
        assert_eq!(seq(&d, 8), ["", "a", "ab", "abc", "abc", "abc", "abc", ""]);
        assert_eq!(steps(&d), 7);
    }

    #[test]
    fn default_color_fallback_is_readable() {
        // No usable color: white and gold, both bright.
        for c in colors_of(&text(AnimKind::Pulse, "x"), true) {
            assert!(luminance(c) > 0.3);
        }
    }

    /// Relative luminance, sRGB (0 black, 1 white).
    fn luminance((r, g, b): Rgb) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    #[test]
    fn rainbow_fallback_matches_the_parsers_rainbow() {
        let colors = |mm: &str| -> Vec<Option<String>> {
            sdk::segments(mm)
                .into_iter()
                .filter(|s| !s.text.is_empty())
                .map(|s| s.color.map(|c| c.to_lowercase()))
                .collect()
        };
        for phase in 0..10u64 {
            let toks = tokenize("Rainbow!");
            let own = colored_chars(toks, |i, len| {
                hue_color(i as f64 / len as f64 + phase as f64 / 10.0)
            });
            let native = format!("<rainbow:{phase}>Rainbow!</rainbow>");
            // The parser works in f32: one step of difference per channel is rounding.
            let (a, b) = (colors(&own), colors(&native));
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(&b) {
                let (x, y) = (x.as_deref().unwrap_or("#"), y.as_deref().unwrap_or("#"));
                let ch =
                    |h: &str, k: usize| i32::from_str_radix(&h[1 + 2 * k..3 + 2 * k], 16).unwrap();
                for k in 0..3 {
                    assert!((ch(x, k) - ch(y, k)).abs() <= 1, "phase {phase}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn a_reset_inside_the_text_does_not_strand_the_closing_tag() {
        for kind in [AnimKind::Rainbow, AnimKind::Pulse, AnimKind::Blink] {
            let mut d = text(kind, "&lBold &7gray &rplain");
            d.colors = vec!["#7f5af0".into(), "#2cb1ff".into()];
            let mm = markup::to_minimessage(&render(&d, 1));
            assert_eq!(sdk::plain(&mm), "Bold gray plain", "{kind:?}: {mm}");
        }
    }

    #[test]
    fn scroll_window_replays_open_styles_and_drops_orphan_closers() {
        let d = AnimationDef {
            width: 4,
            bounce: true,
            ..text(AnimKind::Scroll, "<bold>ABCDEF</bold>GH")
        };
        // Window "CDEF" starts inside the bold run.
        let out = render(&d, 2);
        assert!(out.starts_with("<bold>CDE"), "{out}");
        // Window "EFGH" starts inside it, too, and sees the closer.
        let out = render(&d, 4);
        assert_eq!(sdk::plain(&markup::to_minimessage(&out)), "EFGH");
        // Window "FGH" has the bold closed before it: no tag is replayed.
        let segs = sdk::segments(&markup::to_minimessage(&render(&d, 4)));
        assert!(
            segs.iter().any(|s| s.text.contains('G') && !s.bold),
            "{segs:?}"
        );
    }
}
