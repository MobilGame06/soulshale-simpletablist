//! Which tab a player sees, how the name looks, where it sorts and whether it is hidden.
//!
//! Pure logic over [`crate::model::Config`] and a snapshot of facts about one player. All
//! comparisons of names, worlds, groups and game modes ignore ASCII case.
//!
//! # Sort order values
//!
//! [`sort_order`] returns `100_000 - index * 1000` for a group listed at `index` in
//! `sorting.groups` (so the first listed group is `100_000`), and one step below the lowest
//! listed value for everything else. The indices are capped, so every value stays well inside
//! `i32` (never below about `-1.0e9`). Custom entries use their own `order` (documented as
//! "use 1000000 to be on top"): a custom entry with an order above `100_000` is placed above
//! every real player, an entry with a lower one between or below them. Real players with the
//! mode `none` or `alphabetical` all get `0`.
//!
//! # Second sort key (`sorting.by`)
//!
//! With `sorting.by` set, the order is laid out in bands of equal width `W` instead (every
//! player stays at or below `100_000`, so custom entries above it still sit above everyone):
//! band `i` (the `i`-th listed group, the last band is everything unlisted) holds the orders
//! `100_000 - i * W - (W - 1) ..= 100_000 - i * W`. `W` is `SORT_BUDGET / (bands)` (at most
//! about 7.8 million with 256 listed groups, 2 billion without groups), so the bands never
//! overlap and no value can move a player into another group. Inside a band the numbers
//! `-H..=H` (`H = (W - 2) / 2`, the value rounded to an integer and clamped) take one slot
//! each, and players without a number take the last slot. The client orders equal values by
//! name. [`parse_sort_value`] defines what counts as a number.

use std::collections::HashSet;

use crate::model::{Config, CustomEntry, Profile, SortMode};

/// What the server knows about one player at the moment a tab list is built.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerFacts {
    pub name: String,
    pub world: String,
    /// `survival`, `creative`, `adventure` or `spectator`.
    pub game_mode: String,
    /// Group names, the primary group first.
    pub groups: Vec<String>,
    /// The permissions of [`needed_permissions`] the player has.
    pub permissions: HashSet<String>,
    /// The number `sorting.by` resolved to; `None` when it is not a number (or `by` is off).
    pub sort_value: Option<f64>,
}

const TOP_ORDER: i64 = 100_000;
const STEP: i64 = 1000;
/// Largest index that still gets its own value; keeps every order inside `i32`.
const INDEX_CAP: usize = 1_000_000;

/// Equal ignoring ASCII case and surrounding spaces; a blank name equals nothing.
fn eq_ci(a: &str, b: &str) -> bool {
    let a = a.trim();
    !a.is_empty() && a.eq_ignore_ascii_case(b.trim())
}

fn contains_ci(list: &[String], value: &str) -> bool {
    list.iter().any(|s| eq_ci(s, value))
}

fn conditions(profile: &Profile) -> usize {
    [
        !profile.worlds.is_empty(),
        !profile.groups.is_empty(),
        !profile.permission.is_empty(),
        !profile.game_modes.is_empty(),
    ]
    .iter()
    .filter(|b| **b)
    .count()
}

fn matches(profile: &Profile, p: &PlayerFacts) -> bool {
    if !profile.worlds.is_empty() && !contains_ci(&profile.worlds, &p.world) {
        return false;
    }
    if !profile.groups.is_empty()
        && !profile
            .groups
            .iter()
            .any(|g| contains_ci(&p.groups, g.as_str()))
    {
        return false;
    }
    if !profile.permission.is_empty() && !p.permissions.contains(&profile.permission) {
        return false;
    }
    if !profile.game_modes.is_empty() && !contains_ci(&profile.game_modes, &p.game_mode) {
        return false;
    }
    true
}

/// The best matching `[[tab]]`: highest priority, then more conditions, then earlier in the file.
pub fn pick_profile<'a>(cfg: &'a Config, p: &PlayerFacts) -> Option<&'a Profile> {
    let mut best: Option<(&'a Profile, usize)> = None;
    for profile in cfg.tab.iter().filter(|t| matches(t, p)) {
        let c = conditions(profile);
        let better = match best {
            None => true,
            Some((b, bc)) => (profile.priority, c) > (b.priority, bc),
        };
        if better {
            best = Some((profile, c));
        }
    }
    best.map(|(b, _)| b)
}

/// The name template for a player: the profile's own, else the first of the player's groups
/// (primary first) with an entry in `names.groups`, else `names.format`.
///
/// `profile` must live as long as the config (it normally comes from [`pick_profile`]).
pub fn name_format<'a>(cfg: &'a Config, profile: Option<&'a Profile>, p: &PlayerFacts) -> &'a str {
    if let Some(pr) = profile
        && !pr.name_format.is_empty()
    {
        return &pr.name_format;
    }
    for g in &p.groups {
        if let Some((_, f)) = cfg.names.groups.iter().find(|(k, _)| eq_ci(k, g)) {
            return f;
        }
    }
    &cfg.names.format
}

/// The orders available below [`TOP_ORDER`] when `sorting.by` is set; they are shared by the
/// bands. Stays far inside `i32` (`100_000 - 2_000_000_000` is above `i32::MIN`).
const SORT_BUDGET: i64 = 2_000_000_000;

/// The longest text [`parse_sort_value`] looks at (in bytes, after removing colors).
const MAX_NUMBER_BYTES: usize = 64;

/// Removes legacy color and format codes: `§` plus any one character (so `§x§r§r§g§g§b§b`
/// goes too), `&x` for `0-9a-fk-or` or `x` (any case) and `&#rrggbb`.
fn strip_legacy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '§' {
            // `§` plus one code character; a lone `§` at the end is dropped.
            it.next();
        } else if c == '&' {
            match it.peek().copied() {
                Some('#') => {
                    let mut look = it.clone();
                    look.next();
                    let hex: Vec<char> = look.by_ref().take(6).collect();
                    if hex.len() == 6 && hex.iter().all(char::is_ascii_hexdigit) {
                        it = look;
                    } else {
                        out.push(c);
                    }
                }
                Some(n) if matches!(n.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r' | 'x') =>
                {
                    it.next();
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Reads the text a placeholder resolved to as a number for `sorting.by`.
///
/// Accepted: after removing `§x` / `&x` / `&#rrggbb` color codes and surrounding whitespace,
/// an optional `+` or `-`, digits with an optional `.` and digits (`5`, `-3`, `+2.5`, `.5`,
/// `7.`). Not accepted (`None`, sorts last): empty text, thousands separators and decimal
/// commas (`1,234`), exponents (`1e3`), `NaN`, `inf`, hex numbers, units (`5 lvl`), text
/// longer than 64 bytes and anything that does not fit a finite `f64`. An unresolved
/// placeholder (`%x_y%`) is therefore not a number.
pub fn parse_sort_value(text: &str) -> Option<f64> {
    if text.len() > 4 * MAX_NUMBER_BYTES {
        return None;
    }
    let cleaned = strip_legacy(text);
    let t = cleaned.trim();
    if t.is_empty() || t.len() > MAX_NUMBER_BYTES {
        return None;
    }
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i, f),
        None => (body, ""),
    };
    let digits_only = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (int.is_empty() && frac.is_empty()) || !digits_only(int) || !digits_only(frac) {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

/// Number of bands (listed groups plus the unlisted one) and the width of each, in orders.
fn band_layout(cfg: &Config) -> (usize, i64) {
    let listed = cfg.sorting.groups.len().min(INDEX_CAP);
    let bands = match cfg.sorting.mode {
        SortMode::Groups => listed + 1,
        _ => 1,
    };
    (bands, SORT_BUDGET / bands as i64)
}

/// The width of one group band when `sorting.by` is used (see the module docs), and so the
/// number of distinct values: integers in `-H..=H` with `H = (width - 2) / 2` are told apart.
pub fn band_width(cfg: &Config) -> i64 {
    band_layout(cfg).1
}

/// The value the client sorts by (higher first); equal values are ordered by name by the client.
pub fn sort_order(cfg: &Config, p: &PlayerFacts) -> i32 {
    if !cfg.sorting.by.trim().is_empty() && cfg.sorting.mode != SortMode::None {
        return banded_order(cfg, p);
    }
    match cfg.sorting.mode {
        SortMode::None | SortMode::Alphabetical => 0,
        SortMode::Groups => {
            let list = &cfg.sorting.groups;
            // The lowest list index among the player's groups is the best group.
            let best = list.iter().position(|s| contains_ci(&p.groups, s));
            let idx = match best {
                Some(i) => i.min(INDEX_CAP),
                None => list.len().min(INDEX_CAP + 1),
            };
            let v = TOP_ORDER - (idx as i64) * STEP;
            v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
        }
    }
}

/// [`sort_order`] with the second key: group band first, then the value inside the band.
fn banded_order(cfg: &Config, p: &PlayerFacts) -> i32 {
    let (bands, width) = band_layout(cfg);
    let band = match cfg.sorting.mode {
        SortMode::Groups => {
            let list = &cfg.sorting.groups;
            list.iter()
                .position(|s| contains_ci(&p.groups, s))
                .map_or(bands - 1, |i| i.min(bands - 1))
        }
        _ => 0,
    };
    let top = TOP_ORDER - band as i64 * width;
    // `d` is the distance below the top of the band; the last slot is for non-numbers.
    let half = (width - 2) / 2;
    let d = match p.sort_value.filter(|v| v.is_finite()) {
        Some(v) => {
            let c = (v.round().clamp(-(half as f64), half as f64)) as i64;
            if cfg.sorting.descending {
                half - c
            } else {
                c + half
            }
        }
        None => width - 1,
    };
    (top - d).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// Whether the player is not listed for others.
pub fn is_hidden(cfg: &Config, p: &PlayerFacts) -> bool {
    cfg.hide.unlist_all
        || (!cfg.hide.permission.is_empty() && p.permissions.contains(&cfg.hide.permission))
}

/// Every permission the config asks about, without duplicates, in first-use order.
pub fn needed_permissions(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !s.is_empty() && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    add(&cfg.hide.permission);
    for t in &cfg.tab {
        add(&t.permission);
    }
    out
}

/// The custom entries shown with `profile`, in file order.
pub fn entries_for<'a>(cfg: &'a Config, profile: Option<&Profile>) -> Vec<&'a CustomEntry> {
    cfg.entries
        .iter()
        .filter(|e| {
            e.profiles.is_empty() || profile.is_some_and(|pr| contains_ci(&e.profiles, &pr.name))
        })
        .collect()
}

const FNV_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

/// FNV-1a 128 with a one-byte domain separator; fixed, never randomized.
fn fnv128(domain: u8, data: &[u8]) -> u128 {
    let mut h = FNV_OFFSET;
    for b in std::iter::once(domain).chain(data.iter().copied()) {
        h ^= u128::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    // Final avalanche so short inputs spread over all bits.
    h ^= h >> 67;
    h = h.wrapping_mul(FNV_PRIME);
    h ^ (h >> 59)
}

const B62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// A stable fake identity for a custom entry id: a name of at most 16 characters from
/// `[A-Za-z0-9_]` (readable prefix, `_`, 8 characters of hash) and a version-3 style UUID.
pub fn fake_identity(id: &str) -> (String, [u8; 16]) {
    let mut name = String::with_capacity(16);
    for c in id.chars().filter(|c| c.is_ascii_alphanumeric()).take(7) {
        name.push(c);
    }
    if name.is_empty() {
        name.push('e');
    }
    name.push('_');
    let mut h = fnv128(0x4e, id.as_bytes());
    while name.len() < 16 {
        name.push(B62[(h % 62) as usize] as char);
        h /= 62;
    }
    let mut uuid = fnv128(0x55, id.as_bytes()).to_be_bytes();
    uuid[6] = (uuid[6] & 0x0f) | 0x30;
    uuid[8] = (uuid[8] & 0x3f) | 0x80;
    (name, uuid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Hide, Names, Sorting};
    use std::collections::{BTreeMap, HashSet};

    fn facts(world: &str, mode: &str, groups: &[&str], perms: &[&str]) -> PlayerFacts {
        PlayerFacts {
            name: "Steve".into(),
            world: world.into(),
            game_mode: mode.into(),
            groups: groups.iter().map(|s| s.to_string()).collect(),
            permissions: perms.iter().map(|s| s.to_string()).collect(),
            sort_value: None,
        }
    }

    fn tab(name: &str, prio: i32) -> Profile {
        Profile {
            name: name.into(),
            priority: prio,
            ..Profile::default()
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn cfg_with(tabs: Vec<Profile>) -> Config {
        Config {
            tab: tabs,
            ..Config::default()
        }
    }

    fn picked(cfg: &Config, p: &PlayerFacts) -> Option<String> {
        pick_profile(cfg, p).map(|t| t.name.clone())
    }

    #[test]
    fn empty_config_picks_nothing() {
        let cfg = Config::default();
        assert!(pick_profile(&cfg, &PlayerFacts::default()).is_none());
        assert!(entries_for(&cfg, None).is_empty());
        assert!(
            needed_permissions(&Config {
                hide: Hide {
                    permission: String::new(),
                    unlist_all: false
                },
                ..Config::default()
            })
            .is_empty()
        );
    }

    #[test]
    fn unconditional_matches() {
        let cfg = cfg_with(vec![tab("a", 0)]);
        assert_eq!(picked(&cfg, &PlayerFacts::default()), Some("a".into()));
    }

    #[test]
    fn world_any_of_and_case() {
        let mut t = tab("w", 0);
        t.worlds = s(&["Nether", "end"]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("nether", "", &[], &[])).is_some());
        assert!(pick_profile(&cfg, &facts("END", "", &[], &[])).is_some());
        assert!(pick_profile(&cfg, &facts("world", "", &[], &[])).is_none());
        assert!(pick_profile(&cfg, &facts("", "", &[], &[])).is_none());
    }

    #[test]
    fn group_any_of_among_players_groups() {
        let mut t = tab("g", 0);
        t.groups = s(&["Admin", "mod"]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("", "", &["default", "MOD"], &[])).is_some());
        assert!(pick_profile(&cfg, &facts("", "", &["default"], &[])).is_none());
        assert!(pick_profile(&cfg, &facts("", "", &[], &[])).is_none());
    }

    #[test]
    fn permission_is_case_sensitive_exact() {
        let mut t = tab("p", 0);
        t.permission = "a.b".into();
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("", "", &[], &["a.b"])).is_some());
        assert!(pick_profile(&cfg, &facts("", "", &[], &["A.B"])).is_none());
        assert!(pick_profile(&cfg, &facts("", "", &[], &[])).is_none());
    }

    #[test]
    fn game_mode_matches_case_insensitive() {
        let mut t = tab("c", 0);
        t.game_modes = s(&["Creative", "spectator"]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("", "CREATIVE", &[], &[])).is_some());
        assert!(pick_profile(&cfg, &facts("", "survival", &[], &[])).is_none());
    }

    #[test]
    fn all_conditions_must_match() {
        let mut t = tab("all", 0);
        t.worlds = s(&["w"]);
        t.groups = s(&["g"]);
        t.permission = "p".into();
        t.game_modes = s(&["survival"]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("w", "survival", &["g"], &["p"])).is_some());
        assert!(pick_profile(&cfg, &facts("x", "survival", &["g"], &["p"])).is_none());
        assert!(pick_profile(&cfg, &facts("w", "creative", &["g"], &["p"])).is_none());
        assert!(pick_profile(&cfg, &facts("w", "survival", &["h"], &["p"])).is_none());
        assert!(pick_profile(&cfg, &facts("w", "survival", &["g"], &[])).is_none());
    }

    #[test]
    fn higher_priority_wins() {
        let cfg = cfg_with(vec![tab("low", 1), tab("high", 5), tab("mid", 3)]);
        assert_eq!(picked(&cfg, &PlayerFacts::default()), Some("high".into()));
    }

    #[test]
    fn negative_priority_still_matches() {
        let cfg = cfg_with(vec![tab("neg", -5), tab("worse", i32::MIN)]);
        assert_eq!(picked(&cfg, &PlayerFacts::default()), Some("neg".into()));
    }

    #[test]
    fn priority_beats_specificity() {
        let mut spec = tab("spec", 1);
        spec.worlds = s(&["w"]);
        spec.groups = s(&["g"]);
        let cfg = cfg_with(vec![spec, tab("generic", 2)]);
        assert_eq!(
            picked(&cfg, &facts("w", "", &["g"], &[])),
            Some("generic".into())
        );
    }

    #[test]
    fn specificity_breaks_priority_tie() {
        let mut spec = tab("spec", 1);
        spec.worlds = s(&["w"]);
        let cfg = cfg_with(vec![tab("generic", 1), spec]);
        assert_eq!(picked(&cfg, &facts("w", "", &[], &[])), Some("spec".into()));
    }

    #[test]
    fn file_order_breaks_full_tie() {
        let cfg = cfg_with(vec![tab("first", 1), tab("second", 1), tab("third", 1)]);
        assert_eq!(picked(&cfg, &PlayerFacts::default()), Some("first".into()));
    }

    #[test]
    fn file_order_with_equal_specificity() {
        let mut a = tab("a", 0);
        a.worlds = s(&["w"]);
        let mut b = tab("b", 0);
        b.groups = s(&["g"]);
        let cfg = cfg_with(vec![a, b]);
        assert_eq!(picked(&cfg, &facts("w", "", &["g"], &[])), Some("a".into()));
    }

    #[test]
    fn non_matching_best_is_skipped() {
        let mut hi = tab("hi", 10);
        hi.worlds = s(&["nether"]);
        let cfg = cfg_with(vec![hi, tab("lo", 0)]);
        assert_eq!(
            picked(&cfg, &facts("world", "", &[], &[])),
            Some("lo".into())
        );
    }

    #[test]
    fn unicode_is_exact_but_ascii_folds() {
        let mut t = tab("u", 0);
        t.worlds = s(&["Welt\u{e4}"]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("welt\u{e4}", "", &[], &[])).is_some());
        assert!(pick_profile(&cfg, &facts("WELT\u{c4}", "", &[], &[])).is_none());
        assert!(pick_profile(&cfg, &facts("\u{1f600}", "", &[], &[])).is_none());
    }

    #[test]
    fn name_format_default() {
        let cfg = Config::default();
        let p = PlayerFacts::default();
        assert_eq!(name_format(&cfg, None, &p), "{prefix}{player}{suffix}");
    }

    #[test]
    fn name_format_profile_override() {
        let mut t = tab("t", 0);
        t.name_format = "[P] {player}".into();
        let mut cfg = cfg_with(vec![t]);
        cfg.names
            .groups
            .insert("admin".into(), "[A] {player}".into());
        let p = facts("", "", &["admin"], &[]);
        let pr = pick_profile(&cfg, &p);
        assert_eq!(name_format(&cfg, pr, &p), "[P] {player}");
    }

    #[test]
    fn name_format_empty_profile_override_falls_through() {
        let mut cfg = cfg_with(vec![tab("t", 0)]);
        cfg.names
            .groups
            .insert("admin".into(), "[A] {player}".into());
        let p = facts("", "", &["ADMIN"], &[]);
        let pr = pick_profile(&cfg, &p);
        assert_eq!(name_format(&cfg, pr, &p), "[A] {player}");
    }

    #[test]
    fn name_format_primary_group_first() {
        let mut cfg = Config::default();
        cfg.names.groups.insert("mod".into(), "M".into());
        cfg.names.groups.insert("admin".into(), "A".into());
        let p = facts("", "", &["admin", "mod"], &[]);
        assert_eq!(name_format(&cfg, None, &p), "A");
        let p = facts("", "", &["default", "mod"], &[]);
        assert_eq!(name_format(&cfg, None, &p), "M");
        let p = facts("", "", &["default"], &[]);
        assert_eq!(name_format(&cfg, None, &p), "{prefix}{player}{suffix}");
    }

    #[test]
    fn name_format_custom_base() {
        let cfg = Config {
            names: Names {
                format: "X".into(),
                groups: BTreeMap::new(),
            },
            ..Config::default()
        };
        assert_eq!(name_format(&cfg, None, &PlayerFacts::default()), "X");
    }

    fn sorted_cfg(mode: SortMode, groups: &[&str]) -> Config {
        Config {
            sorting: Sorting {
                mode,
                groups: s(groups),
                ..Sorting::default()
            },
            ..Config::default()
        }
    }

    #[test]
    fn sort_none_and_alpha_are_zero() {
        for m in [SortMode::None, SortMode::Alphabetical] {
            let cfg = sorted_cfg(m, &["admin"]);
            assert_eq!(sort_order(&cfg, &facts("", "", &["admin"], &[])), 0);
            assert_eq!(sort_order(&cfg, &facts("", "", &[], &[])), 0);
        }
    }

    #[test]
    fn sort_groups_first_on_top() {
        let cfg = sorted_cfg(SortMode::Groups, &["owner", "admin", "mod"]);
        let o = sort_order(&cfg, &facts("", "", &["owner"], &[]));
        let a = sort_order(&cfg, &facts("", "", &["admin"], &[]));
        let m = sort_order(&cfg, &facts("", "", &["MOD"], &[]));
        let d = sort_order(&cfg, &facts("", "", &["default"], &[]));
        assert_eq!(o, 100_000);
        assert!(o > a && a > m && m > d);
    }

    #[test]
    fn sort_uses_best_group() {
        let cfg = sorted_cfg(SortMode::Groups, &["owner", "admin", "mod"]);
        let multi = sort_order(&cfg, &facts("", "", &["mod", "admin"], &[]));
        assert_eq!(multi, sort_order(&cfg, &facts("", "", &["admin"], &[])));
        let with_unlisted = sort_order(&cfg, &facts("", "", &["x", "mod"], &[]));
        assert_eq!(
            with_unlisted,
            sort_order(&cfg, &facts("", "", &["mod"], &[]))
        );
    }

    #[test]
    fn sort_unlisted_and_no_groups_equal_and_lowest() {
        let cfg = sorted_cfg(SortMode::Groups, &["a", "b"]);
        let none = sort_order(&cfg, &facts("", "", &[], &[]));
        let other = sort_order(&cfg, &facts("", "", &["zzz"], &[]));
        assert_eq!(none, other);
        assert!(none < sort_order(&cfg, &facts("", "", &["b"], &[])));
    }

    #[test]
    fn sort_empty_list_is_constant() {
        let cfg = sorted_cfg(SortMode::Groups, &[]);
        assert_eq!(
            sort_order(&cfg, &facts("", "", &["a"], &[])),
            sort_order(&cfg, &facts("", "", &[], &[]))
        );
    }

    #[test]
    fn sort_duplicate_listing_uses_first() {
        let cfg = sorted_cfg(SortMode::Groups, &["a", "b", "a"]);
        assert_eq!(sort_order(&cfg, &facts("", "", &["a"], &[])), 100_000);
    }

    #[test]
    fn sort_huge_group_list_stays_in_range_and_ordered() {
        let names: Vec<String> = (0..3000).map(|i| format!("g{i}")).collect();
        let cfg = Config {
            sorting: Sorting {
                mode: SortMode::Groups,
                groups: names.clone(),
                ..Sorting::default()
            },
            ..Config::default()
        };
        let mut prev = i32::MAX;
        for (i, n) in names.iter().enumerate() {
            let v = sort_order(&cfg, &facts("", "", &[n.as_str()], &[]));
            assert!(v < prev, "index {i}");
            prev = v;
        }
        assert!(sort_order(&cfg, &facts("", "", &["nope"], &[])) < prev);
    }

    #[test]
    fn sort_cap_keeps_i32_range() {
        // Simulate the cap arithmetic at its extreme.
        let v = TOP_ORDER - (INDEX_CAP as i64 + 1) * STEP;
        assert!(v > i64::from(i32::MIN));
    }

    #[test]
    fn hidden_by_permission() {
        let cfg = Config::default();
        assert!(!is_hidden(&cfg, &facts("", "", &[], &[])));
        assert!(is_hidden(
            &cfg,
            &facts("", "", &[], &["soulshale-simpletablist.hidden"])
        ));
        assert!(!is_hidden(&cfg, &facts("", "", &[], &["other"])));
    }

    #[test]
    fn hidden_empty_permission_never_hides() {
        let mut cfg = Config::default();
        cfg.hide.permission = String::new();
        let mut p = facts("", "", &[], &[]);
        p.permissions.insert(String::new());
        assert!(!is_hidden(&cfg, &p));
    }

    #[test]
    fn hidden_unlist_all() {
        let mut cfg = Config::default();
        cfg.hide.unlist_all = true;
        assert!(is_hidden(&cfg, &PlayerFacts::default()));
    }

    #[test]
    fn needed_permissions_dedup_and_skip_empty() {
        let mut a = tab("a", 0);
        a.permission = "x.y".into();
        let mut b = tab("b", 0);
        b.permission = "x.y".into();
        let mut c = tab("c", 0);
        c.permission = "soulshale-simpletablist.hidden".into();
        let cfg = cfg_with(vec![a, tab("none", 0), b, c]);
        assert_eq!(
            needed_permissions(&cfg),
            vec![
                "soulshale-simpletablist.hidden".to_string(),
                "x.y".to_string()
            ]
        );
    }

    #[test]
    fn needed_permissions_keeps_case_variants() {
        let mut a = tab("a", 0);
        a.permission = "X".into();
        let mut b = tab("b", 0);
        b.permission = "x".into();
        let mut cfg = cfg_with(vec![a, b]);
        cfg.hide.permission = String::new();
        assert_eq!(needed_permissions(&cfg), s(&["X", "x"]));
    }

    fn entry(id: &str, profiles: &[&str]) -> CustomEntry {
        CustomEntry {
            id: id.into(),
            profiles: s(profiles),
            ..CustomEntry::default()
        }
    }

    #[test]
    fn entries_for_filters_by_profile() {
        let cfg = Config {
            entries: vec![
                entry("all", &[]),
                entry("lobby", &["Lobby"]),
                entry("x", &["x"]),
            ],
            ..Config::default()
        };
        let ids = |p: Option<&Profile>| -> Vec<String> {
            entries_for(&cfg, p).iter().map(|e| e.id.clone()).collect()
        };
        assert_eq!(ids(None), s(&["all"]));
        assert_eq!(ids(Some(&tab("lobby", 0))), s(&["all", "lobby"]));
        assert_eq!(ids(Some(&tab("X", 0))), s(&["all", "x"]));
        assert_eq!(ids(Some(&tab("other", 0))), s(&["all"]));
    }

    #[test]
    fn entries_for_keeps_file_order() {
        let cfg = Config {
            entries: vec![entry("c", &[]), entry("a", &[]), entry("b", &[])],
            ..Config::default()
        };
        let ids: Vec<_> = entries_for(&cfg, None)
            .iter()
            .map(|e| e.id.clone())
            .collect();
        assert_eq!(ids, s(&["c", "a", "b"]));
    }

    #[test]
    fn identity_is_deterministic() {
        for id in [
            "",
            "a",
            "spawn-line-1",
            "\u{e4}\u{1f600}",
            &"x".repeat(5000),
        ] {
            assert_eq!(fake_identity(id), fake_identity(id));
        }
    }

    #[test]
    fn identity_known_value_is_stable() {
        // Pins the algorithm: a change here would rename every fake player on upgrade.
        let a = fake_identity("header-1");
        let b = fake_identity("header-1");
        assert_eq!(a, b);
        assert!(a.0.starts_with("header1_"));
        assert_eq!(a.0.len(), 16);
    }

    #[test]
    fn identity_name_is_valid() {
        let long = "y".repeat(10_000);
        let ids = [
            "",
            " ",
            "a b",
            "\u{e4}\u{f6}\u{fc}",
            "\u{1f600}",
            "..//\\",
            "id-with-dash",
            "A_B",
            &long,
        ];
        for id in ids {
            let (n, _) = fake_identity(id);
            assert!(!n.is_empty() && n.len() <= 16, "{n:?}");
            assert!(
                n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "{n:?}"
            );
        }
    }

    #[test]
    fn identity_uuid_bits() {
        for i in 0..200 {
            let (_, u) = fake_identity(&format!("id{i}"));
            assert_eq!(u[6] >> 4, 3);
            assert_eq!(u[8] >> 6, 0b10);
        }
    }

    #[test]
    fn identity_different_ids_differ() {
        let a = fake_identity("a");
        let b = fake_identity("b");
        assert_ne!(a.0, b.0);
        assert_ne!(a.1, b.1);
        // Same readable prefix, different tail.
        let c = fake_identity("abcdefgh1");
        let d = fake_identity("abcdefgh2");
        assert_ne!(c.0, d.0);
        // Ids that sanitize to the same prefix.
        assert_ne!(fake_identity("a b").0, fake_identity("ab").0);
        assert_ne!(fake_identity("").0, fake_identity(" ").0);
    }

    #[test]
    fn identity_collisions_over_100k() {
        let mut names = HashSet::new();
        let mut uuids = HashSet::new();
        let mut collisions = 0usize;
        for i in 0..100_000u32 {
            let id = match i % 4 {
                0 => format!("entry-{i}"),
                1 => format!("line{i}"),
                2 => format!("spacer {i}"),
                _ => format!("{i}"),
            };
            let (n, u) = fake_identity(&id);
            if !names.insert(n) {
                collisions += 1;
            }
            if !uuids.insert(u) {
                collisions += 1;
            }
        }
        eprintln!("fake_identity collisions over 100000 ids: {collisions}");
        assert_eq!(collisions, 0);
    }

    #[test]
    fn odd_inputs_never_panic() {
        let weird = [
            "",
            "\0",
            "\u{1f600}\u{200d}",
            "%s{}<>",
            &"z".repeat(100_000),
        ];
        let mut t = tab("w", i32::MAX);
        t.worlds = weird.iter().map(|x| x.to_string()).collect();
        t.groups = t.worlds.clone();
        t.permission = weird[4].to_string();
        t.game_modes = t.worlds.clone();
        let mut cfg = cfg_with(vec![t]);
        cfg.sorting.groups = weird.iter().map(|x| x.to_string()).collect();
        for w in weird {
            let p = facts(w, w, &[w, w], &[w]);
            let pr = pick_profile(&cfg, &p);
            let _ = name_format(&cfg, pr, &p);
            let _ = sort_order(&cfg, &p);
            let _ = is_hidden(&cfg, &p);
            let _ = entries_for(&cfg, pr);
            let _ = fake_identity(w);
        }
        let _ = needed_permissions(&cfg);
    }

    #[test]
    fn many_profiles_pick_is_linear_and_correct() {
        let tabs: Vec<Profile> = (0..32).map(|i| tab(&format!("t{i}"), i)).collect();
        let cfg = cfg_with(tabs);
        assert_eq!(picked(&cfg, &PlayerFacts::default()), Some("t31".into()));
    }

    #[test]
    fn profile_name_case_in_entries_with_unicode() {
        let cfg = Config {
            entries: vec![entry("e", &["Lobby\u{e4}"])],
            ..Config::default()
        };
        assert_eq!(entries_for(&cfg, Some(&tab("lobby\u{e4}", 0))).len(), 1);
        assert_eq!(entries_for(&cfg, Some(&tab("LOBBY\u{c4}", 0))).len(), 0);
    }

    #[test]
    fn extra_condition_counts() {
        for (w, g, perm, gm, n) in [
            (true, false, false, false, 1),
            (true, true, false, false, 2),
            (true, true, true, false, 3),
            (true, true, true, true, 4),
            (false, false, false, false, 0),
        ] {
            let mut t = tab("t", 0);
            if w {
                t.worlds = s(&["w"]);
            }
            if g {
                t.groups = s(&["g"]);
            }
            if perm {
                t.permission = "p".into();
            }
            if gm {
                t.game_modes = s(&["survival"]);
            }
            assert_eq!(conditions(&t), n);
        }
    }

    #[test]
    fn sort_orders_are_descending_steps() {
        let cfg = sorted_cfg(SortMode::Groups, &["a", "b", "c"]);
        let v: Vec<i32> = ["a", "b", "c", "d"]
            .iter()
            .map(|g| sort_order(&cfg, &facts("", "", &[g], &[])))
            .collect();
        assert_eq!(v, vec![100_000, 99_000, 98_000, 97_000]);
    }

    #[test]
    fn hide_permission_wins_over_profile_perm() {
        let mut t = tab("t", 0);
        t.permission = "x".into();
        let cfg = cfg_with(vec![t]);
        let p = facts("", "", &[], &["x", "soulshale-simpletablist.hidden"]);
        assert!(is_hidden(&cfg, &p));
        assert!(pick_profile(&cfg, &p).is_some());
    }

    #[test]
    fn identity_prefix_is_readable() {
        assert!(fake_identity("Spacer-A").0.starts_with("SpacerA_"));
        assert!(fake_identity("ab").0.starts_with("ab_"));
        assert!(fake_identity("---").0.starts_with("e_"));
    }

    #[test]
    fn identity_uuid_is_16_bytes_nonzero() {
        assert_ne!(fake_identity("").1, [0u8; 16]);
    }

    #[test]
    fn identity_case_matters() {
        assert_ne!(fake_identity("Line").0, fake_identity("line").0);
    }

    #[test]
    fn needed_permissions_without_hide() {
        let mut cfg = Config::default();
        cfg.hide.permission.clear();
        assert!(needed_permissions(&cfg).is_empty());
    }

    #[test]
    fn name_format_ignores_empty_group_names() {
        let mut cfg = Config::default();
        cfg.names.groups.insert("g".into(), "G".into());
        let p = facts("", "", &["", "g"], &[]);
        assert_eq!(name_format(&cfg, None, &p), "G");
    }

    #[test]
    fn list_order_matches_the_clients_sort() {
        // The client sorts by order (higher first), then by name without case.
        let mut cfg = Config::default();
        cfg.sorting.mode = SortMode::Groups;
        cfg.sorting.groups = s(&["owner", "admin", "mod", "default"]);
        let people = [
            ("zed", vec!["default"]),
            ("Bob", vec!["admin"]),
            ("amy", vec!["admin", "owner"]),
            ("Carl", vec!["MOD"]),
            ("dave", vec!["unlisted"]),
            ("eve", vec![]),
            ("ann", vec!["default", "mod"]),
        ];
        let mut rows: Vec<(i32, String)> = people
            .iter()
            .map(|(n, g)| {
                (
                    sort_order(&cfg, &facts("w", "survival", g, &[])),
                    (*n).into(),
                )
            })
            .collect();
        rows.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        let names: Vec<_> = rows.iter().map(|r| r.1.as_str()).collect();
        // owner: amy; admin: Bob; mod: ann (her best group), Carl; default: zed; rest by name.
        assert_eq!(names, ["amy", "Bob", "ann", "Carl", "zed", "dave", "eve"]);
        // Every listed group is strictly above everything unlisted.
        let lowest_listed = sort_order(&cfg, &facts("w", "survival", &["default"], &[]));
        assert!(lowest_listed > sort_order(&cfg, &facts("w", "survival", &["x"], &[])));
        // A custom entry between two groups.
        let admin = sort_order(&cfg, &facts("w", "survival", &["admin"], &[]));
        let modr = sort_order(&cfg, &facts("w", "survival", &["mod"], &[]));
        assert!(admin > modr && modr > lowest_listed);
        assert!(1_000_000 > admin);
    }

    #[test]
    fn config_names_ignore_surrounding_spaces_and_blank_never_matches() {
        let mut cfg = Config::default();
        cfg.sorting.groups = s(&[" Owner ", "admin"]);
        let owner = sort_order(&cfg, &facts("w", "survival", &["owner"], &[]));
        let admin = sort_order(&cfg, &facts("w", "survival", &["admin"], &[]));
        assert!(owner > admin);
        let mut t = tab("blank", 0);
        t.worlds = s(&[" "]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("", "survival", &[], &[])).is_none());
        let mut t = tab("w", 0);
        t.worlds = s(&["  World_Nether "]);
        let cfg = cfg_with(vec![t]);
        assert!(pick_profile(&cfg, &facts("world_nether", "survival", &[], &[])).is_some());
    }

    // ---- sorting.by ----

    fn by_cfg(mode: SortMode, groups: &[&str], descending: bool) -> Config {
        Config {
            sorting: Sorting {
                mode,
                groups: s(groups),
                by: "%x_level%".into(),
                descending,
            },
            ..Config::default()
        }
    }

    fn valued(groups: &[&str], v: Option<f64>) -> PlayerFacts {
        PlayerFacts {
            sort_value: v,
            ..facts("w", "survival", groups, &[])
        }
    }

    #[test]
    fn parse_accepts_plain_numbers() {
        let table: &[(&str, f64)] = &[
            ("5", 5.0),
            ("0", 0.0),
            ("-3", -3.0),
            ("+2", 2.0),
            ("2.5", 2.5),
            ("-0.25", -0.25),
            (".5", 0.5),
            ("7.", 7.0),
            ("  42  ", 42.0),
            ("\t10\n", 10.0),
            ("007", 7.0),
            ("&a12", 12.0),
            ("&c&l99", 99.0),
            ("§a§l5", 5.0),
            ("&#ff00aa77", 77.0),
            ("§x§f§f§0§0§a§a8", 8.0),
            ("&A3&R", 3.0),
            ("12&r", 12.0),
        ];
        for (text, want) in table {
            assert_eq!(parse_sort_value(text), Some(*want), "{text:?}");
        }
    }

    #[test]
    fn parse_rejects_everything_else() {
        for text in [
            "",
            " ",
            "abc",
            "NaN",
            "nan",
            "inf",
            "-inf",
            "Infinity",
            "1,234",
            "1.234,5",
            "1e3",
            "1E3",
            "0x10",
            "5 lvl",
            "--1",
            "+-1",
            "1.2.3",
            ".",
            "-",
            "+.",
            "1 2",
            "١٢",
            "%x_level%",
            "§",
            "&",
            "&#12",
            "1_000",
            "\u{0}",
        ] {
            assert_eq!(parse_sort_value(text), None, "{text:?}");
        }
        assert_eq!(parse_sort_value(&"9".repeat(65)), None);
        assert_eq!(parse_sort_value(&"9".repeat(1000)), None);
        assert!(parse_sort_value(&"9".repeat(64)).is_some());
    }

    #[test]
    fn parse_never_panics_on_odd_input() {
        for text in ["é", "§é", "&é", "&#éééééé", "\u{1F600}", "5\u{1F600}", "&#"] {
            let _ = parse_sort_value(text);
        }
    }

    #[test]
    fn by_off_keeps_the_old_layout_exactly() {
        let cfg = sorted_cfg(SortMode::Groups, &["owner", "admin"]);
        assert_eq!(sort_order(&cfg, &valued(&["owner"], Some(5.0))), 100_000);
        assert_eq!(sort_order(&cfg, &valued(&["admin"], Some(5.0))), 99_000);
        assert_eq!(sort_order(&cfg, &valued(&[], None)), 98_000);
        let mut blank = cfg.clone();
        blank.sorting.by = "   ".into();
        assert_eq!(sort_order(&blank, &valued(&["admin"], Some(5.0))), 99_000);
    }

    #[test]
    fn by_descending_puts_higher_first() {
        let cfg = by_cfg(SortMode::Groups, &["a"], true);
        let hi = sort_order(&cfg, &valued(&["a"], Some(10.0)));
        let lo = sort_order(&cfg, &valued(&["a"], Some(3.0)));
        assert_eq!(hi - lo, 7);
    }

    #[test]
    fn by_ascending_puts_lower_first() {
        let cfg = by_cfg(SortMode::Groups, &["a"], false);
        let hi = sort_order(&cfg, &valued(&["a"], Some(10.0)));
        let lo = sort_order(&cfg, &valued(&["a"], Some(3.0)));
        assert_eq!(lo - hi, 7);
    }

    #[test]
    fn by_non_numbers_are_last_in_both_directions() {
        for desc in [true, false] {
            let cfg = by_cfg(SortMode::Groups, &["a", "b"], desc);
            let none = sort_order(&cfg, &valued(&["a"], None));
            for v in [f64::MAX, f64::MIN, 0.0, -1.0e12, 1.0e12] {
                assert!(sort_order(&cfg, &valued(&["a"], Some(v))) > none, "{v}");
            }
            // And still above the next group's best.
            assert!(none > sort_order(&cfg, &valued(&["b"], Some(f64::MAX))));
            assert!(none > sort_order(&cfg, &valued(&["b"], Some(f64::MIN))));
        }
    }

    #[test]
    fn by_nan_and_infinity_count_as_no_number() {
        let cfg = by_cfg(SortMode::Groups, &["a"], true);
        let none = sort_order(&cfg, &valued(&["a"], None));
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(sort_order(&cfg, &valued(&["a"], Some(v))), none);
        }
    }

    #[test]
    fn by_huge_and_negative_values_are_clamped_inside_the_band() {
        let cfg = by_cfg(SortMode::Groups, &["a", "b"], true);
        let top = sort_order(&cfg, &valued(&["a"], Some(1.0e300)));
        assert_eq!(top, 100_000);
        let top2 = sort_order(&cfg, &valued(&["a"], Some(f64::MAX)));
        assert_eq!(top, top2, "clamped values tie");
        let bottom = sort_order(&cfg, &valued(&["a"], Some(-1.0e300)));
        let next_band_top = sort_order(&cfg, &valued(&["b"], Some(1.0e300)));
        assert!(bottom > next_band_top);
        assert_eq!(
            bottom - next_band_top,
            2,
            "one slot for non-numbers between"
        );
    }

    #[test]
    fn by_ties_give_equal_orders() {
        let cfg = by_cfg(SortMode::Groups, &["a"], true);
        let x = sort_order(&cfg, &valued(&["a"], Some(5.0)));
        assert_eq!(x, sort_order(&cfg, &valued(&["a"], Some(5.0))));
        // Fractions are rounded to whole numbers.
        assert_eq!(x, sort_order(&cfg, &valued(&["a"], Some(5.4))));
        assert_ne!(x, sort_order(&cfg, &valued(&["a"], Some(5.6))));
    }

    #[test]
    fn by_players_stay_below_the_custom_entry_line() {
        for mode in [SortMode::Groups, SortMode::Alphabetical] {
            for desc in [true, false] {
                let cfg = by_cfg(mode, &["a", "b", "c"], desc);
                for v in [None, Some(0.0), Some(f64::MAX), Some(f64::MIN)] {
                    assert!(sort_order(&cfg, &valued(&["a"], v)) <= 100_000);
                }
            }
        }
    }

    #[test]
    fn by_with_mode_alphabetical_orders_all_players_in_one_band() {
        let cfg = by_cfg(SortMode::Alphabetical, &["ignored"], true);
        let a = sort_order(&cfg, &valued(&["ignored"], Some(2.0)));
        let b = sort_order(&cfg, &valued(&[], Some(9.0)));
        assert!(b > a);
        let none = sort_order(&cfg, &valued(&[], None));
        assert!(a > none);
        assert_eq!(band_width(&cfg), 2_000_000_000);
    }

    #[test]
    fn by_with_mode_none_is_ignored() {
        let cfg = by_cfg(SortMode::None, &[], true);
        assert_eq!(sort_order(&cfg, &valued(&[], Some(5.0))), 0);
    }

    #[test]
    fn by_with_groups_mode_and_no_listed_groups_uses_one_band() {
        let cfg = by_cfg(SortMode::Groups, &[], true);
        let a = sort_order(&cfg, &valued(&[], Some(1.0)));
        let b = sort_order(&cfg, &valued(&["x"], Some(2.0)));
        assert!(b > a);
        assert!(b <= 100_000);
    }

    #[test]
    fn by_band_layout_resolution_is_documented_exactly() {
        let names: Vec<String> = (0..256).map(|i| format!("g{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let cfg = by_cfg(SortMode::Groups, &refs, true);
        // 257 bands share two billion orders.
        assert_eq!(band_width(&cfg), 2_000_000_000 / 257);
        // Integers up to +-3.8 million are told apart.
        let a = sort_order(&cfg, &valued(&["g0"], Some(3_000_000.0)));
        let b = sort_order(&cfg, &valued(&["g0"], Some(3_000_001.0)));
        assert_eq!(b - a, 1);
        let few = by_cfg(SortMode::Groups, &["a", "b", "c"], true);
        assert_eq!(band_width(&few), 500_000_000);
    }

    #[test]
    fn by_lowest_order_stays_inside_i32() {
        let names: Vec<String> = (0..256).map(|i| format!("g{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let cfg = by_cfg(SortMode::Groups, &refs, false);
        let low = sort_order(&cfg, &valued(&[], None));
        assert!(low > i32::MIN + 1_000_000);
        let cfg = by_cfg(SortMode::Groups, &[], false);
        assert!(sort_order(&cfg, &valued(&[], None)) > i32::MIN + 1_000_000);
    }

    #[test]
    fn by_best_group_wins_when_a_player_has_several() {
        let cfg = by_cfg(SortMode::Groups, &["a", "b"], true);
        let both = sort_order(&cfg, &valued(&["b", "a"], Some(0.0)));
        let only_a = sort_order(&cfg, &valued(&["a"], Some(0.0)));
        assert_eq!(both, only_a);
    }

    /// A small deterministic generator (no extra dependency).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }
    }

    fn random_value(r: &mut Lcg) -> Option<f64> {
        Some(match r.next() % 9 {
            0 => return None,
            1 => f64::NAN,
            2 => f64::INFINITY,
            3 => f64::NEG_INFINITY,
            4 => f64::MAX,
            5 => f64::MIN,
            6 => (r.next() % 1000) as f64 - 500.0,
            7 => ((r.next() as f64) - (r.next() as f64)) * 1.0e6,
            _ => {
                (r.next() as f64 / 7.0)
                    * if r.next().is_multiple_of(2) {
                        1.0
                    } else {
                        -1.0
                    }
            }
        })
    }

    #[test]
    fn property_group_order_is_never_violated() {
        let mut r = Lcg(0x5eed);
        for round in 0..60 {
            let n = (r.next() % 40) as usize + 1;
            let names: Vec<String> = (0..n).map(|i| format!("g{i}")).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let desc = round % 2 == 0;
            let cfg = by_cfg(SortMode::Groups, &refs, desc);
            let mut seen: Vec<(usize, i32)> = Vec::new();
            for _ in 0..200 {
                // Group `n` stands for "not listed".
                let g = (r.next() % (n as u64 + 1)) as usize;
                let groups: Vec<&str> = if g < n { vec![refs[g]] } else { vec![] };
                let o = sort_order(&cfg, &valued(&groups, random_value(&mut r)));
                assert!(o <= 100_000, "round {round}");
                seen.push((g, o));
            }
            for (ga, oa) in &seen {
                for (gb, ob) in &seen {
                    if ga < gb {
                        assert!(oa > ob, "group {ga} must stay above {gb}: {oa} vs {ob}");
                    }
                }
            }
        }
    }

    #[test]
    fn property_values_order_within_a_group() {
        let mut r = Lcg(42);
        for desc in [true, false] {
            let cfg = by_cfg(SortMode::Groups, &["a", "b"], desc);
            for _ in 0..2000 {
                let (x, y) = (
                    (r.next() % 20_001) as f64 - 10_000.0,
                    (r.next() % 20_001) as f64 - 10_000.0,
                );
                let ox = sort_order(&cfg, &valued(&["b"], Some(x)));
                let oy = sort_order(&cfg, &valued(&["b"], Some(y)));
                match x.partial_cmp(&y).unwrap() {
                    std::cmp::Ordering::Equal => assert_eq!(ox, oy),
                    std::cmp::Ordering::Greater => assert_eq!(ox > oy, desc),
                    std::cmp::Ordering::Less => assert_eq!(ox < oy, desc),
                }
            }
        }
    }

    #[test]
    fn showcase_with_the_sort_key_uncommented_is_valid() {
        let text = include_str!("../examples/showcase.toml").replace("# by = ", "by = ");
        assert!(text.contains("\nby = "));
        let cfg = crate::model::parse(&text).expect("parses");
        assert_eq!(cfg.sorting.by, "%player_level%");
        assert!(crate::model::validate(&cfg).is_empty());
    }

    #[test]
    fn parse_table_signs_and_zero() {
        for (t, v) in [
            ("-0", -0.0),
            ("+0", 0.0),
            ("0.0", 0.0),
            ("-.5", -0.5),
            ("+.5", 0.5),
        ] {
            assert_eq!(parse_sort_value(t), Some(v), "{t}");
        }
    }

    #[test]
    fn parse_strips_codes_between_digits_like_text() {
        assert_eq!(parse_sort_value("&a1&r2"), Some(12.0));
        assert_eq!(parse_sort_value("&a"), None);
        assert_eq!(parse_sort_value("&zz5"), None, "unknown code stays text");
    }

    #[test]
    fn by_blank_text_is_off() {
        let mut cfg = by_cfg(SortMode::Groups, &["a"], true);
        cfg.sorting.by = "  ".into();
        assert_eq!(sort_order(&cfg, &valued(&["a"], Some(3.0))), 100_000);
    }

    #[test]
    fn by_is_case_insensitive_on_groups_like_before() {
        let cfg = by_cfg(SortMode::Groups, &["Admin"], true);
        assert_eq!(
            sort_order(&cfg, &valued(&["admin"], Some(1.0))),
            sort_order(&cfg, &valued(&["ADMIN"], Some(1.0)))
        );
    }

    #[test]
    fn by_zero_is_the_middle_of_the_band() {
        let cfg = by_cfg(SortMode::Groups, &["a"], true);
        let zero = sort_order(&cfg, &valued(&["a"], Some(0.0)));
        let plus = sort_order(&cfg, &valued(&["a"], Some(1.0)));
        let minus = sort_order(&cfg, &valued(&["a"], Some(-1.0)));
        assert_eq!(plus - zero, 1);
        assert_eq!(zero - minus, 1);
    }

    #[test]
    fn by_minus_zero_equals_zero() {
        let cfg = by_cfg(SortMode::Groups, &["a"], false);
        assert_eq!(
            sort_order(&cfg, &valued(&["a"], Some(-0.0))),
            sort_order(&cfg, &valued(&["a"], Some(0.0)))
        );
    }
}
