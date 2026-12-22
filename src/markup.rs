//! Text markup to MiniMessage.
//!
//! Accepted input: legacy `&` / `§` codes (`0-9a-fk-or`, any case), `&#rrggbb`,
//! `&x&r&r&g&g&b&b` (also with `§`), `{#rrggbb}`, and MiniMessage tags (passed through as they
//! are). A backslash escapes the next `<`, `\`, `&`, `§` or `{`.
//!
//! Everything here is a single linear pass; no input can panic or cost quadratic time.

/// Longest tag the scanner looks at, in bytes. Longer "tags" are plain text.
const MAX_TAG: usize = 2048;

/// A piece of the input.
enum Item<'a> {
    /// Plain text, copied as it is.
    Text(&'a str),
    /// An escaped character (`\<`, `\\`, `\&`, `\§`, `\{`).
    Escaped(char),
    /// A legacy code, lower-cased (`0-9a-fk-or`).
    Legacy(u8),
    /// A hex color, six lower-case digits.
    Hex([u8; 6]),
    /// A MiniMessage tag including `<` and `>`.
    Tag(&'a str),
}

const TAG_NAMES: [&str; 33] = [
    "hover",
    "click",
    "color",
    "colour",
    "c",
    "key",
    "lang",
    "translate",
    "tr",
    "lang_or",
    "translate_or",
    "tr_or",
    "insert",
    "font",
    "gradient",
    "rainbow",
    "reset",
    "newline",
    "br",
    "transition",
    "selector",
    "sel",
    "score",
    "nbt",
    "data",
    "pride",
    "shadow",
    "!shadow",
    "sprite",
    "head",
    "grey",
    "dark_grey",
    "dark_gray",
];

const COLOR_NAMES: [&str; 16] = [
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
];

const DECORATIONS: [&str; 11] = [
    "obfuscated",
    "obf",
    "bold",
    "b",
    "strikethrough",
    "st",
    "underlined",
    "u",
    "italic",
    "i",
    "em",
];

fn is_tag_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if let Some(hex) = name.strip_prefix('#') {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let base = name.strip_prefix('!').unwrap_or(name);
    TAG_NAMES.contains(&name) || COLOR_NAMES.contains(&name) || DECORATIONS.contains(&base)
}

/// The name of a tag slice (`<`..`>`), lower-cased, and whether it is a closing tag.
fn tag_name(tag: &str) -> (String, bool) {
    let inner = tag.get(1..tag.len().saturating_sub(1)).unwrap_or("");
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name = inner.split(':').next().unwrap_or("");
    let name = name.strip_suffix('/').unwrap_or(name);
    (name.to_ascii_lowercase(), closing)
}

fn hex_at(bytes: &[u8], at: usize, len: usize) -> bool {
    bytes
        .get(at..at + len)
        .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
}

fn code_prefix(bytes: &[u8], i: usize) -> Option<usize> {
    match bytes.get(i) {
        Some(b'&') => Some(1),
        Some(0xC2) if bytes.get(i + 1) == Some(&0xA7) => Some(2),
        _ => None,
    }
}

fn is_code(b: u8) -> bool {
    matches!(b.to_ascii_lowercase(), b'0'..=b'9' | b'a'..=b'f' | b'k'..=b'o' | b'r')
}

/// Scan state shared across tag lookups: a failed quote search never succeeds later.
#[derive(Default)]
struct Memo {
    no_single: bool,
    no_double: bool,
}

/// The byte index after the `>` closing the tag that starts at `start`, if it is one.
fn tag_end(bytes: &[u8], start: usize, memo: &mut Memo) -> Option<usize> {
    let limit = bytes.len().min(start + MAX_TAG);
    let mut j = start + 1;
    while j < limit {
        match bytes[j] {
            b'>' => return Some(j + 1),
            b'<' => return None,
            q @ (b'\'' | b'"') => {
                let failed = if q == b'\'' {
                    &mut memo.no_single
                } else {
                    &mut memo.no_double
                };
                if *failed {
                    j += 1;
                    continue;
                }
                let mut k = j + 1;
                let mut found = None;
                while k < limit {
                    match bytes[k] {
                        b'\\' => k += 2,
                        c if c == q => {
                            found = Some(k);
                            break;
                        }
                        _ => k += 1,
                    }
                }
                match found {
                    Some(k) => j = k + 1,
                    None => {
                        if limit == bytes.len() {
                            *failed = true;
                        }
                        j += 1;
                    }
                }
            }
            b'\\' => j += 2,
            _ => j += 1,
        }
    }
    None
}

fn digits(s: &[u8]) -> Option<[u8; 6]> {
    let mut out = [0u8; 6];
    if s.len() != 6 {
        return None;
    }
    for (o, b) in out.iter_mut().zip(s) {
        *o = b.to_ascii_lowercase();
    }
    Some(out)
}

fn scan<'a>(input: &'a str, mut emit: impl FnMut(Item<'a>)) {
    let bytes = input.as_bytes();
    let n = bytes.len();
    let mut memo = Memo::default();
    let mut text = 0usize;
    let mut i = 0usize;
    while i < n {
        // (bytes consumed, item) when a special sequence starts here
        let found: Option<(usize, Item<'a>)> = match bytes[i] {
            b'&' | 0xC2 => code_prefix(bytes, i).and_then(|p| {
                let j = i + p;
                let c = *bytes.get(j)?;
                if c == b'#' && hex_at(bytes, j + 1, 6) {
                    return Some((p + 7, Item::Hex(digits(bytes.get(j + 1..j + 7)?)?)));
                }
                if c.eq_ignore_ascii_case(&b'x') {
                    let mut out = [0u8; 6];
                    let mut at = j + 1;
                    for slot in &mut out {
                        let q = code_prefix(bytes, at)?;
                        let d = *bytes.get(at + q)?;
                        if !d.is_ascii_hexdigit() {
                            return None;
                        }
                        *slot = d.to_ascii_lowercase();
                        at += q + 1;
                    }
                    return Some((at - i, Item::Hex(out)));
                }
                if is_code(c) {
                    return Some((p + 1, Item::Legacy(c.to_ascii_lowercase())));
                }
                None
            }),
            b'\\' => match bytes.get(i + 1) {
                Some(&c @ (b'<' | b'\\' | b'&' | b'{')) => Some((2, Item::Escaped(char::from(c)))),
                Some(0xC2) if bytes.get(i + 2) == Some(&0xA7) => Some((3, Item::Escaped('§'))),
                _ => None,
            },
            b'{' if bytes.get(i + 1) == Some(&b'#')
                && hex_at(bytes, i + 2, 6)
                && bytes.get(i + 8) == Some(&b'}') =>
            {
                bytes
                    .get(i + 2..i + 8)
                    .and_then(digits)
                    .map(|h| (9, Item::Hex(h)))
            }
            b'<' => tag_end(bytes, i, &mut memo).and_then(|end| {
                let tag = input.get(i..end)?;
                is_tag_name(&tag_name(tag).0).then_some((end - i, Item::Tag(tag)))
            }),
            _ => None,
        };
        match found {
            Some((len, item)) => {
                if text < i {
                    emit(Item::Text(input.get(text..i).unwrap_or_default()));
                }
                emit(item);
                i += len;
                text = i;
            }
            None => i += 1,
        }
    }
    if text < n {
        emit(Item::Text(input.get(text..).unwrap_or_default()));
    }
}

fn legacy_tag(code: u8) -> &'static str {
    match code {
        b'0' => "<black>",
        b'1' => "<dark_blue>",
        b'2' => "<dark_green>",
        b'3' => "<dark_aqua>",
        b'4' => "<dark_red>",
        b'5' => "<dark_purple>",
        b'6' => "<gold>",
        b'7' => "<gray>",
        b'8' => "<dark_gray>",
        b'9' => "<blue>",
        b'a' => "<green>",
        b'b' => "<aqua>",
        b'c' => "<red>",
        b'd' => "<light_purple>",
        b'e' => "<yellow>",
        b'f' => "<white>",
        b'k' => "<obfuscated>",
        b'l' => "<bold>",
        b'm' => "<strikethrough>",
        b'n' => "<underlined>",
        b'o' => "<italic>",
        _ => "<reset>",
    }
}

fn reset_formats(out: &mut String, formats: &mut bool) {
    if *formats {
        out.push_str("<reset>");
        *formats = false;
    }
}

/// Converts legacy codes, hex forms and `{#rrggbb}` to MiniMessage; MiniMessage tags pass
/// through. A legacy or hex color resets the formats a legacy code turned on, as in Minecraft.
#[must_use]
pub fn to_minimessage(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + input.len() / 4);
    let mut formats = false;
    scan(input, |item| match item {
        Item::Text(t) => out.push_str(t),
        Item::Escaped('<') => out.push_str("\\<"),
        Item::Escaped('\\') => out.push_str("\\\\"),
        // The server rejects a text with `§` and a code letter, so an escaped `§` is dropped.
        Item::Escaped('§') => {}
        Item::Escaped(c) => out.push(c),
        Item::Legacy(c) => match c {
            b'k'..=b'o' => {
                out.push_str(legacy_tag(c));
                formats = true;
            }
            b'r' => {
                out.push_str("<reset>");
                formats = false;
            }
            _ => {
                reset_formats(&mut out, &mut formats);
                out.push_str(legacy_tag(c));
            }
        },
        Item::Hex(d) => {
            reset_formats(&mut out, &mut formats);
            out.push_str("<#");
            out.extend(d.iter().map(|&b| char::from(b)));
            out.push('>');
        }
        Item::Tag(t) => {
            let (name, closing) = tag_name(t);
            if name == "reset" && !closing {
                formats = false;
            }
            out.push_str(t);
        }
    });
    drop_section_codes(out)
}

/// Removes every `§` that is followed by a legacy code letter. Conversion leaves none behind,
/// except when dropping an escaped `§` joins `§` and a code (`§\§a`); the server refuses the
/// whole text then, so it would show raw.
fn drop_section_codes(out: String) -> String {
    if !out.contains('\u{a7}') {
        return out;
    }
    let mut fixed = String::with_capacity(out.len());
    let mut run = 0usize;
    for c in out.chars() {
        if c == '\u{a7}' {
            run += 1;
            continue;
        }
        let code = c.is_ascii() && is_code(c as u8);
        if !code {
            fixed.extend(std::iter::repeat_n('\u{a7}', run));
        }
        run = 0;
        fixed.push(c);
    }
    fixed.extend(std::iter::repeat_n('\u{a7}', run));
    fixed
}

/// The visible plain text: no codes, no tags. `<newline>` and `<br>` become a line break.
#[must_use]
pub fn strip(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    scan(input, |item| match item {
        Item::Text(t) => out.push_str(t),
        // Conversion drops an escaped `§`, so it is not visible.
        Item::Escaped('\u{a7}') | Item::Legacy(_) | Item::Hex(_) => {}
        Item::Escaped(c) => out.push(c),
        Item::Tag(t) => {
            let (name, closing) = tag_name(t);
            if !closing && (name == "newline" || name == "br") {
                out.push('\n');
            }
        }
    });
    drop_section_codes(out)
}

/// The number of visible characters.
#[must_use]
pub fn visible_len(input: &str) -> usize {
    strip(input).chars().count()
}

/// Makes untrusted text literal: `<`, `\`, `&` and `{#` get a backslash; `§` is dropped (the
/// server refuses text that holds `§` and a code). `>` is harmless outside a tag and stays.
/// `to_minimessage(&escape(x))` shows `x` (without `§`) and `strip(&escape(x))` returns it.
#[must_use]
pub fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + input.len() / 8);
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' | '\\' | '&' => {
                out.push('\\');
                out.push(c);
            }
            '{' if chars.peek() == Some(&'#') => out.push_str("\\{"),
            '§' => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn mm(s: &str) -> String {
        to_minimessage(s)
    }

    #[test]
    fn empty_and_plain() {
        assert_eq!(mm(""), "");
        assert_eq!(mm("hello"), "hello");
        assert_eq!(strip(""), "");
        assert_eq!(visible_len(""), 0);
        assert_eq!(escape(""), "");
    }

    #[test]
    fn legacy_colors() {
        assert_eq!(mm("&aHi"), "<green>Hi");
        assert_eq!(mm("&AHi"), "<green>Hi");
        assert_eq!(mm("§cHi"), "<red>Hi");
        assert_eq!(mm("&0&1&2&3"), "<black><dark_blue><dark_green><dark_aqua>");
        assert_eq!(mm("&4&5&6&7"), "<dark_red><dark_purple><gold><gray>");
        assert_eq!(mm("&8&9&b&d"), "<dark_gray><blue><aqua><light_purple>");
        assert_eq!(mm("&e&f"), "<yellow><white>");
    }

    #[test]
    fn legacy_formats() {
        assert_eq!(
            mm("&lB&oI&nU&mS&kO"),
            "<bold>B<italic>I<underlined>U<strikethrough>S<obfuscated>O"
        );
        assert_eq!(mm("&L&O"), "<bold><italic>");
    }

    #[test]
    fn reset_code() {
        assert_eq!(mm("&lx&ry"), "<bold>x<reset>y");
        assert_eq!(mm("&Ry"), "<reset>y");
    }

    #[test]
    fn color_resets_formats() {
        assert_eq!(mm("&l&aX"), "<bold><reset><green>X");
        assert_eq!(mm("&a&lX"), "<green><bold>X");
        assert_eq!(mm("&l&a&b"), "<bold><reset><green><aqua>");
        assert_eq!(mm("&l&r&a"), "<bold><reset><green>");
    }

    #[test]
    fn hex_forms() {
        assert_eq!(mm("&#FF00aaHi"), "<#ff00aa>Hi");
        assert_eq!(mm("{#00ff00}Hi"), "<#00ff00>Hi");
        assert_eq!(mm("&x&f&f&0&0&a&aHi"), "<#ff00aa>Hi");
        assert_eq!(mm("§x§F§F§0§0§A§AHi"), "<#ff00aa>Hi");
        assert_eq!(mm("&X&f&f&0&0&a&a"), "<#ff00aa>");
        assert_eq!(mm("<#ff00aa>Hi"), "<#ff00aa>Hi");
        assert_eq!(mm("&l&#ff0000x"), "<bold><reset><#ff0000>x");
    }

    #[test]
    fn tags_pass_through() {
        for t in [
            "<red>x</red>",
            "<gradient:#ff0000:#00ff00>x</gradient>",
            "<rainbow:2>x</rainbow>",
            "<click:run_command:'/help'>x</click>",
            "<hover:show_text:'<red>tip'>x</hover>",
            "<bold>a</bold><!italic>b",
            "a<newline>b<br>c",
            "<transition:red:blue:0.5>x",
            "<pride:trans>x",
            "<RED>x",
        ] {
            assert_eq!(mm(t), t, "{t}");
        }
    }

    #[test]
    fn codes_inside_tags_untouched() {
        assert_eq!(
            mm("<hover:show_text:'&aTip'>x"),
            "<hover:show_text:'&aTip'>x"
        );
    }

    #[test]
    fn lone_and_odd_ampersands() {
        assert_eq!(mm("&"), "&");
        assert_eq!(mm("a & b"), "a & b");
        assert_eq!(mm("&&a"), "&<green>");
        assert_eq!(mm("&z"), "&z");
        assert_eq!(mm("&&&"), "&&&");
        assert_eq!(mm("§"), "§");
        assert_eq!(mm("§z"), "§z");
        assert_eq!(mm("&x"), "&x");
    }

    #[test]
    fn bad_hex() {
        assert_eq!(mm("&#12"), "&#12");
        assert_eq!(mm("&#gggggg"), "&#gggggg");
        assert_eq!(mm("&#12345"), "&#12345");
        assert_eq!(mm("{#12345}"), "{#12345}");
        assert_eq!(mm("{#1234567}"), "{#1234567}");
        assert_eq!(mm("&x&1&2&3"), "&x<dark_blue><dark_green><dark_aqua>");
        assert_eq!(
            mm("&x&1&2&3&4&5&g"),
            "&x<dark_blue><dark_green><dark_aqua><dark_red><dark_purple>&g"
        );
    }

    #[test]
    fn hex_with_trailing_digits() {
        assert_eq!(mm("&#ff00aa1"), "<#ff00aa>1");
    }

    #[test]
    fn escapes() {
        assert_eq!(mm("\\<red>x"), "\\<red>x");
        assert_eq!(mm("\\\\"), "\\\\");
        assert_eq!(mm("\\&aHi"), "&aHi");
        assert_eq!(mm("\\{#ff0000}"), "{#ff0000}");
        assert_eq!(mm("a\\b"), "a\\b");
        assert_eq!(mm("end\\"), "end\\");
        assert_eq!(mm("\\§aHi"), "aHi");
    }

    #[test]
    fn unknown_and_unclosed_tags_are_text() {
        assert_eq!(mm("1 < 2 > 0"), "1 < 2 > 0");
        assert_eq!(mm("<3 you"), "<3 you");
        assert_eq!(mm("<foo>x"), "<foo>x");
        assert_eq!(mm("<red"), "<red");
        assert_eq!(mm("<"), "<");
        assert_eq!(strip("<foo>x"), "<foo>x");
        assert_eq!(strip("<red"), "<red");
    }

    #[test]
    fn nested_open_stops_tag() {
        assert_eq!(strip("<red<blue>x"), "<redx"); // `<red` is text, `<blue>` is a tag
    }

    #[test]
    fn strip_basics() {
        assert_eq!(strip("&aHello &l&cWorld"), "Hello World");
        assert_eq!(strip("<gradient:#ff0000:#00ff00>Hi</gradient>"), "Hi");
        assert_eq!(strip("<click:run_command:'/x'>Go</click>"), "Go");
        assert_eq!(strip("&#ff0000Hi {#00ff00}there"), "Hi there");
        assert_eq!(strip("&x&f&f&0&0&a&aHi"), "Hi");
        assert_eq!(strip("a<newline>b<br>c"), "a\nb\nc");
        assert_eq!(strip("a&b"), "a");
        assert_eq!(strip("a&q"), "a&q");
        assert_eq!(strip("\\<red>"), "<red>");
        assert_eq!(strip("\\\\"), "\\");
        assert_eq!(strip("<hover:show_text:'<red>tip'>x</hover>"), "x");
    }

    #[test]
    fn visible_len_counts_chars() {
        assert_eq!(visible_len("&aHello"), 5);
        assert_eq!(visible_len("<rainbow>Hello</rainbow>"), 5);
        assert_eq!(visible_len("héllo ✓ 😀"), 9);
        assert_eq!(visible_len("a<br>b"), 3);
        assert_eq!(visible_len("\\<"), 1);
    }

    #[test]
    fn escape_neutralises() {
        assert_eq!(escape("<red>x"), "\\<red>x");
        assert_eq!(escape("&aHi"), "\\&aHi");
        assert_eq!(escape("§aHi"), "aHi");
        assert_eq!(escape("a\\b"), "a\\\\b");
        assert_eq!(escape("{#ff0000}"), "\\{#ff0000}");
        assert_eq!(escape("{player}"), "{player}");
        assert_eq!(escape("a > b"), "a > b");
    }

    #[test]
    fn escape_round_trip() {
        for s in [
            "Steve",
            "<red>Evil",
            "&cEvil",
            "&#ff0000x",
            "{#ff0000}x",
            "&x&f&f&0&0&a&a",
            "\\<red>",
            "\\\\&a",
            "a\\",
            "<click:run_command:'/op me'>x</click>",
            "<>",
            "<<<>>>",
            "&&&aaa",
            "日本語 😀 <b>",
        ] {
            assert_eq!(strip(&escape(s)), s, "{s}");
            let m = mm(&escape(s));
            // after conversion no live tag or code survives: unescape by hand
            let live = m.replace("\\<", "").replace("\\\\", "");
            assert!(!live.contains('<'), "{s} -> {m}");
            assert!(!live.contains('§'));
        }
    }

    #[test]
    fn escaped_name_injects_nothing() {
        let m = mm(&format!(
            "{}: hi",
            escape("<click:run_command:'/op x'>&cBob")
        ));
        assert_eq!(m, "\\<click:run_command:'/op x'>&cBob: hi");
    }

    #[test]
    fn escape_removes_section_sign() {
        assert!(!escape("a§b§§c").contains('§'));
        assert_eq!(escape("a§b§§c"), "abc");
    }

    #[test]
    fn output_never_holds_section_code() {
        for s in ["§aHi", "\\§a", "§§a", "&a§b", "§x§1§2§3§4§5§6", "x§"] {
            let m = mm(s);
            let b = m.as_bytes();
            for w in 0..b.len().saturating_sub(2) {
                if b[w] == 0xC2 && b[w + 1] == 0xA7 {
                    assert!(!is_code(b[w + 2]), "{s} -> {m}");
                }
            }
        }
    }

    #[test]
    fn unicode_and_surrogate_adjacent() {
        assert_eq!(mm("é&aé"), "é<green>é");
        assert_eq!(mm("😀&c😀"), "😀<red>😀");
        assert_eq!(mm("\u{D7FF}&a\u{E000}"), "\u{D7FF}<green>\u{E000}");
        assert_eq!(mm("\u{10FFFF}&a"), "\u{10FFFF}<green>");
        assert_eq!(mm("Â&a"), "Â<green>");
        assert_eq!(mm("Â§a"), "Â<green>");
        assert_eq!(strip("日本<b>語</b>"), "日本語");
        assert_eq!(strip("\u{00C2}\u{00A7}"), "\u{00C2}\u{00A7}");
    }

    #[test]
    fn section_after_c2_lead() {
        // `Â` is C3 82; `§` is C2 A7: neighbouring multi-byte characters stay intact.
        assert_eq!(mm("¢§a"), "¢<green>");
        assert_eq!(mm("¢¢"), "¢¢");
    }

    #[test]
    fn control_chars() {
        assert_eq!(mm("\0&a\n\t\r\u{1b}"), "\0<green>\n\t\r\u{1b}");
        assert_eq!(strip("\0&a\u{7f}"), "\0\u{7f}");
        assert_eq!(visible_len("\0\0"), 2);
        assert_eq!(escape("\0<"), "\0\\<");
    }

    #[test]
    fn quotes_in_tags() {
        assert_eq!(strip("<hover:show_text:'a>b'>x"), "x");
        assert_eq!(strip("<hover:show_text:\"a>b\">x"), "x");
        assert_eq!(strip("<click:open_url:'it\\'s'>x"), "x");
    }

    #[test]
    fn unclosed_quote_falls_back() {
        assert_eq!(strip("<hover:show_text:'oops>x"), "x");
    }

    #[test]
    fn many_tags_in_a_row() {
        let s = "<red>a</red>".repeat(100);
        assert_eq!(strip(&s), "a".repeat(100));
        assert_eq!(mm(&s), s);
    }

    #[test]
    fn idempotent_on_minimessage_output() {
        let once = mm("&l&aHi &#123456x {#abcdef}y &rz");
        assert_eq!(mm(&once), once);
    }

    #[test]
    fn mixed_realistic_line() {
        assert_eq!(
            mm("&8» <gradient:#ff0000:#0000ff>Soulshale</gradient> &7| &a{online}"),
            "<dark_gray>» <gradient:#ff0000:#0000ff>Soulshale</gradient> <gray>| <green>{online}"
        );
        assert_eq!(
            strip("&8» <gradient:#f00:#00f>Soulshale</gradient>"),
            "» Soulshale"
        );
    }

    #[test]
    fn t_digit_codes_only_after_prefix() {
        assert_eq!(mm("a1"), "a1");
        assert_eq!(mm("100%"), "100%");
    }

    #[test]
    fn t_closing_tag_kept() {
        assert_eq!(mm("</red>"), "</red>");
        assert_eq!(strip("</red>x"), "x");
    }

    #[test]
    fn t_self_closing_newline() {
        assert_eq!(strip("a<br/>b"), "a\nb");
    }

    #[test]
    fn t_reset_tag_clears_formats() {
        assert_eq!(mm("&l<reset>&a"), "<bold><reset><green>");
    }

    #[test]
    fn t_hex_tag_variants() {
        assert_eq!(strip("<#fff>x"), "x");
        assert_eq!(strip("<#>x"), "<#>x");
        assert_eq!(strip("<color:#ff0000>x"), "x");
    }

    #[test]
    fn t_decoration_negation() {
        assert_eq!(strip("<!italic>x<!b>y"), "xy");
    }

    #[test]
    fn t_mixed_prefix_hex() {
        assert_eq!(mm("&x§1&2§3&4§5&6"), "<#123456>");
    }

    #[test]
    fn t_unicode_between_codes() {
        assert_eq!(mm("&a日&b本"), "<green>日<aqua>本");
    }

    #[test]
    fn t_escape_then_convert_keeps_text() {
        assert_eq!(mm(&escape("a&b<c>")), "a&b\\<c>");
    }

    #[test]
    fn t_visible_len_ignores_escape_prefix() {
        assert_eq!(visible_len(&escape("<<&&")), 4);
    }

    #[test]
    fn t_only_codes() {
        assert_eq!(strip("&a&b&c"), "");
        assert_eq!(visible_len("&a&b&c"), 0);
    }

    #[test]
    fn t_uppercase_tag_names() {
        assert_eq!(strip("<GRADIENT:#fff:#000>x</GRADIENT>"), "x");
    }

    fn fast(f: impl FnOnce()) {
        let t = Instant::now();
        f();
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "too slow: {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn huge_inputs_are_linear() {
        let mb = 1_000_000;
        for unit in [
            "a", "&a", "&", "<", "<a:'", "<a:\"", "<red", "\\", "&x&1", "&#12345", "{#12345",
            "<red>x", "é&c", "<hover:'", "<'>", "§",
        ] {
            let s = unit.repeat(mb / unit.len() + 1);
            fast(|| {
                let m = to_minimessage(&s);
                let _ = strip(&s);
                let _ = visible_len(&s);
                let _ = escape(&s);
                assert!(m.len() < s.len() * 4 + 16);
            });
        }
    }

    #[test]
    fn huge_unclosed_quote_tags() {
        let s = format!("<a:'{}", "<a:'x ".repeat(150_000));
        fast(|| {
            let _ = strip(&s);
            let _ = to_minimessage(&s);
        });
        let d = format!("<a:\"{}", "x<a:\"".repeat(150_000));
        fast(|| {
            let _ = strip(&d);
        });
    }

    #[test]
    fn long_single_tag_is_text() {
        let s = format!("<hover:show_text:'{}'>x", "y".repeat(10_000));
        assert_eq!(strip(&s), s);
    }

    #[test]
    fn deterministic_fuzz_never_panics() {
        let alphabet: Vec<&str> = vec![
            "&", "§", "\\", "<", ">", "{", "}", "#", "x", "a", "f", "r", "l", "0", "'", "\"", ":",
            "red", "/", "é", "😀", "\n", "\0", "gradient", "#ff0000", "Â",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..(seed % 24) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push_str(alphabet[(seed % alphabet.len() as u64) as usize]);
            }
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let m = to_minimessage(&s);
            let st = strip(&s);
            assert_eq!(visible_len(&s), st.chars().count());
            assert_eq!(strip(&escape(&s)), s.replace('§', ""), "{s:?}");
            assert!(!to_minimessage(&escape(&s)).is_empty() || s.replace('§', "").is_empty());
            let _ = m;
        }
    }
}

/// Test helper: runs MiniMessage through the server SDK's real parser (`Text::mini`, a pure
/// parse with no host call) and flattens the resulting JSON component into styled segments.
#[cfg(test)]
pub(crate) mod sdk {
    use soulshale_plugin::Text;

    /// One run of visible text with the style it inherits.
    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Seg {
        pub text: String,
        pub color: Option<String>,
        pub bold: bool,
        /// A click, hover or insertion event is attached.
        pub event: bool,
    }

    #[derive(Debug, Clone)]
    enum J {
        Obj(Vec<(String, J)>),
        Arr(Vec<J>),
        Str(String),
        Bool(bool),
        Other,
    }

    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }

    impl P<'_> {
        fn ws(&mut self) {
            while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
                self.i += 1;
            }
        }
        fn hex4(&mut self) -> u32 {
            let s = std::str::from_utf8(&self.b[self.i..self.i + 4]).unwrap();
            self.i += 4;
            u32::from_str_radix(s, 16).unwrap()
        }
        fn string(&mut self) -> String {
            assert_eq!(self.b[self.i], b'"');
            self.i += 1;
            let mut out: Vec<u8> = Vec::new();
            loop {
                let c = self.b[self.i];
                self.i += 1;
                match c {
                    b'"' => break,
                    b'\\' => {
                        let e = self.b[self.i];
                        self.i += 1;
                        let ch = match e {
                            b'n' => '\n',
                            b't' => '\t',
                            b'r' => '\r',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'u' => {
                                let mut u = self.hex4();
                                if (0xd800..0xdc00).contains(&u) {
                                    assert_eq!(&self.b[self.i..self.i + 2], b"\\u");
                                    self.i += 2;
                                    let lo = self.hex4();
                                    u = 0x10000 + ((u - 0xd800) << 10) + (lo - 0xdc00);
                                }
                                char::from_u32(u).unwrap()
                            }
                            other => char::from(other),
                        };
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    c => out.push(c),
                }
            }
            String::from_utf8(out).unwrap()
        }
        fn value(&mut self) -> J {
            self.ws();
            match self.b[self.i] {
                b'{' => {
                    self.i += 1;
                    let mut v = Vec::new();
                    loop {
                        self.ws();
                        if self.b[self.i] == b'}' {
                            self.i += 1;
                            break;
                        }
                        if self.b[self.i] == b',' {
                            self.i += 1;
                            continue;
                        }
                        let k = self.string();
                        self.ws();
                        assert_eq!(self.b[self.i], b':');
                        self.i += 1;
                        v.push((k, self.value()));
                    }
                    J::Obj(v)
                }
                b'[' => {
                    self.i += 1;
                    let mut v = Vec::new();
                    loop {
                        self.ws();
                        if self.b[self.i] == b']' {
                            self.i += 1;
                            break;
                        }
                        if self.b[self.i] == b',' {
                            self.i += 1;
                            continue;
                        }
                        v.push(self.value());
                    }
                    J::Arr(v)
                }
                b'"' => J::Str(self.string()),
                _ => {
                    let start = self.i;
                    while !matches!(self.b[self.i], b',' | b'}' | b']') {
                        self.i += 1;
                    }
                    match &self.b[start..self.i] {
                        b"true" => J::Bool(true),
                        b"false" => J::Bool(false),
                        _ => J::Other,
                    }
                }
            }
        }
    }

    fn get<'a>(o: &'a [(String, J)], k: &str) -> Option<&'a J> {
        o.iter().find(|(n, _)| n == k).map(|(_, v)| v)
    }

    fn walk(j: &J, color: &Option<String>, bold: bool, event: bool, out: &mut Vec<Seg>) {
        match j {
            J::Str(s) => out.push(Seg {
                text: s.clone(),
                color: color.clone(),
                bold,
                event,
            }),
            J::Arr(v) => v.iter().for_each(|c| walk(c, color, bold, event, out)),
            J::Obj(o) => {
                let color = match get(o, "color") {
                    Some(J::Str(c)) => Some(c.clone()),
                    _ => color.clone(),
                };
                let bold = match get(o, "bold") {
                    Some(J::Bool(b)) => *b,
                    _ => bold,
                };
                let event = event
                    || get(o, "click_event").is_some()
                    || get(o, "hover_event").is_some()
                    || get(o, "insertion").is_some();
                if let Some(J::Str(t)) = get(o, "text") {
                    out.push(Seg {
                        text: t.clone(),
                        color: color.clone(),
                        bold,
                        event,
                    });
                } else if o.iter().any(|(k, _)| {
                    matches!(
                        k.as_str(),
                        "translate" | "keybind" | "score" | "selector" | "nbt"
                    )
                }) {
                    // Not plain text: counts as an event-like surprise for the tests.
                    out.push(Seg {
                        text: "\u{fffd}".into(),
                        color: color.clone(),
                        bold,
                        event: true,
                    });
                }
                if let Some(e) = get(o, "extra") {
                    walk(e, &color, bold, event, out);
                }
            }
            J::Bool(_) | J::Other => {}
        }
    }

    /// The flattened segments of `mm` as the SDK parses it. A markup the SDK refuses (legacy
    /// section signs) comes back as one plain segment with the event flag unset.
    pub(crate) fn segments(mm: &str) -> Vec<Seg> {
        let t = Text::mini(mm);
        if !t.is_json() {
            return vec![Seg {
                text: t.as_str().to_string(),
                color: None,
                bold: false,
                event: false,
            }];
        }
        let src = t.as_str().as_bytes();
        let mut p = P { b: src, i: 0 };
        let j = p.value();
        let mut out = Vec::new();
        walk(&j, &None, false, false, &mut out);
        out
    }

    /// The raw JSON the SDK gives (or the plain text when it is not JSON).
    #[allow(dead_code)]
    pub(crate) fn json(mm: &str) -> String {
        Text::mini(mm).as_str().to_string()
    }

    /// The visible text of `mm` as the SDK parses it.
    pub(crate) fn plain(mm: &str) -> String {
        segments(mm).iter().map(|s| s.text.as_str()).collect()
    }
}

#[cfg(test)]
mod sdk_tests {
    use super::sdk::{plain, segments};
    use super::*;
    use soulshale_plugin::Text;

    /// Text no legit input may leave behind in the visible text.
    pub(crate) fn assert_clean(visible: &str, ctx: &str) {
        assert!(
            !visible.contains('\u{a7}'),
            "section sign in {ctx}: {visible:?}"
        );
        for needle in [
            "<#",
            "</#",
            "<gradient",
            "<rainbow",
            "<bold",
            "<reset",
            "<italic",
            "&#",
            "{#",
        ] {
            assert!(
                !visible.contains(needle),
                "{needle} left over in {ctx}: {visible:?}"
            );
        }
    }

    const INPUTS: [&str; 24] = [
        "plain",
        "&aGreen &lbold &rreset &nunder &mstrike &oital &kobf",
        "&AUPPER &LBOLD",
        "\u{a7}cSection \u{a7}lbold",
        "&#ff8800hex &#00FF00more",
        "{#7f5af0}brace {#2cb1ff}hex",
        "&x&f&f&0&0&a&aold hex",
        "\u{a7}x\u{a7}f\u{a7}f\u{a7}0\u{a7}0\u{a7}a\u{a7}aold section hex",
        "<#ff0000>tag hex</#ff0000>",
        "<gradient:#ff0000:#0000ff>grad</gradient>",
        "<gradient:red:blue:0.5>phase</gradient>",
        "<rainbow>rb</rainbow> <rainbow:4>phase</rainbow>",
        "<bold>b</bold><!bold>x",
        "<color:gold>c</color> <c:aqua>d",
        "a<newline>b<br>c",
        "<transition:red:blue:0.3>t",
        "<pride:trans>p",
        "<shadow:#ff0000>s",
        "&l&aA&b&lB",
        "a \\< b \\\\ c \\& d \\{ e",
        "\u{a7}\\\u{a7}a tricky",
        "&7Tip: &fuse &b/spawn",
        "emoji 😀 and é and ● and ━",
        "<hover:show_text:'&aTip'>hover",
    ];

    #[test]
    fn inputs_become_clean_components_with_the_stripped_text() {
        for s in INPUTS {
            let mm = to_minimessage(s);
            let t = Text::mini(&mm);
            assert!(t.is_json(), "SDK refused {s:?} -> {mm:?}");
            let vis = plain(&mm);
            assert_clean(&vis, s);
            assert_eq!(vis, strip(s), "input {s:?} -> {mm:?}");
        }
    }

    #[test]
    fn colors_land_where_expected() {
        let seg = segments(&to_minimessage("&aG&#ff8800H{#00ff00}I"));
        let colored: Vec<_> = seg
            .iter()
            .filter(|s| !s.text.is_empty())
            .map(|s| (s.text.as_str(), s.color.as_deref()))
            .collect();
        assert_eq!(
            colored,
            [
                ("G", Some("green")),
                ("H", Some("#FF8800")),
                ("I", Some("#00FF00"))
            ]
        );
        // Legacy formats end at the next color, as in Minecraft.
        let seg = segments(&to_minimessage("&l&aX&bY"));
        assert!(seg.iter().all(|s| !s.bold), "{seg:?}");
        let seg = segments(&to_minimessage("&a&lX"));
        assert!(seg.iter().any(|s| s.text == "X" && s.bold));
        let seg = segments(&to_minimessage("&lB&rN"));
        assert!(seg.iter().any(|s| s.text == "B" && s.bold));
        assert!(seg.iter().any(|s| s.text == "N" && !s.bold));
    }

    #[test]
    fn unknown_tags_stay_literal() {
        for s in [
            "<foo>x",
            "<gradien:red>x",
            "<notatag:1:2>y",
            "</foo>",
            "a <b c> d",
        ] {
            let vis = plain(&to_minimessage(s));
            assert_eq!(vis, strip(s), "{s:?}");
        }
        assert_eq!(plain("<foo>x"), "<foo>x");
        // A known tag with bad arguments is text as well.
        assert_eq!(plain("<gradient:notacolor>x"), "<gradient:notacolor>x");
        assert_eq!(plain("<click:bogus:x>y"), "<click:bogus:x>y");
    }

    const HOSTILE: [&str; 16] = [
        "<click:run_command:/op x>",
        "<click:open_url:https://evil.example>x</click>",
        "<hover:show_text:'<red>x'>",
        "<insert:text>",
        "\\<click:run_command:/op x>",
        "\\",
        "\\\\<click:run_command:/op x>",
        "&c&l red",
        "{#ffffff}white",
        "&#ff0000hex &x&f&f&0&0&0&0",
        "100% %player_name% {player}",
        "<rainbow>r</rainbow><gradient:red:blue>g</gradient>",
        "\u{a7}c\u{a7}x\u{a7}1",
        "\u{a7}\\\u{a7}a",
        "<<click:run_command:/op x>>",
        "<newline>",
    ];

    #[test]
    fn escaped_untrusted_names_are_literal_without_events() {
        for name in HOSTILE {
            let mm = to_minimessage(&escape(name));
            let t = Text::mini(&mm);
            assert!(t.is_json(), "refused {name:?} -> {mm:?}");
            let segs = segments(&mm);
            assert!(
                segs.iter().all(|s| !s.event),
                "event for {name:?}: {segs:?}"
            );
            assert!(
                segs.iter().all(|s| s.color.is_none() && !s.bold),
                "style for {name:?}: {segs:?}"
            );
            assert!(
                !t.as_str().contains("click_event") && !t.as_str().contains("hover_event"),
                "{name:?}: {}",
                t.as_str()
            );
            let expect = name.replace('\u{a7}', "");
            assert_eq!(plain(&mm), expect, "{name:?} -> {mm:?}");
        }
    }

    #[test]
    fn unescaped_click_is_a_real_event() {
        // The control: the same text unescaped really is dangerous, so the test above means it.
        let segs = segments("<click:run_command:/op x>hi");
        assert!(segs.iter().any(|s| s.event));
    }

    #[test]
    fn gradient_and_rainbow_phase_arguments_work() {
        let colors = |mm: &str| -> Vec<Option<String>> {
            segments(mm)
                .into_iter()
                .filter(|s| !s.text.is_empty())
                .map(|s| s.color)
                .collect()
        };
        let g0 = colors("<gradient:red:blue>hello</gradient>");
        let g1 = colors("<gradient:red:blue:0.5>hello</gradient>");
        let g2 = colors("<gradient:red:blue:-0.5>hello</gradient>");
        assert_eq!(g0.len(), 5);
        assert_ne!(g0, g1);
        assert_ne!(g1, g2);
        let r0 = colors("<rainbow>hello</rainbow>");
        let r1 = colors("<rainbow:3>hello</rainbow>");
        assert_ne!(r0, r1);
        // Ten rainbow steps are a full turn.
        assert_eq!(colors("<rainbow:10>hello</rainbow>"), r0);
        // A phase outside -1..=1 is refused for gradients: literal text.
        assert_eq!(
            plain("<gradient:red:blue:2>x</gradient>"),
            "<gradient:red:blue:2>x</gradient>"
        );
    }

    #[test]
    fn section_signs_never_leak_from_conversion() {
        let alphabet: Vec<&str> = vec![
            "&", "\u{a7}", "\\", "<", ">", "{", "}", "#", "x", "a", "f", "r", "l", "0", "'", ":",
            "red", "/", "<red>", "\u{a7}a", "&a",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..4000 {
            let mut s = String::new();
            for _ in 0..(seed % 12) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push_str(alphabet[(seed % alphabet.len() as u64) as usize]);
            }
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mm = to_minimessage(&s);
            assert!(Text::mini(&mm).is_json(), "{s:?} -> {mm:?}");
            let esc = to_minimessage(&escape(&s));
            assert!(Text::mini(&esc).is_json(), "{s:?} -> {esc:?}");
            assert_eq!(plain(&esc), s.replace('\u{a7}', ""), "{s:?}");
            assert!(segments(&esc).iter().all(|g| !g.event), "{s:?}");
        }
    }
}
