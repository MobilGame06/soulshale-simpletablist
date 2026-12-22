# Commands and permissions

The command is `/stab`. The aliases `/simpletablist` and `/tablist` do the same. Without a
subcommand the help is shown. Every command needs `soulshale-simpletablist.command` (default:
everyone) and then the node of its subcommand.

A subcommand a sender has no node for is not offered in tab completion, is not run and is not
listed in `/stab help`. The console may run everything that needs no player.

## Subcommands

| Command | Node | Default | Console | What it does |
|---|---|---|---|---|
| `/stab help` | `soulshale-simpletablist.command` | everyone | yes | Lists the subcommands the sender may use. Says so when there are none. |
| `/stab reload` | `soulshale-simpletablist.reload` | Op | yes | Reads `config.toml` again and applies it. Reports the number of profiles (`[[tab]]`), animations and custom lines, then the warnings (at most 10 lines, each cut at 200 characters, then "... and N more"). An invalid file is refused, the old settings stay, and its errors are listed the same way. |
| `/stab info` | `soulshale-simpletablist.info` | Op | yes | Version, counts, update interval, players online, players with the list switched off, whether placeholders are on, the groups provider, whether a placeholder provider has answered, the average render pass in microseconds, and packets sent and skipped since the start. |
| `/stab toggle` | `soulshale-simpletablist.toggle` | everyone | no | Switches the header and footer off or on for the sender only. See [Toggle](#toggle). |
| `/stab preview <profile> [seconds]` | `soulshale-simpletablist.preview` | Op | no | Shows the sender the profile `<profile>` for 1 to 300 seconds (default 10). |
| `/stab profile [players]` | `soulshale-simpletablist.info` | Op | yes, with a player | Shows which profile each of the given players saw at the last render pass. Without an argument it is the sender. Takes names and selectors such as `@a`. |
| `/stab animations` | `soulshale-simpletablist.info` | Op | yes | Lists the names of the defined animations (at most 50, then "... and N more"). |
| `/stab refresh` | `soulshale-simpletablist.reload` | Op | yes | Forgets the cached group, prefix and permission data of every player, so the next pass reads them again and renders everything. Packets go out only for what changed. |

`/stab profile` and `/stab animations` need the `info` node, not only the root node. `refresh`
shares the `reload` node.

### Arguments

- `<profile>` is the `name` of a `[[tab]]`. Case does not matter and surrounding spaces are
  ignored. A name with spaces must be typed in double quotes (`/stab preview "Night Mode" 30`);
  tab completion adds the quotes. A `[[tab]]` without a name cannot be previewed or suggested.
  An unknown name lists the available profiles (at most 20).
- `[seconds]` is a whole number from 1 to 300. A number outside the range, text or a number too
  large for the game is refused by the command parser before the plugin runs, so the line turns
  red while typing. A preview ends on its own, when the player leaves or when the server stops;
  it survives `/stab reload`. With no `[[tab]]` in the config there is nothing to preview (the
  built-in fallback tab is not a profile).
- `[players]` of `/stab profile` is a player argument: a name or a selector with several targets.
  Equal targets are listed once, at most 20 lines are printed, then "... and N more". No match
  gives "not online". From the console a player is required.

### Toggle

`/stab toggle` removes the header and footer for the sender (the profile still counts as
selected, `/stab profile` still shows it) and removes the custom lines that have `profiles` for
that player. It does not undo the plugin's other work: the name format, the sort order, hiding and
custom lines without `profiles` stay in effect. The setting is not saved: it is
gone when the player leaves the server. It survives `/stab reload`.

### `/stab info` fields

| Field | Meaning |
|---|---|
| Version | The plugin version |
| Profiles, Animations, Entries | Counts from the loaded config |
| Update interval | `general.update_ticks` in ticks and seconds |
| Online | Players seen at the last pass |
| Switched off | Players who ran `/stab toggle` |
| Placeholders | `on` or `off`: the `general.placeholders` setting |
| Groups provider | Names of the plugins that provide groups, or `none` |
| Placeholder provider | `yes` once a placeholder text was changed by a provider (see [PLACEHOLDERS-AND-PERMS.md](PLACEHOLDERS-AND-PERMS.md)) |
| Render pass (avg.) | A moving average of the pass time in microseconds |
| Packets | Sent and skipped since the plugin started. See [PERFORMANCE.md](PERFORMANCE.md#reading-stab-info) |

### `/stab profile` output

One line per player: `<name> sees the profile <profile>.`, or `<name> sees no tab list profile.`
when no `[[tab]]` matched at the last pass. The profile is the one of the last pass: a player who
joined a moment ago may show nothing yet. A running preview counts as the profile.

### `/stab refresh`

Drops the cached group, prefix and permission data of everybody, so the next pass reads them
again. The message says every tab list is redrawn at the next pass; the packets still go out only
for texts that changed.

### Output

Everything a command prints is escaped: profile names, player names, animation names and every
warning or error from the config are shown as plain text and cannot open a click or hover
event. Messages follow `general.language` (`en`, `de` or `auto`); any other value gives English. With `auto` each player gets the language of their game client (`de_*` is German, everything else English); the console uses `general.fallback_language`. `/stab info` shows the setting and, with `auto`, the language detected for you.

## Permission nodes

The plugin registers these nodes with their defaults. The host does not expand wildcards;
`soulshale-perms` does.

| Node | Default | Meaning |
|---|---|---|
| `soulshale-simpletablist.command` | everyone | The root of every command and `help`. |
| `soulshale-simpletablist.reload` | Op | `reload` and `refresh`. |
| `soulshale-simpletablist.info` | Op | `info`, `profile` and `animations`. |
| `soulshale-simpletablist.toggle` | everyone | `toggle`. |
| `soulshale-simpletablist.preview` | Op | `preview`. |
| `soulshale-simpletablist.hidden` | nobody | Holders are not listed for other players. The node can be changed with `hide.permission`; an empty value turns hiding by permission off. |
| `soulshale-simpletablist.staff` | Op | Not checked by the plugin itself. The `staff.toml` preset uses it as the `permission` of a tab. |

With `soulshale-perms` installed, grant or deny any node through it, for example
`/perms group default permission set soulshale-simpletablist.toggle false`. Check the exact
syntax in the perms documentation. A tab's `permission` and the `hide.permission` are read at
most every 100 ticks (5 seconds), see [PLACEHOLDERS-AND-PERMS.md](PLACEHOLDERS-AND-PERMS.md).
