//! Soulshale Simple Tablist: a custom, animated tab list.
//!
//! Pure logic (no server needed, unit tested): [`markup`], [`anim`], [`model`] (the config),
//! [`select`] (which tab a player sees, names, order) and [`template`] (the text pipeline).
//!
//! The host layer wires it to the plugin SDK:
//!
//! * [`state`]: the shared state ([`state::Core`]) and the plugin type [`state::Tab`];
//! * [`facts`]: reads players and the server (`Source`), the facts the templates use;
//! * [`sender`]: the render pass with its diff caches, and the real `Sink`;
//! * [`lifecycle`]: config loading, events, the one global task, reload.

#![forbid(unsafe_code)]

pub mod anim;
pub mod commands;
pub mod control;
pub mod facts;
pub mod lang;
pub mod lifecycle;
pub mod markup;
pub mod model;
pub mod select;
pub mod sender;
pub mod state;
pub mod template;

use soulshale_plugin::prelude::*;
use soulshale_plugin::{Concurrent, ConcurrentPlugin};

use crate::state::Tab;

impl ConcurrentPlugin for Tab {
    fn load(load: &mut Load<Self, Concurrent>) -> Result<Self> {
        // Writes the default file when it does not exist yet.
        load.config(model::DEFAULT_CONFIG)?;
        let text = lifecycle::read_config_text();
        let (config, messages) = lifecycle::config_or_default(text.as_deref());
        for message in &messages {
            soulshale_plugin::warn!("{message}");
        }
        let tab = Tab::new(config);
        lifecycle::register(load, &tab.core)?;
        commands::register(load)?;
        Ok(tab)
    }

    fn enable(&self, _ctx: &Ctx<'_>) -> Result<()> {
        lifecycle::enable(&self.core)
    }

    fn disable(&self, _ctx: &Ctx<'_>) -> Result<()> {
        lifecycle::disable(&self.core);
        Ok(())
    }
}

soulshale_plugin::export_plugin!(concurrent Tab);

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
