# Features

All keys are listed in [CONFIG.md](CONFIG.md). This page describes what the plugin does and how
the parts fit together.

## Header and footer

A `[[tab]]` has `header` and `footer`, each a list of lines (up to 40 lines, up to 1024 bytes
each). Lines are joined with a newline. Every line accepts the [text syntax](#text-syntax).
With no `[[tab]]` in the config at all, a built-in fallback tab is used.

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
| `{player}` `{display}` `{world}` `{online}` `{max}` `{ping}` `{group}` `{prefix}` `{suffix}` `{gamemode}` `{mspt}` `{tps}` `{time:HH:mm}` | Built-in tokens. `{display}` is the player's name. `{time:...}` is UTC (`{time+2:..}` and `{time-5:..}` shift by whole hours, 0 to 14) and knows `yyyy MM dd HH hh mm ss a`. `{tps}` and `{mspt}` have one decimal. |
| `{anim:name}` | An animation. Nesting depth is at most 4; cycles are cut. The name is case-sensitive; an unknown name stays literal and warns. |
| `%ns_param%`, `{ns_param}` | A placeholder resolved by an installed provider. |

Evaluation order: built-in tokens, then `{anim:name}`, then the provider (only when
`general.placeholders = true`), then the markup is converted to MiniMessage. Unknown tokens stay
literal. `{player}` and `{display}` are escaped; `{prefix}`, `{suffix}` and provider values are
trusted. The result is capped at 4096 bytes. `{mspt}` and `{tps}` are empty when the server does
not report them. See [PLACEHOLDERS-AND-PERMS.md](PLACEHOLDERS-AND-PERMS.md) for the rules about
trust and for text that belongs to no player. Every form with before and after examples is in
[TEXT-SYNTAX.md](TEXT-SYNTAX.md).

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
renders nothing and produces a warning; it never stops the plugin. Animations are driven by the
server tick: all players see the same step, and the text only changes when a pass runs, so an
`interval` below `general.update_ticks` is not smoother than the update rate.

## Tabs per condition

Each `[[tab]]` may restrict `worlds`, `groups`, `permission` and `game_modes`; an empty list
matches everyone. All given conditions must hold. Among matching tabs the highest `priority`
wins, then the one with more conditions, then the first in the file. World, group and game-mode
names compare without case. A `permission` is checked on the player and cached for 100 ticks. If
nothing matches, no header or footer is shown. `/stab preview` overrides the choice for one
player for 1 to 300 seconds.

## Names and sorting

`[names] format` is the name shown in the list (default `{prefix}{player}{suffix}`). A group
format in `[names.groups]` overrides it, and a tab's `name_format` overrides that for the tab.
`[sorting]` has three modes. `groups` (the default) sorts by the position of the player's best
group in the `groups` list; players whose groups are not listed come last, and players that rank
equal are left to the client. With an empty `groups` list nothing is sent. `alphabetical` and
`none` send no sort order of their own, so the client decides.
There is no per-viewer order for real players.

With `by = "%myplugin_level%"` (and `descending`) the players of a group, or of all players with
`alphabetical`, are ranked by a number from a placeholder before the client falls back to the
name. Players without a number are last in their group, and no value can move a player out of its
group. The value is read at the same 100 tick interval as groups and permissions. The exact rules
for numbers and the resolution are in [CONFIG.md](CONFIG.md#second-sort-key-by).

## Hiding

Players with `hide.permission` (default `soulshale-simpletablist.hidden`, empty turns it off) are
not listed for other players; they still see themselves. This removes the list entry only and
is not a full vanish. `hide.unlist_all = true` treats every player as hidden: each player sees
only themselves among the real players, plus the custom lines. A change appears within a pass
or so (the permission check is cached for 100 ticks).

## Custom lines

`[[entries]]` add lines to the list. Each is a fake player with a stable profile name and UUID
derived from its `id` (at most 16 characters, letters, digits and `_`). `order` places it (higher
first, `1000000` for the top), `latency` sets its bars, `skin` names a real player whose skin it
shows (the default skin until it is loaded; a failed lookup is retried after 10 minutes), and
`profiles` limits it to certain tabs. A line without `profiles` is the same for every player and
is rendered without a player; a line with `profiles` is rendered for each viewer.

## Per-player toggle, preview, reload

`/stab toggle` removes the header and footer for the player who ran it, and brings them back on
the next call. Name formats, sorting and hiding are not affected, and neither are custom lines
without `profiles`. Custom lines with `profiles` are removed for that player while the list is
switched off. The setting is forgotten when the player leaves. `/stab preview <profile> [seconds]` shows that tab for 1 to
300 seconds (default 10). `/stab reload` reads `config.toml` again and reports profile, animation
and entry counts and the warnings. See [COMMANDS.md](COMMANDS.md).

## Performance

A single global task renders all players every `general.update_ticks` ticks (default 5). The
rendered text is compared with what was last sent, and a packet is sent only when something
changed. On join the header and footer are also sent immediately (empty prefix, suffix and group;
world unknown means profiles limited to worlds, groups or a permission do not match yet); the
full pass follows 3 ticks later and sends only the difference. Extra passes run 3 ticks after a join and 2 ticks after a world change, respawn or game
mode change. Group, prefix and permission data is cached for 100 ticks per player. A pass sends
at most 2000 packets; the rest follows in the next pass, which continues with the players
not yet reached. `/stab info` shows the smoothed average pass time and how many
packets were sent or skipped since the start.

## Further reading

| Page | Topic |
|---|---|
| [TEXT-SYNTAX.md](TEXT-SYNTAX.md) | Every text form, token, `{time:..}` letter, animation type and cycle length |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Data flow, caches, threading, fake entry identities, reload semantics |
| [RECIPES.md](RECIPES.md) | Complete configs for common setups |
| [PERFORMANCE.md](PERFORMANCE.md) | What costs what and how to tune `update_ticks` |
| [TROUBLESHOOTING.md](TROUBLESHOOTING.md) | Symptom, cause, fix; every reload warning explained |

## Limits of the platform

- **No per-viewer text for real players.** A real player's list name is the same for every
  viewer. Only custom lines can differ.
- **No slot grid.** There is no API to place an entry at a column and row; the client lays the
  list out. You control the sequence with the sort order and the `order` of custom lines.
- **Real players' latency is not settable.** Real players show their real latency; custom lines
  take `latency`.
- **Header and footer are re-sent on events.** The server does not keep them, so the plugin sends
  them again on join, world change and respawn. Between those events a regular pass sends them
  only when the rendered text changed.
- **Hiding is the player list only.** See [Hiding](#hiding).

## Edge cases

- Invalid config: rejected as a whole at `/stab reload`, old settings stay, errors are listed with
  their path. If the file is invalid at server start there are no old settings, so the built-in
  default config is used and the errors are logged.
- Unknown keys and out-of-range numbers: warnings, not errors. `update_ticks` is clamped to 1 to
  200, `interval` to 1 to 1200, `width` to 1 to 256.
- Tabs that can never match, or have no header and footer, and entries with empty text warn.
- Over-long lines, too many animations, tabs, entries or lines are errors (see the limits table
  in [CONFIG.md](CONFIG.md)).
- Without a provider, `%ns_param%` stays literal; an empty answer becomes nothing.
- When the plugin is disabled it takes its changes out of the lists again: custom lines, list
  names, sort orders, unlisted players, header and footer.
- A name format that renders to just the player's own name does not set a list name: the plugin
  resets it, which keeps the server's own look (team colors).
- With `sorting.mode = "groups"` and an empty `groups` list no sort order is sent.
- Entries with the same `id`: the first one in the file is used, the others are ignored (and
  reload warns).
- A BOM at the start of `config.toml` is ignored; an empty file means all defaults.

## Independence

This is an independent project. It is not affiliated with or endorsed by the authors of the
Spigot plugin Simple Tablist.
