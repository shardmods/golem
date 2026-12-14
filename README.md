# Golem

Golem is a headless Minecraft Java Edition client written in Rust. You can drive a player from a terminal, write a bot in Rust, or control a group of bots from any language that speaks JSON.

- **1,300 bots on one CPU core.** In a [30-second benchmark](crates/driver/README.md#benchmarks), every bot stayed connected at 20 ticks per second. Golem used 41.5% of one core. The bots were spread across a flat world at view distance 2, with the server running on separate cores.
- **290/290 vanilla replays passed** across three Minecraft versions on November 16, 2026. A separate run on December 2 passed **266/269**. [See what the verifier checks and where Golem differed.](#replay-accuracy)

Supports **26.1.2**, **26.2** and **26.3**. Development is currently paused.

## Replay accuracy

The [verifier](crates/verify/src/main.rs) gives Golem the same incoming packets, player inputs and ticks that the vanilla client received. It checks outgoing packets **byte for byte**, including their order and timing relative to ticks. It masks and reports fields that can change between runs, such as timestamps and random chat salts.

At each recorded player snapshot, the verifier also checks position, velocity, rotation and flags **bit for bit**. This can catch a movement difference before it shows up in an outgoing packet.

The two historical runs used different sets of recordings. In December, two 26.1.2 replays diverged when Golem sent an offhand swing instead of a movement packet in one and missed a transfer handshake in the other. In a 26.3 replay, Golem sent an extra inventory click.

## Try a recorded session

On Linux, install stable Rust with Cargo, a C compiler, pkg-config and the zlib development headers (`build-essential pkg-config zlib1g-dev` on Debian or Ubuntu).

```sh
git clone https://github.com/shardmods/golem.git
cd golem
cargo build --locked -p golem-driver --bin golem
cargo test --locked -p golem-driver --test session
```

The tests run locally without a Minecraft account or server. One replays a 26.2 session over a pair of sockets, transfers the bot to a second connection and checks that it spawns again.

## Join a local server

With a 26.2 offline-mode test server listening on localhost, run

```sh
./target/debug/golem join 127.0.0.1:25565 --name Alice --version 26.2
```

Once Alice spawns, try these commands in order.

| Input | What happens |
| --- | --- |
| `.state` | Inspect the player's position and current state. |
| `.w 20` | Hold forward for 20 ticks. |
| `.ray` | Inspect the block under the crosshair. |
| `.inv` | List inventory contents. |
| `.quit` | Disconnect. |

For online-mode servers, supply a Minecraft profile ID and access token through the [Rust API](crates/driver/README.md#rust-api).

## Control Golem from another program

Start the driver in one terminal.

```sh
./target/debug/golem serve --unix "$PWD/golem.sock"
```

In a second terminal in the same directory, ask the driver which bots are running.

```python
import json
import socket

with socket.socket(socket.AF_UNIX) as client:
    client.connect("golem.sock")
    client.sendall(b'{"id":1,"op":"list"}\n')
    print(json.loads(client.makefile().readline()))
```

A fresh driver returns an empty bot list. The [driver guide](crates/driver/README.md) shows how to spawn bots, wait for events and send actions. Each request occupies one line and replies carry the request ID. Keep the socket private because the driver accepts commands without authentication.

## How it works

- [Driver](crates/driver) owns connections and clocks. It feeds packets and input events into each [client](crates/client).
- [Simulation](crates/sim) advances movement against the [world](crates/world). The [menu](crates/menu) and [item](crates/item) crates handle screens and inventory.
- [Protocol](crates/proto) encodes and decodes packets. The [extractor](extractor) generates the version-specific tables included in the build.
- The [recording lab](lab) captures vanilla sessions. The [verifier](crates/verify) replays them and reports differences in outgoing packets. Recording new sessions requires additional setup.

## License

Golem's original code is available under the [MIT License](LICENSE). Minecraft is a trademark of Mojang Studios. This project is independent of Mojang and Microsoft.
