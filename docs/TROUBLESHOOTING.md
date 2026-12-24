# Troubleshooting

Each entry is: symptom, cause, fix. Start with `/stab info`, `/stab profile` and the server log:
the plugin logs a line at startup (`N profile(s), N animation(s), N entr(y/ies), update every N
tick(s)`) and every config problem with its path.

Quick checks:

| Command | Tells you |
|---|---|
| `/stab info` | Version, counts, interval, players online, players with the list switched off, placeholders on or off, groups provider, placeholder provider, average pass time, packets sent and skipped |
| `/stab profile [players]` | Which `[[tab]]` each player saw at the last pass |
| `/stab animations` | The names of the defined animations |
| `/stab reload` | Re-reads the file and prints the warnings (or the errors if the file is invalid) |
| `/stab refresh` | Drops the cached group, prefix and permission data of everybody |

## Nothing shows

### 1. No header, no footer, no custom names at all

Cause: the plugin is not loaded or not enabled, or it is loaded and every `[[tab]]` fails to
match.

Fix: look for the startup line in the log and run `/stab info`. If `/stab` is unknown see
[entry 3](#3-stab-is-unknown-or-says-no-permission). If it answers, run `/stab profile`; "sees no
tab list profile" means no `[[tab]]` matched (see the next entry).

### 2. The header is empty for some players only

Cause: no `[[tab]]` matched them. If no tab matches, no header or footer is shown. The built-in
fallback tab is used only when the config has no `[[tab]]` at all.

Fix: add one tab without conditions as the fallback, with a low priority:

```toml
[[tab]]
name = "default"
priority = -1000
header = ["<gray>Welcome, {player}"]
```

Then `/stab profile <player>` shows which tab each player gets.

### 3. `/stab` is unknown or says no permission

Cause: the plugin did not load (check the log for an error from `soulshale-simpletablist`), or the
player lacks `soulshale-simpletablist.command` (default: everyone). A subcommand a player has no
node for is hidden from tab completion and from `/stab help`.

Fix: the aliases are `/simpletablist` and `/tablist`. `reload`, `refresh`, `info`, `profile`,
`animations` and `preview` default to Op. Grant the node with your permissions plugin. The host
does not expand wildcards by itself; `soulshale-perms` does.

### 4. Changes to `config.toml` have no effect

Cause: the file is only read at start and at `/stab reload`. Or it is the wrong file: the path is
`plugins/soulshale-simpletablist/config.toml`.

Fix: run `/stab reload` and read its output. If it reports an error, the old config is still
active (see [entry 11](#11-the-config-is-invalid-at-start) and
[entry 12](#12-reload-fails)).

## Placeholders and tokens

### 5. `%player_ping%` (or any placeholder) stays literal

Causes, in order of likelihood:

* `general.placeholders = false`. `/stab info` shows `Placeholders: off`.
* No plugin that provides the namespace is installed (`soulshale-placeholders` or another
  provider). `/stab info` shows `Placeholder provider: no` until a text was actually changed by a
  provider, so with no placeholder text in the config it stays `no` even if a provider is installed.
* The namespace or parameter does not exist. A placeholder nobody resolves stays exactly as
  written. Check the provider's documentation for the exact name.
* The text belongs to nobody (a custom entry without `profiles`): placeholders that need a
  player stay literal. Add `profiles = ["tabname"]` to render the entry per viewer.

### 6. `{player}` or another `{token}` shows as written

Causes:

* A typo. Tokens are case-sensitive (`{Player}` is not a token) and take no spaces (`{ player }`).
* An unbalanced brace. A token ends at the next `}`; a second `{` before it makes the first one
  literal.
* The token is inside the text of a `gradient`, `typewriter` or `scroll` animation, which cuts
  the text into characters first (see
  [Tokens inside animation text](TEXT-SYNTAX.md#tokens-inside-animation-text)).
* `{anim:name}` where `name` is not defined: it stays literal and reload warns.

Fix: put dynamic tokens in a normal line or in a `frames` animation.

### 7. `{world}` shows `world-3`

Cause: the plugin could not find the name of the world. It learns names from `WorldLoad` events
and by asking for the level name, `<level>_nether`, `<level>_the_end` and every world named in a
`[[tab]]` `worlds` list. Other worlds fall back to `world-<index>`.

Fix: add the world to the `worlds` list of any `[[tab]]` (even a tab you do not otherwise need,
for example with a low priority) and run `/stab reload`.

### 8. A tab with `worlds = [...]` never matches

Cause: the world name does not equal what the plugin thinks it is. World names compare without
case, but must otherwise be equal. For the default world's dimensions the names are
`<level-name>`, `<level-name>_nether` and `<level-name>_the_end`. Check `{world}` in a header to
see the name the plugin uses. Also check the very first render after a join: the immediate first
header does not know groups or permissions, and the world may be unknown, so a tab limited to
worlds can match one pass later (3 ticks).

### 9. `{tps}` and `{mspt}` are empty

Cause: the server did not report them (or reported a non-finite number). They are empty then.

Fix: nothing to configure. `%server_tps%` and `%server_mspt%` from a placeholder provider are
an alternative.

## Prefixes, groups and sorting

### 10. The prefix is empty right after joining

Cause: the groups provider (`soulshale-perms`) loads a player in its own join handler. The
plugin's immediate first header is rendered before that, with no groups, prefix or suffix. The
list name and sort order are first set by the pass 3 ticks after the join. While a player has no
group at all, the groups are read again every 20 ticks, otherwise every 100 ticks.

Fix: nothing, normally. If the prefix is still empty seconds later, `soulshale-perms` is not
installed or the player has no group and no prefix (see
[entry 26](#26-soulshale-perms-is-not-installed)). `/stab refresh` drops the cache.

### 11. The config is invalid at start

Cause: the file has a TOML syntax error or a wrong type, for example `tab[1].header: invalid type:
string "x", expected a sequence`. Every error is logged as `config error: <path>: <reason>`, followed
by `using the built-in default config until the file is fixed`.

Fix: correct the file and run `/stab reload`. Until then the plugin runs with the embedded default
config. Common causes:

| Message begins with | Meaning |
|---|---|
| `syntax:` | Not valid TOML (a missing quote, bracket or `=`) |
| `tab[i].header:` | Wrong type: `header` must be a list of strings: `header = ["a", "b"]` |
| `tab: expected an array of tables` | `[tab]` was written instead of `[[tab]]` |
| `entries: expected an array of tables` | `[entries]` instead of `[[entries]]` |
| `animations: expected a table` | `animations = ...` instead of `[animations.name]` |
| `file is N bytes, at most 1048576 allowed` | The file is larger than 1 MiB |
| `... N items, at most M allowed` | A list is over its limit (see CONFIG.md) |
| `... N bytes is longer than 1024 bytes` | A text value is over 1024 bytes |

The file must be UTF-8. A byte order mark is ignored; a file in another encoding is refused
(`config.toml is not valid UTF-8`).

### 12. Reload fails

Cause: the same as above. At `/stab reload` the old settings stay active, the message
`Reload failed. The old settings stay active.` is printed, followed by up to 10 errors (each cut at
200 characters, then "... and N more").

Fix: correct the errors in the order shown and reload again. To get a fresh default file, delete
`config.toml` and run `/stab reload`: the plugin asks the host to write the default file again
(from the SDK notes; not verified live).

### 13. Names are not sorted the way I want

Causes:

* `sorting.groups` is empty. With `mode = "groups"` and no groups, every player has the same
  order and nothing is sent.
* The group names in `sorting.groups` do not equal the player's group names (they compare
  without case, but must otherwise be equal). With no groups provider, nobody has groups, so
  everyone ranks last.
* `mode = "alphabetical"` or `"none"` send no order of their own; the client decides.
* Players with equal values are ordered by the client (how: not verified live).
* A custom entry with an `order` above `100000` is placed above every real player; a lower one is
  between or below them. The values of real players are `100000 - index * 1000` for the group at
  `index` in `sorting.groups` (0-based), and one step lower than the lowest listed value for
  players whose group is not listed.

Fix: list the groups as `/perms` names them; check `{group}` in a header.

### 14. Sorting uses a different group than the name format

By design. The sort order uses the best (lowest index) group among all groups of the player that
appears in `sorting.groups`. The name format uses the first of the player's groups (primary first)
that has an entry in `[names.groups]`. `{group}` is the primary group.

### 15. The list name is not colored

Causes:

* The name format renders to just the player's name. Then the plugin resets the list name, which
  keeps the server's own look (team colors).
* `{prefix}` is empty (see entry 10, 26).
* The host does not support `set_list_name`: the log says `set_list_name is not supported by this
  server; skipped` (see [entry 33](#33-an-sdk-call-is-not-supported-by-this-server)).
* Another plugin sets the list name too and wins.

### 16. A hidden player is still visible to themselves

By design. A player always sees themselves in their own list. Hiding only removes the list entry
for other viewers; it is not a vanish (the player is still in the world and visible there).

### 17. A hidden player is still visible to others

Causes: the player does not hold `soulshale-simpletablist.hidden` (the default is nobody; Op does
not have it), or `hide.permission` was changed in the config. The permission is cached for 100
ticks (5 seconds); `/stab refresh` applies a change at the next pass. A wildcard only works if your
permissions plugin expands it. The host does not.

## Custom entries

### 18. A custom line shows the same text to everybody

Cause: an entry without `profiles` is rendered once, with no player. `{player}`, `{ping}`, `{group}`
and similar are empty. This is intended: it is one fake player for everyone.

Fix: set `profiles = ["tabname"]` to render the entry per viewer. Then a text that uses
viewer-bound values gets its own host entry per viewer (see
[Fake entries](ARCHITECTURE.md#fake-entries)).

### 19. A custom line is missing for one player

Causes:

* The entry has `profiles` and the player's current tab is not among them.
* The player ran `/stab toggle`: profile-bound entries are removed for that player (entries
  without `profiles` stay).
* The entry's `id` appears twice: the first one is shown, the second is ignored. Reload warns
  about duplicate ids.
* The server's limit of tab entries was reached (next entry).

### 20. "the server's limit of tab list entries is reached"

Cause: the host allows at most 4096 entries per plugin. Global entries and shared per-viewer
entries use 1 handle each. An entry with `profiles` whose text depends on the viewer uses 1
handle per viewer: 64 such entries and 100 viewers would be 6400. A leftover `%...%` or unknown
`{...}` in a profile-bound entry (with placeholders on) also makes it viewer-dependent.

Fix: remove `{player}`-style tokens from entries, use fewer profile-bound entries, or give the
entry no `profiles`. Existing entries are kept; new ones are not added until the next pass.

### 21. The skin of an entry is not shown

Causes:

* `skin` is empty (default skin) or misspelled. It must be the name of a real account.
* The lookup is in progress. The default skin is shown until it arrives; the entry is updated
  afterwards.
* The lookup failed (no network, rate limit, unknown name). It is tried again after 10 minutes.
  Check the name and the server's access to the session servers.
* Skins are looked up with the host's offline profile lookup; there is no config to tune it.

### 22. Rows jump or flicker when an entry changes

Cause: each change of an entry's text, order, latency or skin re-sends the whole entry. An
animation inside the text of an entry changes it every step. Whether the client shows that as
flicker is not verified live.

Fix: use a slower `interval` for animations that you put in entry text, or put the animation in
the header or footer.

## Text and colors

### 23. Colors are very dark or invisible (reload warns "very dark")

Cause: the warning appears for an animation color with a relative luminance below 0.05 (for
example `black`, `dark_blue`, `#101010`, `#333333`). On the dark tab list such text is hard to see.
`dark_gray` (`#555555`), `dark_red` and `dark_purple` do not warn.

Fix: use a lighter color. The warning does not stop the plugin.

### 24. A gradient or long text is cut off (4096 bytes)

Cause: each rendered text value is capped at 4096 bytes. A `gradient` animation writes about 20
bytes per visible character, so a text with more than about 200 characters per line hits the cap.
When the cut falls inside a tag the half tag is removed.

Fix: shorten the text or split it over several lines; use `<gradient:...>` tags for long static
text (one tag for the whole text) instead of a `gradient` animation.

### 25. Formats disappear after a color code

Cause: a legacy or hex color after a legacy format code resets the formats, as in Minecraft:
`&l&aText` is not bold. Use MiniMessage tags (`<green><bold>Text`) or write the color first
(`&a&lText`).

### 26. `soulshale-perms` is not installed

Effect: `{prefix}`, `{suffix}` and `{group}` are empty; `names.groups` and the `groups` of a
`[[tab]]` never match; `sorting.mode = "groups"` gives everyone the same rank; the permission
check of a tab and of `hide.permission` is answered by the server's default (nodes with the default
nobody are false, Op nodes are true for Ops). Everything else works. The plugin does not need
perms; use a `permission` condition and per-game-mode or per-world tabs instead of groups.

### 27. `soulshale-placeholders` is not installed

Effect: `%ns_param%` and `{ns_param}` stay as written. All built-in tokens work. Set
`general.placeholders = false` to turn the lookup off, which also stops the plugin from
neutralising `%`, `{` and `}` in player names.

### 28. A typewriter shows `{pla` while typing

Cause: the animation types the text character by character before the token is resolved, so an
unfinished token is literal text. Put dynamic tokens in a line around the animation.

### 29. An animation does not move, or moves jerkily

Causes and fixes:

* `interval` is larger than you think: the step is `tick / interval`, and one step lasts
  `interval` ticks. Cycle length in ticks is `steps * interval`
  ([table](TEXT-SYNTAX.md#types-keys-and-cycle-lengths)).
* `interval` is smaller than `general.update_ticks`: the text can only change when a pass runs.
  Set `interval` to the update rate or a multiple of it.
* The text has too few visible characters: a `scroll` shorter than `width` does not move with
  `bounce = true`; a `gradient` on one character is one color.
* The animation is defined but has blank text or no frames: reload warns (`this animation type
  needs `text``, `needs a non-empty `frames` list`) and it renders nothing.
* The server lags: animations follow the server's tick counter, so they slow down with it.

### 30. The header lags or does not update during a server stall

Cause: the pass runs as a scheduled task on the server. When the server logs `Can't keep up!`,
tasks run late, so header, footer, names and animations update late. On join the plugin sends the
first header and footer immediately (from the join event), without prefix, group or permission data;
the pass that completes it is a few ticks later and waits for the server.

Fix: remove the cause of the lag. The plugin's own cost is small (see
[PERFORMANCE.md](PERFORMANCE.md)). Raising `general.update_ticks` lowers its load.

### 31. The tab changes only after a few seconds when I grant a permission

Cause: permissions used by a `[[tab]]` or by `hide.permission` are cached for 5 seconds (100
ticks) per player. A change reported by the groups service (perms) drops the cache of that player.

Fix: `/stab refresh`, or wait up to 5 seconds.

### 32. `/stab preview` says "Unknown profile"

Causes: the name must be the `name` of a `[[tab]]`. Case does not matter. A name with spaces needs
double quotes (`/stab preview "Night Mode" 30`); tab completion adds them. A `[[tab]]` without a
name cannot be previewed. With no `[[tab]]` in the config there is nothing to preview (the built-in
tab is not a profile). Seconds must be 1 to 300.

### 33. An SDK call is "not supported by this server"

Cause: the host is older than the plugin expects and lacks a write (for example `set_list_name`,
`set_list_order`, `list_player` or entries). The plugin logs `<kind> is not supported by this server;
skipped` once and stops trying that kind until the plugin is loaded again. The rest keeps working.

Fix: update the server. The plugin was built against Soulshale `0.1.0-beta.38` for Minecraft
`26.4.1` (plugin API 1.0) and needs beta.38 or newer; plugins built on the beta.38 SDK do not load
on older servers. Other versions were not tested.

### 34. Umlauts or symbols are garbled

Cause: the file is not saved as UTF-8. The plugin refuses a file that is not valid UTF-8; if it
is valid UTF-8 and still wrong, check that your editor does not save a different encoding by mistake.

### 35. The same unknown key or clamped value is listed twice at reload

In version 1.0.0 an unknown key (`unknown key (ignored)` and `unknown key `x``) and a clamped number
can be reported twice, once by the validation and once by the loader. Both lines mean the same.
This is cosmetic.

## Reload warnings explained

Warnings never stop the plugin. They are printed after `/stab reload` (up to 10 lines) and logged
at start. `<path>` is a path such as `tab[1].header[0]` (the index counts from 0, in file order).

| Message | Meaning and fix |
|---|---|
| `<path>: unknown key (ignored)`, `unknown key `<path>`` | A key the plugin does not know, for example a typo. Fix the spelling |
| `<path>: N is outside A..=B, clamped to C` | A number was out of range (`update_ticks` 1..=200, `interval` 1..=1200, `width` 1..=256) and was set to the nearest allowed value |
| `general.update_ticks: N is outside 1..=200 (will be clamped)` | The same, seen by the validation for a config built in code |
| `general.language: "x" is not "en", "de" or "auto"` | Only `en`, `de` and `auto` exist. Commands use English for other values (`de_DE` and `de-AT` are read as German by the commands but still warn) |
| `general.fallback_language: "x" is not "en" or "de"` | Only `en` and `de` can be the fallback of `auto`; anything else gives English |
| `language = "auto"` shows English to a German player | The server has not reported the client language yet, or the client is not set to German. Run `/stab info`: the `Your language` line shows what was detected (`unknown` means the fallback is used). The language is read when the client sends its settings at join and again whenever the player changes it |
| `<path>: unknown animation {anim:x}` | A text refers to an animation that is not defined. It stays literal |
| `animations.x: refers to itself through {anim:..}, the cycle is cut` | An animation uses itself, directly or through others. The inner reference renders as nothing |
| `animations.x: type "frames" needs a non-empty `frames` list` | A `frames` animation without frames renders nothing |
| `animations.x: this animation type needs `text`` | Any other type without text (or with only blanks) renders nothing |
| `animations.x.colors[i]: "c" is not #rrggbb or a color name` | An invalid color; it is skipped |
| `animations.x.colors[i]: "c" is very dark and hard to see on the tab list` | See [entry 23](#23-colors-are-very-dark-or-invisible-reload-warns-very-dark) |
| `animations.x.interval: N is outside 1..=1200` | Seen by the validation of a config built in code |
| `animations.x: colors is empty, the default colors are used` | `gradient` and `pulse` without usable colors use white and gold |
| `tab[i].name: duplicate profile name "x"` | Two tabs have the same name (without case). Previews and `profiles` find the first one |
| `tab[i]: header and footer are both empty` | The tab shows nothing |
| `tab[i].worlds: only blank entries, this tab can never match` (also `groups`) | The list holds only empty strings |
| `tab[i].game_modes[j]: "x" is not survival, creative, adventure or spectator` | An invalid mode name |
| `tab[i].game_modes: no valid game mode, this tab can never match` | None of the listed modes is valid |
| `entries[i].id: empty id` | An entry needs an id |
| `entries[i].id: duplicate id "x" (ids clash without case)` | Two entries have the same id. Only the first is shown |
| `entries[i].id: "x" is longer than 16 characters, the fake profile name would not fit` | Use at most 16 characters |
| `entries[i].id: "x" should only use letters, digits and _` | Other characters are not part of the profile name |
| `entries[i].text: empty text` | The entry is shown as a blank row |
| `entries[i].profiles[j]: no [[tab]] named "x"` | The profile name does not exist, so the entry is never shown for it |
| `could not restart the update task: ...` | After a reload that changed `update_ticks`, the host refused the new task. The old one keeps running; try `/stab reload` again |

Errors (the file is rejected) are the ones listed in [entry 11](#11-the-config-is-invalid-at-start).
