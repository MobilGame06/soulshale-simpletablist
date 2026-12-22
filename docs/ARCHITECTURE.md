# Architecture

How the plugin is built and what happens between an event on the server and a packet on a
player's screen. Everything here was read from the source of version 1.0.0. Statements about what
a Minecraft client does with the packets are marked "not verified live".

## Overview

The plugin is a native Soulshale plugin written in Rust (`crate-type = ["cdylib"]`,
`threading = "concurrent"`, `#![forbid(unsafe_code)]`). It uses only the plugin SDK of the host. It
writes these things to the server's tab list:

| Write | SDK call | Scope |
|---|---|---|
| Header and footer | `Player::tab_list` | One player, one packet |
| Name of a real player in the list | `Player::set_list_name` | Global: every viewer sees the same name |
| Sort order of a real player | `Player::set_list_order` | Global |
| Hide a real player from one viewer | `PlayerView::list_player(target, false)` | Per viewer |
| Custom lines (fake players) | `TabEntry::show_everyone`, `PlayerView::tab_entry` | Everyone or one viewer |

The server does not store a header or footer, so the plugin sends them again when needed (see
[Events](#events-and-the-one-global-pass)).

## Module map

| File | Role | Needs a server to test |
|---|---|---|
| `src/model.rs` | Config structs, `parse`, hard limits, `validate` (the warnings), the embedded default config (`include_str!("../config.toml")`), the built-in fallback tab | no |
| `src/markup.rs` | Text markup to MiniMessage: legacy codes, hex forms, escaping, `strip`, `escape` | no |
| `src/anim.rs` | The seven animation types, `render(def, tick)` and `steps(def)` | no |
| `src/template.rs` | The text pipeline: tokens, `{anim:}`, provider call, caps, markup | no |
| `src/select.rs` | Which `[[tab]]` a player sees, name format, sort order, hiding, needed permissions, fake-entry identity | no |
| `src/facts.rs` | `Source` trait (reads), the real reader `SdkSource`, world-name store, skin store | partly |
| `src/state.rs` | `Core` (all shared state), the plugin type `Tab`, the text cache, counters, error throttle | no |
| `src/sender.rs` | `run_pass`, `first_render`, `shutdown`, the `Sink` trait and the real `SdkSink` | no (fakes are used) |
| `src/lifecycle.rs` | Config loading, event handlers, the one periodic task, reload, enable, disable | partly |
| `src/commands.rs`, `src/lang.rs` | `/stab` and its English and German messages | partly |
| `src/control.rs` | The `Control` trait: the only interface between the commands and the core | no |
| `src/lib.rs` | Wires everything to the SDK (`load`, `enable`, `disable`) | no |

The render pass talks to the server through two traits, `Source` (reads) and `Sink` (writes), so
its decisions are covered by unit tests with recording fakes (`src/sender/tests.rs`).

## Data flow

```
 event (join, leave, world change, respawn, game mode, groups changed, WorldLoad)
   |  handlers only mark state or schedule a pass; they never render
   v
 dirty / resend marks in Core  --------------------------------+
   |                                                           |
   v                                                           |
 THE ONE GLOBAL PASS  (run_pass, Owner::Global)  <-- periodic task every update_ticks
   |                                                + one-shot passes after join / change
   |  1. take dirty marks, take config (Arc), sweep previews, remove orphan entries
   |  2. read facts of every online player  (Source: fast facts every pass,
   |     slow facts = groups, prefix, suffix, permissions from a 100-tick cache)
   |  3. global custom entries (rendered once, no player)
   |  4. per viewer, in rotating order, up to the send cap:
   v
 facts -> profile (preview, else best match, else built-in tab)
        -> template (tokens, {anim:}, provider)      src/template.rs
        -> markup (legacy/hex -> MiniMessage)         src/markup.rs
        -> Text::mini (parsed, cached by string)      src/state.rs TextCache
        -> diff against what was last sent            PlayerCache
        -> sink (one SDK call per changed item)       src/sender.rs
```

### Events and the one global pass

All rendering happens in `run_pass`. Handlers in `lifecycle.rs` only mark state:

| Event | What the handler does |
|---|---|
| `PlayerJoin` | `Core::joined` (forget everything sent to this player, mark dirty), send the immediate first header and footer (`first_render`), schedule a pass in 3 ticks (`JOIN_DELAY_TICKS`) |
| `PlayerLeave` | `Core::forget`: drop caches, preview, toggle, queue the player's own fake entries for removal |
| `PlayerChangeWorld`, `PlayerRespawn` | Mark the player dirty and "resend" (header and footer are sent again even if unchanged), schedule a pass in 2 ticks (`CHANGE_DELAY_TICKS`) |
| `PlayerGameModeChange` | Mark dirty, schedule a pass in 2 ticks (the event comes before the change, so the pass waits) |
| `WorldLoad` | Learn the world's name for the `{world}` token and the `worlds` condition |
| Groups changed (service callback) | Mark one player dirty (a player changed) or everybody (a group changed) |

A "dirty" mark makes the next pass read groups, prefix, suffix and permissions of that player
again instead of using the cache. A "resend" mark additionally clears the remembered header and
footer so they are sent again.

Two one-shot passes are coalesced: a request for a join pass while one is already waiting is
dropped, the same for change passes. The periodic task is created in `enable` with a first delay
of 1 tick and a period of `general.update_ticks`.

### The pass in detail

`sender::run_pass` (one call, one thread):

1. Returns at once when the plugin is stopped or another pass is running. Passes never overlap
   (an atomic flag, released by a guard even if the pass panics).
2. Takes the dirty marks, the resend marks and the current config, drops expired previews and
   removes the queued orphan entries for everybody.
3. Reads the online players. With nobody online it clears its caches and ends.
4. Reads the server numbers (`server::stats`: tick, online, max, TPS, MSPT). If that fails, a
   private tick counter that advances by `update_ticks` per pass is used, and `{tps}`/`{mspt}`
   are empty.
5. Phase 1, facts: for every online player the fast facts (name, game mode, ping, world) are read,
   and the slow facts come from the cache or are read again (see
   [Caching](#caching)). A player whose fast facts cannot be read is skipped in this pass.
6. Global custom entries are synchronised (rendered once, without a player).
7. Phase 2, viewers: each viewer is served in this order: header and footer, list name, sort
   order, hidden players, profile-bound custom entries. Every item is compared with what was last
   sent to this viewer and an SDK call is made only when it differs.
8. Counters are updated (packets sent, comparisons skipped, smoothed pass time).

Rendered header lines are joined with a newline. When a rendered line contains `<`, a `<reset>`
is appended after it (except after the last line), so a color or format left open in one line
cannot run into the next.

The list name: when the rendered name format is just the player's own name (plain or escaped),
the plugin sends an empty list name instead, which resets the entry to the server's own look
(team colors). The sort order is `0` and nothing is sent when `sorting.mode = "groups"` has an
empty `groups` list and `sorting.by` is empty. With `sorting.by` the number is resolved in phase 1
next to the groups (`sender::read_sort_value`, cached in `Slow` for 100 ticks) and
`select::sort_order` lays the orders out in equal bands per group (see `select.rs`).

### First header on join

The groups provider (for example `soulshale-perms`) loads a player in its own join handler, so
reading groups inside the plugin's join handler would return nothing. `first_render` therefore
sends only header and footer right away, rendered from what is known at that moment: no groups,
no prefix, no suffix, no permissions, and a world that may be unknown. A `[[tab]]` limited to
worlds, groups or a permission then does not match yet, so an unconditioned tab (or the built-in
tab) is used. Nothing is sent when the player has toggled the list off, when a pass is running
(that pass serves the player), or when the plugin is stopped. The result is stored in the same diff
cache, so the pass 3 ticks later sends only what differs. Names, order, hiding and custom entries
are never touched by `first_render`.

## Threading and locking

* `threading = "concurrent"`: the host may call handlers and commands from several threads at
  once. Handlers get `&Self`, so all mutable state sits behind locks or atomics in `Core`.
* The pass, the one-shot passes and the periodic task run on `Owner::Global`. Every SDK call the
  plugin makes is a `[global]` or `[host]` call (any thread, no world access), so no world is
  ever lent to the plugin.
* **No lock is held across an SDK call.** Maps are taken out, the SDK is called, the result is
  stored back (for example the global entry map in `sync_global`, the player cache in the pass).
* Poisoned mutexes are recovered (`lock` uses `into_inner`), so one panic cannot jam the plugin.
* The config is an `Arc<Config>` behind an `RwLock`. A pass clones the `Arc` once at its start,
  so a reload never changes the config in the middle of a pass. A reload marks everybody dirty
  after storing the new config.
* A pass that panics is caught (`catch_unwind`) and logged at error level; the next pass runs
  normally. The same holds for the first render and the skin lookup.
* Events and commands never render. They mark state or schedule a pass, which also keeps
  re-entrant calls (a handler caused by the plugin's own SDK call) out of the logic.
* Skin lookups are the only background work: `scheduler::run_async` runs
  `OfflinePlayer::lookup` and writes the answer into a lock-protected store that the next pass reads.

## Caching

| What | Where | Size or lifetime | What happens when it is full or old |
|---|---|---|---|
| Groups, prefix, suffix, permissions per player ("slow facts") | `Core::slow` | 100 ticks (5 s); 20 ticks while the player has no group | Read again at the next pass. Dropped on "dirty", on `/stab refresh`, on `/stab reload` and when the groups service reports a change |
| Parsed texts (`Text::mini` results) | `TextCache` | 2048 entries, keyed by the MiniMessage source | The whole cache is cleared when it is full (not a least-recently-used cache). Cleared on reload |
| Last sent header, footer, list name, order, unlisted set, per-viewer entries | `PlayerCache` per player | Until the player leaves or joins again | Rebuilt by the next pass; a join starts with nothing sent |
| Global custom entries as last sent | `Core::global_entries` | One view per entry id | Entries gone from the config are removed for everybody |
| Shared per-viewer entries as last sent | `Core::shared_entries` | One view per entry id | See [Fake entries](#fake-entries) |
| World names by handle | `WorldNames` | Forever (certain names), guesses are dropped on reload | See below |
| Skins of entries | `SkinStore` | Until the entry is gone from the config; at most 256 | Failed lookups are tried again after 10 minutes; a lookup that never answered is requested again after 10 minutes |
| Previews | `Core::previews` | The preview length | Removed when expired, when the player leaves |
| Entries queued for removal ("orphans") | `Core::orphans` | At most 8192 | Further ones are dropped |
| Error log throttle | `ErrorLog` | One message per kind per 60 s, at most 64 kinds | Cleared when full |

The send cap: a pass makes at most 2000 successful SDK calls (`DEFAULT_MAX_SENDS`). It is a
constant, not a config key. When the cap is reached the pass stops before the next viewer and
remembers where it stopped; the next pass starts there, so nobody is starved. The first viewer of
a pass is always served, and resend marks of viewers that were not reached are kept. Inner loops
(unlisting, per-viewer entries) also stop at the cap.

World names: the SDK has no safe way to read a name from a world handle. The plugin learns names
from `WorldLoad` events (the default world's `level-name`, with `_nether` or `_the_end` added for
those dimensions), and otherwise asks `World::find` for likely names: the level name, the level
name with `_nether` and `_the_end`, and every world listed in a `[[tab]]` `worlds`. When nothing
matches, the stand-in name `world-<index>` is used and remembered as a guess.

## Fake entries

A custom line is a fake player: a tab list entry with a profile name, a UUID, a display name, an
order, a latency and optionally skin properties. The identity comes from `select::fake_identity`
and is stable for an `id`.

* **Profile name**: always 16 characters of `[A-Za-z0-9_]`: up to the first 7 letters or digits of
  the id, an underscore, then characters from a 128-bit FNV-1a hash of the id. An id without any
  letter or digit starts with `e`.
* **UUID**: a version-3 style UUID from the same hash with a different domain byte.

Three kinds of host entries exist:

| Kind | When | UUID | Host handles used |
|---|---|---|---|
| Global | The entry has no `profiles` | Shared UUID (from `id`) | 1 in total. Rendered once with no player; sent with `show_everyone`, so later joiners get it too |
| Shared per-viewer | The entry has `profiles` and its text is the same for every viewer | Shared UUID (from `id`) | 1 in total. Sent to each viewer who should see it (named viewers) |
| Exclusive per-viewer | The entry has `profiles` and its text differs by viewer | Exclusive UUID: from `id`, a `0x01` byte and the viewer's UUID as 32 hex digits | 1 per viewer per entry |

How the plugin decides whether a text is viewer-dependent: it renders the text twice with two
fully different fact sets (player, display, world, ping, group, prefix, suffix, game mode) and a
probe provider that marks every text still containing `%` or `{`. If the two results differ, the
entry is viewer-dependent. Consequences: an entry that uses only `{online}`, `{max}`, `{time:..}`,
`{tps}`, `{mspt}` or animations is shared; any `{player}`, `{ping}`, `{world}`, `{group}`,
`{prefix}`, `{suffix}`, `{gamemode}` makes it exclusive; with `general.placeholders = true`, a
leftover `%...%` or an unknown `{...}` also makes it exclusive. If an entry changes its kind in a
reload, the old host entry is removed first and the entry is started over.

The host allows at most 4096 entries per plugin. When it answers "limit" the pass stops adding
new entries for the rest of that pass, keeps those that exist and logs a warning (throttled).

An entry with a blank text is sent with a single space as text, so that it still takes a row.

An entry whose `id` appears twice is rendered once; the first one in the file wins.

### Removal bookkeeping

* A viewer who leaves: the exclusive UUIDs of that viewer are queued as orphans and removed for
  everybody at the next pass (this frees their handles).
* An entry removed from the config: its shared UUID is queued as an orphan at the reload and
  removed at the next pass.
* An entry a viewer no longer qualifies for (profile changed, list toggled off): removed for that
  viewer only (shared) or removed everywhere (exclusive UUID).
* `disable` (server stop, plugin disabled): `shutdown` removes every entry, relists every
  unlisted player, resets list names and orders, and clears header and footer. Errors are
  ignored because players may already be gone.

### Unlisting (hiding)

A player is "hidden" when `hide.unlist_all` is true or the player has `hide.permission`. For each
viewer, each hidden player other than the viewer is unlisted once. The pair is recorded in the
viewer's `unlisted` set, so no repeated calls are made. A recorded player who is online and
is no longer hidden for this viewer (or is the viewer) is listed again. The host keeps the flag
while the viewer is online, also when the target leaves and joins again (per the SDK notes), so
entries for players that left stay in the set; only when the set grows beyond 8192 entries are
the ones that are not online cut. A player always sees themselves.

## Previews and toggle

A preview is stored as `{profile name, end time in milliseconds}` per player. The pass looks the
profile up by name (without case) in the current config each time; when the name no longer
exists after a reload, the normal selection is used. A preview ends by time (checked at each pass
and at the immediate first render), when the player leaves, or when the server stops. The command
limits it to 1 to 300 seconds. It survives `/stab reload`.

The toggle is a set of player UUIDs. For a toggled-off player the profile is still selected (so
`/stab profile` still shows it), but the header and footer are empty and the profile-bound custom
entries are removed for that player. Name format, sort order, hiding and the entries without
`profiles` stay. The set is dropped when the player leaves.

## Reload semantics

`/stab reload` (`lifecycle::reload`):

1. Asks the host to write the default `config.toml` if the file does not exist.
2. Reads the file (a regular file, at most 1 MiB, UTF-8, a BOM is ignored).
3. Parses and validates. On an error nothing changes: the old config stays active and the errors
   are returned.
4. On success: the new config replaces the old one, orphans are queued for entries that are gone,
   the skin store keeps only skins still in use, the text cache and the guessed world names are
   cleared, and everybody is marked dirty. The per-player caches are not cleared, so the next pass
   sends only what actually changed.
5. If `general.update_ticks` changed, the periodic task is replaced by one with the new period
   (the new task is scheduled first, then swapped in under a lock, then the old one is cancelled).

Previews and toggles survive. Players that are online stay online; there is no re-join.

At server start there is no old config. A file that cannot be parsed is replaced by the embedded
default config for the run (errors are logged with the prefix `config error:`), and a later
`/stab reload` with a fixed file takes over.

## What each failure does

| Failure | Effect |
|---|---|
| `config.toml` missing at start | The host writes the default file; the plugin runs with it |
| `config.toml` unreadable or invalid at start | Embedded default config is used, errors are logged. Reload takes the file once it is valid |
| Invalid file at reload | Old config stays, every error is printed (10 lines, then "and N more") |
| SDK call: player gone (`NotFound`) | The player is skipped and its caches dropped; its exclusive entries are queued for removal |
| SDK call: kind not supported by the host (`Unsupported`) | That kind of write is switched off until the plugin is loaded again; logged once per minute |
| SDK call: entry limit (`Limit`) | No new entries for the rest of the pass; logged (throttled) |
| SDK call: any other error | Logged (throttled, one line per kind per minute). The cache is not updated, so the next pass tries again |
| A panic inside a pass | Caught, `a tab list pass panicked; it is skipped` is logged at error level, the next pass runs |
| No groups provider | Groups are empty, `{prefix}`, `{suffix}`, `{group}` are empty, tabs with `groups` never match, `sorting.mode = "groups"` puts everybody last |
| No placeholder provider | Placeholders stay as written |
| Placeholder call fails | The text is left unchanged |
| Server numbers unavailable | A private tick counter drives animations; `{tps}`, `{mspt}` are empty; `{online}` and `{max}` are the number of listed players |
| Skin lookup fails | The default skin is shown; tried again after 10 minutes |
| Game mode unknown | Reported as `survival` |
| World name unknown | `world-<index>` |
| Server stalls ("Can't keep up") | Tasks run late, so header and footer update late; the immediate first render on join still sends the first header |

## Not covered by the plugin

* Per-viewer text for real players (the SDK sets one list name for everybody).
* Placing a name at a column and row (the client lays the list out).
* Changing the latency bars of real players.
* Anything a client does with the packets; these points are "not verified live": whether the client
  keeps the header and footer over a world change, how it breaks ties between equal sort orders,
  and whether re-sending an entry causes flicker.
