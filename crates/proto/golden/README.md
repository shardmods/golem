# Golden data from the real game

`<ver>.txt` holds one line per sample packet:

    <state> <c2s|s2c> <label> <packet id name> <status> <frame hex as encoded by the game> | <field dump>

How it is made (`./regen.sh [versions...]`):

1. `cargo run -p golem-proto --example golden_candidates -- <ver>` encodes every sample in
   `src/samples.rs` (at least one of every packet of every state, several variants of most).
2. `Oracle.java` is compiled against that version's real server classes (`ref/gen/<ver>`), boots
   the game (`Bootstrap.bootStrap()`, vanilla datapack loaded like a dedicated server so every
   registry and item component is bound) and, for each candidate frame:
   decodes it with the real `GameProtocols` / `ConfigurationProtocols` / `LoginProtocols` /
   `StatusProtocols` / `HandshakeProtocols` codec (packet id included), requires the frame to be
   fully consumed, **re-encodes the resulting real packet object with the real codec**, and dumps
   the object's fields reflectively.
3. `status` is `ok` when the game's bytes equal the candidate, `noncanonical` when the game
   decoded it but writes different bytes, `error:...` when the game rejected the frame.

`cargo test -p golem-proto` (no Java needed) then checks every line: status, strict decode of the
game's bytes, byte-identical re-encode, the sample generator still producing those bytes, and a
by-name comparison of scalar fields between our `Debug` output and the game's dump.

Everything heavy runs through the `heavy` job queue.
