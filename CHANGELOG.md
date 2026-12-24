# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.0.2] - unreleased

### Changed

- Built against the Soulshale beta.38 SDK; needs beta.38 or newer.

### Added

- Plugin list metadata (`soulshale-plugin.toml`) and an icon (`assets/icon.png`).

## [1.0.1] - 2026-12-22

### Added

- `general.language = "auto"` picks `en` or `de` for the command messages from the client
  language of the player who runs the command (`de_*` is German, everything else English), and
  `general.fallback_language` (`en` or `de`) is used for the console and unknown client
  languages. `/stab info` shows the setting and the detected language (#1).
- `sorting.by` and `sorting.descending`: an optional second sort key from a placeholder (for
  example `%myplugin_level%`), applied after the group and before the name. Numbers are ranked
  higher first (or lower first with `descending = false`), values that are not numbers sort last
  in their group, and the group order is never broken. Works with `mode = "groups"` and
  `"alphabetical"`, is read at the same 100 tick interval as groups and permissions, and is shown
  in `/stab info`. See [docs/CONFIG.md](docs/CONFIG.md#sorting) (#2).

## [1.0.0] - 2026-12-22

First release (1.0.0), built against Soulshale `0.1.0-beta.35` for Minecraft `26.4.1`, plugin API
`1.0`.

### Added

- Animated header and footer with seven animation types: `frames`, `typewriter`, `scroll`,
  `gradient`, `rainbow`, `pulse`, `blink`; used in any text as `{anim:name}`.
- Text syntax: legacy `&` codes, hex colors (`&#rrggbb`, `<#rrggbb>`, `{#rrggbb}`), MiniMessage
  tags (`<gradient>`, `<rainbow>`, `<click>`, `<hover>`).
- Built-in tokens `{player}`, `{display}`, `{world}`, `{online}`, `{max}`, `{ping}`, `{group}`,
  `{prefix}`, `{suffix}`, `{gamemode}`, `{mspt}`, `{tps}`, `{time:HH:mm}`.
- Tabs per world, group, permission and game mode, chosen by priority and number of conditions.
- Name formats with prefix and suffix, per group and per tab.
- Sorting by group order, alphabetical, or the game's order.
- Hiding players with a permission (`soulshale-simpletablist.hidden`) and an option to list no
  real players.
- Custom lines (`[[entries]]`) with order, latency, skin and per-tab visibility.
- Per-player toggle, tab preview and config reload.
- Commands `/stab` (aliases `/simpletablist`, `/tablist`): `help`, `reload`, `info`, `toggle`,
  `preview`, `profile`, `animations`, `refresh`.
- Optional integration with `soulshale-perms` (prefix, suffix, groups) and any placeholder
  provider (`%ns_param%`, `{ns_param}`). Nothing is required.
- Six example presets in `examples/`, English and German messages.
- Low overhead: one global task and a packet only when the rendered text changed.
- Validation with limits and warnings; an invalid config is rejected and the old one stays.
- Command output escapes every name, profile and config message, so none can open a click or
  hover event. Profile names with spaces can be previewed (in quotes). `/stab profile` takes
  several players and selectors. Messages in German use real umlauts.
- Time tokens with an offset: `{time+2:HH:mm}`, `{time-5:HH:mm}` (whole hours, 0 to 14), and the
  pattern letters `hh` (12-hour clock) and `a` (AM or PM).

### Changed

- A player who joins gets a header and footer immediately, rendered from what is known at that
  moment (no groups, prefix or permissions yet). The regular pass 3 ticks later sends only the
  difference. A slow first join no longer leaves the list empty.
- Custom entries with `profiles` share one host entry between all viewers when their text is the
  same for everybody, and use one host entry per viewer only when the text depends on the viewer.
  This keeps the number of host entries (limit 4096 per plugin) low.

### Fixed

- Fixes after the review of the first version: shared fake entries, the rendering of `gradient`
  and `scroll` animations, the escaping of command output, and the documentation.

### Documentation

- New pages: `docs/ARCHITECTURE.md`, `docs/TEXT-SYNTAX.md`, `docs/TROUBLESHOOTING.md`,
  `docs/RECIPES.md`, `docs/PERFORMANCE.md` and the index `docs/README.md`.
- Corrected: `{time:...}` supports offsets, `hh` and `a`; `/stab toggle` removes the custom
  entries that have `profiles`; the first header on join.

### Known issues

- At `/stab reload` an unknown key or a clamped number can be listed twice, once by the
  validation and once by the loader. Both lines mean the same.
