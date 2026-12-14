//! Where each menu's slots sit in its GUI (`Slot.x`, `Slot.y`, relative to the screen's
//! `leftPos`/`topPos`). A screen maps the cursor to a slot with these (`isHovering`).
//!
//! The registry menus and the `InventoryMenu` are read from `data/<ver>/layout.txt`, which the
//! golden harness dumps from the real constructors (`golden/run.sh`, `Harness.dumpLayout`). The
//! mount menus (their slot count depends on the packet's column count) and the creative
//! `ItemPickerMenu` are ported by hand from their constructors below.

use crate::menu::MenuKind;
use golem::version::Version;
use std::collections::HashMap;
use std::sync::OnceLock;

static TABLES: [OnceLock<HashMap<String, Vec<(i32, i32)>>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

fn table(v: Version) -> &'static HashMap<String, Vec<(i32, i32)>> {
    TABLES[v.idx()].get_or_init(|| {
        let src = match v {
            Version::V26_1 => include_str!("../data/26.1.2/layout.txt"),
            Version::V26_2 => include_str!("../data/26.2/layout.txt"),
            Version::V26_3 => include_str!("../data/26.3/layout.txt"),
        };
        let mut m = HashMap::new();
        for line in src.lines() {
            let mut f = line.split_ascii_whitespace();
            if f.next() != Some("L") {
                continue;
            }
            let Some(kind) = f.next() else { continue };
            let pos = f
                .filter_map(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some((x.parse().ok()?, y.parse().ok()?))
                })
                .collect();
            m.insert(kind.to_owned(), pos);
        }
        m
    })
}

/// `AbstractContainerMenu.addStandardInventorySlots(inventory, left, top)`: 27 main slots in
/// three rows, then the hotbar 58 pixels below the first row.
fn standard_inventory(out: &mut Vec<(i32, i32)>, left: i32, top: i32) {
    for y in 0..3 {
        for x in 0..9 {
            out.push((left + x * 18, top + y * 18));
        }
    }
    for x in 0..9 {
        out.push((left + x * 18, top + 58));
    }
}

/// Slot positions of a menu, in slot order. `columns` is the mount inventory's column count
/// (`ClientboundMountScreenOpenPacket.inventoryColumns`), ignored for other menus.
pub fn slot_positions(kind: MenuKind, columns: i32, v: Version) -> Vec<(i32, i32)> {
    let name = match kind {
        MenuKind::Generic9(r) => return table(v).get(&format!("generic_9x{r}")).cloned().unwrap_or_default(),
        MenuKind::Generic3x3 => "generic_3x3",
        MenuKind::Crafter => "crafter_3x3",
        MenuKind::Anvil => "anvil",
        MenuKind::Beacon => "beacon",
        MenuKind::BlastFurnace => "blast_furnace",
        MenuKind::BrewingStand => "brewing_stand",
        MenuKind::Crafting => "crafting",
        MenuKind::Enchantment => "enchantment",
        MenuKind::Furnace => "furnace",
        MenuKind::Grindstone => "grindstone",
        MenuKind::Hopper => "hopper",
        MenuKind::Lectern => "lectern",
        MenuKind::Loom => "loom",
        MenuKind::Merchant => "merchant",
        MenuKind::ShulkerBox => "shulker_box",
        MenuKind::Smithing => "smithing",
        MenuKind::Smoker => "smoker",
        MenuKind::CartographyTable => "cartography_table",
        MenuKind::Stonecutter => "stonecutter",
        MenuKind::Inventory => "inventory",
        MenuKind::Horse | MenuKind::Nautilus => {
            // HorseInventoryMenu / NautilusInventoryMenu: saddle (8,18), body armor (8,36), the
            // horse's chest slots (horses only, 3 rows of `columns` from (80,18)), then the
            // standard inventory at (8,84).
            let mut out = vec![(8, 18), (8, 36)];
            if kind == MenuKind::Horse && columns > 0 {
                for y in 0..3 {
                    for x in 0..columns {
                        out.push((80 + x * 18, 18 + y * 18));
                    }
                }
            }
            standard_inventory(&mut out, 8, 84);
            return out;
        }
        MenuKind::ItemPicker => {
            // CreativeModeInventoryScreen.ItemPickerMenu: 5 rows of 9 CustomCreativeSlots from
            // (9,18), then addInventoryHotbarSlots(inventory, 9, 112).
            let mut out = Vec::with_capacity(54);
            for y in 0..5 {
                for x in 0..9 {
                    out.push((9 + x * 18, 18 + y * 18));
                }
            }
            for x in 0..9 {
                out.push((9 + x * 18, 112));
            }
            return out;
        }
    };
    table(v).get(name).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::Env;
    use crate::menu::Menu;
    use crate::inventory::Player;

    /// Every layout has exactly one position per slot of the ported menu.
    #[test]
    fn layout_matches_slot_counts() {
        for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
            let env = Env::vanilla(v);
            let p = Player::default();
            let kinds = [
                MenuKind::Generic9(1), MenuKind::Generic9(2), MenuKind::Generic9(3), MenuKind::Generic9(4), MenuKind::Generic9(5), MenuKind::Generic9(6),
                MenuKind::Generic3x3, MenuKind::Crafter, MenuKind::Anvil, MenuKind::Beacon, MenuKind::BlastFurnace, MenuKind::BrewingStand,
                MenuKind::Crafting, MenuKind::Enchantment, MenuKind::Furnace, MenuKind::Grindstone, MenuKind::Hopper, MenuKind::Lectern,
                MenuKind::Loom, MenuKind::Merchant, MenuKind::ShulkerBox, MenuKind::Smithing, MenuKind::Smoker, MenuKind::CartographyTable,
                MenuKind::Stonecutter, MenuKind::Inventory, MenuKind::ItemPicker,
            ];
            for k in kinds {
                let m = Menu::new(k, 1, &p, env);
                assert_eq!(slot_positions(k, 0, v).len(), m.slots.len(), "{k:?} {v:?}");
            }
            // generic_9x3 against the hand rule: 27 chest slots from (8,18), inventory at (8,85)
            let g = slot_positions(MenuKind::Generic9(3), 0, v);
            assert_eq!(g[0], (8, 18));
            assert_eq!(g[27], (8, 85));
            assert_eq!(g[54], (8, 143));
        }
    }
}
