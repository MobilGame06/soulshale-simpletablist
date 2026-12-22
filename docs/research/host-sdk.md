# Soulshale host SDK: what a tab list plugin can use

Research notes (read-only). SDK checkout: `<sdk>`, tag `v0.1.0-beta.35+mc26.4.1`, commit `aacfa73`.

Path shorthand used for citations (`file:line`):

- `P/` = `<sdk>/crates/soulshale-plugin/src` (the safe Rust SDK)
- `A/` = `<sdk>/crates/soulshale-abi/src` (the C ABI definition, doc comments are the contract)
- `B/` = `<sdk>/crates/soulshale-plugin-bridge/src` (the server side of the calls)
- `H/` = `<sdk>/crates/soulshale-plugin-host/src` (the plugin host: config, services)
- `docs/` = `<sdk>/docs`
- `perms/` = `soulshale-perms/src`, `ph/` = `soulshale-placeholders/src` (the two example plugins)

Every claim has a citation or says "unverified". All code snippets of this file were collected into one
scratch crate and passed `cargo check` against exactly this tag (Rust 1.99.0, `crate-type = ["cdylib"]`,
`threading = "concurrent"` style plugin). Nothing was run on a live server.

## 0. Thread and owner rules

- `[global]` ABI functions are thread-safe, "may be called from any thread after `load`", and answer from
  server-wide state that "may be up to one tick old" (`A/lib.rs:35-37`, `docs/plugins-host.md:151-152`).
  Everything a tab list sends is `[global]`: `set_tab_list` (`A/players.rs:441`), `set_list_name` and
  `set_list_order` (`A/players.rs:515,518`), `tab_entry`, `tab_remove`, `tab_listed` (`A/client.rs:498,501,505`),
  and the reads `info`, `online`, `name`, `position(s)`, `profile_properties` (`A/players.rs:424-429,561-563,575`).
- `[host]` functions (registration, scheduler, config, `has_permission`, all `services::*`) are answered by the
  plugin host itself and need no `Ctx` (`A/macros.rs:112`, `A/commands.rs:367`, `A/services.rs:327,356`).
- `[read(x)]` / `[write(x)]` need the `Ctx` of the owner of `x` (`A/macros.rs:109-111`). A tab list needs none,
  so all its work can run on `Owner::Global` and never touch a world.
- `threading = "serialized"` (default): never two calls at once, handlers get `&mut Self`.
  `threading = "concurrent"`: called from every owner at once, handlers get `&Self`, mutable state in
  atomics/locks/`OwnerLocal` (`docs/plugins-concepts.md:117-125`, `P/lib.rs:140-204`). Both example plugins are
  `concurrent` (`plugin.toml` of each) and export with `export_plugin!(concurrent T)` (`ph/lib.rs:89`).
- Tasks get no plugin state; they capture an `Arc` (`docs/plugins-scheduler.md:188`; `every` takes
  `Fn + Send + Sync + 'static`, `P/scheduler.rs:114-119`).

## 1. Sending tab list data

### 1.1 Header and footer: `Player::tab_list`

```rust
Player::new(uuid).tab_list(&header_text, &footer_text)?;   // P/player.rs:116
```

- `[global]` (`A/players.rs:441`); empty texts remove header/footer (doc `A/players.rs:440`).
- One packet to that player, sent at once: `self.sink(player)?.send(&TabList{..})` (`B/players.rs:414-426`).
  An offline player gives an error (`sink`): unverified which code, expect `NotFound`.
- The server stores nothing: the only `TabList` senders are this call and the proxy (grep over `B/`, `H/`).
  The official `soulshale-tablist` "sends the latest numbers to every player who joins" (`docs/tablist.md:9-10`),
  so the plugin must send on join itself.
- Whether the vanilla client keeps header/footer over world change, respawn and the configuration phase:
  unverified (client behaviour). Cheap mitigation: send again on `PlayerChangeWorld`, `PlayerRespawn` and in
  every render pass whose text changed.
- No length limit is applied in the bridge (`component(header)` only converts); protocol limits: unverified.

### 1.2 Real players' names: `set_list_name`, `set_list_order`

```rust
Player::new(uuid).set_list_name(&Text::mini("<red>[Admin] <white>Steve"))?;  // P/view.rs:321
Player::new(uuid).set_list_order(10)?;                                         // P/view.rs:327
```

- Both "Since 1.4" (`A/players.rs:513-518`). An older host does not offer them (`A/lib.rs:28-33`).
- The effect is **global**: "for every player and those that join later" (`A/players.rs:513-514`). There is no
  per-viewer variant for real players; per-viewer text needs fake entries (1.3) plus `list_player`.
- Empty text resets to the real name: only `Text::Plain("")` or `Text::Json("")` count (`B/player_views.rs:243-246`,
  doc `P/view.rs:319-320`). `Text::mini("")` yields what? unverified; pass `Text::plain("")` to reset.
- Sent immediately: the server writes the value into its roster entry and broadcasts one `PlayerInfoUpdate`
  (`UPDATE_DISPLAY_NAME` or `UPDATE_LIST_ORDER`) to everyone (`B/player_views.rs:234-276`). One call changes
  either name or order, not both (`B/player_views.rs:259-266`). Cost: one broadcast per call, so call only on change.
- Offline player: `NotFound` "the player is not online" (`B/player_views.rs:240-242`).
- World change / respawn: nothing in the bridge touches the roster entry, so the value stays (no code path found).
  After the player leaves and rejoins: unverified; the roster entry is per session and `set_display_name` is
  documented "gone when the player leaves" (`A/players.rs:565`), so assume the list name is gone too and set it
  again on every join.
- `set_list_order(i32)`: "higher numbers come first, 0 by default" (`A/players.rs:516-517`). How the client breaks
  ties or sorts spectators: client behaviour, unverified (the fake-entry doc says spectators are listed last and
  greyed, `A/client.rs:334`).

### 1.3 Fake entries: `PlayerView::tab_entry` and `TabEntry`

```rust
use soulshale_plugin::{TabEntry, abi::game_mode};

TabEntry::new(Uuid::from_u128(0x5354_4c00_0000_0001), "stl_line_01") // P/view.rs:743 (name 1..=16 chars)
    .skin(value_b64, Some(signature))        // P/view.rs:765  builds the `textures` property
    .properties(json)                        // P/view.rs:772  JSON array [{"name","value","signature"}]
    .listed(true)                            // P/view.rs:779  unlisted still gives a fake player its skin
    .show_hat(true)                          // P/view.rs:786
    .latency(0)                              // P/view.rs:793  milliseconds (the bars)
    .game_mode(game_mode::SURVIVAL)          // P/view.rs:800  0..=3, spectator is last and greyed
    .display_name(Text::mini("<gray>text"))  // P/view.rs:807  shown instead of the profile name
    .order(100)                              // P/view.rs:814  higher first
    .show_everyone()?;                       // P/view.rs:820  every player, also those who join later
TabEntry::remove_everywhere(uuid)?;          // P/view.rs:825  from everyone, frees the slot

PlayerView::of(viewer).tab_entry(&entry)?;            // P/view.rs:296  one viewer (also for_all(&[Uuid]), :60)
PlayerView::of(viewer).remove_tab_entry(uuid)?;       // P/view.rs:302
PlayerView::of(viewer).list_player(real, false)?;     // P/view.rs:308  unlist / list an ONLINE player for that viewer
```

Rules (server side, `B/client_views/tab.rs` unless noted):

- Profile name 1..=16 characters and a non-nil UUID, else `InvalidArgument`; game mode must be 0..=3
  (`B/client.rs:404-431`).
- The UUID must not be an online player's, and must not belong to another plugin's entry (`tab.rs:136-149`).
  Use a UUID range of your own.
- At most `MAX_HANDLES = 4096` entries per plugin (`A/client.rs:135-138`, `B/client_views.rs:181-189`), then
  `Limit`.
- Calling `tab_entry` with a known UUID replaces the stored item and re-sends the full "add player + all update
  actions" packet to the audience (`tab.rs:150-176`, packet in `TabItem::add`, `tab.rs:36-61`). Every change
  therefore costs one full entry packet: diff before sending. Whether the vanilla client treats a repeated ADD
  as an in-place update without flicker: unverified.
- Audience: no viewers = everybody, **including later joiners**; the join hook `joined()` sends every matching
  entry after the real players' list (`tab.rs:253-262`, doc `A/client.rs:494-497`). Named viewers see the entry
  "over reconfigurations until it is removed" (doc `A/client.rs:496-497`) but are forgotten when they leave
  (`forget_viewer`, `tab.rs:97-105`): re-send per-viewer entries after each join.
- Removal: `remove_everywhere` sends the remove packet and frees the slot; with named viewers it only hides it for
  them (`tab.rs:178-210`). `NotFound` when the plugin has no such entry. A disabled plugin's entries are removed
  (`tab.rs:280-290`).
- A single named viewer that is offline gives `NotFound`; with several viewers offline ones are skipped
  (`B/client_views.rs:237-257`).
- `list_player(real, listed)` is "kept while the viewer is online, also when the player joins again"
  (`A/client.rs:502-505`; `tab.rs:225-247`, `joined`, `tab.rs:253-278`); the target must be online. Unlisting a
  viewer from its own list: unverified (the sibling path `set_player_listed` ignores `viewer == other`,
  `B/player_views.rs:280-282`, but `tab_listed` has no such check).
- Whether fake entries count in `server::stats().online`: unverified (they live in `tab.entries`, not in
  `roster.players`, `tab.rs:78-82`).

### 1.4 Skin for a fake entry

- Online player: `soulshale_plugin::raw::players::profile_properties(uuid) -> Result<String>` (`A/players.rs:575`,
  "Since 1.11"; raw wrappers are generated, `P/raw/generate.rs:1-12`). The result is the JSON array
  `[{"name","value","signature"?}]`, exactly what `TabEntry::properties(json)` takes (`P/view.rs:772`,
  `B/client.rs:416`). There is no safe `Player` wrapper; the raw call compiled in the scratch crate.
- Any account: `OfflinePlayer::lookup(name, flags)` / `OfflinePlayer::of(uuid).profile(flags)` (`P/offline.rs:97-105`)
  returns the session server's JSON object `{"id","name","properties":[..]}`. Flags: `TEXTURES = 1` (fetch the
  skin), `CACHED = 2` (never a network request, allowed on every thread) (`A/players.rs:155-164`). Without
  `CACHED` it "waits for the services: call it from a background task" and answers `WrongOwner` from another
  callback (`A/players.rs:652-659`); it is rate limited (`Limit`) and cached (six hours). Run it with
  `scheduler::run_async` and pull `properties` out of the JSON.
- Default skin: leave `properties` empty (doc `P/view.rs:741-742`: "no skin").

## 2. Reading player facts

| Need | Call | Notes |
|---|---|---|
| online players | `Player::online() -> Vec<Player>` (`P/player.rs:43`) | `[global]`, `A/players.rs:424` |
| name / uuid | `Player::name()` (`P/player.rs:61`), `Player::uuid()` | `[global]`; offline gives an error |
| game mode, ping, op level, world handle | `Player::info() -> PlayerInfo` (`P/player.rs:66`, `A/players.rs:235-246`) | `[global]`; `ping` = "latency in milliseconds, as the player list shows it" |
| world, position | `Player::position()`, `Player::positions()` (`P/player.rs:205,210`) | `[global]`, at most one tick old; `positions()` is ONE call for all players (`A/players.rs:561-563`) |
| permission | `Player::has_permission(node)` (`P/player.rs:183`) | `[host]`: provider's answer, else the node's default (`A/commands.rs:365-367`) |
| counts, TPS, MSPT, limit | `server::stats()` (`P/server.rs:15`, `A/server.rs:38-53`) | `tick`, `mspt` (avg last 100 ticks), `tps`, `tick_rate`, `online`, `max_players`; `[global]` |
| placeholders | `services::resolve_placeholders` / `resolve_bracket_placeholders` | see 2.1 |

Points that differ from what one might assume:

- **Latency of real players is readable**: `Player::info()?.ping` (`A/players.rs:243-245`); the placeholders plugin
  reads it the same way (`ph/lifecycle.rs:470`).
- **World name**: `PlayerInfo.world` and `PlayerPosition.world` are `WorldHandle`s; there is no `World::name()`.
  Options: (a) `World::info(|i| ..)` hands a `&WorldInfo` whose `dimension` (e.g. `minecraft:overworld`) and `folder`
  are `abi::Str` (`P/world.rs:83`, `A/worlds.rs:298-300`); turning them into `&str` needs
  `unsafe { s.to_str() }` (`A/view.rs:38`) inside the closure; `folder` is the level name for all default
  dimensions ("the default world's `level-name` for its dimensions"), so use `dimension` to tell them apart.
  (b) reverse lookup with `World::find(candidate)` and cache the name by handle `(index, generation)`, as the
  placeholders plugin does (`ph/lifecycle.rs:337-367`). (c) learn names from `event::WorldLoad`
  (`e.world()`, `e.folder()`, `ph/lifecycle.rs:518-522`). The perms plugin decided "the SDK offers no safe way to
  read a world's name" (`perms/lifecycle.rs:14-15`); (a) works with one `unsafe` line. Or use the placeholder
  `%player_world%` from the placeholders plugin: the exact placeholder names are unverified here.
- **Game mode** is `info.game_mode`; constants `abi::game_mode::{SURVIVAL, CREATIVE, ADVENTURE, SPECTATOR}`
  (`A/lib.rs:459-468`).
- **Groups, prefix, suffix** (`P/services.rs:683-735`, `[host]`, any thread): `Groups::prefix(uuid)`,
  `suffix`, `primary`, `meta(uuid, key)` return `Result<Option<String>>`; `Groups::of(uuid, world)` returns
  `Result<Vec<String>>` (primary first, `world` empty = everywhere); `Groups::all()`.
  Without a groups provider every groups call answers `NotFound` (`A/services.rs:354-355`): `value`/`prefix`/...
  turn that into `Ok(None)` (`P/services.rs:705-715`, `optional`), but `Groups::of` and `Groups::all` return
  `Err(NotFound)`, so use `.unwrap_or_default()` (the scratch crate does).
  Cost: one in-memory call into the provider on the caller's thread ("answer from memory",
  `docs/plugins-providers.md:178-181`). Perms answers from a cached per-player view and returns an empty list /
  `None` until its own `PlayerJoin` handler has loaded that player (`perms/integration.rs:47-76`,
  `perms/lifecycle.rs:25-31`). The first render for a joiner must therefore run a few ticks **after** the join
  event, not inside the join handler.
- **Format of perms prefix/suffix**: legacy `&` strings (the chat code parses them with `Text::legacy` after
  cleaning, `perms/chat.rs:48-52`). Use `Text::legacy`, not `Text::mini`, for them.
- **Change notification**: `services::on_groups_changed(|holder| ..)` is called "on the thread that reports it
  (any thread)" (`P/services.rs:647-649`); `Holder::Group("")` means anyone (`P/services.rs:636-638`). Only mark
  players dirty there; do not call into your own handlers. Perms reports every change (`perms/integration.rs:92-101`).

### 2.1 Placeholder API: cost and rules

- `resolve_placeholders(Option<Uuid>, text) -> Result<String>` replaces `%ns_params%`;
  `resolve_bracket_placeholders` replaces `{ns_params}` (`P/services.rs:154-161`). Unresolved ones stay in the
  text (`docs/plugins-providers.md:203-204`); with no provider the call still returns the text unchanged (the
  replace finds nobody, `H/api/services.rs:208-220`). `placeholder(ns, params, player) -> Result<Option<String>>`
  gives one value (`P/services.rs:164`).
- Input limit 1 MiB, then `Limit` (`H/api/services.rs:31,209-211`).
- For each placeholder the host asks only the **first** provider of the namespace: highest priority, later
  registration wins on a tie (`H/api/services.rs:73-87`, `docs/plugins-providers.md:171-173`). One level only; the
  placeholders plugin resolves `{}` nested in parameters itself (`ph/host.rs:5-7`).
- Thread: `[host]`, so any thread; providers run inline on the caller, and "a provider that is slow to answer
  slows the caller, which may be a tick" (`docs/plugins-providers.md:178-181`). The placeholders plugin answers
  from a snapshot that a global task refreshes every `snapshot.refresh_ticks` (default 20, `ph/settings.rs:254`),
  so `%player_ping%` style values are up to about a second old.
- Cost per call: no figure in the SDK (unverified). Skip the call for strings without `%` or `{`.
- No second-player (relational) form through the host: the relational API is inside the placeholders plugin only
  (`ph/api.rs`, `parse_relational`); not reachable from another plugin: unverified.

## 3. Events

All markers live in `soulshale_plugin::event` (`docs/plugins-events.md:193-196`). Registration, in `load`:

```rust
load.on::<event::PlayerJoin>()
    .priority(Priority::MONITOR)                       // P/load.rs:284 (any i32; lower runs first)
    .handle(|this, ctx, e| { /* e.player(), e.name() */ Ok(()) })?;   // P/load.rs:305-320
```

| What | Marker | Record accessors | Source |
|---|---|---|---|
| join | `event::PlayerJoin` | `player()`, `name()`, `world()`, `message()` | `P/event/kinds.rs:13-19`, `A/events/player.rs:140-153` |
| leave | `event::PlayerLeave` | same record | `P/event/kinds.rs:22-26` |
| world change | `event::PlayerChangeWorld` | `player()`, `from()` (WorldHandle), `to()` (Location) | `P/event/kinds.rs:~280-285`, `A/events/player.rs:489-499` |
| respawn | `event::PlayerRespawn` | same `PlayerWorldEvent` | `P/event/kinds.rs:273-279` |
| game mode | `event::PlayerGameModeChange` | `player()`, `from()`, `to()` (u32) | `P/event/kinds.rs:289-296`, `A/events/player.rs:500-510` |
| tick end | `event::TickEnd` (events 1.30, global owner) | tick time | `P/event/kinds_world.rs:1331-1339` |

Notes:

- `PlayerGameModeChange` fires when the mode is "about to change" and is cancellable (`P/event/kinds.rs:289`):
  use `e.to()`; `info().game_mode` still shows the old mode inside the handler.
- `PlayerJoin` fires "after the join message" (`P/event/kinds.rs:12`). After `PlayerLeave`, `Player::info()` is
  expected to fail (unverified order); drop your caches in the leave handler.
- Handlers run on the owner of the event's subject; join, leave, chat and commands run with every world lent
  (`docs/plugins-events.md:216`, `docs/plugins-host.md:157-160`). A plugin that uses only `[global]`/`[host]`
  calls does not care which owner it is on.
- Order against other plugins: `NORMAL` is the default; `MONITOR` runs last and must not change the event
  (`P/load.rs:251-269`). Perms loads its player at `NORMAL` (`perms/lifecycle.rs:25`). Still defer the first
  render by a few ticks.
- **Re-entrancy ("called again while in a call")**: by default a handler "does not run for an event the plugin's
  own call caused on the same thread; `nested()` lets it" (`docs/plugins-events.md:217-218`). ABI text: the handler
  "may run while its plugin is already in a call on the same thread ... Without it such a call is dropped"
  (`A/events/kinds.rs:780-786`). For a *serialized* plugin the state is in use during the outer call, so a nested
  call is refused (`P/load.rs:295-300`, `P/entry.rs:25-26,133`). For a *concurrent* plugin the state is shared, so
  a nested call only fails while the plugin is not ready yet, i.e. inside its own `load` (`P/entry.rs:49-54,133`:
  `WRONG_PHASE`). Rules: use `threading = "concurrent"`; never call your own command/handler logic from inside a
  handler (schedule a task instead); never hold a `Mutex` across an SDK call. Whether tab list calls fire plugin
  events: no sign of it in the SDK path, unverified.
- Events that fire while the plugin loads are dropped for a concurrent plugin (`P/entry.rs:133`): in `enable`,
  pick up players already online with `Player::online()` (what `ph/lifecycle.rs` does with `refresh()` in
  `enable`, `ph/lib.rs:62-68`).
- Typed SDK handlers can only be added in `load`; `Subscription::cancel()` removes one (`P/load.rs:271-280`).
  Subscribing later exists only in the C ABI (`docs/plugins-events.md:219-220`).

## 4. Scheduling

```rust
let id: TaskId = scheduler::every(Owner::Global, 20, 2, |_ctx| { /* pass */ Ok(()) })?;   // P/scheduler.rs:114
scheduler::run_on(Owner::Global, 3, move |_ctx| { /* once, e.g. first render */ Ok(()) })?; // P/scheduler.rs:84
scheduler::run_async(move || { /* file/network; no game calls */ })?;                      // P/scheduler.rs:126
id.cancel()?;                                                                              // P/scheduler.rs:29
```

- `every(owner, delay_ticks, period_ticks, f)`: period is clamped to at least 1; returns a `TaskId`; "a running
  call finishes" after `cancel` (`P/scheduler.rs:112-122`, `docs/plugins-scheduler.md:184-187`). `run_on` with
  delay 0 runs "as soon as the owner runs tasks" (`P/scheduler.rs:83`). All times are ticks (50 ms).
- Owners: `Global` (between ticks, no worlds), `Entity(uuid)` (follows the entity between worlds, ends when it
  is removed), `World`, `Region`, `Exclusive`, `Background` (`P/ctx.rs:65-80`, `docs/plugins-host.md:162-170`).
- Per-player `Owner::Entity` tasks are not needed for a tab list and are fragile: the placeholders plugin found
  that a respawn can replace the entity and end its task, so it restarts per-player tasks on `PlayerRespawn` and
  "heals" stale ones (`ph/lifecycle.rs:294-317,510-514`). One global task avoids that.
- Examples: perms uses `Owner::Background` for its sweep (`perms/lifecycle.rs:88-106`) and `run_on(Owner::Global,
  delay, ..)` for work that calls `[global]` host functions (`perms/lifecycle.rs:54-75`). The placeholders plugin
  refreshes everything in one `Owner::Global` task that uses one `Player::positions()` call plus per-player
  `info()` (`ph/lifecycle.rs:368-445,560-575`).
- Cancel/restart pattern: `Mutex<Option<TaskId>>`, cancel, then schedule again (`ph/lifecycle.rs:560-583`); cancel
  in `disable` (`ph/lib.rs:70-75`).
- Panics: a panic inside a task is caught and reported (`P/scheduler.rs:58-81`, `P/entry.rs:~108-121`); a panic in a
  handler disables the plugin (`docs/plugins-concepts.md:156-158`). Wrap the pass body in `catch_unwind`, as
  `ph/lifecycle.rs:566-568` does.
- `sleep-safe` (plugin.toml): default `false`, a loaded plugin keeps the server awake (`docs/plugins.md:112`).
  Setting it to `true` is only valid if nothing runs while nobody is online: a deliberate choice, unverified for
  this plugin. Skip the pass cheaply when `Player::online()` is empty.

## 5. Commands and permissions

```rust
type Cmd = Command<MyPlugin, Concurrent>;                        // ph/commands/mod.rs:409
fn root(name: &str) -> Cmd {
    Cmd::literal(name)                                           // P/command.rs:265
        .requires("soulshale-simpletablist.command")             // :290  permission node
        .executes(|this, ctx, inv| { inv.reply(&Text::plain("help"))?; Ok(1) })  // :298, :667
        .then(Cmd::literal("reload").requires("soulshale-simpletablist.reload")  // :276
            .executes(|_t, _c, _inv| Ok(1)))
        .then(Cmd::argument("name", ArgType::Word)               // :270
            .suggests(|_t, _c, req| Ok(vec![req.remaining().to_owned()]))  // :308, :700
            .executes(|_t, _c, inv| { let _ = inv.string("name"); Ok(1) })) // :563
}
load.permission("soulshale-simpletablist.reload", PermissionDefault::Op)?;   // P/load.rs:217
load.command(root("tab"))?;
load.command(root("stl"))?;      // alias
```

- **Aliases**: no alias API. Both examples build the tree once per name and register each root with
  `load.command` (`perms/commands/mod.rs:388-394`: `/perms`, `/sperms`, `/lp`; `ph/commands/mod.rs:524-525`:
  `/papi`, `/placeholderapi`).
- **Subcommands**: `literal(..).then(..)`; a node without `executes` is not runnable. `.requires(node)` on every
  literal also hides it from the command tree of players without the node (`ph/commands/mod.rs:16`);
  `.requires_level(0..=4)` is the operator-level form (`docs/plugins-commands.md:40`).
- **Permission nodes with defaults**: `load.permission(node, PermissionDefault::{False, True, Op, NotOp})`
  (`P/load.rs:217-219,366-387`); both examples register every node as `Op` (`perms/commands/mod.rs:391`,
  `ph/commands/mod.rs:522`). The host does no wildcard expansion: "`node.*` patterns are not expanded"
  (`A/commands.rs:362-364`); wildcards only work if the permission provider expands them (perms does,
  `perms/commands/mod.rs:5-8`). Register every concrete node.
- **Checks in code**: `Player::has_permission(node)` (`P/player.rs:183`). After a player's permissions change,
  `soulshale_plugin::update(uuid)` re-sends the command tree (`P/command.rs:716`; perms does it in
  `perms/lifecycle.rs:54-75`).
- **Tab completion**: `.suggests(|this, ctx, req| Ok(Vec<String>))` on an argument node; `req.remaining()` is what
  was typed so far (`P/command.rs:700`); filter yourself (`starting_with`, `ph/commands/args.rs:37`,
  `perms/commands/args.rs:320`). Argument types: `Word`, `String`, `GreedyString`, `Integer{min,max}`, `Bool`,
  `Player`, `Players`, ... (`P/command.rs:34-110`); readers `inv.string/int/bool/players` (`P/command.rs:547-580`).
- **Sender**: `inv.sender()` is `Sender::{Player, Console, CommandBlock, Entity}` (`P/command.rs:609-617`);
  `inv.player()` errors for non-players (`:659-665`); `inv.reply(&Text)` logs for the console (`:667`).
- `executes` returns the Brigadier result (`Ok(1)` by convention); an `Err` message goes to the sender
  (`P/command.rs:296-297`). Commands run on the owner of their sender (`docs/plugins-commands.md:5-6`), so shared
  state needs a lock or atomics (as with events).
- A registered command can be removed at runtime with `raw::commands::remove(name)` (`docs/plugins-commands.md:58-61`).

## 6. Config

```rust
const DEFAULTS: &str = include_str!("../config.toml");      // ph/settings.rs:67 (written when the file is missing)
let cfg: Config = load.config(DEFAULTS)?;                    // P/load.rs:222
cfg.string(k) / string_or(k, d) / int(k) / float(k) / bool(k) / bool_or(k, d)   // P/data.rs:20-44
cfg.text(k)    // MiniMessage-parsed Text                                       // P/data.rs:46-48
cfg.toml(k)    // any value (tables, arrays) as TOML text                        // P/data.rs:50-52
cfg.set(k, toml_text)?; cfg.save()?;                                             // P/data.rs:55-62
```

- `load.config(defaults)`: "writes `defaults` there first when the file does not exist", then loads
  `plugins/<id>/config.toml` (`A/data.rs:260-262`, `H/api/data.rs:38-60`). Keys are dotted paths (`P/data.rs:11-12`).
- A missing key is `NotFound`, a wrong type an error (`H/api/data.rs:62-78,175-198`); both examples wrap every read
  with a default and clamp ranges (`ph/settings.rs:355-359,376-400`, `perms/settings.rs:19-40`).
- Lists of tables (animation frames, custom lines): read with `cfg.toml("key")` and parse with the `toml` crate
  into serde structs, as the placeholders plugin does (`ph/settings.rs:78-97,326-338`).
- **Reload**: calling `raw::data::config_load(DEFAULTS)` again re-reads the file and replaces the host's table
  (`H/api/data.rs:38-60`: no phase check there); an invalid file returns `InvalidArgument` and the old table stays
  (`H/api/data.rs:55-58`). The placeholders plugin does exactly this in `/papi reload` (`ph/lifecycle.rs:586-592`)
  but hedges ("asking again may be refused outside `load`"); no refusal exists in the host code I read. Verify live.
- The server never edits an existing config, so new keys need defaults in code at every read.

## 7. What is not possible, and the closest alternative

| Wanted | Possible? | Closest alternative |
|---|---|---|
| Per-viewer text for real players | No, `set_list_name` is global (`A/players.rs:513-514`) | Unlist the real player for that viewer (`list_player(viewer, p, false)`) and show a per-viewer fake entry with the real skin from `profile_properties`; costs N x M entries against `MAX_HANDLES = 4096` (`A/client.rs:138`) |
| Real players' latency | Readable: `info().ping` | Fake entries take `latency(ms)` |
| Bukkit-style slot grid `(column, row)` | No API. The client lays the list out itself (columns of rows: client behaviour, unverified) | Control the sequence with `order` and pad with blank fake entries (`display_name` of a space) |
| Ordering granularity | `i32` order, higher first (`A/players.rs:516`, `A/client.rs:338`); tie-break by the client, unverified | Leave gaps between values (steps of 10) |
| Per-viewer order of real players | No | Fake entries |
| Header/footer kept by the server | No | Re-send on join, change world, respawn, and in passes |
| TPS/MSPT per world | Server-wide only (`A/server.rs:38-53`) | Placeholder expansions, if the placeholders plugin offers any: unverified |
| RAM/CPU | Not in `server::stats()` | The official tablist reads cgroup/proc itself on Linux (`docs/tablist.md:31-41`; `uses = ["files"]`) |
| Text length limits | Unverified | Keep lines short |
| Hide a real player from every list | Per viewer: `list_player` | `setEntityHidden` also removes it from the viewer's list as a side effect (`B/player_views.rs:278-300`) |

## 8. `Text::mini`: caching and cost

- `Text` is `Clone + Eq + Hash + Default`, a `String` plus a `json` flag (`P/text.rs:18-24`). `Text::mini(markup)` is
  a pure parse inside the plugin (no host call) that produces the JSON component as a string (`P/text.rs:49-54`,
  output shape `P/text.rs:232-258`). It can be cloned, cached, compared and used as a map key.
- `Text::raw()` only borrows the string for the ABI (`P/text.rs:119-129`): no copy per call.
- Cost: no benchmark in the SDK (unverified). Gradients and rainbows expand to one JSON object per character
  (`P/text.rs:240-244`), so long gradients make large packets; cache the parsed `Text` per resolved string.
- Unknown tags and tags with bad arguments stay literal; `\<` is a literal `<`; text with `§` codes stays plain
  (`P/text.rs:37-48`). `Text::legacy("&6x")` reads `&` codes and `&#rrggbb` (`P/text.rs:56-60`).
- `text!("..{}..", v)` parses its arguments as markup too, so untrusted values (player names, resolved
  placeholders) can inject tags (`P/text.rs:212-216`): resolve placeholders first, then escape `<` in the resolved
  values (or substitute after parsing) before `Text::mini`. Exact escaping rule beyond `\<`: unverified.
- Animated colours: `<gradient>`, `<rainbow>`, `<transition>` are supported (`P/text.rs:44-47`). Whether the optional
  phase argument works in this parser: unverified; the safe approach is per-frame templates with shifted colour
  stops, each parsed once and cached.

## 9. Recommended host design

Data flow (one global pass, `threading = "concurrent"`, no per-player tasks):

1. `load`: read config, register permissions, commands (root and alias roots), event handlers,
   `on_groups_changed`. `enable`: start ONE `every(Owner::Global, 20, period, pass)` and keep its `TaskId`;
   mark every player from `Player::online()` dirty.
2. Handlers only mark state or schedule: `PlayerJoin` -> dirty + `run_on(Global, 3, first_render)`;
   `PlayerLeave` -> drop caches and per-viewer fake entries; `PlayerChangeWorld`, `PlayerRespawn`,
   `PlayerGameModeChange` (use `e.to()`) -> dirty; `on_groups_changed` -> dirty (player or all).
3. Pass: one `Player::online()`, one `server::stats()`, one `Player::positions()` (or `info()` per player);
   `Groups::*` only if the template uses prefix/suffix/group; `has_permission` only for permission-gated tabs.
4. Per player: choose template (world -> group -> permission -> default), pick the animation frame, build the raw
   string, resolve placeholders only if it contains `%`/`{`, compare with the last SENT string per slot (header,
   footer, list name, order). Only on a change: parse (`mini` for config text, `legacy` for perms prefix), then
   `tab_list` / `set_list_name` / `set_list_order`.
5. Custom fake lines: `show_everyone()` when global, `PlayerView::of(v)` when per viewer; diff against the last
   sent `TabEntry` fields; keep a registry of used fake UUIDs so reload can `remove_everywhere` stale ones.

Caching: `Mutex<HashMap<u128, PlayerCache>>` holding last-sent strings/order, locked only to compare and store
(never across an SDK call); a bounded map of parsed `Text` keyed by string; animation frames pre-parsed at config load.

Owners: everything on `Owner::Global`. Only skin lookups (`OfflinePlayer::lookup` with `TEXTURES`) go through
`scheduler::run_async`; results come back through a lock-protected map read by the next pass.

Fallbacks: no groups provider -> treat `Groups::*` errors as empty; no placeholders provider -> unresolved text
stays (optionally strip it); `set_list_name` unsupported on an old host -> keep header/footer only;
`profile_properties` error -> default skin; `Limit` on entries -> log once, stop adding; log each error kind once
per minute; `catch_unwind` around the pass (`ph/lifecycle.rs:566-568`).

Reload: `raw::data::config_load(DEFAULTS)`, rebuild settings and swap behind a lock, clear caches (forces re-render),
cancel and restart the task, remove fake entries no longer configured.

Open questions to verify live (all marked "unverified" above):

1. Does the client keep header/footer after world change, respawn and rejoin? (decides re-send points)
2. Is the `set_list_name` value gone after leave and rejoin? (assumed yes)
3. Does a second `raw::data::config_load` at runtime re-read the file without error (reload)?
4. Does a repeated `tab_entry` with a known UUID update the row without flicker in the vanilla client?
5. Is a 2-3 tick delay after `PlayerJoin` enough for the perms prefix to exist? Does `MONITOR` priority change it?
6. What does `Text::mini("")` give as reset value versus `Text::plain("")` for `set_list_name`?
7. Does the `<gradient:...:phase>` / `<rainbow:phase>` argument work in this parser?
8. Client sorting, row/column layout and the maximum number of visible entries; can blank spacer entries form columns?
9. Do fake entries count in `server::stats().online` or the server list?
10. Does `list_player(viewer, viewer, false)` hide a player from its own list?
11. MSPT cost of `resolve_placeholders` with the placeholders plugin for about 100 players at a 2-tick period.
12. Does `World::info(..).dimension` separate nether/end from the overworld, and what do extra worlds report?
