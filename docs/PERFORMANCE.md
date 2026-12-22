# Performance

What the plugin does on every pass, what that costs, and how to tune it. The cost model comes
from reading the code of version 1.0.0. Numbers are marked with where they come from.

## The model in one paragraph

One periodic task renders all players every `general.update_ticks` ticks (default 5). Every pass
renders each viewer's texts again and compares them with what was last sent; an SDK call is made
only for what changed. So the work has two parts: a rendering part that grows with
`players x texts` and runs every pass, and a sending part that grows with the number of changes.
An idle tab list (no animation, no changing numbers) costs the rendering part only.

## What costs what

| Work | When | Cost grows with |
|---|---|---|
| Read online players and server numbers | Every pass | Once per pass |
| Read name, game mode, ping and world of each player | Every pass | Players (2 SDK reads per player: `info` and `name`) |
| Read groups, prefix, suffix and each permission the config asks about | Per player when its cache is older than 100 ticks (20 ticks while it has no group), on a join, on "dirty", on a groups change | Players x (3 + number of distinct permissions) per 5 seconds |
| Render header, footer and name (tokens, animations, markup) | Every pass, every viewer | Players x texts x text length |
| Ask the placeholder provider | Every text that still contains `%` or `{` after the tokens, every pass, every viewer | Players x placeholder texts. Runs inline on the pass thread |
| Parse a changed text with `Text::mini` | Only when a text is sent; cached by its string | Changes, cache hits for strings shared by many players |
| Send header and footer | Only when the rendered header or footer changed | Players x changes |
| Set the list name or order | Only when it changed. Each call is one broadcast to everyone | Changes |
| Unlist or list a hidden player | Once per viewer and hidden player pair | Viewers x hidden players |
| Global custom entry | One call to everyone when its text changed | Changes |
| Shared per-viewer entry | One call to the viewer who is behind, only when the text changed | Viewers |
| Exclusive per-viewer entry | One call per viewer when its text changed | Viewers x entries x changes |

Things that make texts change every pass (and so cause packets every pass):

* an animation whose step changes (a step lasts `interval` ticks),
* `{ping}` (it changes often), `{time:ss}` (every second), `{tps}`, `{mspt}`,
* placeholders whose value changes.

`{online}` and `{max}` change only when players come and go.

## `update_ticks`

A pass can only change a text when it runs, so `update_ticks` is both the smoothness limit of
animations and the rate of the rendering work. One tick is 50 ms.

| `update_ticks` | Passes per second | Use when |
|---|---|---|
| 1 or 2 | 20 or 10 | A fast gradient or scroll on a small server |
| 5 (default) | 4 | Animations that change every few ticks |
| 10 | 2 | Slow animations (a pulse, tips), many players |
| 20 | 1 | Static tab, almost no load (`minimal.toml`) |
| 40 and more | 0.5 and less | Very large servers with a mostly static tab |

Rules of thumb:

* Set each animation's `interval` to `update_ticks` or a multiple of it. An `interval` below
  `update_ticks` does not make it smoother. An `interval` above it means passes in between send
  nothing for that text.
* With animations in the header or footer, the packets per second are about
  `players x 20 / update_ticks` (every player gets a packet on every pass in which the animated
  step changed). 100 players at `update_ticks = 5` is about 400 packets per second. Doubling
  `update_ticks` halves it.
* Put the fast animation in one line instead of many; the whole header or footer is one packet,
  whatever it contains.
* Events (join, world change, respawn, game mode change) cause extra one-shot passes (3 and 2
  ticks later). Those passes are coalesced: many joins at once cause one pass.

## Number of players and entries

* The pass reads each player, so the cost per pass is roughly linear in the number of players.
* **Send cap**: one pass makes at most 2000 successful SDK calls. If more are needed (for example
  a reload on a very large server, or an animation on 2000+ players), the pass stops, remembers the
  viewer it stopped at, and the next pass continues there. Nobody is starved; the animation of the
  later viewers simply lags by a pass. The cap is a constant in the code, not a config key.
* **Custom entries**: global entries are cheap (one call to everyone). Profile-bound entries whose
  text depends on the viewer need their own host entry per viewer: with 100 viewers and 10 such
  entries that is 1000 host entries and, when their text animates, 1000 calls per step. The host
  allows 4096 entries per plugin. Prefer entries without `profiles`, or whose text uses only
  `{online}`, `{max}`, `{time:..}` and animations (those share one host entry).
* **Hidden players**: each viewer gets one call per hidden player, once. Not repeated per pass.
* **Text cache**: 2048 parsed texts, cleared as a whole when full. Texts that are unique per
  player (a header with `{player}` or `{ping}`) take one slot per player, so on a server with more
  than about 2000 distinct texts the cache is cleared regularly and texts are parsed again when sent.
  Parsing is done only for texts that are sent.
* **Gradient animations** write about 20 bytes per visible character (one tag pair per
  character). Long gradient lines make large packets and sit near the 4096-byte cap at about 200
  characters. A `<gradient:..>` tag in a static line is one tag for the whole text.

## Placeholders

Provider calls run inline on the pass thread, and a slow provider slows the pass (SDK note: "a
provider that is slow to answer slows the caller"). A placeholder text is sent to the provider every
pass for every viewer. To reduce it:

* put placeholders in as few lines as possible, and static text in lines without `%` and `{`,
* raise `update_ticks`,
* use the built-in tokens where one exists (`{ping}`, `{world}`, `{tps}`, `{time:..}` need no
  provider),
* set `general.placeholders = false` if you use none; the provider is then never asked.

A text without `%` and without `{` is never sent to the provider.

## Measured numbers

| Measurement | Value | Source |
|---|---|---|
| Average render pass on a test server with 5 bots | about 0.5 ms (500 microseconds) | Read from `/stab info` by the maintainer during a live test; not re-measured for this page |
| A pass over 1000 simulated players, steady state (nothing changed) | Must be under 500 ms; zero packets sent | Asserted by the unit test `a_pass_over_a_thousand_players_is_fast` in `src/sender/tests.rs` |
| The same pass when an animation step changed | Must be under 1 s, 1000 packets | Same test. Both limits are generous because the test runs in a debug build |
| 1000 players, a second pass without changes: packets | 0 | `a_thousand_unchanged_players_send_zero_packets` |
| 1000 players, one animation change | exactly 1000 header/footer packets | `a_thousand_players_get_exactly_one_packet_per_animation_change` |

The 1000-player test prints the actual times. To see them, run the test with its output:

```
cargo test --release a_pass_over_a_thousand_players_is_fast -- --nocapture
```

These tests use in-memory fakes for the server. They measure the plugin's own work (rendering,
diffing, bookkeeping), not the SDK calls, the packets or the client. Real server cost can be
higher; use `/stab info` on your own server.

## Render cost of 100 players (benchmark)

Measured with the ignored benchmark `src/sender/bench.rs` in a release build on an ordinary
desktop-class machine, against in-memory fakes (so no SDK calls, and a cheap stand-in for the
placeholder provider). 100 players spread over the three showcase profiles, animations advancing
on every pass, steady state (the first 20 passes are not counted), average of 300 passes:

```
cargo test --release -- --ignored --nocapture bench
```

| Config (100 players) | Before | After |
|---|---|---|
| `examples/showcase.toml`, `update_ticks = 3`, stable pings | 9.1 ms | 6.3 ms |
| the same, pings change on every pass | 10.2 ms | 7.2 ms |
| the same with `update_ticks = 1`, stable pings | 6.3 ms | 3.8 ms |
| the same with `update_ticks = 1`, pings change | 7.5 ms | 4.7 ms |
| `lobby.toml` | 1.7 ms | 0.7 ms |
| `modern.toml` | 9.4 ms | 7.5 ms |
| `german.toml` | 6.5 ms | 5.7 ms |
| default config | 6.7 ms | 4.5 ms |
| `minimal.toml`, `staff.toml`, `survival.toml` | 0.3, 0.6, 1.1 ms | 0.3, 0.4, 1.1 ms |

What changed: a header, footer or name line that is the same for every player (no player token
such as `{player}` or `{ping}`, no `%` placeholder) is rendered once per pass and reused, and an
animation effect (gradient, rainbow, typewriter, scroll, pulse, blink) without per-player text is
rendered once per step. The text sent is byte-identical: the unit tests
`output_is_identical_to_the_unoptimized_pass` (digest of every packet of every preset over 60
passes) and `memo_render_equals_plain_render_for_every_preset` pin it.

What is left is almost all `Text::mini`, the SDK's MiniMessage parser: about 60 microseconds for
a typical 500-byte header or footer, paid once per distinct text that is sent. Texts that are
unique per player (a `%player_level%` in the footer, `{player}` in an animation) cannot share it,
so a tab with such lines and an animation costs about one parse per player and pass. To lower it:
raise `update_ticks`, make the animated lines the same for everybody, and keep per-player
placeholders out of lines that animate. Rendering is not skipped for players whose inputs did not
change: a host placeholder can change without the plugin noticing, so the result of a text with a
placeholder is always rendered again.

### `sorting.by`

`sorting.by` costs one host placeholder resolution per player every 100 ticks (it is read with the
groups and cached with them), plus a few integer operations per pass. In the benchmark the
showcase with `by = "%player_level%"` takes about 6.2 ms per pass with stable pings and 6.9 ms with
changing pings, against 6.4 and 6.8 ms without it (within measurement noise: the work is one
resolve per player per 100 ticks). A
changed number sends one `set_list_order` packet for that player, only when the resulting order
changed; the 2000 packet cap of a pass applies as for every other packet. The trade-off of the
band layout (resolution against the number of listed groups) is explained in
[CONFIG.md](CONFIG.md#second-sort-key-by).

## Reading `/stab info`

| Line | Meaning |
|---|---|
| `Update interval` | `general.update_ticks` in ticks and seconds |
| `Online` | Players seen at the last pass |
| `Switched off` | Players who ran `/stab toggle` |
| `Render pass (avg.)` | A moving average of the time of a whole pass in microseconds (each new pass counts one eighth), including SDK reads and writes. Compare it with the length of a tick: 50 000 microseconds. The pass should stay far below that; this is a guideline, not a measured limit |
| `Packets: N sent, M skipped` | Since the plugin started. "Sent" counts successful SDK writes (header/footer, name, order, unlist, entries). "Skipped" counts comparisons where nothing had changed |
| `Groups provider` | Names of the providers that answer the groups contract (`none` when there are none) |
| `Placeholder provider` | `yes` only after a text was actually changed by a provider |

How to read the packet line: with a static tab, `skipped` grows quickly and `sent` stays flat.
With a header animation, `sent` grows by about the number of players per step. If `sent` grows
much faster than you expect, find the text that changes every pass (`{ping}`, `{time:ss}`, an
animation with a small `interval`, a placeholder).

If the pass time is high:

1. Raise `update_ticks`.
2. Reduce placeholder texts (see above).
3. Reduce profile-bound entries that depend on the viewer.
4. Check the server itself (`{mspt}`): the pass runs between ticks and is slowed by a lagging
   server. See [TROUBLESHOOTING.md](TROUBLESHOOTING.md#30-the-header-lags-or-does-not-update-during-a-server-stall).

## Startup and reload cost

* A reload parses the file, clears the text cache and marks everybody dirty. The per-player
  caches stay, so the next pass sends only what changed. Reading groups and permissions of every
  player happens once in that pass (100 players: 100 x (3 + permissions) host calls).
* `/stab refresh` does the same without re-reading the file.
* On a join the plugin sends the first header and footer at once, then a pass 3 ticks later.
* When the plugin is disabled it removes every entry, list name, order and unlisted flag it set.
