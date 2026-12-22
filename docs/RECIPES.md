# Recipes

Complete, copy-ready `config.toml` files for common setups. Each recipe is a whole file: save
it as `plugins/soulshale-simpletablist/config.toml` and run `/stab reload`. Keys are described
in [CONFIG.md](CONFIG.md), text forms in [TEXT-SYNTAX.md](TEXT-SYNTAX.md).

All TOML of this page was checked to be valid TOML syntax with a TOML parser. The recipes were
not run on a live server. Placeholder names (`%perms_...%`, `%server_...%`, `%player_...%`) come from
[PLACEHOLDERS-AND-PERMS.md](PLACEHOLDERS-AND-PERMS.md); they need `soulshale-perms` and
`soulshale-placeholders`.

Two reminders that apply to every recipe:

* Add one `[[tab]]` without conditions as the fallback, or players who match no tab get no
  header and footer.
* Group names in `sorting.groups`, `names.groups` and `groups` must equal the names in your
  permissions plugin (case does not matter).

## 1. Rank colors from perms

The name in the list shows the prefix from `soulshale-perms`, a format per group, and the list is
sorted by rank.

```toml
[general]
update_ticks = 10

[names]
format = "{prefix}{player}{suffix}"

[names.groups]
owner = "<gradient:#ff5555:#ffaa00><bold>OWNER</bold></gradient> <white>{player}"
admin = "<red><bold>ADMIN</bold> <white>{player}"
mod   = "<aqua>MOD <white>{player}"
vip   = "<gold>VIP <white>{player}"

[sorting]
mode = "groups"
groups = ["owner", "admin", "mod", "vip", "default"]

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["", "<gray>Rank <white>{group}  <dark_gray>|  <gray>Ping <white>{ping}ms", ""]
```

How it works: a group with a format in `[names.groups]` uses it (the first of the player's groups
that has one wins, primary group first); everyone else uses `[names] format`. The sort order uses
the best listed group.

## 2. Per-world tabs

```toml
[general]
update_ticks = 10

[[tab]]
name = "overworld"
worlds = ["world"]
header = ["", "<green><bold>OVERWORLD</bold>", ""]
footer = ["<gray>World <white>{world}  <dark_gray>|  <gray>Mode <white>{gamemode}"]

[[tab]]
name = "nether"
priority = 10
worlds = ["world_nether"]
header = ["", "<gradient:#ff4d4d:#ffb347><bold>THE NETHER</bold></gradient>", ""]
footer = ["<gray>Stay safe, {player}"]

[[tab]]
name = "end"
priority = 10
worlds = ["world_the_end"]
header = ["", "<light_purple><bold>THE END</bold>", ""]
footer = ["<gray>Watch the void"]

[[tab]]
name = "other"
priority = -1
header = ["", "<gray>World <white>{world}", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]
```

The names `world`, `world_nether` and `world_the_end` are the defaults for a level named `world`.
Use the names of your server's worlds. Run with a header that prints `{world}` first if you are
unsure (see [TROUBLESHOOTING.md](TROUBLESHOOTING.md#7-world-shows-world-3)).

## 3. A staff tab

Staff see TPS, MSPT and the mode; everyone else sees a plain tab. The staff tab has a higher
priority.

```toml
[general]
update_ticks = 10

[[tab]]
name = "public"
header = ["", "<aqua><bold>MY SERVER</bold>", "<gray>{online}/{max} online", ""]
footer = ["", "<gray>Ping <white>{ping}ms", ""]

[[tab]]
name = "staff"
priority = 100
permission = "soulshale-simpletablist.staff"
header = ["", "<red><bold>STAFF</bold>", "<gray>Mode <white>{gamemode}  <dark_gray>|  <gray>World <white>{world}", ""]
footer = [
  "",
  "<gray>TPS <white>{tps}  <dark_gray>|  <gray>MSPT <white>{mspt}  <dark_gray>|  <gray>Ping <white>{ping}ms",
  "<gray>Online <white>{online}<dark_gray>/<white>{max}",
  "",
]
```

`soulshale-simpletablist.staff` is Op by default. Grant it to a group with your permissions plugin.
A change of permissions takes up to 5 seconds to show (the check is cached for 100 ticks).

## 4. Vanish

Players with `soulshale-simpletablist.hidden` are not listed for other players. They still see
themselves, and they are still in the world: this is the list only.

```toml
[hide]
permission = "soulshale-simpletablist.hidden"

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]
```

Grant the node to staff with your permissions plugin. `{online}` counts the players the server
has online, vanished ones included. For an event lobby where nobody should see the other players,
use `unlist_all`:

```toml
[hide]
unlist_all = true
```

With `unlist_all`, each player sees only themselves among the real players, plus the custom
entries.

## 5. An event banner without a countdown

The plugin has no scheduler for dates. A banner is a tab or entries you switch by editing the file
and running `/stab reload`; the banner itself can pulse and blink.

```toml
[animations.event]
type = "pulse"
text = "<bold>SUMMER EVENT</bold>"
colors = ["#ffd24d", "#ff7a3d"]
interval = 5

[animations.live]
type = "blink"
text = "<bold>LIVE</bold>"
colors = ["#ff5555", "#ffaaaa"]
interval = 10

[[tab]]
name = "default"
header = ["", "{anim:event} {anim:live}", "<gray>Join the event at <white>/warp event", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]

[[entries]]
id = "event"
text = "{anim:event}"
order = 1000000
```

The entry has no `profiles`, so it is one fake player shown to everyone, on top of the list
(any order above 100000 is above all real players).

## 6. Rotating tips

`frames` shows one text at a time. One frame lasts `interval` ticks; here 5 seconds.

```toml
[animations.tips]
type = "frames"
interval = 100
frames = [
  "<#2cb1ff>Tip <dark_gray>» <gray>Use <white>/spawn</white> to go back to the start",
  "<#2cb1ff>Tip <dark_gray>» <gray>Read the <white>/rules</white>",
  "<#2cb1ff>Tip <dark_gray>» <gray>Be kind to each other",
]

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["", "{anim:tips}", ""]
```

Use `hold` to keep the last frame longer, and `bounce = true` to play the frames back and forth.
Frames may contain tokens such as `{player}` and placeholders.

## 7. A news marquee

`scroll` moves a window of `width` characters over the text. Pad the text with spaces so the
gap between repeats is visible.

```toml
[animations.news]
type = "scroll"
text = "  Welcome to My Server!  Vote with /vote for rewards!  Have fun!  "
width = 30
interval = 2

[general]
update_ticks = 2

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["", "<aqua>{anim:news}", ""]
```

`interval = 2` with `update_ticks = 2` moves one character every 2 ticks (10 characters per
second). The window cuts the text per character, so keep tokens out of the scrolled text (see
[TEXT-SYNTAX.md](TEXT-SYNTAX.md#tokens-inside-animation-text)).

## 7b. Rank players by a level inside their group

Needs a plugin that provides a numeric placeholder (here `%myplugin_level%`). Within each group the
highest level is on top; players without a number are last; equal levels are sorted by name. Set
`descending = false` for lowest first.

```toml
[sorting]
mode = "groups"
groups = ["owner", "admin", "mod", "default"]
by = "%myplugin_level%"
descending = true
```

Without `groups` and with `mode = "alphabetical"` the level orders all players. Updates show within
about 100 ticks. Check `/stab info` (it shows the sort key). Custom lines with an `order` that sit
between groups need the wider layout described in [CONFIG.md](CONFIG.md#second-sort-key-by).

## 8. Section header lines inside the list

Custom entries are fake players that take a row. Their `order` is compared with the order of real
players. With `sorting.groups = ["owner", "admin", "mod", "default"]` the real players have the
values 100000 (owner), 99000, 98000 and 97000 (default), and 96000 for players in no listed group.
An entry with a value between two of them sits between those groups.

```toml
[sorting]
mode = "groups"
groups = ["owner", "admin", "mod", "default"]

[[entries]]
id = "staff_head"
text = "<gold><bold>-- STAFF --"
order = 100500

[[entries]]
id = "player_head"
text = "<gray><bold>-- PLAYERS --"
order = 97500

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]
```

Order values: real players get `100000 - 1000 * index`; use `x500` values to sit between two groups.
How the client orders equal values is not verified live, and neither is whether fake entries
count in `{online}`.

## 9. A German server

```toml
[general]
language = "de"
update_ticks = 10

[names]
format = "{prefix}{player}{suffix}"

[sorting]
mode = "groups"
groups = ["owner", "admin", "mod", "default"]

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MEIN SERVER</bold>", "<gray>Willkommen, <white>{player}", ""]
footer = [
  "",
  "<gray>Spieler online: <white>{online}<dark_gray>/<white>{max}  <dark_gray>|  <gray>Ping: <white>{ping}ms",
  "<gray>Uhrzeit: <white>{time+1:HH:mm}",
  "",
]
```

`language = "de"` switches the messages of `/stab` to German. The file is UTF-8, so umlauts
work. `{time+1:HH:mm}` is UTC plus one hour; the plugin has no daylight saving, change the offset
twice a year or use a placeholder provider for local time.

## 10. A minimal tab

The least work: one tab, no animation, one update per second.

```toml
[general]
update_ticks = 20

[[tab]]
name = "default"
header = ["<bold>My Server</bold>", "<gray>{online}/{max} online"]
footer = ["<gray>Ping {ping}ms"]
```

## 11. A lobby and a survival server on one network

Run the plugin on each server with its own config. The plugin only knows its own server: `{online}`
and `{max}` are that server's numbers.

Lobby server (`config.toml` on the lobby):

```toml
[general]
update_ticks = 5

[animations.title]
type = "gradient"
text = "<bold>NETWORK LOBBY</bold>"
colors = ["#7f5af0", "#2cb1ff", "#00e0b8"]
interval = 5
bounce = true

[[tab]]
name = "lobby"
header = ["", "{anim:title}", "<gray>Pick a server with the compass", ""]
footer = ["", "<gray>Lobby <white>{online}<dark_gray>/<white>{max}", ""]

[[entries]]
id = "net"
text = "<dark_gray><st>      </st> <gray>play.example.org <dark_gray><st>      </st>"
order = -1000
```

Survival server:

```toml
[general]
update_ticks = 10

[[tab]]
name = "nether"
priority = 10
worlds = ["world_nether"]
header = ["", "<gradient:#ff4d4d:#ffb347><bold>SURVIVAL: NETHER</bold></gradient>", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]

[[tab]]
name = "survival"
header = ["", "<green><bold>SURVIVAL</bold>", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}  <dark_gray>|  <gray>Ping <white>{ping}ms"]
```

Player counts of the whole network need a placeholder provider that knows the proxy; this plugin
does not read the network.

## 12. Values with placeholders

Provider values use `%namespace_param%` (the host resolves it) or `{namespace_param}` (resolved
after the built-in tokens, so the name must not be a built-in one such as `{online}`).

```toml
[general]
placeholders = true
update_ticks = 10

[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = [
  "<gray>Online <white>%server_online%<dark_gray>  |  <gray>Ping <white>%player_ping%ms",
  "<gray>TPS <white>%server_tps%<dark_gray>  |  <gray>Rank <white>%perms_primary_group%",
  "<gray>Daytime <white>%world_is_day%",
]
```

Without `soulshale-placeholders` the `%...%` text stays as written (`/stab info` shows the
provider state). `{player}`-style built-in tokens keep working. Provider values are trusted and not
escaped (see [TEXT-SYNTAX.md](TEXT-SYNTAX.md#placeholders-from-providers)).

## 13. Different tabs per game mode

```toml
[[tab]]
name = "default"
header = ["", "<bold><#7f5af0>MY SERVER</bold>", ""]
footer = ["<gray>Online <white>{online}<dark_gray>/<white>{max}"]

[[tab]]
name = "creative"
priority = 10
game_modes = ["creative"]
header = ["", "<light_purple><bold>CREATIVE</bold>", ""]
footer = ["<gray>Build something nice, {player}"]

[[tab]]
name = "spectator"
priority = 10
game_modes = ["spectator"]
header = ["", "<gray><bold>SPECTATING</bold>", ""]
footer = ["<gray>You are watching"]
```

The game mode is read at each pass and on a game mode change (the pass runs 2 ticks after the
change).

## 14. An animated header with everything

A pulsing line, a gradient title that slides, a typed welcome and a rainbow, together.

```toml
[general]
update_ticks = 4

[animations.title]
type = "gradient"
text = "<bold>S O U L S H A L E</bold>"
colors = ["#7f5af0", "#2cb1ff", "#00e0b8"]
interval = 4
bounce = true

[animations.rainbow]
type = "rainbow"
text = "<bold>~ WELCOME ~</bold>"
interval = 4

[animations.type]
type = "typewriter"
text = "<#2cb1ff>Have a great stay"
interval = 4
hold = 10

[animations.live]
type = "pulse"
text = "●"
colors = ["#00e0b8", "#138f78"]
interval = 4

[[tab]]
name = "default"
header = ["", "{anim:title}", "{anim:rainbow}", "{anim:type}", ""]
footer = ["", "{anim:live} <gray>Online <white>{online}<dark_gray>/<white>{max}", ""]
```

Each animated line changes every pass, so every player receives a packet every 4 ticks (see
[PERFORMANCE.md](PERFORMANCE.md)). For servers with many players use a larger `update_ticks`.
