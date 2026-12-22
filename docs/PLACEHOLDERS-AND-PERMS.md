# Placeholders and perms

Neither `soulshale-perms` nor `soulshale-placeholders` is required. Without them every built-in
`{token}` works; `{prefix}` and `{suffix}` are empty and `%ns_param%` stays literal.

## soulshale-perms

With `soulshale-perms` installed, the plugin reads from its groups service:

| Use | Source |
|---|---|
| `{prefix}`, `{suffix}` in names and text | The winning prefix and suffix of the player. |
| `{group}`, group formats in `[names.groups]`, group conditions of `[[tab]]` | The player's groups, primary group first. |
| Sorting with `[sorting] mode = "groups"` | The order of the `groups` list against the player's groups. |
| `permission` of a `[[tab]]` and `hide.permission` | The server's permission check, which `soulshale-perms` answers. |

`/stab info` shows which groups provider answers.

Perms also registers the namespace `perms`, so these work in any text when a placeholder resolver
is available (see below). Only names that exist in the perms documentation are listed:

| Placeholder | Returns |
|---|---|
| `%perms_prefix%`, `%perms_suffix%` | Prefix and suffix as raw `&` text. |
| `%perms_group%`, `%perms_primary_group%`, `%perms_primary_group_name%` | The primary group. |
| `%perms_groups%` | All groups, joined by `, `. |
| `%perms_highest_group_by_weight%`, `%perms_lowest_group_by_weight%` | The group with the highest or lowest weight. |
| `%perms_meta_<key>%` | A meta value. |
| `%perms_group_prefix_<g>%`, `%perms_group_suffix_<g>%` | The prefix or suffix of a group. |
| `%perms_has_permission_<node>%`, `%perms_check_permission_<node>%` | true or false. |

For a player without data, or for the console, perms leaves the placeholder unresolved.

Example, a rank line in a footer:

```toml
footer = ["<gray>Rank <white>%perms_primary_group%</white> | {anim:tip}"]
```

## soulshale-placeholders

With `general.placeholders = true` (the default), text is passed to the placeholder service after
the built-in tokens and animations. `%ns_param%` and `{ns_param}` are both recognized. The
service is provided by `soulshale-placeholders` or any other plugin that registers a namespace.
`/stab info` shows whether a provider is installed.

Examples with names from the placeholders documentation:

| Placeholder | Returns |
|---|---|
| `%server_online%` | Players online. |
| `%server_tps%`, `%server_mspt%` | Tick rate and tick time. |
| `%player_ping%`, `%player_world%`, `%player_health%` | Facts about the player the text is for. |
| `%world_is_day%` | Whether it is day in the player's world. |

The `custom` namespace of `soulshale-placeholders` lets you define your own values in its config
and use them here. See the documentation of that plugin for the full list.

## Rules

- A placeholder nobody resolves stays exactly as written. An empty answer replaces it with
  nothing.
- Values from providers are trusted and are not escaped.
- Set `general.placeholders = false` to turn provider lookups off.
