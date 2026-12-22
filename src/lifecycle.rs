//! Loading the config, events, the one global task, reload and shutdown.
//!
//! Handlers only mark state or schedule a pass; they never render. The pass itself
//! (`sender::run_pass`) runs on `Owner::Global` in ONE periodic task.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use soulshale_plugin::scheduler::{self, TaskId};
use soulshale_plugin::services::{self, Holder};
use soulshale_plugin::{
    Concurrent, Ctx, Load, Owner, PermissionDefault, Player, Result, data_dir, event,
};

use crate::control::ReloadReport;
use crate::facts::SdkSource;
use crate::model::{self, Config};
use crate::sender::{SdkSink, run_pass, shutdown};
use crate::state::{Core, Tab, lock, unix_ms};

/// Ticks to wait after a join before the first render (the groups provider loads the player in
/// its own join handler).
pub const JOIN_DELAY_TICKS: u64 = 3;
/// Ticks to wait after a world change, respawn or game mode change before rendering again.
pub const CHANGE_DELAY_TICKS: u64 = 2;

/// The permission nodes and who has them without a permission plugin.
pub const PERMISSIONS: [(&str, PermissionDefault); 7] = [
    ("soulshale-simpletablist.command", PermissionDefault::True),
    ("soulshale-simpletablist.reload", PermissionDefault::Op),
    ("soulshale-simpletablist.info", PermissionDefault::Op),
    ("soulshale-simpletablist.toggle", PermissionDefault::True),
    ("soulshale-simpletablist.preview", PermissionDefault::Op),
    ("soulshale-simpletablist.hidden", PermissionDefault::False),
    ("soulshale-simpletablist.staff", PermissionDefault::Op),
];

// ---------------------------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------------------------

/// The warnings of a parsed config: validation, unknown keys and clamped values.
pub fn warnings_of(cfg: &Config) -> Vec<String> {
    let mut out = model::validate(cfg);
    out.extend(
        cfg.unknown_keys
            .iter()
            .map(|k| format!("unknown key `{k}`")),
    );
    out.extend(cfg.clamped.iter().cloned());
    out
}

/// Parses config text into the config and its warnings.
pub fn evaluate(text: &str) -> Result<(Config, Vec<String>), Vec<String>> {
    let cfg = model::parse(text)?;
    let warnings = warnings_of(&cfg);
    Ok((cfg, warnings))
}

/// The embedded default config (or all defaults if that ever fails to parse).
pub fn embedded_default() -> Config {
    model::parse(model::DEFAULT_CONFIG).unwrap_or_default()
}

/// The config to start with: the file's, or on a parse error the embedded default. The
/// strings are errors and warnings to log.
pub fn config_or_default(text: Option<&str>) -> (Config, Vec<String>) {
    match text {
        None => (
            embedded_default(),
            vec!["config.toml could not be read, using the built-in default".to_string()],
        ),
        Some(t) => match evaluate(t) {
            Ok(ok) => ok,
            Err(errors) => {
                let mut out: Vec<String> = errors
                    .into_iter()
                    .map(|e| format!("config error: {e}"))
                    .collect();
                out.push("using the built-in default config until the file is fixed".into());
                (embedded_default(), out)
            }
        },
    }
}

/// The text of `plugins/<id>/config.toml`.
pub fn read_config_text() -> Option<String> {
    let path = data_dir().ok()?.join("config.toml");
    std::fs::read_to_string(path).ok()
}

/// Applies config text: returns what changed and whether the task period changed.
pub fn apply_text(core: &Core, text: &str) -> Result<(ReloadReport, bool), Vec<String>> {
    let (cfg, warnings) = evaluate(text)?;
    let report = ReloadReport {
        profiles: cfg.tab.len(),
        animations: cfg.animations.len(),
        entries: cfg.entries.len(),
        warnings,
    };
    let ticks = cfg.general.update_ticks.clamp(1, 200);
    let period_changed = core.task_ticks.load(Ordering::Relaxed) != 0
        && core.task_ticks.load(Ordering::Relaxed) != ticks;
    core.apply_config(cfg);
    Ok((report, period_changed))
}

/// `/stab reload`: reads the file again and swaps the settings. An invalid file is an error and
/// the old settings stay.
pub fn reload(core: &Arc<Core>) -> Result<ReloadReport, Vec<String>> {
    soulshale_plugin::raw::data::config_load(model::DEFAULT_CONFIG)
        .map_err(|e| vec![format!("config.toml: {e}")])?;
    let text =
        read_config_text().ok_or_else(|| vec!["config.toml could not be read".to_string()])?;
    let (mut report, period_changed) = apply_text(core, &text)?;
    if period_changed && let Err(e) = start_task(core) {
        report
            .warnings
            .push(format!("could not restart the update task: {e}"));
    }
    Ok(report)
}

// ---------------------------------------------------------------------------------------------
// The pass and its task
// ---------------------------------------------------------------------------------------------

/// Runs one pass against the real server; a panic is caught and logged.
pub fn run_sdk_pass(core: &Arc<Core>) {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let src = SdkSource::new(core, core.config());
        let sink = SdkSink::new(core);
        run_pass(core, &src, &sink, unix_ms());
    }));
    if outcome.is_err() {
        soulshale_plugin::error!("a tab list pass panicked; it is skipped");
    }
}

/// Starts the one periodic task (after stopping a running one).
pub fn start_task(core: &Arc<Core>) -> Result<()> {
    stop_task(core);
    let ticks = core.config().general.update_ticks.clamp(1, 200);
    let for_task = core.clone();
    let id = scheduler::every(Owner::Global, 20, u64::from(ticks), move |_: &Ctx<'_>| {
        run_sdk_pass(&for_task);
        Ok(())
    })?;
    *lock(&core.task) = Some(id);
    core.task_ticks.store(ticks, Ordering::Relaxed);
    Ok(())
}

pub fn stop_task(core: &Core) {
    let id: Option<TaskId> = lock(&core.task).take();
    if let Some(id) = id {
        let _ = id.cancel();
    }
    core.task_ticks.store(0, Ordering::Relaxed);
}

/// Renders once, `delay` ticks from now. A request while an earlier one of the same kind is
/// still waiting is dropped: that pass reads the same dirty marks.
pub fn schedule_pass(core: &Arc<Core>, delay: u64, joined: bool) {
    let pending = if joined {
        &core.join_pending
    } else {
        &core.change_pending
    };
    if pending.swap(true, Ordering::AcqRel) {
        return;
    }
    let for_task = core.clone();
    let scheduled = scheduler::run_on(Owner::Global, delay, move |_: &Ctx<'_>| {
        let pending = if joined {
            &for_task.join_pending
        } else {
            &for_task.change_pending
        };
        pending.store(false, Ordering::Release);
        run_sdk_pass(&for_task);
        Ok(())
    });
    if scheduled.is_err() {
        pending.store(false, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------------------------
// Worlds
// ---------------------------------------------------------------------------------------------

/// The name `World::find` knows a world by, from the `WorldLoad` event: the default world's
/// dimensions share the level folder, so the dimension tells them apart.
pub fn world_name_for(dimension: &str, folder: &str) -> String {
    let dim = dimension.strip_prefix("minecraft:").unwrap_or(dimension);
    match dim {
        "the_nether" => format!("{folder}_nether"),
        "the_end" => format!("{folder}_the_end"),
        _ => folder.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Load, enable, disable
// ---------------------------------------------------------------------------------------------

/// Registers the permissions, the event handlers and the groups listener.
pub fn register(load: &mut Load<Tab, Concurrent>, core: &Arc<Core>) -> Result<()> {
    for (node, default) in PERMISSIONS {
        load.permission(node, default)?;
    }

    load.on::<event::PlayerJoin>().handle(|this, _, e| {
        this.core.joined(e.player().to_u128());
        schedule_pass(&this.core, JOIN_DELAY_TICKS, true);
        Ok(())
    })?;
    load.on::<event::PlayerLeave>().handle(|this, _, e| {
        this.core.forget(e.player().to_u128());
        Ok(())
    })?;
    load.on::<event::PlayerChangeWorld>().handle(|this, _, e| {
        this.core.mark_resend(e.player().to_u128());
        schedule_pass(&this.core, CHANGE_DELAY_TICKS, false);
        Ok(())
    })?;
    load.on::<event::PlayerRespawn>().handle(|this, _, e| {
        this.core.mark_resend(e.player().to_u128());
        schedule_pass(&this.core, CHANGE_DELAY_TICKS, false);
        Ok(())
    })?;
    // The event comes before the change: render a little later, when the new mode is read.
    load.on::<event::PlayerGameModeChange>()
        .handle(|this, _, e| {
            this.core.mark_dirty(e.player().to_u128());
            schedule_pass(&this.core, CHANGE_DELAY_TICKS, false);
            Ok(())
        })?;
    load.on::<event::WorldLoad>().handle(|this, _, e| {
        let h = e.world();
        this.core.worlds.learn(
            (h.index, h.generation),
            &world_name_for(e.dimension(), e.folder()),
        );
        Ok(())
    })?;

    let for_listener = core.clone();
    let listening = services::on_groups_changed(move |holder| match holder {
        Holder::Player(uuid) => for_listener.mark_dirty(uuid.to_u128()),
        Holder::Group(_) => for_listener.mark_dirty_all(),
    });
    if let Err(e) = listening {
        soulshale_plugin::debug!("groups changes are not observed: {e}");
    }
    Ok(())
}

/// Starts the task and picks up the players that are already online.
pub fn enable(core: &Arc<Core>) -> Result<()> {
    core.mark_dirty_all();
    if let Ok(players) = Player::online() {
        for p in players {
            core.mark_dirty(p.uuid().to_u128());
        }
    }
    start_task(core)?;
    let cfg = core.config();
    soulshale_plugin::info!(
        "{} profile(s), {} animation(s), {} entr(y/ies), update every {} tick(s)",
        cfg.tab.len(),
        cfg.animations.len(),
        cfg.entries.len(),
        cfg.general.update_ticks
    );
    Ok(())
}

/// Stops the task and takes everything back out of the lists.
pub fn disable(core: &Arc<Core>) {
    stop_task(core);
    let sink = SdkSink::new(core);
    if catch_unwind(AssertUnwindSafe(|| shutdown(core, &sink))).is_err() {
        soulshale_plugin::error!("cleaning up the tab list panicked");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_share_the_level_folder_but_get_their_own_names() {
        assert_eq!(world_name_for("minecraft:overworld", "world"), "world");
        assert_eq!(
            world_name_for("minecraft:the_nether", "world"),
            "world_nether"
        );
        assert_eq!(
            world_name_for("minecraft:the_end", "world"),
            "world_the_end"
        );
        assert_eq!(world_name_for("custom:dim", "lobby"), "lobby");
        assert_eq!(world_name_for("", ""), "");
    }

    #[test]
    fn the_embedded_default_parses_without_warnings() {
        let (cfg, warnings) = match evaluate(model::DEFAULT_CONFIG) {
            Ok(ok) => ok,
            Err(e) => panic!("{e:?}"),
        };
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg, embedded_default());
        assert!(!cfg.tab.is_empty());
    }

    #[test]
    fn a_broken_file_falls_back_to_the_default_with_errors() {
        let (cfg, messages) = config_or_default(Some("[general]\nupdate_ticks = \"fast\"\n"));
        assert_eq!(cfg, embedded_default());
        assert!(messages.len() >= 2);
        assert!(messages[0].starts_with("config error:"));
    }

    #[test]
    fn a_missing_file_falls_back_too() {
        let (cfg, messages) = config_or_default(None);
        assert_eq!(cfg, embedded_default());
        assert_eq!(messages.len(), 1);
    }

    #[test]
    fn a_good_file_is_used_with_its_warnings() {
        let (cfg, messages) =
            config_or_default(Some("[general]\nupdate_ticks = 500\nmystery = 1\n"));
        assert_eq!(cfg.general.update_ticks, 200);
        assert!(messages.iter().any(|m| m.contains("mystery")));
        assert!(messages.iter().any(|m| m.contains("clamped")));
    }

    #[test]
    fn odd_text_never_panics() {
        for t in [
            "",
            "\u{feff}",
            "[[tab]]",
            "=",
            "[",
            "\u{0}",
            "a = ",
            "\u{1F600} = 1",
        ] {
            let _ = config_or_default(Some(t));
        }
    }

    #[test]
    fn apply_text_swaps_the_config_and_reports_counts() {
        let core = Core::new(Config::default());
        let text = "[[tab]]\nname = \"a\"\n[[tab]]\nname = \"b\"\n[[entries]]\nid = \"x\"\n";
        let (report, changed) = match apply_text(&core, text) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(report.profiles, 2);
        assert_eq!(report.entries, 1);
        assert!(!changed, "no task is running");
        assert_eq!(core.config().tab.len(), 2);
    }

    #[test]
    fn apply_text_detects_a_new_period_only_while_a_task_runs() {
        let core = Core::new(Config::default());
        core.task_ticks.store(5, Ordering::Relaxed);
        let same = apply_text(&core, "[general]\nupdate_ticks = 5\n");
        assert!(matches!(same, Ok((_, false))));
        let other = apply_text(&core, "[general]\nupdate_ticks = 10\n");
        assert!(matches!(other, Ok((_, true))));
    }

    #[test]
    fn a_broken_reload_keeps_the_old_config() {
        let core = Core::new(Config::default());
        let _ = apply_text(&core, "[[tab]]\nname = \"keep\"\n");
        let err = apply_text(&core, "[[tab]]\nname = 5\n");
        assert!(err.is_err());
        assert_eq!(core.config().tab[0].name, "keep");
    }

    #[test]
    fn permissions_cover_every_documented_node_once() {
        let nodes: Vec<&str> = PERMISSIONS.iter().map(|(n, _)| *n).collect();
        for want in [
            "command", "reload", "info", "toggle", "preview", "hidden", "staff",
        ] {
            let full = format!("soulshale-simpletablist.{want}");
            assert_eq!(nodes.iter().filter(|n| **n == full).count(), 1, "{full}");
        }
        assert_eq!(nodes.len(), 7);
    }

    #[test]
    fn permission_defaults_match_the_plan() {
        let get = |n: &str| {
            PERMISSIONS
                .iter()
                .find(|(k, _)| *k == format!("soulshale-simpletablist.{n}"))
                .map(|(_, d)| *d)
        };
        assert_eq!(get("command"), Some(PermissionDefault::True));
        assert_eq!(get("toggle"), Some(PermissionDefault::True));
        assert_eq!(get("hidden"), Some(PermissionDefault::False));
        assert_eq!(get("reload"), Some(PermissionDefault::Op));
        assert_eq!(get("staff"), Some(PermissionDefault::Op));
    }
}
