# Live edge-case tests (real Soulshale server)

Server: Soulshale 0.1.0-beta.36 (MC 26.4.1), offline mode, scratch copy on port 25593, Windows.
Plugin: release build of soulshale-simpletablist 1.0.0, perms 1.0.0, placeholders 1.0.0.
Bots: `SOULSHALE_DEBUG__TEST_BOTS` accepts at most 16 (`40 is out of range (0..=16)`), so
scenarios that asked for 20 or 40 bots ran with 16. `Player moved wrongly` warnings ignored.
Numbers are from `/stab info` (render pass average, packets) and `tick query`.

## Summary

| # | Scenario | Result |
|---|----------|--------|
| 1 | Tablist alone, default config, 10 bots | PASS |
| 2 | With perms only | PASS |
| 3 | With placeholders only | PASS |
| 4 | All three, showcase config, 16 bots (40 not possible) | PASS |
| 5 | Broken configs at start | FAIL (3 of 10 cases) |
| 6 | Reload storm 30x reload, 30x refresh, 16 bots | PASS |
| 7 | Permission churn | PASS |
| 8 | update_ticks = 1, all intervals = 1, 16 bots | PASS |
| 9 | Placeholders reloaded/disabled | PASS |
| 10 | Shutdown with many bots | PASS |

## FAIL: scenario 5, the plugin does not start for some broken configs

The expectation was: the plugin starts with the built-in default and logs why. This holds for
type errors, too many profiles, empty file, BOM, and a file over 1 MiB. It does NOT hold when
the host's own config loader rejects the file.

| Case | Result |
|------|--------|
| (a) syntactically invalid TOML (`[general` / `= =` / `[[tab]` / `header = [`) | FAIL, plugin skipped |
| (a2) file with invalid UTF-8 bytes (random bytes, 2 MB) | FAIL, plugin skipped |
| (e) `config.toml` is a directory | FAIL, plugin skipped |
| (b) empty file | PASS, 0 profiles, `/stab reload` after fixing works |
| (c) only a BOM | PASS, same as empty |
| (h) BOM + valid config | PASS, loaded, profile `fixed` |
| (d) 2 MB of comments + valid config | PASS, `config.toml is larger than 1024 KiB; using the built-in default`; `/stab reload` says `Reload failed. The old settings stay active.`; after the file is replaced, reload works |
| (f) wrong types everywhere | PASS, 16 `config error: ...` lines, default config in use, reload lists the errors, fixed file loads |
| (g) 100 profiles | PASS, `config error: tab: 100 items, at most 32 allowed`, default in use |
| (i) file deleted at runtime, then reload | PASS, the default file is rewritten and loaded |

Evidence (invalid TOML, UTF-8, directory), at startup:

```
[ERROR]: [soulshale-simpletablist] .\plugins\soulshale-simpletablist\config.toml: TOML parse error at line 1, column 9
[ERROR]: [soulshale-simpletablist] load failed: the config is invalid: TOML parse error at line 1, column 9
[ERROR]: Skipping plugin soulshale-simpletablist: its load failed (status 5)
```

```
[ERROR]: [soulshale-simpletablist] .\plugins\soulshale-simpletablist\config.toml: stream did not contain valid UTF-8
[ERROR]: [soulshale-simpletablist] load failed: the config is invalid: stream did not contain valid UTF-8 (InvalidArgument)
[ERROR]: Skipping plugin soulshale-simpletablist: its load failed (status 5)
```

```
[ERROR]: [soulshale-simpletablist] .\plugins\soulshale-simpletablist\config.toml: Zugriff verweigert (os error 5)
[ERROR]: Skipping plugin soulshale-simpletablist: its load failed (status 5)
```

Consequences: the plugin is not loaded at all, so `/stab` and `/tablist` do not exist, there is
no tab list, and `/stab reload` cannot recover it. Only a server restart after fixing the file
helps. (The reload path has the same call: `reload()` first calls `config_load` and returns an
error if the host rejects the file, which is fine there because the old settings stay.)

Root cause (suspect): `src/lib.rs` line 39, in `Tab::load`:

```rust
load.config(model::DEFAULT_CONFIG)?;
```

The host validates the file as TOML and UTF-8 inside this call and the `?` aborts the whole
plugin load. The code after it (`lifecycle::config_or_default_from(lifecycle::read_config())`)
already handles every bad file correctly and was never reached. Suggested fix: do not
propagate the error. Log it with `warn!`/`error!` and continue with the embedded default (the
bad file stays on disk untouched). Possibly also keep a way to recover without a restart, for
example do not register the host-managed config but read the file with `read_config_file`
only. `src/lifecycle.rs` (`read_config_file`, `decode_config`) already covers directory,
size and UTF-8 itself, so the host call is not needed to get that safety.

## Scenarios 1 to 3, 10 bots, default config

| Scenario | Providers | Render pass | Packets after about 30 s |
|----------|-----------|-------------|--------------------------|
| 1 alone | groups none, placeholders no | 0.92 to 1.06 ms | 1510 sent / 3035 skipped |
| 2 perms | groups soulshale-perms | 0.87 to 1.16 ms | 2138 sent / 4255 skipped |
| 3 placeholders | placeholder provider yes | 0.93 to 1.03 ms | 1520 sent / 3025 skipped |

No ERROR or plugin WARN lines. `/stab reload` = `Reloaded: 1 profiles, 3 animations, 0 entries. No warnings.`
`/stab refresh`, `/stab animations`, `/tablist` all work. `papi parse TestBot %player_name%` gives `TestBot`.
The "skipped" counter shows the diff logic works: about two thirds of passes send nothing.
Setting `soulshale-simpletablist.hidden` with perms did not error and `/stab info` stayed stable.

## Scenario 4, everything on, showcase config, 16 bots

- Loaded: 3 profiles, 7 animations, 4 entries, update every 3 ticks. Reload: no warnings.
- Render pass average: 6.9 ms right after join, then 5.6 ms, then 4.4 ms (3-tick interval = 150 ms).
- Packets: 1641 sent at 15 s, 6489 sent / 14447 skipped at 60 s.
- Server CPU about 12 to 13 percent of one core, 143 to 149 MB; `tick query`: average 4.7 ms per tick (target 50 ms), 20.0 TPS.
- Profiles resolve correctly: TestBot (staff perm) sees `staff`, TestBot3 (creative) sees `creative`, TestBot5 sees `lobby`.
- `%server_tps_colored%` resolves to `20.00` and `%perms_primary_group_name%` to `default`.
- No `Can't keep up`. 40 bots cannot be tested (server cap 16); the pass cost scales roughly
  with player count, so about 11 to 17 ms per pass is expected for 40 players with this config
  (estimate, not measured). Because the pass runs off the main tick this is not a tick cost.

## Scenario 6, reload storm (16 bots, perms + placeholders + showcase)

30x `/stab reload`, 30x `/stab refresh`, then 10x alternating, at 50 ms spacing: 40 reload
reports and 40 refresh messages, no ERROR/WARN, no panic. Average tick time after the storm
3.7 ms, render pass 3.4 ms. PASS.

## Scenario 7, permission churn (16 bots)

Sequence: created groups admin/test/vip, parent chains, set and unset `soulshale-simpletablist.hidden`
and `.staff` on bots 2 to 8 three times at 200 ms spacing, parent loops (admin->test, test->admin,
vip->vip), `group admin rename boss`, `deletegroup boss`, `deletegroup test`, `user TestBot clear`,
`deletegroup default` (refused by perms: "the default group default cannot be deleted"),
`perms reload`.

- `/stab profile TestBot`: `staff` while it holds the permission, `lobby` after the group changes and clear.
- `/stab profile @a` lists all 16 players, no error. Note: `/stab profile *` is rejected with `Invalid name or UUID`;
  the selector for all players is `@a`. Not a bug, but worth a line in the docs (the task text used `*`).
- No ERROR/WARN from the plugin, no panic, render pass 3.4 to 4.1 ms, tick fine.

## Scenario 8, update_ticks = 1 and every animation interval = 1 (16 bots)

Render pass 4.3 ms, then 4.0 and 3.7 ms. 13800 packets sent / 30057 skipped in 43 s. CPU 9 to 11
percent of one core, 130 to 185 MB. Average tick 6.2 ms (target 50 ms). No `Can't keep up`. PASS.
Note the pass takes about 4 ms and runs every 50 ms here, so the plugin uses roughly 8 percent
of one core at its fastest setting.

## Scenario 9, placeholders reloaded while the tablist runs

`/papi disable player`, `/papi disable server`, `/papi enable ...`, `/papi unregister player`,
`/papi reload` x3, `/stab refresh`, `/stab reload`, `/perms reload`, `/papi dump`: no ERROR/WARN
from the tablist, `/stab info` keeps working (`Placeholder provider: yes`), render pass stays 3.3 to 4.1 ms,
packets keep rising. (`/papi disable perms` is refused by papi because perms is a plugin provider, not an
expansion: `No expansion with the identifier perms is registered.`) PASS.

## Scenario 10, shutdown with 16 bots

`stop`: tablist, placeholders, perms, lobby disabled in order, all bots disconnected with
`multiplayer.disconnect.server_shutdown`, exit code 0 after 0.5 s, no ERROR lines. PASS.
All other scenarios also ended with exit code 0 within 0.5 s (and 0.1 to 0.2 s for the cases where the plugin was skipped).

## Other observations

- `Plugin soulshale-lobby was called again while in a call (an event handler); the call is dropped (logged once)`
  appears in several runs at bot join. It comes from the `soulshale-lobby` plugin in the scratch server, not from the tablist.
- `lp` is an alias of `/perms`; `hidden` and group changes do not show in `/stab info`
  (there is no counter for hidden players); `Switched off: 0` refers to players who switched the tablist off.
- The client side (what is really drawn in the TAB list) could not be seen with test bots; the checks
  above rest on server logs, `/stab info`, and `/stab profile`.
- Scratch files: `scratchpad\live-edge\run.py` (driver) and the per-scenario logs in `scratchpad\live-edge\out`.
