# Golem

## slop project, not really maintaining, feel free to fork

Golem is a headless Minecraft Java Edition client written in Rust. You can drive a player from a terminal, write a bot in Rust, or control a group of bots from any language that speaks JSON.

- **1,300 bots on one CPU core.** In a [30-second benchmark](crates/driver/README.md#benchmarks), every bot stayed connected at 20 ticks per second. Golem used 41.5% of one core. The bots were spread across a flat world at view distance 2, with the server running on separate cores.
- **290/290 vanilla replays passed** across three Minecraft versions on November 16, 2026. A separate run on December 2 passed **266/269**. [See what the verifier checks and where Golem differed.](#replay-accuracy)

Supports **26.1.2**, **26.2** and **26.3**. Development is currently paused.

## Replay accuracy

The [verifier](crates/verify/src/main.rs) gives Golem the same incoming packets, player inputs and ticks that the vanilla client received. It checks outgoing packets **byte for byte**, including their order and timing relative to ticks. It masks and reports fields that can change between runs, such as timestamps and random chat salts.

At each recorded player snapshot, the verifier also checks position, velocity, rotation and flags **bit for bit**. This can catch a movement difference before it shows up in an outgoing packet.

The two historical runs used different sets of recordings. In December, two 26.1.2 replays diverged when Golem sent an offhand swing instead of a movement packet in one and missed a transfer handshake in the other. In a 26.3 replay, Golem sent an extra inventory click.
