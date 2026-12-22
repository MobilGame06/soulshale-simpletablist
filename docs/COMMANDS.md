# Commands and permissions

The command is `/stab`. The aliases `/simpletablist` and `/tablist` do the same. Without a
subcommand the help is shown.

## Subcommands

| Command | Permission | Default | What it does |
|---|---|---|---|
| `/stab help` | `soulshale-simpletablist.command` | everyone | Lists the subcommands you may use. |
| `/stab reload` | `soulshale-simpletablist.reload` | Op | Reads `config.toml` again. Reports the number of tabs, animations and custom lines and every warning. An invalid file is refused and the old settings stay. |
| `/stab info` | `soulshale-simpletablist.info` | Op | Version, counts, update interval, players online, players with the list switched off, the groups provider, whether a placeholder provider is installed, average pass time, packets sent and skipped. |
| `/stab toggle` | `soulshale-simpletablist.toggle` | everyone | Switches the plugin's tab list off or on for you only. |
| `/stab preview <profile> [seconds]` | `soulshale-simpletablist.preview` | Op | Shows you the tab `<profile>` for a number of seconds. |
| `/stab profile` | `soulshale-simpletablist.command` | everyone | Shows which tab you see now. |
| `/stab animations` | `soulshale-simpletablist.command` | everyone | Lists the names of the defined animations. |
| `/stab refresh` | `soulshale-simpletablist.reload` | Op | Renders every player's list again at the next pass. |

`<profile>` is the `name` of a `[[tab]]`. The exact argument forms and the console behaviour are
those of the running plugin; `/stab help` shows them.

## Other permission nodes

| Node | Default | Meaning |
|---|---|---|
| `soulshale-simpletablist.hidden` | false | Holders are not listed for others. The node can be changed with `hide.permission`. |
| `soulshale-simpletablist.staff` | Op | Not checked by the plugin on its own. The `staff.toml` preset uses it as a tab condition. |

All nodes with their defaults:

| Node | Default |
|---|---|
| `soulshale-simpletablist.command` | true |
| `soulshale-simpletablist.reload` | Op |
| `soulshale-simpletablist.info` | Op |
| `soulshale-simpletablist.toggle` | true |
| `soulshale-simpletablist.preview` | Op |
| `soulshale-simpletablist.hidden` | false |
| `soulshale-simpletablist.staff` | Op |

With `soulshale-perms` installed, grant or deny any node through it, for example
`/perms group default permission set soulshale-simpletablist.toggle false`. Check the syntax in
the perms documentation.
