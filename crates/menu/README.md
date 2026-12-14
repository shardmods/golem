# golem-menu

Literal port of the vanilla client's container prediction (26.1.2 / 26.2 / 26.3): `Inventory`,
`AbstractContainerMenu.clicked`, every menu's slots / `quickMoveStack` / result logic, the
`MultiPlayerGameMode` glue that turns a click into `ServerboundContainerClickPacket` contents, the
clientbound container handlers and the `AbstractContainerScreen` input logic.

* `Env` — registries, tags, synced recipe data, enchantments (`Env::vanilla(v)`; overwrite with what the server sent).
* `Containers` — player + inventory menu + open menu; packet handlers; `handle_container_input`.
* `Menu` — one menu (`Menu::new`, `Menu::new_mount`), `clicked`, `click_menu_button`, per-menu extras.
* `screen::ContainerScreen` / `screen::CreativeScreen` — GUI gestures to click sequences.

Verification: `golden/run.sh` drives the real game's menus with random operations and records the
state after every step; `tests/golden.rs` replays them (`golden/data/<ver>/*.txt.gz`). A longer
local run: `heavy golden/run.sh 26.3 -- 40 400 /some/dir` then `GOLDEN_DIR=/some/dir cargo test -p golem-menu`.
