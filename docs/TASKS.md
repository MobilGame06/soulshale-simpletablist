# Tasks: soulshale-simpletablist

A custom, animated tab list for Soulshale, modelled on the feature set of the Spigot plugin
"Simple Tablist" (header/footer, animations, hex colors, per-world/group tabs, placeholders,
LuckPerms-style names and sorting). Everything the user reads is English. Commits are written
as if the repository were public: no secrets, no local paths or user names, no co-author line.

## Rules for every task

* Work in a private copy: `cp -r` the repo (without `target/`) to a scratch folder, build there
  with your own `CARGO_TARGET_DIR`, then copy ONLY the files you own back into the repository.
  Never edit a file you do not own. Never commit. Never start a Soulshale server.
* Pure logic, unit tested (no server). `#![forbid(unsafe_code)]`, no `unwrap()` on user input,
  no panics on any input (fuzz-like tests with odd strings, huge values, empty values).
* `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test` clean.
* Scripted edits must open files as UTF-8 with `newline=''`.
* The shared contracts below are fixed; add, do not rename.

## Architecture and contracts

```
src/markup.rs    A  text markup -> MiniMessage
src/anim.rs      B  animations
src/model.rs     C  config model (seed exists), parse, validate, defaults
src/select.rs    D  which tab, name format, sort order, hiding
src/template.rs  E  the text pipeline
(wave 2)  host.rs, lifecycle.rs, commands.rs, lang.rs, state.rs, lib.rs wiring
```

### A markup.rs
```rust
pub fn to_minimessage(input: &str) -> String;  // legacy & and § codes, &#rrggbb, &x&r&r&g&g&b&b,
                                               // <#rrggbb>, {#rrggbb}, #rrggbb in <gradient:..>;
                                               // MiniMessage tags pass through; &r = <reset>;
                                               // a legacy color resets formats like Minecraft
pub fn strip(input: &str) -> String;           // the visible plain text (no tags, no codes)
pub fn visible_len(input: &str) -> usize;
pub fn escape(input: &str) -> String;          // makes untrusted text literal (player names)
```
The server's `Text::mini` supports `<gradient>`, `<rainbow>`, `<transition>`, `<pride>`.

### B anim.rs
```rust
pub fn render(def: &model::AnimationDef, tick: u64) -> String;  // MiniMessage-ready, pure
pub fn steps(def: &model::AnimationDef) -> u64;                 // length of one cycle in steps
```
`tick` is the global tick; the step is `tick / interval`. Each type of `AnimKind` is smooth and
loops (or bounces). Gradient and pulse shift colors per step; rainbow shifts the phase.
Invalid or empty definitions never panic: they render `""`.

### C model.rs and config.toml
`model::parse(toml: &str) -> Result<Config, Vec<String>>` (errors with a path, `[[tab]]` index
and a reason), `model::validate(&Config) -> Vec<String>` (warnings: unknown animation
references, duplicate ids, entry names too long, bad colors, empty tabs), `DEFAULT_CONFIG: &str`
(the commented default `config.toml`, `include_str!("../config.toml")`), and `Config::default_tab()`.
Limits are enforced (update_ticks 1..=200, at most 64 animations, 32 profiles, 64 entries, 40
lines per header/footer, 1024 bytes per line). Also `docs/CONFIG.md`: every key, default, range.

### D select.rs
```rust
pub struct PlayerFacts { pub name: String, pub world: String, pub game_mode: String,
                         pub groups: Vec<String> /* primary first */, pub permissions: HashSet<String> }
pub fn pick_profile<'a>(cfg: &'a Config, p: &PlayerFacts) -> Option<&'a Profile>;
pub fn name_format<'a>(cfg: &'a Config, profile: Option<&Profile>, p: &PlayerFacts) -> &'a str;
pub fn sort_order(cfg: &Config, p: &PlayerFacts) -> i32;     // higher first, see Sorting
pub fn is_hidden(cfg: &Config, p: &PlayerFacts) -> bool;
pub fn needed_permissions(cfg: &Config) -> Vec<String>;      // every permission the config asks
pub fn entries_for<'a>(cfg: &'a Config, profile: Option<&Profile>) -> Vec<&'a CustomEntry>;
pub fn fake_identity(id: &str) -> (String /* profile name <= 16 */, [u8; 16] /* stable UUID */);
```
Names, worlds and groups compare without case. The best profile: highest `priority`, then the
most specific (more conditions), then file order.

### E template.rs
```rust
pub struct Facts { pub player: String, pub display: String, pub world: String, pub online: usize,
                   pub max: usize, pub ping: i32, pub group: String, pub prefix: String,
                   pub suffix: String, pub game_mode: String, pub mspt: Option<f64>,
                   pub tps: Option<f64>, pub unix_ms: i64 }
pub trait Resolver { fn resolve(&self, text: &str) -> String; }   // host placeholders, per player
pub struct NoResolver;                                             // returns the text unchanged
pub fn render(cfg: &Config, text: &str, facts: &Facts, tick: u64, r: &dyn Resolver) -> String;
```
Order: built-in tokens `{player} {display} {world} {online} {max} {ping} {group} {prefix}
{suffix} {gamemode} {mspt} {tps} {time:<pattern>}` (and `%...%` forms of the same names are NOT
built in), then `{anim:name}` (recursion depth <= 4, cycles cut), then the resolver (only when
`general.placeholders`), then markup -> MiniMessage. Values of tokens that come from players
(`player`, `display`) are escaped; `prefix`/`suffix` are trusted (admin-set). A resolver value
is trusted. Output length is capped (4096 bytes). Unknown tokens stay literal.

## Wave 1 (parallel, pure): A markup, B anim, C model, D select, E template, F examples, G SDK
research (`docs/research/host-sdk.md`).
## Wave 2: the host layer, commands, language, live tests with test bots, docs, CI, release.

## Wave 2 (host layer; the SDK facts are verified in docs/research/host-sdk.md)

* H1 core: `src/state.rs` (the plugin type `Tab`, implements `control::Control`), `src/facts.rs`
  (read players from the SDK), `src/sender.rs` (diff cache, sends header/footer/names/order/fake
  entries), `src/lifecycle.rs` (events, the one global pass, reload), `src/lib.rs` wiring.
* H2 commands: `src/commands.rs` (`/stab`, aliases `/simpletablist` and `/tablist`), `src/lang.rs`
  (en/de messages), only through `control::Control`.
* H3 docs: README.md, CHANGELOG.md, docs/FEATURES.md, docs/COMMANDS.md.
