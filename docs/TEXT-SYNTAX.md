# Text syntax

Every text value in `config.toml` uses the same syntax: header and footer lines, name formats,
animation texts and frames, and custom entry texts. This page lists every form, the order in
which they are resolved, the animation types and the rules that keep player names safe.

The examples show the conversion to MiniMessage that the plugin does. The final look in the game
depends on the client.

## Order of resolution

For each text, in this order:

1. **Tokens and animations**, in one left-to-right pass: `{player}`, `{world}`, `{time:..}`,
   `{anim:name}` and the other built-in tokens. A value inserted by a token is not scanned again.
   The only exception is an animation frame, which is expanded by design (nesting depth at most
   4, a cycle is cut).
2. **The placeholder provider** (only when `general.placeholders = true` and the text still
   contains `%` or `{`): first `%ns_param%`, then `{ns_param}`.
3. The text is cut to 4096 bytes (see [The 4096-byte cap](#the-4096-byte-cap)).
4. **Markup conversion**: legacy codes, hex forms and escapes become MiniMessage.
5. The text is cut to 4096 bytes again.
6. The server's MiniMessage parser (`Text::mini`) turns it into a text component. The parsed
   result is cached by its string.

Header and footer: each line goes through steps 1 to 5 on its own. The lines are then joined with a
newline, and a `<reset>` is inserted after a line that contains `<` (except after the last line).

## Color and format forms

| You write | Meaning | After conversion |
|---|---|---|
| `&a`, `&c`, `&7` | Legacy color (`&0` to `&9`, `&a` to `&f`, any case) | `<green>`, `<red>`, `<gray>` |
| `&l` `&o` `&n` `&m` `&k` | Bold, italic, underlined, strikethrough, obfuscated | `<bold>`, `<italic>`, `<underlined>`, `<strikethrough>`, `<obfuscated>` |
| `&r` | Reset everything | `<reset>` |
| `§a` | Same as `&a` (the section sign works in every code) | `<green>` |
| `&#7f5af0` | Hex color | `<#7f5af0>` |
| `&x&7&f&5&a&f&0` | Hex color, Spigot spelling (also with `§`) | `<#7f5af0>` |
| `{#7f5af0}` | Hex color, brace spelling | `<#7f5af0>` |
| `<#7f5af0>` | Hex color, MiniMessage spelling | passes through |
| `<red>`, `<gold>`, `<dark_gray>` | MiniMessage color names | passes through |
| `<bold>`, `<b>`, `<i>`, `<u>`, `<st>`, `<obf>`, `<!bold>` | MiniMessage decorations | pass through |
| `<gradient:#7f5af0:#2cb1ff>...</gradient>` | Gradient over the enclosed text | passes through |
| `<rainbow>...</rainbow>` | Rainbow over the enclosed text | passes through |
| `<click:run_command:/spawn>`, `<hover:show_text:'Hi'>` | Click and hover events | pass through |
| `<reset>`, `<newline>`, `<br>` | Reset, line break | pass through |
| `\<` | A literal `<` (no tag) | `\<` (kept escaped for the parser) |
| `\\` | A literal backslash | `\\` |
| `\&` | A literal `&` (no code) | `&` |
| `\{` | A literal `{` (needed only before `#hex}`) | `{` |

The recognised MiniMessage tag names are: `hover`, `click`, `color`/`colour`/`c`, `key`, `lang`,
`translate`/`tr` and their `_or` forms, `insert`, `font`, `gradient`, `rainbow`, `reset`,
`newline`/`br`, `transition`, `selector`/`sel`, `score`, `nbt`, `data`, `pride`, `shadow`,
`!shadow`, `sprite`, `head`, the 16 color names (also `grey`, `dark_grey`), `#` followed by hex
digits, and the decorations `obfuscated`/`obf`, `bold`/`b`, `strikethrough`/`st`,
`underlined`/`u`, `italic`/`i`, `em`, each also with a leading `!`. A tag longer than 2048 bytes
is plain text. Anything else that looks like a tag is not converted by this plugin; the server's
parser then decides what it does with it (it shows unknown tags as text according to the SDK
notes; not verified live).

### Before and after

```
&aGreen &lBold&r plain
  ->  <green>Green <bold>Bold<reset> plain

&l&aHi
  ->  <bold><reset><green>Hi         (a legacy color resets the formats, as in Minecraft)

&#7f5af0Violet and {#2cb1ff}blue
  ->  <#7f5af0>Violet and <#2cb1ff>blue

<gradient:#7f5af0:#2cb1ff>Soulshale</gradient> &7online
  ->  <gradient:#7f5af0:#2cb1ff>Soulshale</gradient> <gray>online

\<bold> is not bold, and 5 \& 6 stays as written
  ->  \<bold> is not bold, and 5 & 6 stays as written

&z, & and &#12 are not codes
  ->  stay as written
```

Notes:

* A legacy or hex color after a legacy format code (`&l`, `&o`, `&n`, `&m`, `&k`) inserts a
  `<reset>` first. This matches Minecraft. To keep bold, write the color first (`&a&lText`) or use
  MiniMessage tags (`<green><bold>Text`), which do not reset each other.
* A `<reset>` also ends tags opened earlier in the same text.
* The backslash does not stop token expansion. `\{player}` still becomes the name (with a
  backslash in front), because tokens are resolved before markup.
* An escaped `§` is dropped: the server rejects a text that contains `§` followed by a code
  letter.

## Built-in tokens

Token names are case-sensitive. A token has no spaces: `{ player }` and `{Player}` are not tokens.
An unknown token stays literal, braces included.

| Token | Value | Notes |
|---|---|---|
| `{player}` | The player's name | Escaped (see [Escaping](#escaping-and-why-player-names-are-safe)) |
| `{display}` | The player's name | The same as `{player}`; there is no separate display name |
| `{world}` | The world the player is in | The level name for the overworld, `<level>_nether` and `<level>_the_end` for the other dimensions, other worlds by their configured name; `world-<index>` when the name could not be found |
| `{online}` | Players online | From the server's numbers |
| `{max}` | Player slots | From the server's numbers |
| `{ping}` | The player's latency in ms | As the server reports it for the list (`-1` stays `-1`) |
| `{group}` | The player's primary group | Empty without a groups provider |
| `{prefix}`, `{suffix}` | Prefix and suffix from the groups service | Raw text as the provider returns it (usually `&` codes); trusted, not escaped |
| `{gamemode}` | `survival`, `creative`, `adventure`, `spectator` | An unknown mode number is reported as `survival` |
| `{mspt}` | Milliseconds per tick | One decimal; empty when the server does not report it |
| `{tps}` | Ticks per second | One decimal (`20.0`); empty when not reported |
| `{time:<pattern>}` | The current time | See below |
| `{anim:<name>}` | An animation | See below |

Text that belongs to nobody (a custom entry without `profiles`) is rendered once with no player:
`{player}`, `{display}`, `{world}`, `{group}`, `{prefix}`, `{suffix}` and `{gamemode}` are empty
and `{ping}` is `0`. `{online}`, `{max}`, `{tps}`, `{mspt}` and `{time:..}` work.

How braces are read: a token ends at the next `}`. If another `{` comes first, the first `{` is
literal text. `{{player}` gives `{Steve`, `{a{player}b}` gives `{aSteveb}`, `{player` gives
`{player`.

### `{time:...}`

Without an offset the time is UTC. `{time+2:HH:mm}` and `{time-5:HH:mm}` shift it by whole hours
(0 to 14, one or two digits). There is no daylight saving: use the offset that is valid now.
`{time+15:..}` is not a token and stays literal.

| Letters | Meaning | Example (2024-03-05 07:08:09 UTC) |
|---|---|---|
| `yyyy` | Year, four digits | `2024` |
| `MM` | Month, two digits | `03` |
| `dd` | Day, two digits | `05` |
| `HH` | Hour, 24-hour clock, two digits | `07` |
| `hh` | Hour, 12-hour clock, two digits (`12` for midnight and noon) | `07` |
| `mm` | Minute, two digits | `08` |
| `ss` | Second, two digits | `09` |
| `a` | `AM` or `PM` | `AM` |

Everything else is copied as it is. The letters are case-sensitive (`MM` is the month, `mm` the
minute; `YYYY` and a single `M` stay literal). Be careful: every `a` becomes AM or PM, also inside
words, so `{time:HH:mm 'at'}` prints `07:08 'AMt'`. Put plain words outside the token.

```
{time:HH:mm}            ->  07:08
{time+2:HH:mm}          ->  09:08
{time-5:hh:mm a}        ->  02:08 AM
{time:dd.MM.yyyy}       ->  05.03.2024
```

## Animations in text

`{anim:name}` inserts the current frame of `[animations.name]`. The name is case-sensitive.

* An unknown name stays literal (`{anim:name}` is shown) and `/stab reload` warns about it.
* Frames are expanded like normal text: a `frames` animation may contain tokens, placeholders and
  other animations. Nesting is limited to depth 4. A reference that would start an animation that
  is already being expanded renders as nothing.
* The text of the `typewriter`, `scroll`, `gradient`, `rainbow`, `pulse` and `blink` types is
  *not* expanded before the animation cuts or colors it. See [Tokens inside animation text](#tokens-inside-animation-text).

### Timing

All animations are driven by the server's tick counter: the step is `tick / interval`, so every
player sees the same step. The text only changes when a pass runs, so an `interval` below
`general.update_ticks` is not smoother than the update rate. Set `interval` to `update_ticks` (or
a multiple of it) for an even movement.

The cycle length in ticks is `steps * interval`.

### Types, keys and cycle lengths

| Key | Used by | Meaning |
|---|---|---|
| `type` | all | `frames` (default), `typewriter`, `scroll`, `gradient`, `rainbow`, `pulse`, `blink` |
| `interval` | all | Ticks per step, 1 to 1200 (default 10) |
| `frames` | `frames` | The texts, one per step. At least one |
| `text` | all other types | The text. Needs a non-blank value |
| `width` | `scroll` | Visible characters, 1 to 256 (default 16) |
| `colors` | `gradient`, `pulse`, `blink` | `#rrggbb`, `#rgb` or a color name. Invalid ones are skipped |
| `bounce` | `frames`, `typewriter`, `scroll`, `gradient`, `rainbow` | Run backwards at the end instead of restarting |
| `hold` | `frames`, `typewriter` | Extra steps to hold at the end |

Keys a type does not use are ignored without a warning (for example `colors` on `scroll`).

| Type | Steps in one cycle | What it shows |
|---|---|---|
| `frames` | `n + hold`, with `bounce`: `+ max(n - 2, 0)` (at least 1) | Frame 0 to n-1 (the last one for `hold` more steps), with `bounce` back down to frame 1 |
| `typewriter` | `len + 1 + hold`, with `bounce`: `+ (len - 1)` | 0 letters, 1 letter, ... all `len` letters, holds, then restarts or (bounce) erases back to 1 letter. `len` is the number of visible characters |
| `scroll` | without `bounce`: `len + width`; with `bounce`: `2 * max(len - width, 0)` (at least 1) | A window of `width` visible characters. Without bounce it wraps around with `width` blanks behind the text; with bounce it slides to the end and back, with no padding |
| `gradient` | 24, with `bounce`: 48 | Every character in its own color; the colors slide along the text |
| `rainbow` | 10, with `bounce`: 20 | Rainbow phase 0 to 9 (`<rainbow:phase>`) |
| `pulse` | `8 * number of colors` | The whole text fades from color to color and back to the first (a loop). Without valid colors: white and gold, so 16 steps. `bounce` has no effect |
| `blink` | `max(number of colors, 2)` | With 2 or more colors: the colors take turns. With 0 or 1 color: the text is shown and hidden in turns (in that color) |

Examples with the defaults of `config.toml`: `title` (gradient, bounce, interval 5) has 48 steps, so
a cycle of 240 ticks (12 s). `tip` (3 frames, interval 100) cycles in 300 ticks (15 s). `live`
(pulse, 2 colors, interval 5) has 16 steps, so 80 ticks (4 s).

Colors: the 16 Minecraft names (`black`, `dark_blue`, `dark_green`, `dark_aqua`, `dark_red`,
`dark_purple`, `gold`, `gray`, `dark_gray`, `blue`, `green`, `aqua`, `red`, `light_purple`,
`yellow`, `white`; `grey` and `dark_grey` also work) or hex (`#rrggbb`, `#rgb`). Without valid
colors, `gradient` and `pulse` use white and gold.

Formats inside the text: tags and codes in the text of `gradient`, `typewriter`, `scroll`, `pulse`
and `blink` keep working. A `gradient` colors each visible character in its own tag and
closes it again (so a long gradient does not hit the parser's nesting limit); `rainbow`, `pulse` and
`blink` wrap the whole text in one tag, unless the text could reset (it has `&r`, `<reset>` or a
color after a format code), in which case each character is wrapped so a reset cannot undo the
color.

Each visible character of a `gradient` costs about 20 bytes (`<#rrggbb>` and `</#rrggbb>` plus
the character). A gradient text of more than about 200 characters per line runs into the
[4096-byte cap](#the-4096-byte-cap).

### Tokens inside animation text

The `gradient`, `typewriter` and `scroll` animations split their `text` into single characters
before the token pass runs. So:

* In a `gradient`, `{player}` becomes `{` `p` `l` ... each in its own color tag; the token is no
  longer one piece and stays as literal text. Put the token in a normal line, or use a `frames`
  animation.
* In a `typewriter` or `scroll`, `{player}` is typed or cut character by character: while it is
  incomplete you see `{pla` as literal text, and once it is complete it becomes the name. The same
  holds for `%placeholders%`.
* `rainbow`, `pulse` and `blink` keep the text in one piece unless it contains a reset (see above),
  so tokens work in them.

This follows from the order in the code; it is described here from reading the source and was not
tested in a live client.

For the same reason a `typewriter` text with a `<gradient>` tag re-spreads the gradient over the
letters shown so far. Use one solid color for a typed line.

## Escaping and why player names are safe

The player's name is the only token that comes from the player (and `{display}`, which is the
same value). Before it is inserted it is escaped with `markup::escape`:

| Character in the name | Result |
|---|---|
| `<` | `\<` |
| `\` | `\\` |
| `&` | `\&` |
| `{` followed by `#` | `\{` |
| `§` | removed |

So a name can never open a tag, a color code, a click or hover event. With
`general.placeholders = true` the escaped value also has `%`, `{` and `}` replaced by full-width
look-alike characters, so it cannot form a placeholder for the provider. A name is inserted after
the left-to-right scan, so `{world}` in a name is not expanded either.

`{prefix}`, `{suffix}` and provider values are not escaped on purpose: they come from the server
administrator or another plugin.

## The 4096-byte cap

Every rendered text value (one header line, one footer line, one name, one entry text) is cut to
4096 bytes, at a character boundary:

* during token expansion (the output stops growing at 4096 bytes),
* after the provider call, and
* after the markup conversion.

When the cut falls in the middle of a tag or a color code (`<gradi`, `&#7f5`, `{#7f5af0`) within
the last 64 bytes, that fragment is removed too, so no half tag is shown as text; a trailing
single backslash is removed as well. The cap applies to the text after expansion: a line in the
config is limited to 1024 bytes, but a `gradient` animation can grow it.

The plugin does not know the client's own limits on header, footer or name length; keep lines
short (not verified live).

## Placeholders from providers

With `general.placeholders = true` the text is passed to the host's placeholder service once per
text, after tokens and animations. The service asks the provider of the namespace. The plugin
first resolves `%ns_param%` and, if the result still contains `{`, resolves `{ns_param}`.

* A text without `%` and `{` is not sent to the service.
* A placeholder nobody resolves stays exactly as written. An empty answer replaces it with
  nothing.
* The provider is asked on behalf of the player the text is for. For a custom entry without
  `profiles` there is no player: placeholders that need one stay literal.
* **Trust level**: a provider's value is trusted and not escaped. If it contains `&a`, `<red>` or
  `<click:...>`, they work. Only install providers you trust, and be careful with placeholders
  that return text a player typed (nicknames, chat messages). The built-in `{player}` is the safe
  way to show a name.
* Every placeholder asked costs a call into the provider on the pass thread. See
  [PERFORMANCE.md](PERFORMANCE.md).

See [PLACEHOLDERS-AND-PERMS.md](PLACEHOLDERS-AND-PERMS.md) for the placeholders that
`soulshale-perms` and `soulshale-placeholders` offer.
