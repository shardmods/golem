# Determinism of the vanilla client

Experiment: 10 scripts, each recorded 3 times on separate boat sandboxes against a fresh server from
the same world template (`lab/record -r 3 -o lab/tapes/_determinism ...`), compared with
`python3 lab/tapetool.py detdir lab/tapes/_determinism` (r1 vs r2, r1 vs r3; main-thread serverbound
packets aligned on script ticks). Recorder self-check on all 78 final tapes: 0 encode mismatches.

## Result per script (26.2)

| script | r1 vs r2 | r1 vs r3 |
|--------|----------|----------|
| idle-60s | identical, 1201 ticks / 1261 packets, state identical | identical |
| break-place-survival | identical, 396 ticks / 621 packets | identical |
| chat-commands | same order on all 212 ticks; bytes differ only in `chat` (4) and `chat_command_signed` (3) | same |
| fuzz-03 | same order on all 1632 ticks; 23 `container_click` differ in bytes | identical, 3414 packets |
| fuzz-01 | identical for 114 ticks, then a mouse turn lands one tick apart | same |
| walk-jump-sprint-sneak | identical for 474 ticks, then mouse turn | identical for 196 ticks, then mouse turn |
| creative-flight | identical for 164 ticks, then mouse turn | same |
| inventory-chest-crafting | identical for 54 ticks, then mouse turn (`look` after a server teleport) | same |
| combat | identical for 336 ticks (position bytes differ after the live zombie's knockback) | identical for 275 ticks |
| elytra-flight | order same for 600+ ticks, position bytes differ from tick ~160 (server teleport timing) | same |

The login, configuration and join phase was the same in every pair apart from the number and
payload of `chunk_batch_received` and how many `client_tick_end` were sent while loading (4 pairs
also differed in where an off-thread reply landed).

## What varies, and why (what a verifier may mask or must replay from the tape)

1. **Mouse turn vs tick alignment** (the main cause of divergence). Vanilla applies mouse movement
   once per frame, after that frame's ticks. When a frame runs two ticks (frame took > 50 ms), a
   turn takes effect one tick later than when a frame runs one. The rotation packet then moves by
   a tick and everything after depends on it. This is frame-rate dependence of vanilla itself, not
   of the recorder; the tape records it exactly (`FrameStart`, `Input::Turn` positions), so a
   replay that applies `Turn` where the tape has it is deterministic. Nothing to mask.
2. **Server-initiated events land on a varying client tick**: teleports (`accept_teleportation` +
   echo move packets), `give` (inventory `stateId`), knockback, damage. Replaying `PacketIn` at
   tape positions reproduces them. Nothing to mask.
3. **`chunk_batch_received`** (off-thread): the float is computed from wall-clock time per batch,
   and the number of batches differs. Mask payload; do not tie to ticks.
4. **`keep_alive`** (off-thread): echoes the server's id. Order relative to ticks varies.
5. **`chat`, `chat_command_signed`**: 8-byte timestamp (`Instant.now()`) and 8-byte salt
   (`chat` byte offsets after the message string; see `tapetool.py diff`). Mask both. Server was in
   offline mode: no signatures; with signing, signature bytes follow from these.
6. **`container_click`**: `stateId` and hashed slot contents depend on which server inventory
   update had arrived (case 2). Reproduced by replaying `PacketIn`; otherwise mask `stateId`.
7. **Off-thread vs main-thread order on the wire**: `wire-reorder` notes (0 to 11 per tape) mark
   packets vanilla itself wrote in a different order than it sent. Verify off-thread packets as a
   separate ordered stream.
8. **Villager trades, mob AI, entity ids of late spawns**: server-side randomness; only affects
   inbound packets and what they cause.

Purely client-driven behaviour with no mouse turn straddling a slow frame (idle, digging, placing,
inventory fuzzing without turns) was byte-identical across runs, positions included.

## Known gaps

* **boat saved snapshot `golem-lab` does not exist**: the account's 10 saved-snapshot slots are
  full (run3-*, run4-*, rewind-render) and the wallet is empty, so `boat snapshot ... golem-lab`
  is refused. The image lives in the stopped sandbox `golem-lab-base` (bx_j9x6qdz8), which
  `lab/record` forks. A stopped sandbox's data is kept 14 days: free a slot and run
  `boat resume bx_j9x6qdz8 && boat snapshot bx_j9x6qdz8 golem-lab && boat stop bx_j9x6qdz8`, or
  rebuild any time with `lab/setup/build-base`.
* boat allows 60 sandbox starts per hour; a corpus run uses 10.
* 26.1.2 and 26.3 have 5 sample tapes each, not the full corpus (`lab/record -v 26.3 ...` works).
  26.1.2 has no `playerSectionCompiled` mark (no such callback in that version).
* Key repeat events (a held key's action 2) are not injected; scancode is 0 on GLFW versions.
* Scripted input is tick-exact and frame rate is that of software rendering (about 58 fps, with
  multi-tick frames during chunk loading); no human-timed tape exists yet.
* Sign and book editing, recipe book, beacon/enchanting/loom screens, shield use, fishing,
  minecarts, nether/end travel, resource-pack prompts, server transfer and cookies, signed chat
  (online mode) are not in the corpus. Hooks exist for sign/book/recipe actions but are unexercised.
* The server occasionally crashes in world generation ("Feature placement") if a join generates
  chunks; templates pre-generate 500 chunks around spawn and `lab/record` retries such jobs once.
* `golem/src/tape` was tested through an isolated crate including `mod.rs` (the workspace did not
  build at the time); `real_tapes` passed over all 38 corpus tapes before the `Mark` event was
  added, and `Mark` parsing has only been exercised by `lab/tapetool.py`.
