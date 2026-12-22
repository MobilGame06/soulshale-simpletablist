# Placeholders and perms

Neither `soulshale-perms` nor `soulshale-placeholders` is required. Without them every built-in
`{token}` works; `{prefix}` and `{suffix}` are empty, `{group}` is empty, tabs with `groups`
never match and `%ns_param%` stays literal.

## soulshale-perms

With `soulshale-perms` installed (or any plugin that provides the host's groups service), the
plugin reads from it:

| Use | Source |
|---|---|
| `{prefix}`, `{suffix}` in names and text | The winning prefix and suffix of the player. |
| `{group}` | The first group of the player (the primary group). |
| Group formats in `[names.groups]`, `groups` of a `[[tab]]` | The player's groups, primary group first. The first group of the player that has a format wins. Group names compare without case. |
| Sorting with `[sorting] mode = "groups"` | The position of the player's best group in the `groups` list of `[sorting]`; a group not in the list sorts after all listed ones. |
| `sorting.by` | Resolved per player through the placeholder provider (any `%plugin_name%` that gives a number, or `{...}` placeholders), read every 100 ticks together with the groups. Without a provider the text stays literal, which is not a number, so nobody is ranked. |
| `permission` of a `[[tab]]` and `hide.permission` | The server's permission check for the player, which `soulshale-perms` answers. Only the nodes named in the config are asked. |

`{prefix}` and `{suffix}` are inserted as written by the provider: with perms they are raw `&`
text, so `&c[Admin] ` renders red. They are trusted and not escaped.

### When the data is read

- Groups, prefix, suffix and the permission checks of a player are cached for 100 ticks
  (5 seconds). While the player has no group at all the cache lasts 20 ticks, so a late-loading
  provider is picked up quickly.
- A change reported by the groups service (a player or a group changed) drops the cache of that
  player, or of everybody for a group change, and the list is rendered again soon after.
  `/stab reload` and `/stab refresh` also drop every cache.
- The first render after a join runs 3 ticks after the join event; one after a world change,
  respawn or game mode change runs 2 ticks after it. A regular pass runs every
  `general.update_ticks` ticks (default 5).

`/stab info` shows `active` as the groups provider once any player was seen with a group, and
`none` before that. It cannot tell "no provider" from "no player has a group".

### Placeholders registered by perms

Perms also registers the namespace `perms`, so these work in any text when `general.placeholders`
is on. Only names that exist in the perms documentation are listed:

| Placeholder | Returns |
|---|---|
| `%perms_prefix%`, `%perms_suffix%` | Prefix and suffix as raw `&` text. |
| `%perms_primary_group_name%`, `%perms_primary_group%`, `%perms_group%` | The primary group. |
| `%perms_groups%` | All groups, direct and inherited, joined by `, `. |
| `%perms_highest_group_by_weight%`, `%perms_lowest_group_by_weight%` | The player's group with the highest or lowest weight. |
| `%perms_meta_<key>%` | A meta value. |
| `%perms_group_prefix_<g>%`, `%perms_group_suffix_<g>%` | The prefix or suffix of a group. |
| `%perms_has_permission_<node>%` | true or false: the node is set to true on the player itself. No wildcards, no inheritance. |
| `%perms_check_permission_<node>%` | true or false: the permission check grants the node, wildcards included. |

For a player perms has no data for, and for text that belongs to nobody (see below), perms leaves
the placeholder unresolved.

Example, a rank line in a footer:

```toml
footer = ["<gray>Rank <white>%perms_primary_group%</white> | {anim:tip}"]
```

## soulshale-placeholders

With `general.placeholders = true` (the default), the text of every line is passed to the host's
placeholder service after the built-in tokens and animations. `%ns_param%` is resolved first,
then `{ns_param}` (the bracket form) in what is left. The service is provided by
`soulshale-placeholders` or any other plugin that registers a namespace. Text without `%` and
`{` is not sent to the service.

`/stab info` shows `yes` for the placeholder provider only after a text was actually changed by
the service. With no placeholder in the config it stays `no` even if a provider is installed.

Examples with names from the placeholders documentation:

| Placeholder | Returns |
|---|---|
| `%server_online%` | Players online. |
| `%server_tps%`, `%server_mspt%` | Tick rate and tick time. |
| `%player_ping%`, `%player_world%`, `%player_health%` | Facts about the player the text is for. `%player_health%` is unresolved until the player's data was read once. |
| `%world_is_day%` | `yes` or `no`: whether it is day in the player's world. |

The `custom` namespace of `soulshale-placeholders` lets you define your own values in its config
and use them here. See the documentation of that plugin for the full list.

## Rules

- **Order.** Built-in tokens, then `{anim:name}`, then the placeholder service, then the color
  markup. A value that comes from the service may therefore contain `&` codes, hex codes and
  MiniMessage tags, and they are applied.
- **Unresolved stays literal.** A placeholder nobody resolves stays exactly as written. An empty
  answer replaces it with nothing.
- **Trust.** Values from providers, `{prefix}` and `{suffix}` are trusted and not escaped.
  `{player}` and `{display}` are escaped, and while placeholders are on their `%`, `{` and `}`
  are replaced by look-alike characters, so a name cannot form a placeholder.
- **Text that belongs to nobody.** A custom line without `profiles` is the same for every
  player. It is rendered once with no player: `{player}`, `{display}`, `{world}`, `{group}`,
  `{prefix}`, `{suffix}`, `{ping}` and `{gamemode}` are empty or zero, and placeholders that need
  a player stay literal. Give the line `profiles` to render it per viewer with that viewer's
  values.
- **`{display}`** is the player's name, the same as `{player}`; there is no separate display
  name.
- **`{time:...}`** is UTC (`{time+2:..}` and `{time-5:..}` shift it by whole hours, 0 to 14) and
  knows `yyyy`, `MM`, `dd`, `HH`, `hh`, `mm`, `ss` and `a` (AM or PM); other characters are
  literal. See [TEXT-SYNTAX.md](TEXT-SYNTAX.md#time).
- **`{tps}` and `{mspt}`** have one decimal and are empty when the server does not report them.
- Set `general.placeholders = false` to turn the service off. `%ns_param%` then stays literal.
- **Cost.** The provider is asked inline on the pass thread, for every text that still contains
  `%` or `{`, for every viewer, at every pass. See [PERFORMANCE.md](PERFORMANCE.md#placeholders).
- **Entries and probing.** To decide whether a profile-bound custom entry needs a host entry per
  viewer, the plugin renders its text twice with a probe in place of the provider. A text that
  still contains `%` or `{` after the built-in tokens (a placeholder, or an unknown `{token}`)
  counts as viewer-dependent. See [ARCHITECTURE.md](ARCHITECTURE.md#fake-entries).
