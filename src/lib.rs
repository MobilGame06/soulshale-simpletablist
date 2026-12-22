//! Soulshale Simple Tablist: a custom, animated tab list.
//!
//! Pure logic (no server needed, unit tested): [`markup`], [`anim`], [`model`] (the config),
//! [`select`] (which tab a player sees, names, order) and [`template`] (the text pipeline).
//! The host layer (wired last) reads facts about players, renders and sends.

#![forbid(unsafe_code)]

pub mod anim;
pub mod control;
pub mod markup;
pub mod model;
pub mod select;
pub mod template;

#[cfg(test)]
mod examples_tests {
    use crate::model::{parse, validate};

    const PRESETS: &[(&str, &str)] = &[
        ("modern", include_str!("../examples/modern.toml")),
        ("minimal", include_str!("../examples/minimal.toml")),
        ("survival", include_str!("../examples/survival.toml")),
        ("lobby", include_str!("../examples/lobby.toml")),
        ("staff", include_str!("../examples/staff.toml")),
        ("german", include_str!("../examples/german.toml")),
    ];

    #[test]
    fn every_preset_parses_without_errors_or_warnings() {
        for (name, text) in PRESETS {
            let cfg = parse(text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let warnings = validate(&cfg);
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
        }
    }
}
