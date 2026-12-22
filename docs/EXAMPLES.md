# Example presets

Six ready-made configurations live in `examples/`. Each one is a complete `config.toml`.

## Install a preset

1. Copy the file to `plugins/soulshale-simpletablist/config.toml` (replace the old one).
2. Run `/stab reload` in the console or in game.

Placeholders written as `%name_param%` need `soulshale-placeholders`; the rank names and
prefixes need `soulshale-perms`. Without them the text stays as written or empty, and every
`{token}` still works. Every file was checked to be valid TOML (`python -I`, `tomllib`) and is
meant to parse with the plugin's own config parser.

## modern.toml

A moving gradient title, a pulsing footer line, live stats and a tip rotator. Use it as the
default for most servers.

```
                 SOULSHALE            <- gradient moves
         ------------------------------
          Welcome back, Steve!

  [Admin] Alex          [VIP] Mia          Steve

  Online 12/100 | Ping 23ms | TPS 20.0
  World world | Time 18:42
  Have fun and play fair               <- pulses
  Tip: use /spawn to get back to safety
```

## minimal.toml

Two header lines and one footer line, no animation, one update per second. Use it when you
want a clean list with almost no load.

```
        My Server
      12/100 online

  Alex   Mia   Steve

      Ping: 23ms
```

## survival.toml

One tab per world (`world`, `world_nether`, `world_the_end`, plus a fallback), live health and
food, the player count of the current world and a tip rotator. Rename the worlds to match your
server.

```
              SURVIVAL
          World: world

  Alex   Mia   Steve

  20.0 health  18 food
  In this world: 7 | Ping: 23ms
  Tip: claim your land before you build
```

## lobby.toml

A typewriter welcome (one solid color, so it does not shimmer while typing), a rainbow line, owner names in rainbow, and two custom `[[entries]]` that
act as section headers inside the list.

```
   Welcome to the Soulshale lobby|      <- typed letter by letter
              PLAY NOW                  <- rainbow
     You are on 42 players strong

  -- STAFF --                           <- custom entry
  Owner (rainbow)
  Admin
  -- PLAYERS --                         <- custom entry
  Mia   Steve

   Waiting for games...
   Ping 23ms | 18:42
```

## staff.toml

Everyone sees the public tab. Players with `soulshale-simpletablist.staff` (priority 100) see a
staff tab with TPS, MSPT, game mode and rank. Players with `soulshale-simpletablist.hidden` are
left out of the list. Grant the permission with soulshale-perms.

```
Public:                         Staff:
      Soulshale                       STAFF MODE       <- pulses
    12/100 online                Rank: mod | Mode: creative

  Alex   Mia   Steve            Alex   Mia   Steve

    Ping: 23ms                  TPS 20.0 | MSPT 4.1 | Ping 23ms
                                World world | Online 12/100
```

## german.toml

The modern layout with German texts and `language = "de"` for the plugin's own messages.

```
                 SOULSHALE
          Willkommen, Steve!
          Dein Rang: admin

  Alex   Mia   Steve

  Spieler online: 12/100 | Ping: 23ms
  Welt: world | Uhrzeit: 18:42
  Tipp: mit /spawn kommst du zurueck zum Start
```
