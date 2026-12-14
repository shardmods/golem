# golem-item

Item stacks, data components and their hashing as the Minecraft 26.1.2 / 26.2 / 26.3 network sees
them. Every format was read from the 26.x sources and is checked against bytes produced by the
real game.

## Layout

| Path | What |
| --- | --- |
| `src/stack.rs` | `ItemStack`, `ItemStackTemplate`, `Patch` (network codecs, trusted + untrusted) and stack semantics |
| `src/component.rs`, `src/types.rs` | every data component type: stream codec (`Wire`) and Codec side (`Hv`) |
| `src/hash.rs`, `src/hashed.rs` | `HashOps` port (CRC32C) and `HashedStack` |
| `src/text.rs`, `src/profile.rs`, `src/nbtcodec.rs`, `src/snbt.rs` | text components, profiles, Codec-form NBT, SNBT writer (all needed for hashing) |
| `src/reg.rs`, `src/defaults.rs` | registry / enum name tables and per-item default components, per version |
| `src/particle.rs`, `src/display.rs`, `src/trade.rs`, `src/chat.rs` | adjacent network types |
| `src/kind_gen.rs`, `src/particle_gen.rs` | generated id tables (`tools/gen_kinds.py`, `tools/gen_particles.py`) |
| `data/<ver>/` | data dumped from the real game: `registries.txt`, `enums.txt`, `defaults.bin` (used at runtime) and the golden samples `stacks.txt`, `misc.txt` (tests only) |
| `golden/` | the JVM harness that produces `data/` |

## Regenerating data

Needs the unpacked server bundles under `ref/gen/<ver>` and JDK 25.

```
heavy crates/item/golden/run.sh 26.1.2 26.2 26.3
python3 crates/item/tools/gen_kinds.py
python3 crates/item/tools/gen_particles.py     # reads ref/src/<ver>/.../ParticleTypes.java
```

The harness boots the game the way a dedicated server does (registries + vanilla datapack through
`WorldLoader`, so data-driven registries get the ids a real server announces) and writes:

* `stacks.txt` — one sample per line: `label, optional-codec bytes, untrusted-codec bytes,
  HashedStack bytes (entries sorted by type id; "!" if the real client fails to hash it),
  typeId:hash;...`. Sources: every item's default stack, default component values moved onto other
  items, removed defaults, `/give` strings from `golden/give.txt` (parsed by the game's item
  parser), creative-tab stacks, seeded random combinations, nested containers, and
  `GoldenRaw.java`: hand-assembled bytes no vanilla server would send (non-canonical text NBT,
  patch entries equal to defaults, duplicate map keys, inline holders, ...) recorded with what the
  real client makes of them.
* `misc.txt` — `kind, bytes` for particles, recipe / slot displays, ingredients, trades, number
  formats, bound chat types.
* `golden/build/<ver>/debug/stacks.debug.txt` (not checked in) — the `NbtOps` rendering of every
  hashed component; `tests/golden.rs` prints it next to golem's `HVal` dump on a mismatch.

## Tests

`cargo test -p golem-item` needs no Java. `tests/golden.rs` asserts, per version, that every sample
decodes and re-encodes byte-exactly and that every component hash and `HashedStack` equals the real
client's. `GOLDEN_VERBOSE=<n>` prints the first n mismatches, `GOLDEN_KIND=<component path>`
restricts hash checks to one component type.

## Things worth knowing

* `ItemStack::decode` keeps the patch exactly as received (so re-encoding is byte-exact). The real
  client additionally drops patch entries equal to the item's defaults when it builds the stack;
  `ItemStack::sanitize` does that, and `HashedStack::create` applies it before hashing.
* Hashes use registry *keys*, so they depend on the registries the server announced during
  configuration. `Registries::vanilla(v)` is a vanilla server's set; replace data-driven ones with
  `Registries::set`.
* The order of entries inside a `HashedStack` is arbitrary on the real client (it iterates an
  identity hash map), so no byte order is "the" client's; golem writes patch order.
* Known limits of the hashing model are listed in the module docs of `nbtcodec.rs` and in
  `hashed.rs`: Codec range validation is not replicated (values the real client would refuse to
  hash get a hash), Codec-form NBT is assumed to be in the form the game itself writes, and inline
  dialog definitions in text click events hash structurally.
