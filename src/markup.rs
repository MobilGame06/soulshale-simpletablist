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
    out
}

/// The visible plain text: no codes, no tags. `<newline>` and `<br>` become a line break.
#[must_use]
pub fn strip(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    scan(input, |item| match item {
        Item::Text(t) => out.push_str(t),
        Item::Escaped(c) => out.push(c),
        Item::Legacy(_) | Item::Hex(_) => {}
        Item::Tag(t) => {
            let (name, closing) = tag_name(t);
            if !closing && (name == "newline" || name == "br") {
                out.push('\n');
            }
        }
    });
    out
}

/// The number of visible characters.
#[must_use]
pub fn visible_len(input: &str) -> usize {
    let mut n = 0usize;
    scan(input, |item| match item {
        Item::Text(t) => n += t.chars().count(),
        Item::Escaped(_) => n += 1,
        Item::Legacy(_) | Item::Hex(_) => {}
        Item::Tag(t) => {
            let (name, closing) = tag_name(t);
            if !closing && (name == "newline" || name == "br") {
                n += 1;
            }
        }
    });
    n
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
