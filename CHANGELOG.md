# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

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
