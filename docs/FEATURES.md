# Features

All keys are listed in [CONFIG.md](CONFIG.md). This page describes what the plugin does and how
the parts fit together.

## Header and footer

A `[[tab]]` has `header` and `footer`, each a list of lines (up to 40 lines, up to 1024 bytes
each). Lines are joined with a newline. Every line accepts the [text syntax](#text-syntax).

## Text syntax

| Syntax | Meaning |
|---|---|
| `&a`, `&l`, `&r`, `§a` | Legacy codes. A legacy color resets formats, `&r` resets everything. |
| `&#rrggbb`, `&x&r&r&g&g&b&b` | Hex color. |
| `<#rrggbb>` | Hex color, MiniMessage spelling. |
| `{#rrggbb}` | Hex color, brace spelling. |
| `<gradient:#a:#b>`, `<rainbow>` | Gradient and rainbow over the enclosed text. |
| `<click:...>`, `<hover:...>` | Click and hover events. |
| other MiniMessage tags | Pass through (`<bold>`, `<gray>`, ...). |
| `{player}` `{display}` `{world}` `{online}` `{max}` `{ping}` `{group}` `{prefix}` `{suffix}` `{gamemode}` `{mspt}` `{tps}` `{time:HH:mm}` | Built-in tokens. |
| `{anim:name}` | An animation. Nesting depth is at most 4; cycles are cut. |
| `%ns_param%`, `{ns_param}` | A placeholder resolved by an installed provider. |

Evaluation order: built-in tokens, then `{anim:name}`, then the provider (only when
`general.placeholders = true`), then the markup is converted to MiniMessage. Unknown tokens stay
literal. `{player}` and `{display}` are escaped; `{prefix}`, `{suffix}` and provider values are
trusted. The result is capped at 4096 bytes. `{mspt}` and `{tps}` are empty when the server does
not report them.

## Animations

Defined as `[animations.<name>]`, used as `{anim:<name>}`. One step lasts `interval` ticks.

| Type | Needs | Behaviour |
|---|---|---|
| `frames` | `frames` | One text per step. `hold` keeps the last step longer. |
| `typewriter` | `text` | Types the text letter by letter. `hold` keeps the full text. |
| `scroll` | `text`, `width` | A window of `width` visible characters moves over the text. |
| `gradient` | `text`, `colors` | A color gradient slides over the text. |
| `rainbow` | `text` | The rainbow phase shifts per step. |
| `pulse` | `text`, `colors` | The text fades between the colors. |
| `blink` | `text`, `colors` | The text switches between the colors. |

`bounce = true` runs backwards at the end instead of restarting. An invalid or empty definition
renders nothing and produces a warning; it never stops the plugin.

## Tabs per condition

Each `[[tab]]` may restrict `worlds`, `groups`, `permission` and `game_modes`; an empty list
matches everyone. All given conditions must hold. Among matching tabs the highest `priority`
wins, then the one with more conditions, then the first in the file. World, group and game-mode
names compare without case. If nothing matches, no header or footer is shown.

## Names and sorting

`[names] format` is the name shown in the list (default `{prefix}{player}{suffix}`). A group
format in `[names.groups]` overrides it, and a tab's `name_format` overrides that for the tab.
`[sorting]` has three modes: `groups` (the order of the `groups` list, groups not listed last,
then by name), `alphabetical`, and `none` (the game's order).

## Hiding

Players with `hide.permission` (default `soulshale-simpletablist.hidden`) are not listed for
others. `hide.unlist_all = true` lists no real players at all and leaves only custom lines.

## Custom lines

`[[entries]]` add lines to the list. Each is a fake player with a stable profile name and UUID
derived from its `id`. `order` places it (higher first, `1000000` for the top), `latency` sets
its bars, `skin` names a real player whose skin it shows, and `profiles` limits it to certain
tabs.

## Per-player toggle, preview, reload

`/stab toggle` switches the plugin's tab list off or on for the player who ran it. `/stab preview
<profile>` shows that tab for a few seconds. `/stab reload` reads `config.toml` again and reports
profile, animation and entry counts and all warnings. See [COMMANDS.md](COMMANDS.md).

## Performance

A single global task renders all players every `general.update_ticks` ticks. The rendered text is
compared with what was last sent, and a packet is sent only when something changed. `/stab info`
shows the average pass time and how many packets were sent or skipped.

## Limits of the platform

- **No per-viewer text for real players.** A real player's list name is the same for every
  viewer. Only custom lines can differ.
- **No slot grid.** There is no API to place an entry at a column and row; the client lays the
  list out. You control the sequence with the sort order and the `order` of custom lines.
- **Real players' latency is not settable.** Real players show their real latency; custom lines
  take `latency`.
- **Header and footer are re-sent on events.** The server does not keep them, so the plugin sends
  them again on join, world change and respawn, and in its regular passes.

## Edge cases

- Invalid config: rejected as a whole, old settings stay, errors are listed with their path.
- Unknown keys and out-of-range numbers: warnings, not errors. `update_ticks` is clamped to 1 to
  200, `interval` to 1 to 1200, `width` to 1 to 256.
- Tabs that can never match, or have no header and footer, and entries with empty text warn.
- Over-long lines, too many animations, tabs, entries or lines are errors (see the limits table
  in [CONFIG.md](CONFIG.md)).
- Without a provider, `%ns_param%` stays literal; an empty answer becomes nothing.
- A BOM at the start of `config.toml` is ignored; an empty file means all defaults.

## Independence

This is an independent project. It is not affiliated with or endorsed by the authors of the
Spigot plugin Simple Tablist.
