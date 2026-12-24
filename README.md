# Soulshale Simple Tablist

A custom, animated tab list for a [Soulshale](https://soulshale.org) server. It is a native
Soulshale plugin written in Rust. It sets the header and footer of the player list, formats and
sorts the names in it, adds custom lines, and animates all of it with gradients, hex colors and
placeholders.

It needs no other plugin. `soulshale-perms` (prefixes, suffixes, groups) and
`soulshale-placeholders` (any placeholder provider) are optional.

**Version 1.0.2** (see the [changelog](CHANGELOG.md)), built against Soulshale `0.1.0-beta.38`
for Minecraft `26.4.1`. The plugin needs plugin API `1.0` and Soulshale beta.38 or newer: plugins
built on the beta.38 SDK do not load on older servers.

This is an independent project. It is not affiliated with or endorsed by the authors of the Spigot
plugin Simple Tablist. The feature set was used as a guide for what a tab list plugin should do.

## Documentation

| Page | What is in it |
|---|---|
| [docs/FEATURES.md](docs/FEATURES.md) | Every feature in detail, the text syntax, animation types, tab selection, names and sorting, limits of the platform, edge cases |
| [docs/CONFIG.md](docs/CONFIG.md) | Every `config.toml` key with default and range, the limits, the warnings |
| [docs/COMMANDS.md](docs/COMMANDS.md) | `/stab` subcommands and permission nodes |
| [docs/PLACEHOLDERS-AND-PERMS.md](docs/PLACEHOLDERS-AND-PERMS.md) | How the plugin works with `soulshale-perms` and `soulshale-placeholders` |
| [docs/EXAMPLES.md](docs/EXAMPLES.md) | The six presets in `examples/` |
| [docs/TEXT-SYNTAX.md](docs/TEXT-SYNTAX.md) | Every text form with before and after, every token, the `{time:..}` letters, every animation type with cycle lengths, escaping |
| [docs/RECIPES.md](docs/RECIPES.md) | Fourteen complete configs: ranks, worlds, staff, vanish, tips, marquee, section headers, networks |
| [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) | Symptom, cause, fix, and every reload warning explained |
| [docs/PERFORMANCE.md](docs/PERFORMANCE.md) | What costs what, `update_ticks`, how to read `/stab info` |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Data flow, caches, threading, fake entry identities, reload semantics |
| [docs/README.md](docs/README.md) | The index of all documentation |
| [CHANGELOG.md](CHANGELOG.md) | What changed |

## Features

- **Animated header and footer.** Seven animation types: `frames`, `typewriter`, `scroll`,
  `gradient`, `rainbow`, `pulse`, `blink`. Define them in the config and use them anywhere as
  `{anim:name}`.
- **Colors.** Legacy `&` codes, hex colors in four spellings, and MiniMessage tags such as
  `<gradient>`, `<rainbow>`, `<click>` and `<hover>`.
- **Tabs per condition.** A header and footer per world, group, permission or game mode. The best
  matching tab wins.
- **Name formats.** Prefix and suffix in the list, a format per group, a format per tab.
- **Sorting.** By group order, alphabetical, or the game's own order, optionally ranked inside each
  group by a number from any placeholder (`by = "%myplugin_level%"`).
- **Hiding.** Players with a permission are not listed for other players (the list entry only).
- **Custom lines.** Extra entries in the list (fake players) with their own order, latency and
  skin.
- **Per-player toggle.** Every player can remove the header and footer for themselves.
- **Preview.** Show yourself another tab for 1 to 300 seconds.
- **Reload.** `/stab reload` applies a changed config; a broken file is rejected and the old
  settings stay.
- **Low overhead.** One global task renders all players. A packet is sent only when the rendered
  text changed.
- **Languages.** The plugin's own messages are available in English and German (`language = "auto"` follows each player's game language).

## Text syntax

Every text value (header and footer lines, names, animation frames, custom lines) accepts the
same syntax (the full reference is [docs/TEXT-SYNTAX.md](docs/TEXT-SYNTAX.md)). Parts are applied in this order: built-in tokens, `{anim:name}`, placeholders from
other plugins, then the color markup.

| Syntax | Meaning |
|---|---|
| `&a`, `&l`, `&r` (also `§a`) | Legacy color and format codes. A legacy color resets the formats, as in Minecraft. `&r` resets. |
| `&#rrggbb` | Hex color. `&x&r&r&g&g&b&b` also works. |
| `<#rrggbb>` | Hex color, MiniMessage spelling. |
| `{#rrggbb}` | Hex color, brace spelling. |
| `<gradient:#7f5af0:#2cb1ff>...</gradient>` | Gradient over the enclosed text. |
| `<rainbow>...</rainbow>` | Rainbow over the enclosed text. |
| `<click:...>`, `<hover:...>` | MiniMessage click and hover events. |
| `<bold>`, `<gray>`, ... | Other MiniMessage tags pass through. |
| `{player}` | The player's name. |
| `{display}` | The player's name (the same as `{player}`). |
| `{world}` | The player's world. |
| `{online}`, `{max}` | Players online, player slots. |
| `{ping}` | The player's latency in ms. |
| `{group}` | The player's primary group (empty without a groups provider). |
| `{prefix}`, `{suffix}` | Prefix and suffix from the groups service. |
| `{gamemode}` | The player's game mode. |
| `{mspt}`, `{tps}` | Server tick time and tick rate, one decimal. Empty when not reported. |
| `{time:HH:mm}` | The current time in UTC. The pattern knows `yyyy`, `MM`, `dd`, `HH`, `hh`, `mm`, `ss`, `a` (AM or PM). `{time+2:HH:mm}` and `{time-5:HH:mm}` shift it by whole hours (0 to 14). |
| `{anim:name}` | The animation `[animations.name]`. Nesting is limited to depth 4. |
| `%ns_param%`, `{ns_param}` | A placeholder resolved by an installed provider, for example `%player_ping%`. Only when `general.placeholders = true`. |

Unknown tokens stay literal. `{player}` and `{display}` are escaped, so a player cannot inject
tags or placeholders through a name. `{prefix}`, `{suffix}` and provider values are trusted, because an
administrator sets them. A rendered line is capped at 4096 bytes.

## Installation

1. Download `soulshale-simpletablist-<version>.soul` from the releases and put it as it is into
   the server's `plugins/` folder. Check it against `SHA256SUMS`.
2. Start the server. The folder `plugins/soulshale-simpletablist/` is created with a commented
   `config.toml`.
3. Edit the config and run `/stab reload`.

Optional: install `soulshale-perms` for prefixes, suffixes and group sorting, and
`soulshale-placeholders` (or any other provider) for `%ns_param%` placeholders. Nothing is
required.

## Quick start

1. Pick a preset from [examples/](examples/): `modern.toml`, `minimal.toml`, `survival.toml`,
   `lobby.toml`, `staff.toml` or `german.toml`.
2. Copy it to `plugins/soulshale-simpletablist/config.toml`.
3. Run `/stab reload`.
4. Run `/stab preview <profile>` to look at another tab, and `/stab info` to see what is loaded.

A minimal config with one tab and one animation:

```toml
[animations.title]
type = "gradient"
text = "<bold>MY SERVER</bold>"
colors = ["#7f5af0", "#2cb1ff"]
interval = 2
bounce = true

[[tab]]
name = "default"
header = ["{anim:title}", "<gray>Welcome, <white>{display}"]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]
```

## Commands and permissions

The command is `/stab`, with the aliases `/simpletablist` and `/tablist`.

| Command | Permission | Default |
|---|---|---|
| `/stab help` | `soulshale-simpletablist.command` | everyone |
| `/stab reload` | `soulshale-simpletablist.reload` | Op |
| `/stab info` | `soulshale-simpletablist.info` | Op |
| `/stab toggle` | `soulshale-simpletablist.toggle` | everyone |
| `/stab preview <profile> [seconds]` | `soulshale-simpletablist.preview` | Op |
| `/stab profile [players]` | `soulshale-simpletablist.info` | Op |
| `/stab animations` | `soulshale-simpletablist.info` | Op |
| `/stab refresh` | `soulshale-simpletablist.reload` | Op |

Every command also needs `soulshale-simpletablist.command` (everyone). A subcommand a player may
not use is hidden from tab completion and from `/stab help`. Two more nodes are not commands:
`soulshale-simpletablist.hidden` (not listed for others, default nobody) and `soulshale-simpletablist.staff` (default Op; used by the `staff.toml` preset to pick
the staff tab). Details are in [docs/COMMANDS.md](docs/COMMANDS.md).

## How it works with other plugins

- **soulshale-perms.** `{prefix}`, `{suffix}` and `{group}` come from the groups service, so
  names in the list show ranks. Group order drives the sorting. Permission conditions on tabs
  and the hide permission are checked with the server's permission check, which
  `soulshale-perms` answers when installed. Group data is cached for 100 ticks. See
  [docs/PLACEHOLDERS-AND-PERMS.md](docs/PLACEHOLDERS-AND-PERMS.md).
- **soulshale-placeholders.** Any text may contain `%ns_param%` or `{ns_param}`. The host asks the
  installed provider (`%ns_param%` first, then `{ns_param}`). Without a provider the text stays
  as written.

Neither is required. Without them every built-in `{token}` still works; `{prefix}` and `{suffix}`
are empty.

## Limits of the platform

The server's plugin API sets these limits. They are not choices of this plugin.

- **No per-viewer text for real players.** The name shown for a real player in the list is the
  same for every viewer. A different text per viewer is only possible for custom lines.
- **No slot grid.** There is no API to place a name at a column and row. The client lays the list
  out itself. You control the sequence with the sort order and custom lines.
- **Real players' latency is not settable.** The bars of real players show their real latency.
  Custom lines have a `latency` value.
- **Header and footer are re-sent on events.** The server does not keep them. The plugin sends
  them again when a player joins, changes world or respawns. Otherwise a pass sends them only
  when the text changed.

## Edge cases

- An invalid `config.toml` is rejected as a whole. At `/stab reload` the previous settings stay
  active and every error is listed with its path. At server start there are no previous
  settings, so the built-in default is used and the errors are logged.
- Unknown keys and out-of-range numbers do not fail the load. They are reported as warnings.
- If no `[[tab]]` matches a player, no header or footer is shown. Add one tab without
  conditions as the fallback. With no `[[tab]]` at all, a built-in tab is used.
- A reference to an undefined animation stays as written (`{anim:name}`) and produces a warning.
- Without a placeholder provider, `%ns_param%` stays literal. An empty answer from a provider
  replaces the placeholder with nothing.
- Entry ids longer than 16 characters warn; ids that differ only in case clash.
- A player who ran `/stab toggle` gets no header and footer from this plugin until they toggle
  again or leave. Name formats, sorting, hiding and custom lines without `profiles` stay in
  effect; custom lines with `profiles` are removed for that player.

## Build

```
cargo build --release --locked
```

The toolchain is pinned in `rust-toolchain.toml` (rustc 1.99). Tests: `cargo test`.

The plugin list entry (name, description, category) is in `soulshale-plugin.toml`; its icon is
`assets/icon.png`.

## FAQ

**Do I need soulshale-perms or soulshale-placeholders?** No. Both are optional.

**Why is the header empty for some players?** No `[[tab]]` matched them. Add a tab without
conditions.

**Why do prefixes not show?** `{prefix}` and `{suffix}` come from the groups service
(`soulshale-perms`). Without a groups provider they are empty.

**Can I show different text to different viewers?** Not for real players, see
[Limits of the platform](#limits-of-the-platform).

**How often is the list updated?** Every `general.update_ticks` ticks (default 5), and 2 to 3
ticks after a join, world change, respawn or game mode change. A player who joins also gets a header
and footer right away, before groups and prefix are loaded, so a slow first join does not leave
the list empty; the later pass sends only what differs. A packet is sent only when the
text changed. Groups, prefixes and permissions are re-read every 100 ticks (5 seconds), or at
once when the groups service reports a change.

**How do I hide a staff member?** Grant `soulshale-simpletablist.hidden`. The player is then
not listed for others (they still see themselves).

## License

Apache-2.0, see `LICENSE`.
