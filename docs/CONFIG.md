# Configuration reference

The plugin writes a commented `config.toml` on first start. Reload it with `/tablist reload`.
A broken file is rejected as a whole (the previous config stays active) and every error is
listed with its path, for example `tab[1].header: invalid type: string "x", expected a sequence`.
Unknown keys and out-of-range numbers never fail the load; they are reported as warnings.

An empty file is valid and means "all defaults". A UTF-8 byte order mark is ignored.

## Text

Every text value (header and footer lines, names, animation frames, entries) accepts:

* legacy codes `&a`, `&l`, `&r` and `§a`, hex colors `&#7f5af0`, `&x&7&f&5&a&f&0`
* MiniMessage tags: `<#7f5af0>`, `<gradient:#7f5af0:#2cb1ff>`, `<rainbow>`, `<bold>`, ...
* built-in tokens: `{player} {display} {world} {online} {max} {ping} {group} {prefix} {suffix}
  {gamemode} {mspt} {tps} {time:<pattern>}` (for example `{time:HH:mm}`)
* `{time:...}` is UTC. `{time+2:HH:mm}` or `{time-5:HH:mm}` shift it by whole hours (0 to 14).
  Pattern letters: `yyyy` year, `MM` month, `dd` day, `HH` hour (24h), `hh` hour (12h), `mm` minute,
  `ss` second, `a` AM or PM. `a` counts only as a single letter with no other ASCII letter
  right next to it (`hh:mm a` gives `03:00 PM`; the `a` in `at` or `aa` stays as written).
  Everything else is copied as it is.
* animations: `{anim:name}` (see below; nesting is limited to depth 4)
* with `general.placeholders = true`: placeholders of other plugins, for example `%vault_eco_balance%`

Unknown tokens stay literal. Player-controlled values (`{player}`, `{display}`) are escaped,
`{prefix}` and `{suffix}` are trusted. The rendered text is capped at 4096 bytes.

## Limits

| What | Limit | Over the limit |
| --- | --- | --- |
| file size | 1 MiB | error |
| `general.update_ticks` | 1 to 200 | clamped, warning |
| `animations.*.interval` | 1 to 1200 | clamped, warning |
| `animations.*.width` | 1 to 256 | clamped, warning |
| animations | 64 | error |
| `[[tab]]` profiles | 32 | error |
| `[[entries]]` | 64 | error |
| header lines, footer lines (each, per profile) | 40 | error |
| bytes per text line (any text value) | 1024 | error |
| items in any other list (frames, colors, worlds, groups, game modes, profiles) | 256 | error |
| entry `id` | 16 characters | warning |

## `[general]`

| Key | Default | Range | Meaning |
| --- | --- | --- | --- |
| `update_ticks` | `5` | 1 to 200 | Ticks between renders (20 ticks = 1 second). Lower is smoother and costs more. |
| `placeholders` | `true` | | Resolve placeholders from other plugins. |
| `language` | `"en"` | `en`, `de`, `auto` | Language of the plugin's own messages (the `/stab` replies). `auto` picks it from the client language of the player who runs the command: every `de_*` locale (`de_de`, `de_at`, `de_ch`) gets German, everything else English. Anything else warns and gives English. |
| `fallback_language` | `"en"` | `en`, `de` | The language `auto` uses for the console, command blocks and players whose client language is not known (yet). Ignored when `language` is `en` or `de`. Anything else warns and gives English. |

```toml
[general]
update_ticks = 2
```

## `[animations.<name>]`

Define as many as you need (up to 64) and use them anywhere as `{anim:name}`. The name is
case-sensitive. Referencing an unknown animation produces a warning, and the reference stays in the text
as you wrote it (`{anim:oops}`), so the mistake is visible.

Tokens (`{player}`, `{online}`, `{time:..}`, nested `{anim:..}`) and, with
`general.placeholders = true`, placeholders of other plugins inside the `text` of an animation are
resolved first and the effect (typewriter, scroll, gradient, rainbow, pulse, blink) then works on
the result, so `&7Welcome, &f{player}&7!` types out the real name. A value is never scanned
again after it was inserted. Because of that, a `%placeholder%` that is resolved inside an
animation text shows any `%` it produced as a full-width `\uFF05`.

| Key | Default | Meaning |
| --- | --- | --- |
| `type` | `"frames"` | `frames`, `typewriter`, `scroll`, `gradient`, `rainbow`, `pulse`, `blink` |
| `interval` | `10` | Ticks per step, 1 to 1200 (clamped). |
| `frames` | `[]` | `frames` only: the texts, one per step. Needs at least one. |
| `text` | `""` | All other types: the text. Needs a non-blank value. |
| `width` | `16` | `scroll` only: visible characters, 1 to 256 (clamped). |
| `colors` | `[]` | `gradient`, `pulse`, `blink`: `#rrggbb` or a name such as `gold`. |
| `bounce` | `false` | Run backwards at the end instead of restarting. For `gradient` and `rainbow` the colors slide out and back. |
| `hold` | `0` | Extra steps to hold at the end (`typewriter`, `frames`). |

Color names: `black dark_blue dark_green dark_aqua dark_red dark_purple gold gray dark_gray
blue green aqua red light_purple yellow white` (`grey` spellings also work). Other values warn.
`gradient` and `pulse` without colors fall back to default colors (with a warning). Colors that
are very dark (black, `dark_blue`, `#101010`, ...) are hard to see on the dark tab list and warn too.
An animation that refers to itself through `{anim:..}` also warns; the cycle is cut.

Notes:

* One animation step per render looks smoothest: set `interval` to `update_ticks` (or a multiple).
* A `gradient` colors every character on its own, so legacy and MiniMessage formats in its text
  (`&l`, `<bold>`) are kept. `rainbow`, `pulse` and `blink` color the whole text.
* `typewriter` and `scroll` cut the text: tags that are open at the cut keep applying, but a
  `<gradient>` inside a `typewriter` text re-spreads over the letters shown so far. For a
  typed line use one solid color; use a `gradient` animation for moving colors.

```toml
[animations.title]
type = "gradient"
text = "<bold>SOULSHALE</bold>"
colors = ["#7f5af0", "#2cb1ff", "#00e0b8"]
interval = 5
bounce = true

[animations.tip]
type = "frames"
interval = 100
frames = ["Tip one", "Tip two"]

[animations.news]
type = "scroll"
text = "Welcome to Soulshale - have fun! "
width = 24
interval = 2
```

## `[names]`

| Key | Default | Meaning |
| --- | --- | --- |
| `format` | `"{prefix}{player}{suffix}"` | The name shown in the list. |
| `groups` | (none) | Table `group = "format"`; group names compare without case. |

A `[[tab]]` can override the format with its own `name_format`.

```toml
[names]
format = "{prefix}{player}{suffix}"

[names.groups]
owner = "<red><bold>OWNER</bold> {player}"
```

## `[sorting]`

| Key | Default | Meaning |
| --- | --- | --- |
| `mode` | `"groups"` | `groups` (by `groups` order, then name), `alphabetical`, `none` (the game's order). |
| `groups` | `[]` | The first group is shown on top. Groups not listed come last. |
| `by` | `""` | Optional second sort key: a placeholder such as `%myplugin_level%` (or text with placeholders, at most 256 bytes) that resolves to a number per player. Empty = off. |
| `descending` | `true` | With `by`: higher numbers first. `false` puts lower numbers first. |

```toml
[sorting]
mode = "groups"
groups = ["owner", "admin", "mod", "default"]
```

### Second sort key (`by`)

With `by` set, players are ordered by group first (as before), then by the number `by` resolves
to, then by name (the client orders equal values by name). `by` works with `mode = "groups"` and
`mode = "alphabetical"` (then the number orders all players); with `mode = "none"` it is ignored
(the validator warns). It is resolved per player through the installed placeholder provider and
read together with groups and permissions, so a change shows up within about 100 ticks (5 s), or
at once after `/stab refresh` or a reload. The order is sent again only when it changed.

What counts as a number (everything else, including an unresolved placeholder, sorts last in the
group): optional `+` or `-`, digits, optional `.` and digits (`5`, `-3`, `2.5`, `.5`). Legacy color
codes (`&a`, `§a`, `&#rrggbb`) and surrounding spaces are ignored. Not numbers: empty text,
`1,234` (no thousands separators or decimal commas), `1e3`, `NaN`, `inf`, `0x10`, `5 lvl`, and
text over 64 bytes. If no provider is installed (or `general.placeholders` is off) nobody has a
number and the plain group order applies.

Resolution: a Minecraft list order is one 32-bit number, so the groups share it as equal bands:
`W = 2,000,000,000 / (listed groups + 1)`. Inside a band the value is rounded to a whole number
and clamped to `-H..=H` with `H = (W - 2) / 2`; every whole number in that range has its own
place, values beyond it tie at the end (then the name decides), and a value can never move a
player into another group. With 3 listed groups `H` is about 250 million; with the maximum of 256
listed groups it is about 3.9 million. Fractions are rounded (use a scaled placeholder such as
a value times 100 if you need decimals). Players stay at or below `100000`, so custom lines with
a higher `order` still sit above everybody. Note that the bands are wide with `by`: a custom line
that should sit between two groups needs an order in the gap (for the first group `100000 - W`),
not the 1000-step positions used without `by`.

## `[hide]`

| Key | Default | Meaning |
| --- | --- | --- |
| `permission` | `"soulshale-simpletablist.hidden"` | Holders are not listed for others (vanish). |
| `unlist_all` | `false` | List no real players at all, only `[[entries]]`. |

## `[[tab]]`

Header and footer per condition. All conditions are optional; an empty list matches everyone.
The best matching profile wins: highest `priority`, then the most conditions, then file order.
If nothing matches, no header or footer is shown, so add one tab without conditions as the
fallback. Without any tab at all, a built-in tab is used.

| Key | Default | Meaning |
| --- | --- | --- |
| `name` | `""` | Identifier, referenced by `entries.profiles`. Duplicates warn. |
| `priority` | `0` | Higher wins. May be negative. |
| `worlds` | `[]` | World names (no case). |
| `groups` | `[]` | Group names (no case). |
| `permission` | `""` | A permission the player needs. |
| `game_modes` | `[]` | `survival`, `creative`, `adventure`, `spectator` (no case). |
| `header` | `[]` | Lines, joined with a newline. Up to 40. |
| `footer` | `[]` | Lines, joined with a newline. Up to 40. |
| `name_format` | `""` | Overrides `[names] format` for this tab. |

A tab whose conditions can never match (only blank world or group entries, no valid game mode)
and a tab with empty header and footer both produce warnings.

```toml
[[tab]]
name = "nether"
priority = 10
worlds = ["world_nether"]
header = ['<gradient:#ff4d4d:#ffb347><bold>THE NETHER</bold></gradient>']
footer = ['<gray>Stay safe, {player}']
```

## `[[entries]]`

Extra lines in the player list (fake players). Up to 64.

| Key | Default | Meaning |
| --- | --- | --- |
| `id` | `""` | Unique, up to 16 letters, digits or `_`. It is the base of the fake profile name and UUID; ids that differ only in case clash. |
| `text` | `""` | The shown text (colors, tokens, animations). |
| `order` | `0` | Position in the list, higher first. Use `1000000` for the top. |
| `latency` | `0` | Latency bars in ms (0 shows full bars). |
| `skin` | `""` | A real player's name whose skin is shown (empty: default skin). |
| `profiles` | `[]` | Only for these `[[tab]]` names (empty: everyone). Unknown names warn. |

```toml
[[entries]]
id = "rules"
text = "<yellow>Read /rules"
order = 1000000
profiles = ["default"]
```

## Warnings

`validate` reports, without failing: unknown keys; clamped numbers; `{anim:x}` for an undefined
animation (in any text); duplicate profile names and entry ids; entry ids that are empty, too
long or contain odd characters; bad animation colors; animations without frames or text; tabs
that can never match; tabs with empty header and footer; entries with empty text or an unknown
profile; an unsupported `language`.
