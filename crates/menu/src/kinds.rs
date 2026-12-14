//! Per-menu behaviour: slot layout (so indices match the game), `quickMoveStack`, `onTake`
//! side effects, `slotsChanged` cascades and `clickMenuButton`.

use crate::env::Env;
use crate::ext::{same, StackExt};
use crate::inventory::{EquipmentSlot, Player};
use crate::menu::{ContKind, Menu, MenuError, MenuKind, MountInfo, Res, SlotKind, PLAYER};
use golem::version::Version;
use golem_item::{ItemStack, Kind};

const SIMPLE: ContKind = ContKind::Simple { max: 99 };

impl Menu {
    /// The client-side constructor of a menu (`MenuType.create(containerId, inventory)`, or
    /// `new InventoryMenu(...)` / `new ItemPickerMenu(player)`).
    ///
    /// Mount inventories need [`Menu::new_mount`].
    pub fn new(kind: MenuKind, container_id: i32, p: &Player, env: &Env) -> Menu {
        let mut m = Menu::blank(kind, container_id);
        match kind {
            MenuKind::Generic9(rows) => {
                let n = rows as usize * 9;
                let c = m.add_cont(SIMPLE, n);
                for i in 0..n {
                    m.add_slot(c, i, SlotKind::Plain);
                }
                m.add_std_inventory();
            }
            MenuKind::Generic3x3 => {
                let c = m.add_cont(SIMPLE, 9);
                for i in 0..9 {
                    m.add_slot(c, i, SlotKind::Plain);
                }
                m.add_std_inventory();
            }
            MenuKind::Crafter => {
                let c = m.add_cont(ContKind::Crafting { w: 3 }, 9);
                let r = m.add_cont(ContKind::Result, 1);
                for i in 0..9 {
                    m.add_slot(c, i, SlotKind::Crafter);
                }
                m.add_std_inventory();
                m.add_slot(r, 0, SlotKind::CrafterResult);
                m.data = vec![0; 10];
            }
            MenuKind::Anvil => {
                let c = m.add_cont(SIMPLE, 2);
                let r = m.add_cont(ContKind::Result, 1);
                m.add_slot(c, 0, SlotKind::AnvilInput);
                m.add_slot(c, 1, SlotKind::AnvilInput);
                m.add_slot(r, 2, SlotKind::CombinerResult);
                m.add_std_inventory();
                m.data = vec![0];
            }
            MenuKind::Smithing => {
                let c = m.add_cont(SIMPLE, 3);
                let r = m.add_cont(ContKind::Result, 1);
                m.add_slot(c, 0, SlotKind::SmithTemplate);
                m.add_slot(c, 1, SlotKind::SmithBase);
                m.add_slot(c, 2, SlotKind::SmithAddition);
                m.add_slot(r, 3, SlotKind::CombinerResult);
                m.add_std_inventory();
                m.data = vec![0];
            }
            MenuKind::Beacon => {
                let c = m.add_cont(ContKind::Simple { max: 1 }, 1);
                m.add_slot(c, 0, SlotKind::BeaconPayment);
                m.add_std_inventory();
                m.data = vec![0; 3];
            }
            MenuKind::Furnace | MenuKind::BlastFurnace | MenuKind::Smoker => {
                let c = m.add_cont(SIMPLE, 3);
                m.add_slot(c, 0, SlotKind::Plain);
                m.add_slot(c, 1, SlotKind::FurnaceFuel);
                m.add_slot(c, 2, SlotKind::FurnaceResult);
                m.add_std_inventory();
                m.data = vec![0; 4];
            }
            MenuKind::BrewingStand => {
                let c = m.add_cont(SIMPLE, 5);
                for i in 0..3 {
                    m.add_slot(c, i, SlotKind::BrewPotion);
                }
                m.add_slot(c, 3, SlotKind::BrewIngredient);
                m.add_slot(c, 4, SlotKind::BrewFuel);
                m.add_std_inventory();
                m.data = vec![0; if env.version >= Version::V26_3 { 4 } else { 2 }];
            }
            MenuKind::Crafting => {
                let r = m.add_cont(ContKind::Result, 1);
                let c = m.add_cont(ContKind::Crafting { w: 3 }, 9);
                m.add_slot(r, 0, SlotKind::CraftResult);
                for i in 0..9 {
                    m.add_slot(c, i, SlotKind::Plain);
                }
                m.add_std_inventory();
            }
            MenuKind::Inventory => {
                let r = m.add_cont(ContKind::Result, 1);
                let c = m.add_cont(ContKind::Crafting { w: 2 }, 4);
                m.add_slot(r, 0, SlotKind::CraftResult);
                for i in 0..4 {
                    m.add_slot(c, i, SlotKind::Plain);
                }
                for (i, eq) in [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet].into_iter().enumerate() {
                    m.add_slot(PLAYER, 39 - i, SlotKind::Armor { eq, mount: false });
                }
                m.add_std_inventory();
                m.add_slot(PLAYER, 40, SlotKind::Plain);
            }
            MenuKind::Enchantment => {
                let c = m.add_cont(SIMPLE, 2);
                m.add_slot(c, 0, SlotKind::EnchantItem);
                m.add_slot(c, 1, SlotKind::EnchantLapis);
                m.add_std_inventory();
                m.data = vec![0, 0, 0, p.enchantment_seed, -1, -1, -1, -1, -1, -1];
            }
            MenuKind::Grindstone => {
                let c = m.add_cont(SIMPLE, 2);
                let r = m.add_cont(ContKind::Result, 1);
                m.add_slot(c, 0, SlotKind::GrindInput);
                m.add_slot(c, 1, SlotKind::GrindInput);
                m.add_slot(r, 2, SlotKind::GrindResult);
                m.add_std_inventory();
            }
            MenuKind::Hopper => {
                let c = m.add_cont(SIMPLE, 5);
                for i in 0..5 {
                    m.add_slot(c, i, SlotKind::Plain);
                }
                m.add_std_inventory();
            }
            MenuKind::Lectern => {
                let c = m.add_cont(SIMPLE, 1);
                m.add_slot(c, 0, SlotKind::Lectern);
                m.data = vec![0];
            }
            MenuKind::Loom => {
                let c = m.add_cont(SIMPLE, 3);
                let o = m.add_cont(SIMPLE, 1);
                m.add_slot(c, 0, SlotKind::LoomBanner);
                m.add_slot(c, 1, SlotKind::LoomDye);
                m.add_slot(c, 2, SlotKind::LoomPattern);
                m.add_slot(o, 0, SlotKind::LoomResult);
                m.add_std_inventory();
                m.data = vec![0];
            }
            MenuKind::Merchant => {
                let c = m.add_cont(ContKind::Merchant, 3);
                m.add_slot(c, 0, SlotKind::Plain);
                m.add_slot(c, 1, SlotKind::Plain);
                m.add_slot(c, 2, SlotKind::MerchantResult);
                m.add_std_inventory();
            }
            MenuKind::ShulkerBox => {
                let c = m.add_cont(SIMPLE, 27);
                for i in 0..27 {
                    m.add_slot(c, i, SlotKind::Shulker);
                }
                m.add_std_inventory();
            }
            MenuKind::CartographyTable => {
                let c = m.add_cont(SIMPLE, 2);
                let r = m.add_cont(ContKind::Result, 1);
                m.add_slot(c, 0, SlotKind::CartoMap);
                m.add_slot(c, 1, SlotKind::CartoAdditional);
                m.add_slot(r, 2, SlotKind::CartoResult);
                m.add_std_inventory();
            }
            MenuKind::Stonecutter => {
                let c = m.add_cont(SIMPLE, 1);
                let r = m.add_cont(ContKind::Result, 1);
                m.add_slot(c, 0, SlotKind::Plain);
                m.add_slot(r, 1, SlotKind::StonecutterResult);
                m.add_std_inventory();
                m.data = vec![0];
            }
            MenuKind::ItemPicker => {
                let c = m.add_cont(SIMPLE, 45);
                for i in 0..45 {
                    m.add_slot(c, i, SlotKind::CreativePicker);
                }
                m.add_hotbar();
            }
            MenuKind::Horse | MenuKind::Nautilus => {
                // callers should use `new_mount`; this is a zero-column mount with permissive rules
                return Menu::new_mount(kind, container_id, 0, MountInfo { entity_type: -1, can_use_saddle: true, can_use_body: true, saddle_active: true, body_active: true });
            }
        }
        m
    }

    /// `HorseInventoryMenu` / `NautilusInventoryMenu` as opened by `ClientboundMountScreenOpenPacket`
    /// (`columns` = its inventory columns; a nautilus has none).
    pub fn new_mount(kind: MenuKind, container_id: i32, columns: i32, mount: MountInfo) -> Menu {
        let mut m = Menu::blank(kind, container_id);
        let saddle = m.add_cont(ContKind::Equipment, 1);
        let body = m.add_cont(ContKind::Equipment, 1);
        let size = (columns.max(0) * 3) as usize;
        let inv = m.add_cont(SIMPLE, size);
        m.add_slot(saddle, 0, SlotKind::Armor { eq: EquipmentSlot::Saddle, mount: true });
        m.add_slot(body, 0, SlotKind::Armor { eq: EquipmentSlot::Body, mount: true });
        if kind == MenuKind::Horse {
            for i in 0..size {
                m.add_slot(inv, i, SlotKind::Plain);
            }
        }
        m.add_std_inventory();
        m.mount = Some(mount);
        m
    }

    /// `removed(player)`, client side.
    pub fn removed(&mut self) {
        match self.kind {
            MenuKind::Inventory => self.conts[0].items[0] = ItemStack::EMPTY,
            MenuKind::CartographyTable | MenuKind::Stonecutter => self.conts[1].items[0] = ItemStack::EMPTY,
            _ => {}
        }
    }

    // ------------------------------------------------------------------ predicates

    pub(crate) fn is_fuel(&self, s: &ItemStack, env: &Env) -> bool {
        if env.version >= Version::V26_3 {
            s.has_c(Kind::CookingFuel, env.version)
        } else {
            env.fuel.contains(s.item_or_air())
        }
    }
    fn can_smelt(&self, s: &ItemStack, env: &Env) -> bool {
        env.prop(
            match self.kind {
                MenuKind::BlastFurnace => "minecraft:blast_furnace_input",
                MenuKind::Smoker => "minecraft:smoker_input",
                _ => "minecraft:furnace_input",
            },
            s,
        )
    }
    pub(crate) fn is_potion_input(&self, s: &ItemStack, env: &Env) -> bool {
        if env.version >= Version::V26_3 {
            env.prop("minecraft:brewing_input", s) || env.item_in("brewing_potion_inputs", s)
        } else {
            let it = &env.items;
            s.is_item(it.potion) || s.is_item(it.splash_potion) || s.is_item(it.lingering_potion) || s.is_item(it.glass_bottle)
        }
    }
    pub(crate) fn is_brewing_ingredient(&self, s: &ItemStack, env: &Env) -> bool {
        if env.version >= Version::V26_3 {
            env.prop("minecraft:brewing_reagent", s)
        } else {
            !s.is_empty() && env.brewing_ingredients.contains(s.item)
        }
    }
    pub(crate) fn is_brewing_fuel(s: &ItemStack, env: &Env) -> bool {
        if env.version >= Version::V26_3 {
            s.has_c(Kind::BrewingFuel, env.version)
        } else {
            env.item_in("brewing_fuel", s)
        }
    }
    pub(crate) fn is_dye_item(s: &ItemStack, env: &Env) -> bool {
        env.item_in("loom_dyes", s) && s.has_c(Kind::Dye, env.version)
    }
    pub(crate) fn is_pattern_item(s: &ItemStack, env: &Env) -> bool {
        env.item_in("loom_patterns", s) && s.has_c(Kind::ProvidesBannerPatterns, env.version)
    }
    /// `CrafterMenu.isSlotDisabled`
    pub fn crafter_slot_disabled(&self, slot: i32) -> bool {
        self.kind == MenuKind::Crafter && slot > -1 && slot < 9 && self.data[slot as usize] == 1
    }
    /// `CrafterMenu.setSlotState(slot, enabled)` (the screen also sends
    /// `ServerboundContainerSlotStateChangedPacket`).
    pub fn crafter_set_slot_state(&mut self, slot: i32, enabled: bool) -> Res {
        if self.kind != MenuKind::Crafter {
            return Err(MenuError::Other);
        }
        if slot < 0 || slot as usize >= self.slots.len() {
            return Err(MenuError::BadIndex(slot));
        }
        if self.slots[slot as usize].kind != SlotKind::Crafter {
            return Err(MenuError::Other);
        }
        self.data[slot as usize] = if enabled { 0 } else { 1 };
        Ok(())
    }
    /// `stonecutterRecipes().selectByInput(stack).size()`
    fn stonecutter_count(s: &ItemStack, env: &Env) -> i32 {
        if s.is_empty() {
            return 0;
        }
        env.stonecutter.iter().filter(|e| e.contains(s.item)).count() as i32
    }

    // ------------------------------------------------------------------ change cascades

    /// `container.setChanged()`
    pub(crate) fn cont_set_changed(&mut self, p: &mut Player, env: &Env, c: u8) {
        if c == PLAYER {
            p.inventory.times_changed = p.inventory.times_changed.wrapping_add(1);
            return;
        }
        match (self.kind, c) {
            (MenuKind::Anvil | MenuKind::Smithing, _)
            | (MenuKind::Grindstone, 0)
            | (MenuKind::CartographyTable, _)
            | (MenuKind::Enchantment, 0)
            | (MenuKind::Loom, 0)
            | (MenuKind::Stonecutter, 0) => self.slots_changed(p, env, c),
            (MenuKind::Merchant, 0) => self.merchant_update_sell_item(p, env),
            _ => {}
        }
    }

    /// `menu.slotsChanged(container)`
    pub(crate) fn slots_changed(&mut self, p: &mut Player, env: &Env, c: u8) {
        match self.kind {
            MenuKind::Anvil if c == 0 => self.anvil_create_result(p, env),
            MenuKind::Smithing if c == 0 => self.conts[1].items[0] = ItemStack::EMPTY,
            MenuKind::Grindstone if c == 0 => self.grindstone_create_result(env),
            MenuKind::CartographyTable => {
                let map_empty = self.conts[0].items[0].is_empty();
                let add_empty = self.conts[0].items[1].is_empty();
                let result_empty = self.conts[1].items[0].is_empty();
                if !(result_empty || (!map_empty && !add_empty)) {
                    self.conts[1].items[0] = ItemStack::EMPTY;
                }
            }
            MenuKind::Enchantment if c == 0 => {
                let s = &self.conts[0].items[0];
                let v = env.version;
                let enchantable =
                    !s.is_empty() && s.has_c(Kind::Enchantable, v) && matches!(s.comp(Kind::Enchantments, v), Some(golem_item::Value::Enchantments(e)) if e.is_empty());
                if !enchantable {
                    for i in 0..3 {
                        self.data[i] = 0;
                        self.data[4 + i] = -1;
                        self.data[7 + i] = -1;
                    }
                }
            }
            MenuKind::Loom => self.loom_slots_changed(p, env),
            MenuKind::Merchant => self.merchant_update_sell_item(p, env),
            MenuKind::Stonecutter => {
                let input = &self.conts[0].items[0];
                if !input.is_item(self.stonecutter_input) {
                    self.stonecutter_input = input.item_or_air();
                    let count = Self::stonecutter_count(input, env);
                    // setupRecipeList
                    self.data[0] = -1;
                    self.slot_set(p, env, 1, ItemStack::EMPTY);
                    self.stonecutter_recipes = count;
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ onTake

    fn on_quick_craft(&mut self, i: usize, diff: i32) {
        if diff > 0 && self.slots[i].kind == SlotKind::CraftResult {
            // removeCount += count; checkTakeAchievements(copy) resets it
            self.remove_count = 0;
        }
    }

    /// `slot.onTake(player, carried)` minus what it does to `carried` itself
    /// (see [`Menu::on_take_stack`]).
    pub(crate) fn on_take(&mut self, p: &mut Player, env: &Env, i: usize) -> Res {
        let v = env.version;
        match self.slots[i].kind {
            SlotKind::CrafterResult => {}
            SlotKind::CraftResult => {
                let grid = 1u8;
                let w = match self.conts[grid as usize].kind {
                    ContKind::Crafting { w } => w as usize,
                    _ => 3,
                };
                let h = w;
                // CraftingInput.ofPositioned
                let items = &self.conts[grid as usize].items;
                let (mut left, mut right, mut top, mut bottom) = (w as i32 - 1, 0i32, h as i32 - 1, 0i32);
                for y in 0..h {
                    let mut row_empty = true;
                    for x in 0..w {
                        if !items[x + y * w].is_empty() {
                            left = left.min(x as i32);
                            right = right.max(x as i32);
                            row_empty = false;
                        }
                    }
                    if !row_empty {
                        top = top.min(y as i32);
                        bottom = bottom.max(y as i32);
                    }
                }
                let (nw, nh) = (right - left + 1, bottom - top + 1);
                if nw <= 0 || nh <= 0 {
                    return Ok(());
                }
                // CraftingRecipe.defaultCraftingReminder, read before the grid changes
                let mut remaining: Vec<ItemStack> = Vec::with_capacity((nw * nh) as usize);
                for y in 0..nh {
                    for x in 0..nw {
                        let s = &items[(x + left + (y + top) * w as i32) as usize];
                        remaining.push(if s.is_empty() { ItemStack::EMPTY } else { env.remainders.get(&s.item).map(|r| r.copy()).unwrap_or(ItemStack::EMPTY) });
                    }
                }
                for y in 0..nh {
                    for x in 0..nw {
                        let slot = (x + left + (y + top) * w as i32) as u8;
                        let mut replacement = remaining[(x + y * nw) as usize].take();
                        if !self.cell(p, grid, slot).is_empty() {
                            self.cont_remove_item(p, env, grid, slot, 1);
                        }
                        if !replacement.is_empty() {
                            let cur = self.cell(p, grid, slot);
                            if cur.is_empty() {
                                self.cont_set_item(p, env, grid, slot, replacement);
                            } else if same(cur, &replacement) {
                                replacement.count += cur.cnt();
                                self.cont_set_item(p, env, grid, slot, replacement);
                            } else if !p.inventory.add(&mut replacement, p.instabuild, v) {
                                p.drop(&replacement, false);
                            }
                        }
                    }
                }
            }
            SlotKind::CombinerResult => match self.kind {
                MenuKind::Anvil => self.anvil_on_take(p, env),
                _ => {
                    // SmithingMenu.onTake: shrinkStackInSlot(0..3)
                    for slot in 0..3u8 {
                        if !self.conts[0].items[slot as usize].is_empty() {
                            let mut s = self.conts[0].items[slot as usize].take();
                            s.count -= 1;
                            self.cont_set_item(p, env, 0, slot, s);
                        }
                    }
                }
            },
            SlotKind::GrindResult => {
                self.cont_set_item(p, env, 0, 0, ItemStack::EMPTY);
                self.cont_set_item(p, env, 0, 1, ItemStack::EMPTY);
            }
            SlotKind::CartoResult => {
                self.slot_remove(p, env, 0, 1);
                self.slot_remove(p, env, 1, 1);
                self.slot_set_changed(p, env, i);
            }
            SlotKind::LoomResult => {
                self.slot_remove(p, env, 0, 1);
                self.slot_remove(p, env, 1, 1);
                if !self.has_item(p, 0) || !self.has_item(p, 1) {
                    self.data[0] = -1;
                }
                self.slot_set_changed(p, env, i);
            }
            SlotKind::MerchantResult => self.merchant_on_take(p, env),
            SlotKind::StonecutterResult => {
                let remaining = self.slot_remove(p, env, 0, 1);
                if !remaining.is_empty() {
                    // setupResultSlot(selected): the client has no recipe -> empty result
                    self.slot_set(p, env, 1, ItemStack::EMPTY);
                }
                self.slot_set_changed(p, env, i);
            }
            _ => self.slot_set_changed(p, env, i),
        }
        Ok(())
    }

    // ------------------------------------------------------------------ quickMoveStack

    /// Strip + `onTake` for the stack still sitting in slot `i`.
    fn on_take_in_slot(&mut self, p: &mut Player, env: &Env, i: usize) -> Res {
        let mut st = self.item_mut(p, i).take();
        self.on_take_stack(i, &mut st, env);
        *self.item_mut(p, i) = st;
        self.on_take(p, env, i)
    }

    /// `quickMoveStack(player, slot)`. Returns the item id of the stack it returns (0 = `EMPTY`).
    pub(crate) fn quick_move_stack(&mut self, p: &mut Player, env: &Env, i: usize) -> Res<i32> {
        let v = env.version;
        if self.kind == MenuKind::Lectern {
            return Ok(0);
        }
        if self.kind == MenuKind::ItemPicker {
            let n = self.slots.len();
            if i >= n - 9 && i < n && self.has_item(p, i) {
                self.slot_set_by_player(p, env, i, ItemStack::EMPTY);
            }
            return Ok(0);
        }
        if !self.has_item(p, i) {
            return Ok(0);
        }
        let orig_item = self.item(p, i).item;
        let orig = self.item(p, i).cnt();
        let n = self.slots.len();
        macro_rules! mv {
            ($a:expr, $b:expr, $back:expr) => {
                self.move_item_stack_to(p, env, i, $a, $b, $back)
            };
        }
        macro_rules! quick_craft {
            () => {{
                let diff = orig - self.item(p, i).cnt();
                self.on_quick_craft(i, diff);
            }};
        }
        // how the method ends: A = no onTake, B = the usual, C = cartography/stonecutter flavour
        #[derive(PartialEq)]
        enum Tail {
            A,
            B,
            C,
        }
        let mut tail = Tail::B;
        let mut drop_after = false;
        match self.kind {
            MenuKind::Generic9(_) | MenuKind::Hopper | MenuKind::ShulkerBox => {
                let size = match self.kind {
                    MenuKind::Generic9(rows) => rows as usize * 9,
                    MenuKind::Hopper => 5,
                    _ => 27,
                };
                if i < size {
                    if !mv!(size, n, true) {
                        return Ok(0);
                    }
                } else if !mv!(0, size, false) {
                    return Ok(0);
                }
                tail = Tail::A;
            }
            MenuKind::Generic3x3 | MenuKind::Crafter => {
                if i < 9 {
                    if !mv!(9, 45, true) {
                        return Ok(0);
                    }
                } else if !mv!(0, 9, false) {
                    return Ok(0);
                }
            }
            MenuKind::Horse | MenuKind::Nautilus => {
                let size = self.conts[2].items.len();
                let pstart = 2 + if self.kind == MenuKind::Horse { size } else { 0 };
                if i < pstart {
                    if !mv!(pstart, n, true) {
                        return Ok(0);
                    }
                } else if self.may_place(1, self.item(p, i), p, env) && !self.has_item(p, 1) {
                    if !mv!(1, 2, false) {
                        return Ok(0);
                    }
                } else if self.may_place(0, self.item(p, i), p, env) && !self.has_item(p, 0) {
                    if !mv!(0, 1, false) {
                        return Ok(0);
                    }
                } else if size == 0 || !mv!(2, pstart, false) {
                    let pend = pstart + 27;
                    let hend = pend + 9;
                    if i >= pend && i < hend {
                        mv!(pstart, pend, false);
                    } else if i >= pstart && i < pend {
                        mv!(pend, hend, false);
                    } else {
                        mv!(pend, pend, false);
                    }
                    return Ok(0);
                }
                tail = Tail::A;
            }
            MenuKind::Inventory => {
                let eq = Menu::equipment_slot_for_item(self.item(p, i), env);
                if i == 0 {
                    if !mv!(9, 45, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                    drop_after = true;
                } else if (1..9).contains(&i) {
                    if !mv!(9, 45, false) {
                        return Ok(0);
                    }
                } else if eq.is_humanoid_armor() && !self.has_item(p, (8 - eq.index()) as usize) {
                    let pos = (8 - eq.index()) as usize;
                    if !mv!(pos, pos + 1, false) {
                        return Ok(0);
                    }
                } else if eq == EquipmentSlot::Offhand && !self.has_item(p, 45) {
                    if !mv!(45, 46, false) {
                        return Ok(0);
                    }
                } else if (9..36).contains(&i) {
                    if !mv!(36, 45, false) {
                        return Ok(0);
                    }
                } else if (36..45).contains(&i) {
                    if !mv!(9, 36, false) {
                        return Ok(0);
                    }
                } else if !mv!(9, 45, false) {
                    return Ok(0);
                }
            }
            MenuKind::Crafting => {
                if i == 0 {
                    Menu::on_crafted_by(self.item_mut(p, i), env);
                    if !mv!(10, 46, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                    drop_after = true;
                } else if (10..46).contains(&i) {
                    if !mv!(1, 10, false) {
                        if i < 37 {
                            if !mv!(37, 46, false) {
                                return Ok(0);
                            }
                        } else if !mv!(10, 37, false) {
                            return Ok(0);
                        }
                    }
                } else if !mv!(10, 46, false) {
                    return Ok(0);
                }
            }
            MenuKind::Furnace | MenuKind::BlastFurnace | MenuKind::Smoker => {
                if i == 2 {
                    if !mv!(3, 39, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i != 1 && i != 0 {
                    if self.can_smelt(self.item(p, i), env) {
                        if !mv!(0, 1, false) {
                            return Ok(0);
                        }
                    } else if self.is_fuel(self.item(p, i), env) {
                        if !mv!(1, 2, false) {
                            return Ok(0);
                        }
                    } else if (3..30).contains(&i) {
                        if !mv!(30, 39, false) {
                            return Ok(0);
                        }
                    } else if (30..39).contains(&i) && !mv!(3, 30, false) {
                        return Ok(0);
                    }
                } else if !mv!(3, 39, false) {
                    return Ok(0);
                }
            }
            MenuKind::Anvil | MenuKind::Smithing => {
                let r = if self.kind == MenuKind::Anvil { 2 } else { 3 };
                let (inv_start, inv_end, use_end) = (r + 1, r + 28, r + 37);
                if i == r {
                    if !mv!(inv_start, use_end, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i < r {
                    if !mv!(inv_start, use_end, false) {
                        return Ok(0);
                    }
                } else if self.can_move_into_input_slots(p, env, i) && i >= inv_start && i < use_end {
                    if !mv!(0, r, false) {
                        return Ok(0);
                    }
                } else if i >= inv_start && i < inv_end {
                    if !mv!(inv_end, use_end, false) {
                        return Ok(0);
                    }
                } else if i >= inv_end && i < use_end && !mv!(inv_start, inv_end, false) {
                    return Ok(0);
                }
            }
            MenuKind::Grindstone => {
                if i == 2 {
                    if !mv!(3, 39, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i != 0 && i != 1 {
                    if !self.conts[0].items[0].is_empty() && !self.conts[0].items[1].is_empty() {
                        if (3..30).contains(&i) {
                            if !mv!(30, 39, false) {
                                return Ok(0);
                            }
                        } else if (30..39).contains(&i) && !mv!(3, 30, false) {
                            return Ok(0);
                        }
                    } else if !mv!(0, 2, false) {
                        return Ok(0);
                    }
                } else if !mv!(3, 39, false) {
                    return Ok(0);
                }
            }
            MenuKind::Beacon => {
                if i == 0 {
                    if !mv!(1, 37, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if !self.has_item(p, 0) && self.may_place(0, self.item(p, i), p, env) && self.item(p, i).cnt() == 1 {
                    if !mv!(0, 1, false) {
                        return Ok(0);
                    }
                } else if (1..28).contains(&i) {
                    if !mv!(28, 37, false) {
                        return Ok(0);
                    }
                } else if (28..37).contains(&i) {
                    if !mv!(1, 28, false) {
                        return Ok(0);
                    }
                } else if !mv!(1, 37, false) {
                    return Ok(0);
                }
            }
            MenuKind::BrewingStand => {
                if i > 4 {
                    if Menu::is_brewing_fuel(self.item(p, i), env) {
                        if mv!(4, 5, false) || (self.may_place(3, self.item(p, i), p, env) && !mv!(3, 4, false)) {
                            return Ok(0);
                        }
                    } else if self.may_place(3, self.item(p, i), p, env) {
                        if !mv!(3, 4, false) {
                            return Ok(0);
                        }
                    } else if self.is_potion_input(self.item(p, i), env) {
                        if !mv!(0, 3, false) {
                            return Ok(0);
                        }
                    } else if (5..32).contains(&i) {
                        if !mv!(32, 41, false) {
                            return Ok(0);
                        }
                    } else if (32..41).contains(&i) {
                        if !mv!(5, 32, false) {
                            return Ok(0);
                        }
                    } else if !mv!(5, 41, false) {
                        return Ok(0);
                    }
                } else {
                    if !mv!(5, 41, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                }
            }
            MenuKind::CartographyTable => {
                if i == 2 {
                    Menu::on_crafted_by(self.item_mut(p, i), env);
                    if !mv!(3, 39, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i != 1 && i != 0 {
                    let s = self.item(p, i);
                    if s.has_c(Kind::MapId, v) {
                        if !mv!(0, 1, false) {
                            return Ok(0);
                        }
                    } else if !s.is_item(env.items.paper) && !s.is_item(env.items.map) && !s.is_item(env.items.glass_pane) {
                        if (3..30).contains(&i) {
                            if !mv!(30, 39, false) {
                                return Ok(0);
                            }
                        } else if (30..39).contains(&i) && !mv!(3, 30, false) {
                            return Ok(0);
                        }
                    } else if !mv!(1, 2, false) {
                        return Ok(0);
                    }
                } else if !mv!(3, 39, false) {
                    return Ok(0);
                }
                tail = Tail::C;
            }
            MenuKind::Enchantment => {
                if i == 0 || i == 1 {
                    if !mv!(2, 38, true) {
                        return Ok(0);
                    }
                } else if self.item(p, i).is_item(env.items.lapis_lazuli) {
                    if !mv!(1, 2, true) {
                        return Ok(0);
                    }
                } else {
                    if self.has_item(p, 0) || !self.may_place(0, self.item(p, i), p, env) {
                        return Ok(0);
                    }
                    let single = self.item(p, i).copy_with_count(1);
                    self.item_mut(p, i).count -= 1;
                    self.slot_set_by_player(p, env, 0, single);
                }
            }
            MenuKind::Loom => {
                if i == 3 {
                    if !mv!(4, 40, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i > 2 {
                    let s = self.item(p, i);
                    if env.banner_items.contains(s.item_or_air()) {
                        if !mv!(0, 1, false) {
                            return Ok(0);
                        }
                    } else if Menu::is_dye_item(s, env) {
                        if !mv!(1, 2, false) {
                            return Ok(0);
                        }
                    } else if Menu::is_pattern_item(s, env) {
                        if !mv!(2, 3, false) {
                            return Ok(0);
                        }
                    } else if (4..31).contains(&i) {
                        if !mv!(31, 40, false) {
                            return Ok(0);
                        }
                    } else if (31..40).contains(&i) && !mv!(4, 31, false) {
                        return Ok(0);
                    }
                } else if !mv!(4, 40, false) {
                    return Ok(0);
                }
            }
            MenuKind::Merchant => {
                if i == 2 {
                    if !mv!(3, 39, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                } else if i != 0 && i != 1 {
                    if (3..30).contains(&i) {
                        if !mv!(30, 39, false) {
                            return Ok(0);
                        }
                    } else if (30..39).contains(&i) && !mv!(3, 30, false) {
                        return Ok(0);
                    }
                } else if !mv!(3, 39, false) {
                    return Ok(0);
                }
            }
            MenuKind::Stonecutter => {
                if i == 1 {
                    Menu::on_crafted_by(self.item_mut(p, i), env);
                    if !mv!(2, 38, true) {
                        return Ok(0);
                    }
                    quick_craft!();
                    drop_after = true;
                } else if i == 0 {
                    if !mv!(2, 38, false) {
                        return Ok(0);
                    }
                } else if Menu::stonecutter_count(self.item(p, i), env) > 0 {
                    if !mv!(0, 1, false) {
                        return Ok(0);
                    }
                } else if (2..29).contains(&i) {
                    if !mv!(29, 38, false) {
                        return Ok(0);
                    }
                } else if (29..38).contains(&i) && !mv!(2, 29, false) {
                    return Ok(0);
                }
                tail = Tail::C;
            }
            MenuKind::Lectern | MenuKind::ItemPicker => unreachable!(),
        }
        // `stack` is the object that was in the slot. Once it is empty the slot gets `EMPTY`, and
        // callbacks may refill the slot (merchant, anvil): from then on `stack` is detached.
        let rem = self.item(p, i).cnt();
        if rem == 0 {
            self.slot_set_by_player(p, env, i, ItemStack::EMPTY);
            if tail == Tail::C {
                self.slot_set_changed(p, env, i);
            }
        } else {
            self.slot_set_changed(p, env, i);
        }
        if tail == Tail::A {
            return Ok(orig_item);
        }
        if rem == orig {
            return Ok(0);
        }
        if self.kind == MenuKind::BrewingStand || rem == 0 {
            // onTake(player, <copy or the emptied, detached stack>): nothing to strip
            let mut none = ItemStack::EMPTY;
            self.on_take_stack(i, &mut none, env);
            self.on_take(p, env, i)?;
        } else {
            self.on_take_in_slot(p, env, i)?;
        }
        if drop_after && rem != 0 {
            let s = self.item(p, i).clone();
            p.drop(&s, false);
        }
        Ok(orig_item)
    }

    /// `ItemCombinerMenu.canMoveIntoInputSlots(stack)` for the stack in slot `i`.
    fn can_move_into_input_slots(&self, p: &Player, env: &Env, i: usize) -> bool {
        if self.kind != MenuKind::Smithing {
            return true;
        }
        let s = self.item(p, i);
        if env.prop("minecraft:smithing_template", s) && !self.has_item(p, 0) {
            true
        } else if env.prop("minecraft:smithing_base", s) && !self.has_item(p, 1) {
            true
        } else {
            env.prop("minecraft:smithing_addition", s) && !self.has_item(p, 2)
        }
    }

    // ------------------------------------------------------------------ clickMenuButton

    /// `clickMenuButton(player, buttonId)`: the client-side half of a menu button
    /// (`ServerboundContainerButtonClickPacket` is sent when this returns `true`).
    pub fn click_menu_button(&mut self, p: &mut Player, env: &Env, id: i32) -> Res<bool> {
        match self.kind {
            MenuKind::Enchantment => {
                if !(0..3).contains(&id) {
                    return Ok(false);
                }
                let item_empty = self.conts[0].items[0].is_empty();
                let currency = &self.conts[0].items[1];
                let cost = id + 1;
                if (currency.is_empty() || currency.cnt() < cost) && !p.instabuild {
                    return Ok(false);
                }
                let c = self.data[id as usize];
                if c <= 0 || item_empty || ((p.experience_level < cost || p.experience_level < c) && !p.instabuild) {
                    return Ok(false);
                }
                Ok(true)
            }
            MenuKind::Lectern => {
                if id >= 100 {
                    self.data[0] = id - 100;
                    return Ok(true);
                }
                match id {
                    1 => {
                        self.data[0] -= 1;
                        Ok(true)
                    }
                    2 => {
                        self.data[0] += 1;
                        Ok(true)
                    }
                    3 => {
                        if !p.may_build {
                            return Ok(false);
                        }
                        let mut book = self.conts[0].items[0].take();
                        if !p.inventory.add(&mut book, p.instabuild, env.version) {
                            p.drop(&book, false);
                        }
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            MenuKind::Loom => {
                if id >= 0 && (id as usize) < self.loom_patterns.len() {
                    self.data[0] = id;
                    let pattern = self.loom_patterns[id as usize];
                    self.loom_setup_result_slot(p, env, pattern);
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            MenuKind::Stonecutter => {
                if self.data[0] == id {
                    return Ok(false);
                }
                if id >= 0 && id < self.stonecutter_recipes {
                    self.data[0] = id;
                    self.slot_set(p, env, 1, ItemStack::EMPTY);
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
