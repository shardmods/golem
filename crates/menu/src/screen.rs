//! `AbstractContainerScreen` input handling: how mouse and keyboard events over a container GUI
//! become `slotClicked` calls (and therefore click packets), including quick-craft drags,
//! double-click pickup-all, shift-double-click, hotbar/offhand swap keys, drop key, middle-click
//! clone and the bundle selection packets. [`CreativeScreen`] ports
//! `CreativeModeInventoryScreen.slotClicked`.
//!
//! The 26.1.2 touchscreen mode (`options.touchscreen`, off by default, removed in 26.2) is not
//! modelled.

use crate::client::{ClickError, ClickPacket, Containers};
use crate::env::Env;
use crate::ext::{same, StackExt};
use crate::inventory::{Effect, Inventory};
use crate::menu::{ClickType, Menu, MenuKind, SlotKind, SLOT_CLICKED_OUTSIDE};
use golem_item::{ItemStack, Kind, Value};

/// A mouse button, by default binding: `Middle` is "pick block".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mouse {
    Left,
    Right,
    Middle,
}

impl Mouse {
    /// `getContainerClickButton(event)`
    fn num(self) -> i32 {
        match self {
            Mouse::Left => 0,
            Mouse::Right => 1,
            Mouse::Middle => 2,
        }
    }
}

/// Where the mouse is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Over an (active) slot of the menu.
    Slot(usize),
    /// Outside of the GUI panel (`hasClickedOutside`).
    Outside,
    /// Inside the panel but on no slot.
    Nothing,
}

impl Target {
    fn slot(self) -> Option<usize> {
        match self {
            Target::Slot(i) => Some(i),
            _ => None,
        }
    }
    fn slot_id(self) -> i32 {
        match self {
            Target::Slot(i) => i as i32,
            Target::Outside => SLOT_CLICKED_OUTSIDE,
            Target::Nothing => -1,
        }
    }
}

/// A key press handled by `AbstractContainerScreen.keyPressed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// Hotbar key 1..9 (index 0..8).
    Hotbar(u8),
    /// Swap-with-offhand key (F).
    SwapOffhand,
    /// Drop key (Q), with or without Ctrl.
    Drop { ctrl: bool },
}

/// What a screen-level gesture produced, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// `MultiPlayerGameMode.handleContainerInput(containerId, slot, button, type)` is entered
    /// (before the prediction runs; effects of the prediction follow, then the click packet).
    Input { container_id: i32, slot: i32, button: i32, ty: ClickType },
    /// Send `ServerboundContainerClickPacket`.
    Click(ClickPacket),
    /// A side effect of the prediction (see [`Effect`]).
    Effect(Effect),
    /// `CreativeModeInventoryScreen.slotClicked` got a creative slot (`isCreativeSlot`: an
    /// item-grid slot or the destroy slot): the search box selects its whole text
    /// (`moveCursorToEnd(false); setHighlightPos(0)`).
    CreativeSlotClicked,
}

/// What `AbstractContainerScreen` needs from the menu it shows: the slots (by index in the
/// screen's `menu.slots`), their predicates and the screen's `slotClicked`. [`Containers`] is the
/// backend of every container screen; [`CreativeBackend`] is the creative inventory's.
pub trait Backend {
    /// `menu.slots.size()`
    fn slot_count(&self) -> usize;
    /// `menu.getCarried()`
    fn carried(&self) -> &ItemStack;
    /// `slot.getItem()`
    fn item(&self, i: usize) -> &ItemStack;
    fn has_item(&self, i: usize) -> bool {
        !self.item(i).is_empty()
    }
    /// `player.hasInfiniteMaterials()`
    fn instabuild(&self) -> bool;
    fn is_active(&self, i: usize) -> bool;
    fn may_pickup(&self, env: &Env, i: usize) -> bool;
    fn may_place(&self, env: &Env, i: usize, s: &ItemStack) -> bool;
    fn can_drag_to(&self, i: usize) -> bool;
    /// `menu.canTakeItemForPickAll(EMPTY, slot)`
    fn can_take_item_for_pick_all(&self, i: usize) -> bool;
    /// `a.container == b.container`
    fn same_container(&self, a: usize, b: usize) -> bool;
    /// The screen's `slotClicked(slot, slotId, button, type)`, `onMouseClickAction` excluded.
    fn slot_clicked(&mut self, env: &Env, slot: Option<usize>, slot_id: i32, button: i32, ty: ClickType, out: &mut Vec<Out>) -> Result<(), ClickError>;
    /// `BundleItem.toggleSelectedItem(slot i's stack, index)`.
    fn toggle_bundle(&mut self, env: &Env, i: usize, index: i32) -> Result<(), ClickError>;
    /// `AbstractContainerMenu.canItemQuickReplace(slot, stack, ignoreSize)`
    fn can_item_quick_replace(&self, env: &Env, i: usize, stack: &ItemStack, ignore_size: bool) -> bool {
        let s = self.item(i);
        if s.is_empty() {
            return true;
        }
        same(stack, s) && s.cnt() + if ignore_size { 0 } else { stack.cnt() } <= stack.max(env.version)
    }
}

impl Backend for Containers {
    fn slot_count(&self) -> usize {
        self.menu().slots.len()
    }
    fn carried(&self) -> &ItemStack {
        &self.menu().carried
    }
    fn item(&self, i: usize) -> &ItemStack {
        self.menu().item(&self.player, i)
    }
    fn instabuild(&self) -> bool {
        self.player.instabuild
    }
    fn is_active(&self, i: usize) -> bool {
        self.menu().is_active(i)
    }
    fn may_pickup(&self, env: &Env, i: usize) -> bool {
        self.menu().may_pickup(i, &self.player, env)
    }
    fn may_place(&self, env: &Env, i: usize, s: &ItemStack) -> bool {
        self.menu().may_place(i, s, &self.player, env)
    }
    fn can_drag_to(&self, i: usize) -> bool {
        self.menu().can_drag_to(i)
    }
    fn can_take_item_for_pick_all(&self, i: usize) -> bool {
        self.menu().can_take_item_for_pick_all(i)
    }
    fn same_container(&self, a: usize, b: usize) -> bool {
        self.menu().slots[a].cont == self.menu().slots[b].cont
    }
    fn slot_clicked(&mut self, env: &Env, slot: Option<usize>, slot_id: i32, button: i32, ty: ClickType, out: &mut Vec<Out>) -> Result<(), ClickError> {
        // CrafterScreen.slotClicked: an empty crafter slot toggles (before super.slotClicked)
        if let Some(s) = slot {
            let m = self.menu();
            if m.kind == MenuKind::Crafter && m.slots[s].kind == SlotKind::Crafter && !m.has_item(&self.player, s) && !self.player.spectator {
                let toggle = match ty {
                    ClickType::Pickup if m.crafter_slot_disabled(slot_id) => Some(true),
                    ClickType::Pickup if m.carried.is_empty() => Some(false),
                    ClickType::Swap if m.crafter_slot_disabled(slot_id) && !self.player.inventory.get(button).is_empty() => Some(true),
                    _ => None,
                };
                if let Some(enabled) = toggle {
                    let cid = m.container_id;
                    self.menu_mut().crafter_set_slot_state(slot_id, enabled).map_err(ClickError::Menu)?;
                    out.push(Out::Effect(Effect::SlotStateChanged { slot: slot_id, container_id: cid, enabled }));
                }
            }
        }
        // this.minecraft.gameMode.handleContainerInput(this.menu.containerId, slotId, buttonNum, type, player)
        let id = self.menu().container_id;
        out.push(Out::Input { container_id: id, slot: slot_id, button, ty });
        let r = self.handle_container_input(env, id, slot_id, button, ty);
        for e in self.take_effects() {
            out.push(Out::Effect(e));
        }
        if let Some(pkt) = r? {
            out.push(Out::Click(pkt));
        }
        Ok(())
    }
    fn toggle_bundle(&mut self, env: &Env, i: usize, index: i32) -> Result<(), ClickError> {
        let (menu, p) = self.split();
        menu.set_selected_bundle_item_index(p, env, i as i32, index).map_err(ClickError::Menu)
    }
}

/// Input state of one open `AbstractContainerScreen`.
#[derive(Clone, Debug, Default)]
pub struct ContainerScreen {
    /// `hoveredSlot`
    pub hovered: Option<usize>,
    last_click_slot: Option<usize>,
    quick_craft_slots: Vec<usize>,
    is_quick_crafting: bool,
    quick_crafting_type: i32,
    quick_crafting_button: i32,
    skip_next_release: bool,
    doubleclick: bool,
    last_quick_moved: ItemStack,
}

/// `BundleContents.getNumberOfItemsToShow()`
pub fn bundle_items_to_show(s: &ItemStack, env: &Env) -> i32 {
    let n = match s.comp(Kind::BundleContents, env.version) {
        Some(Value::Stacks(v)) => v.len() as i32,
        _ => 0,
    };
    let available = if n > 12 { 11 } else { 12 };
    let on_non_full_row = n % 4;
    let empty_space = if on_non_full_row == 0 { 0 } else { 4 - on_non_full_row };
    n.min(available - empty_space)
}

/// A mouse button event as `AbstractContainerScreen` reads it: the button number and which key
/// mappings it matches (`KeyMapping.matchesMouse`).
#[derive(Clone, Debug, Default)]
pub struct MouseEv {
    /// `event.button()`: 0 left, 1 right, 2 middle, ...
    pub button: i32,
    /// `event.hasShiftDown()`
    pub shift: bool,
    /// `options.keyPickItem.matchesMouse(event)`
    pub pick_item: bool,
    /// `options.keySwapOffhand.matchesMouse(event)`
    pub swap_offhand: bool,
    /// `options.keyHotbarSlots[i].matchesMouse(event)` for each `i`.
    pub hotbar: [bool; 9],
}

impl MouseEv {
    /// A button with the default bindings (middle = pick item).
    pub fn of(button: Mouse, shift: bool) -> MouseEv {
        MouseEv { button: button.num(), shift, pick_item: button == Mouse::Middle, ..Default::default() }
    }
}

/// A key press as `AbstractContainerScreen.keyPressed` reads it (after `Screen.keyPressed`).
#[derive(Clone, Debug, Default)]
pub struct KeyEv {
    /// `options.keyInventory.matches(event)`
    pub inventory: bool,
    pub pick_item: bool,
    pub drop: bool,
    pub swap_offhand: bool,
    pub hotbar: [bool; 9],
    /// `event.hasControlDown()`
    pub ctrl: bool,
}

fn target_parts(t: Target) -> (Option<usize>, bool) {
    match t {
        Target::Slot(i) => (Some(i), false),
        Target::Outside => (None, true),
        Target::Nothing => (None, false),
    }
}

impl ContainerScreen {
    /// A fresh screen (`skipNextRelease` starts out true, as in the constructor).
    pub fn new() -> ContainerScreen {
        ContainerScreen { skip_next_release: true, ..Default::default() }
    }

    /// `BundleMouseActions.toggleSelectedBundleItem`
    fn toggle_selected_bundle_item<B: Backend + ?Sized>(&self, b: &mut B, env: &Env, slot: usize, index: i32, out: &mut Vec<Out>) -> Result<(), ClickError> {
        if index < bundle_items_to_show(b.item(slot), env) {
            b.toggle_bundle(env, slot, index)?;
            out.push(Out::Effect(Effect::SelectBundleItem { slot: slot as i32, index }));
        }
        Ok(())
    }
    /// `BundleMouseActions.matches(slot)` with `slot.hasItem()` (the callers' guard).
    fn is_bundle<B: Backend + ?Sized>(b: &B, env: &Env, slot: usize) -> bool {
        slot < b.slot_count() && b.has_item(slot) && env.item_in("bundles", b.item(slot))
    }
    /// Mouse wheel over a bundle selected item `index` (see `BundleMouseActions.onMouseScrolled`;
    /// the wheel-to-index arithmetic is left to the caller).
    pub fn select_bundle_item<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, slot: usize, index: i32) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        if Self::is_bundle(b, env, slot) {
            self.toggle_selected_bundle_item(b, env, slot, index, &mut out)?;
        }
        Ok(out)
    }
    /// The hovered slot changed (`onStopHovering` for the previous one).
    pub fn set_hovered<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, slot: Option<usize>) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        if let Some(prev) = self.hovered {
            if Some(prev) != slot && Self::is_bundle(b, env, prev) {
                self.toggle_selected_bundle_item(b, env, prev, -1, &mut out)?;
            }
        }
        self.hovered = slot;
        Ok(out)
    }

    /// `slotClicked(slot, slotId, buttonNum, containerInput)`: `onMouseClickAction` (bundle
    /// unselect on quick-move/swap), then the backend's `slotClicked`.
    pub fn slot_clicked<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, slot: Option<usize>, mut slot_id: i32, button: i32, ty: ClickType, out: &mut Vec<Out>) -> Result<(), ClickError> {
        if let Some(s) = slot {
            slot_id = s as i32;
            if (ty == ClickType::QuickMove || ty == ClickType::Swap) && Self::is_bundle(b, env, s) {
                self.toggle_selected_bundle_item(b, env, s, -1, out)?;
            }
        }
        b.slot_clicked(env, slot, slot_id, button, ty, out)
    }

    /// `AbstractContainerScreen.mouseClicked` after the widgets (`super.mouseClicked`) declined.
    /// `slot`: `getHoveredSlot(event.x, event.y)`; `outside`: `hasClickedOutside(...)`.
    pub fn mouse_clicked_ev<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, slot: Option<usize>, outside: bool, ev: &MouseEv, double_click: bool) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        let cloning = ev.pick_item && b.instabuild();
        self.doubleclick = self.last_click_slot == slot && double_click;
        self.skip_next_release = false;
        if ev.button != 0 && ev.button != 1 && !cloning {
            self.check_hotbar_mouse_clicked(b, env, ev, &mut out)?;
        } else {
            let mut slot_id = slot.map(|s| s as i32).unwrap_or(-1);
            if outside {
                slot_id = SLOT_CLICKED_OUTSIDE;
            }
            if slot_id != -1 && !self.is_quick_crafting {
                if b.carried().is_empty() {
                    if cloning {
                        self.slot_clicked(b, env, slot, slot_id, ev.button, ClickType::Clone, &mut out)?;
                    } else {
                        let quick_key = slot_id != SLOT_CLICKED_OUTSIDE && ev.shift;
                        let mut ty = ClickType::Pickup;
                        if quick_key {
                            self.last_quick_moved = match slot {
                                Some(s) if b.has_item(s) => b.item(s).copy(),
                                _ => ItemStack::EMPTY,
                            };
                            ty = ClickType::QuickMove;
                        } else if slot_id == SLOT_CLICKED_OUTSIDE {
                            ty = ClickType::Throw;
                        }
                        self.slot_clicked(b, env, slot, slot_id, ev.button, ty, &mut out)?;
                    }
                    self.skip_next_release = true;
                } else {
                    self.is_quick_crafting = true;
                    self.quick_crafting_button = ev.button;
                    self.quick_craft_slots.clear();
                    if ev.button == 0 {
                        self.quick_crafting_type = 0;
                    } else if ev.button == 1 {
                        self.quick_crafting_type = 1;
                    } else if cloning {
                        self.quick_crafting_type = 2;
                    }
                }
            }
        }
        self.last_click_slot = slot;
        Ok(out)
    }

    /// `checkHotbarMouseClicked`: hotbar / offhand keys bound to a mouse button, over the
    /// hovered slot (the one of the last frame, not the event position).
    fn check_hotbar_mouse_clicked<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, ev: &MouseEv, out: &mut Vec<Out>) -> Result<(), ClickError> {
        let Some(h) = self.hovered else { return Ok(()) };
        if !b.carried().is_empty() {
            return Ok(());
        }
        if ev.swap_offhand {
            return self.slot_clicked(b, env, Some(h), h as i32, 40, ClickType::Swap, out);
        }
        for i in 0..9 {
            if ev.hotbar[i] {
                self.slot_clicked(b, env, Some(h), h as i32, i as i32, ClickType::Swap, out)?;
            }
        }
        Ok(())
    }

    fn should_add_slot_to_quick_craft<B: Backend + ?Sized>(&self, b: &B, env: &Env, slot: usize) -> bool {
        let carried = b.carried();
        self.is_quick_crafting
            && !carried.is_empty()
            && (carried.cnt() > self.quick_craft_slots.len() as i32 || self.quick_crafting_type == 2)
            && b.can_item_quick_replace(env, slot, carried, true)
            && b.may_place(env, slot, carried)
            && b.can_drag_to(slot)
    }

    /// `mouseDragged` over `slot` (`getHoveredSlot` at the drag position). Returns whether a
    /// slot was added to the quick-craft set.
    pub fn mouse_dragged_ev<B: Backend + ?Sized>(&mut self, b: &B, env: &Env, slot: Option<usize>) -> bool {
        if let Some(s) = slot {
            if self.should_add_slot_to_quick_craft(b, env, s) && !self.quick_craft_slots.contains(&s) {
                self.quick_craft_slots.push(s);
                return true;
            }
        }
        false
    }

    /// `AbstractContainerScreen.mouseReleased`.
    pub fn mouse_released_ev<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, slot: Option<usize>, outside: bool, ev: &MouseEv) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        let mut slot_id = slot.map(|s| s as i32).unwrap_or(-1);
        if outside {
            slot_id = SLOT_CLICKED_OUTSIDE;
        }
        if self.doubleclick && slot.is_some() && ev.button == 0 && b.can_take_item_for_pick_all(slot.unwrap_or(0)) {
            let s = slot.unwrap_or(0);
            if ev.shift {
                if !self.last_quick_moved.is_empty() {
                    for t in 0..b.slot_count() {
                        if b.may_pickup(env, t) && b.has_item(t) && b.same_container(t, s) && b.can_item_quick_replace(env, t, &self.last_quick_moved, true) {
                            self.slot_clicked(b, env, Some(t), t as i32, ev.button, ClickType::QuickMove, &mut out)?;
                        }
                    }
                }
            } else {
                self.slot_clicked(b, env, slot, slot_id, ev.button, ClickType::PickupAll, &mut out)?;
            }
            self.doubleclick = false;
        } else {
            if self.is_quick_crafting && self.quick_crafting_button != ev.button {
                self.is_quick_crafting = false;
                self.quick_craft_slots.clear();
                self.skip_next_release = true;
                return Ok(out);
            }
            if self.skip_next_release {
                self.skip_next_release = false;
                return Ok(out);
            }
            if self.is_quick_crafting && !self.quick_craft_slots.is_empty() {
                // quickCraftToSlots (a HashSet in the game: the order of the middle clicks is
                // arbitrary there; here it is the order the slots were dragged over)
                let ty = self.quick_crafting_type;
                self.slot_clicked(b, env, None, SLOT_CLICKED_OUTSIDE, Menu::quickcraft_mask(0, ty), ClickType::QuickCraft, &mut out)?;
                for s in self.quick_craft_slots.clone() {
                    self.slot_clicked(b, env, Some(s), s as i32, Menu::quickcraft_mask(1, ty), ClickType::QuickCraft, &mut out)?;
                }
                self.slot_clicked(b, env, None, SLOT_CLICKED_OUTSIDE, Menu::quickcraft_mask(2, ty), ClickType::QuickCraft, &mut out)?;
            } else if !b.carried().is_empty() {
                if ev.pick_item {
                    self.slot_clicked(b, env, slot, slot_id, ev.button, ClickType::Clone, &mut out)?;
                } else {
                    let quick_key = slot_id != SLOT_CLICKED_OUTSIDE && ev.shift;
                    if quick_key {
                        self.last_quick_moved = match slot {
                            Some(s) if b.has_item(s) => b.item(s).copy(),
                            _ => ItemStack::EMPTY,
                        };
                    }
                    self.slot_clicked(b, env, slot, slot_id, ev.button, if quick_key { ClickType::QuickMove } else { ClickType::Pickup }, &mut out)?;
                }
            }
        }
        self.is_quick_crafting = false;
        Ok(out)
    }

    /// `checkHotbarKeyPressed`: returns whether a hotbar/offhand key swapped.
    pub fn check_hotbar_key_pressed<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, k: &KeyEv, out: &mut Vec<Out>) -> Result<bool, ClickError> {
        if b.carried().is_empty() {
            if let Some(h) = self.hovered {
                if k.swap_offhand {
                    self.slot_clicked(b, env, Some(h), h as i32, 40, ClickType::Swap, out)?;
                    return Ok(true);
                } else if let Some(i) = k.hotbar.iter().position(|&x| x) {
                    self.slot_clicked(b, env, Some(h), h as i32, i as i32, ClickType::Swap, out)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `AbstractContainerScreen.keyPressed` from the inventory-key check on (the caller has
    /// run `Screen.keyPressed`: escape and focused widgets). Returns `(handled, outs)`;
    /// `handled` with `k.inventory` means the screen asks to be closed (`onClose`).
    pub fn key_pressed_ev<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, k: &KeyEv) -> Result<(bool, Vec<Out>), ClickError> {
        let mut out = Vec::new();
        if k.inventory {
            return Ok((true, out));
        }
        self.check_hotbar_key_pressed(b, env, k, &mut out)?;
        if let Some(h) = self.hovered {
            if h < b.slot_count() && b.has_item(h) {
                if k.pick_item {
                    self.slot_clicked(b, env, Some(h), h as i32, 0, ClickType::Clone, &mut out)?;
                } else if k.drop {
                    self.slot_clicked(b, env, Some(h), h as i32, if k.ctrl { 1 } else { 0 }, ClickType::Throw, &mut out)?;
                }
            }
        }
        Ok((false, out))
    }

    /// The per-frame part of `extractContents`/`extractSlot` that has effects: the quick-craft
    /// set drops slots that can no longer take the carried stack, `hoveredSlot` becomes `hovered`
    /// and leaving a slot runs `onStopHovering` (a bundle there gets
    /// `ServerboundSelectBundleItemPacket(slot, -1)`).
    pub fn render<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env, hovered: Option<usize>) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        if self.is_quick_crafting && self.quick_craft_slots.len() != 1 && !b.carried().is_empty() {
            let carried = b.carried().clone();
            let keep: Vec<usize> = self
                .quick_craft_slots
                .iter()
                .copied()
                .filter(|&s| !b.is_active(s) || (b.can_item_quick_replace(env, s, &carried, true) && b.can_drag_to(s)))
                .collect();
            self.quick_craft_slots = keep;
        }
        let prev = self.hovered;
        self.hovered = hovered;
        if let Some(p) = prev {
            if Some(p) != hovered && Self::is_bundle(b, env, p) {
                self.toggle_selected_bundle_item(b, env, p, -1, &mut out)?;
            }
        }
        Ok(out)
    }

    /// `onClose`: `onStopHovering(hoveredSlot)` (the caller closes the container).
    pub fn on_close<B: Backend + ?Sized>(&mut self, b: &mut B, env: &Env) -> Result<Vec<Out>, ClickError> {
        let mut out = Vec::new();
        if let Some(h) = self.hovered {
            if Self::is_bundle(b, env, h) {
                self.toggle_selected_bundle_item(b, env, h, -1, &mut out)?;
            }
        }
        Ok(out)
    }

    /// `quickCraftSlots.clear()` (the creative screen does it when it changes tabs).
    pub fn clear_quick_craft(&mut self) {
        self.quick_craft_slots.clear();
    }
    /// `quickCraftSlots` (for rendering / inspection).
    pub fn quick_craft_slots(&self) -> &[usize] {
        &self.quick_craft_slots
    }
    pub fn is_quick_crafting(&self) -> bool {
        self.is_quick_crafting
    }

    // ------------------------------------------------------------------ default-binding gestures

    /// `mouseClicked` with the default bindings (middle button = pick item).
    pub fn mouse_clicked(&mut self, c: &mut Containers, env: &Env, target: Target, button: Mouse, shift: bool, double_click: bool) -> Result<Vec<Out>, ClickError> {
        let (slot, outside) = target_parts(target);
        self.mouse_clicked_ev(c, env, slot, outside, &MouseEv::of(button, shift), double_click)
    }
    /// `mouseDragged`: the mouse moved (button held) over `target`.
    pub fn mouse_dragged(&mut self, c: &Containers, env: &Env, target: Target) {
        self.mouse_dragged_ev(c, env, target.slot());
    }
    /// `mouseReleased(event)` with the default bindings.
    pub fn mouse_released(&mut self, c: &mut Containers, env: &Env, target: Target, button: Mouse, shift: bool) -> Result<Vec<Out>, ClickError> {
        let (slot, outside) = target_parts(target);
        self.mouse_released_ev(c, env, slot, outside, &MouseEv::of(button, shift))
    }
    /// `keyPressed` over the hovered slot ([`Self::hovered`]) with the default bindings.
    pub fn key_pressed(&mut self, c: &mut Containers, env: &Env, key: Key) -> Result<Vec<Out>, ClickError> {
        let mut k = KeyEv::default();
        match key {
            Key::Hotbar(i) => k.hotbar[i as usize] = true,
            Key::SwapOffhand => k.swap_offhand = true,
            Key::Drop { ctrl } => {
                k.drop = true;
                k.ctrl = ctrl;
            }
        }
        Ok(self.key_pressed_ev(c, env, &k)?.1)
    }
    /// Press and release `button` on `target` without moving the mouse.
    pub fn click(&mut self, c: &mut Containers, env: &Env, target: Target, button: Mouse, shift: bool) -> Result<Vec<Out>, ClickError> {
        let mut out = self.set_hovered(c, env, target.slot())?;
        // no mouse movement between press and release: `mouseDragged` never fires
        out.extend(self.mouse_clicked(c, env, target, button, shift, false)?);
        out.extend(self.mouse_released(c, env, target, button, shift)?);
        Ok(out)
    }
    /// Two quick left clicks on `target` (pickup-all, or with shift: move all like stacks).
    pub fn double_click(&mut self, c: &mut Containers, env: &Env, target: Target, shift: bool) -> Result<Vec<Out>, ClickError> {
        let mut out = self.click(c, env, target, Mouse::Left, shift)?;
        out.extend(self.mouse_clicked(c, env, target, Mouse::Left, shift, true)?);
        out.extend(self.mouse_released(c, env, target, Mouse::Left, shift)?);
        Ok(out)
    }
    /// Hold `button` with a carried stack and drag across `slots`, then release over the last one.
    pub fn drag(&mut self, c: &mut Containers, env: &Env, slots: &[usize], button: Mouse) -> Result<Vec<Out>, ClickError> {
        let Some(&first) = slots.first() else { return Ok(Vec::new()) };
        let mut out = self.mouse_clicked(c, env, Target::Slot(first), button, false, false)?;
        for &s in slots {
            self.mouse_dragged(c, env, Target::Slot(s));
        }
        let last = slots[slots.len() - 1];
        out.extend(self.mouse_released(c, env, Target::Slot(last), button, false)?);
        Ok(out)
    }
}

/// Which tab of the creative inventory is selected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CreativeTab {
    /// The survival-inventory tab (`CreativeModeTab.Type.INVENTORY`).
    Inventory,
    /// Any item tab (including search and saved hotbars).
    Items,
}

/// What was clicked in the creative inventory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CreativeTarget {
    /// Item tabs: one of the 45 item-grid slots.
    Picker(usize),
    /// Item tabs: hotbar slot 0..9 (menu slots 45..54).
    Hotbar(usize),
    /// Inventory tab: a slot of the `InventoryMenu`, by its index there (5..46; the crafting
    /// slots 0..5 are not shown).
    InventorySlot(usize),
    /// Inventory tab: the "destroy item" slot.
    Destroy,
    /// Outside of the panel.
    Outside,
    /// Inside the panel, on no slot.
    Nothing,
    /// A slot id with no slot behind it (other than -1 / -999: only scripted input sends these;
    /// vanilla passes the id on and the menu throws).
    Missing(i32),
}

/// `CreativeModeInventoryScreen` (its `slotClicked`), with its `ItemPickerMenu`.
#[derive(Clone, Debug)]
pub struct CreativeScreen {
    pub tab: CreativeTab,
    /// `ItemPickerMenu`; its carried item is the inventory menu's.
    pub picker: Menu,
}

impl CreativeScreen {
    /// Opens the creative inventory: attaches the listener (which may emit `CreativeSet` effects).
    pub fn open(c: &mut Containers, env: &Env) -> CreativeScreen {
        let picker = Menu::new(MenuKind::ItemPicker, 0, &c.player, env);
        c.set_creative_screen(env, true);
        CreativeScreen { tab: CreativeTab::Items, picker }
    }
    /// The screen closed (`removed()`).
    pub fn close(self, c: &mut Containers, env: &Env) {
        c.set_creative_screen(env, false);
    }
    /// Sets what the 45 visible grid slots show (`scrollTo` over the tab's item list).
    pub fn set_grid(&mut self, items: &[ItemStack]) {
        for i in 0..45 {
            self.picker.conts[0].items[i] = items.get(i).cloned().unwrap_or(ItemStack::EMPTY);
        }
    }

    /// `slotClicked(slot, slotId, buttonNum, containerInput)`. Effects (creative slot packets,
    /// drops) are returned in order; no click packets are ever sent from this screen.
    pub fn slot_clicked(&mut self, c: &mut Containers, env: &Env, target: CreativeTarget, button: i32, mut ty: ClickType) -> Result<Vec<Effect>, ClickError> {
        let v = env.version;
        c.player.other_inventory_open = false;
        let quick_key = ty == ClickType::QuickMove;
        let outside = target == CreativeTarget::Outside;
        let slot_id = match target {
            CreativeTarget::Outside => SLOT_CLICKED_OUTSIDE,
            CreativeTarget::Missing(id) => id,
            _ => -1,
        };
        let has_slot = !matches!(target, CreativeTarget::Outside | CreativeTarget::Nothing | CreativeTarget::Missing(_));
        if outside && ty == ClickType::Pickup {
            ty = ClickType::Throw;
        }
        if ty == ClickType::Throw && !c.player.can_drop_items() {
            return Ok(c.take_effects());
        }
        // (bundle unselect of onMouseClickAction is left to the caller's ContainerScreen)
        if !has_slot && self.tab != CreativeTab::Inventory && ty != ClickType::QuickCraft {
            if !c.inventory_menu.carried.is_empty() && outside {
                if !c.player.can_drop_items() {
                    return Ok(c.take_effects());
                }
                if button == 0 {
                    let s = c.inventory_menu.carried.take();
                    c.player.drop(&s, true);
                    c.player.handle_creative_mode_item_drop(&s, env);
                }
                if button == 1 {
                    let one = c.inventory_menu.carried.split_j(1);
                    c.player.drop(&one, true);
                    c.player.handle_creative_mode_item_drop(&one, env);
                }
            }
            return Ok(c.take_effects());
        }
        // slot.mayPickup(player)
        let may_pickup = match target {
            CreativeTarget::Picker(i) => self.picker.may_pickup(i, &c.player, env),
            CreativeTarget::Hotbar(i) => self.picker.may_pickup(45 + i, &c.player, env),
            CreativeTarget::InventorySlot(i) => c.inventory_menu.may_pickup(i, &c.player, env),
            _ => true,
        };
        if has_slot && !may_pickup {
            return Ok(c.take_effects());
        }
        if target == CreativeTarget::Destroy && quick_key {
            for i in 0..c.inventory_menu.slots.len() {
                c.inventory_menu.slot_set(&mut c.player, env, i, ItemStack::EMPTY);
                c.player.handle_creative_mode_item_add(&ItemStack::EMPTY, i as i32, env);
            }
        } else if self.tab == CreativeTab::Inventory {
            match target {
                CreativeTarget::Destroy => c.inventory_menu.carried = ItemStack::EMPTY,
                CreativeTarget::InventorySlot(i) if ty == ClickType::Throw && c.inventory_menu.has_item(&c.player, i) => {
                    let n = if button == 0 { 1 } else { c.inventory_menu.item(&c.player, i).max(v) };
                    let to_drop = c.inventory_menu.slot_remove(&mut c.player, env, i, n);
                    let after = c.inventory_menu.item(&c.player, i).clone();
                    c.player.drop(&to_drop, true);
                    c.player.handle_creative_mode_item_drop(&to_drop, env);
                    c.player.handle_creative_mode_item_add(&after, i as i32, env);
                }
                _ if ty == ClickType::Throw && outside && !c.inventory_menu.carried.is_empty() => {
                    let s = c.inventory_menu.carried.take();
                    c.player.drop(&s, true);
                    c.player.handle_creative_mode_item_drop(&s, env);
                }
                _ => {
                    let idx = match target {
                        CreativeTarget::InventorySlot(i) => i as i32,
                        _ => slot_id,
                    };
                    c.inventory_menu.clicked(&mut c.player, env, idx, button, ty).map_err(ClickError::Menu)?;
                    c.broadcast_inventory_changes(env);
                }
            }
        } else if let (CreativeTarget::Picker(i), true) = (target, ty != ClickType::QuickCraft) {
            let clicked = self.picker.conts[0].items[i].clone();
            match ty {
                ClickType::Swap => {
                    if !clicked.is_empty() {
                        // Inventory.setItem: a negative slot is `items.set(slot)` -> IndexOutOfBounds
                        if button < 0 {
                            return Err(ClickError::Menu(crate::menu::MenuError::BadIndex(button)));
                        }
                        c.player.inventory.set_item(button, clicked.copy_with_count(clicked.max(v)));
                        c.broadcast_inventory_changes(env);
                    }
                }
                ClickType::Clone => {
                    if c.inventory_menu.carried.is_empty() && !clicked.is_empty() {
                        c.inventory_menu.carried = clicked.copy_with_count(clicked.max(v));
                    }
                }
                ClickType::Throw => {
                    if !clicked.is_empty() {
                        let to_drop = clicked.copy_with_count(if button == 0 { 1 } else { clicked.max(v) });
                        c.player.drop(&to_drop, true);
                        c.player.handle_creative_mode_item_drop(&to_drop, env);
                    }
                }
                _ => {
                    let carried = &mut c.inventory_menu.carried;
                    if !carried.is_empty() && !clicked.is_empty() && same(carried, &clicked) {
                        if button == 0 {
                            if quick_key {
                                let m = carried.max(v);
                                carried.set_cnt(m);
                            } else if carried.cnt() < carried.max(v) {
                                carried.count += 1;
                            }
                        } else {
                            carried.count -= 1;
                        }
                    } else if !clicked.is_empty() && carried.is_empty() {
                        let count = if quick_key { clicked.max(v) } else { clicked.cnt() };
                        *carried = clicked.copy_with_count(count);
                    } else if button == 0 {
                        *carried = ItemStack::EMPTY;
                    } else if !carried.is_empty() {
                        carried.count -= 1;
                    }
                }
            }
        } else {
            // the picker menu itself (hotbar slots, drags, clicks outside)
            let idx = match target {
                CreativeTarget::Hotbar(i) => (45 + i) as i32,
                CreativeTarget::Picker(i) => i as i32,
                _ => slot_id,
            };
            let hotbar = match target {
                CreativeTarget::Hotbar(i) => Some(i),
                _ => None,
            };
            let mut old = hotbar.map(|i| c.player.inventory.items[i].clone()).unwrap_or(ItemStack::EMPTY);
            self.picker.carried = c.inventory_menu.carried.take();
            let r = self.picker.clicked(&mut c.player, env, idx, button, ty);
            c.inventory_menu.carried = self.picker.carried.take();
            r.map_err(ClickError::Menu)?;
            if button & 3 == 2 {
                for i in 0..9 {
                    let s = c.player.inventory.items[i].clone();
                    c.player.handle_creative_mode_item_add(&s, 36 + i as i32, env);
                }
            } else if let Some(h) = hotbar {
                debug_assert!(Inventory::is_hotbar_slot(h as i32) && self.picker.slots[45 + h].kind == SlotKind::Plain);
                if ty == ClickType::Throw && !old.is_empty() && !c.inventory_menu.carried.is_empty() {
                    let n = if button == 0 { 1 } else { old.cnt() };
                    let to_drop = old.copy_with_count(n);
                    // oldItemStack.shrink(n): the stack object in the slot itself
                    old.count -= n;
                    c.player.inventory.items[h] = if old.count <= 0 { ItemStack::EMPTY } else { old.clone() };
                    c.player.drop(&to_drop, true);
                    c.player.handle_creative_mode_item_drop(&to_drop, env);
                }
                c.broadcast_inventory_changes(env);
            } else if matches!(target, CreativeTarget::Picker(i) if Inventory::is_hotbar_slot(i as i32)) {
                // Inventory.isHotbarSlot(slot.getContainerSlot()): an item-grid slot's container
                // slot is its CONTAINER index, so grid slots 0..9 (reached here by quick-craft
                // steps) count as hotbar slots too
                c.broadcast_inventory_changes(env);
            }
        }
        Ok(c.take_effects())
    }
}

/// The creative inventory as an `AbstractContainerScreen` backend. Its `menu.slots` are, on item
/// tabs, the `ItemPickerMenu`'s 45 grid slots and 9 hotbar slots; on the inventory tab one
/// `SlotWrapper` per inventory-menu slot (same index) and the destroy-item slot (index 46, a slot
/// of the picker's `CONTAINER`).
pub struct CreativeBackend<'a> {
    pub c: &'a mut Containers,
    pub s: &'a mut CreativeScreen,
}

/// Index of the destroy-item slot on the inventory tab.
pub const DESTROY_SLOT: usize = 46;

impl CreativeScreen {
    /// `menu.slots.size()` for the selected tab.
    pub fn slot_count(&self) -> usize {
        match self.tab {
            CreativeTab::Inventory => DESTROY_SLOT + 1,
            CreativeTab::Items => 54,
        }
    }
    /// What a `menu.slots` index (or none) is.
    pub fn target(&self, slot: Option<usize>, slot_id: i32) -> CreativeTarget {
        match (self.tab, slot) {
            (CreativeTab::Inventory, Some(DESTROY_SLOT)) => CreativeTarget::Destroy,
            (CreativeTab::Inventory, Some(i)) => CreativeTarget::InventorySlot(i),
            (CreativeTab::Items, Some(i)) if i < 45 => CreativeTarget::Picker(i),
            (CreativeTab::Items, Some(i)) => CreativeTarget::Hotbar(i - 45),
            (_, None) if slot_id == SLOT_CLICKED_OUTSIDE => CreativeTarget::Outside,
            (_, None) if slot_id != -1 => CreativeTarget::Missing(slot_id),
            _ => CreativeTarget::Nothing,
        }
    }
}

impl CreativeBackend<'_> {
    fn on_inventory_tab(&self) -> bool {
        self.s.tab == CreativeTab::Inventory
    }
}

impl Backend for CreativeBackend<'_> {
    fn slot_count(&self) -> usize {
        self.s.slot_count()
    }
    fn carried(&self) -> &ItemStack {
        &self.c.inventory_menu.carried
    }
    fn item(&self, i: usize) -> &ItemStack {
        if self.on_inventory_tab() {
            if i == DESTROY_SLOT {
                &self.s.picker.conts[0].items[0]
            } else {
                self.c.inventory_menu.item(&self.c.player, i)
            }
        } else {
            self.s.picker.item(&self.c.player, i)
        }
    }
    fn instabuild(&self) -> bool {
        self.c.player.instabuild
    }
    fn is_active(&self, i: usize) -> bool {
        // SlotWrapper.isActive -> target.isActive()
        !self.on_inventory_tab() || i == DESTROY_SLOT || self.c.inventory_menu.is_active(i)
    }
    fn may_pickup(&self, env: &Env, i: usize) -> bool {
        if self.on_inventory_tab() {
            i == DESTROY_SLOT || self.c.inventory_menu.may_pickup(i, &self.c.player, env)
        } else {
            self.s.picker.may_pickup(i, &self.c.player, env)
        }
    }
    fn may_place(&self, env: &Env, i: usize, st: &ItemStack) -> bool {
        if self.on_inventory_tab() {
            i == DESTROY_SLOT || self.c.inventory_menu.may_place(i, st, &self.c.player, env)
        } else {
            self.s.picker.may_place(i, st, &self.c.player, env)
        }
    }
    /// `ItemPickerMenu.canDragTo`: `slot.container != CONTAINER`
    fn can_drag_to(&self, i: usize) -> bool {
        if self.on_inventory_tab() {
            i != DESTROY_SLOT
        } else {
            self.s.picker.can_drag_to(i)
        }
    }
    fn can_take_item_for_pick_all(&self, i: usize) -> bool {
        self.can_drag_to(i)
    }
    fn same_container(&self, a: usize, b: usize) -> bool {
        if self.on_inventory_tab() {
            match (a == DESTROY_SLOT, b == DESTROY_SLOT) {
                (true, true) => true,
                (false, false) => self.c.inventory_menu.slots[a].cont == self.c.inventory_menu.slots[b].cont,
                _ => false,
            }
        } else {
            self.s.picker.slots[a].cont == self.s.picker.slots[b].cont
        }
    }
    fn slot_clicked(&mut self, env: &Env, slot: Option<usize>, slot_id: i32, button: i32, ty: ClickType, out: &mut Vec<Out>) -> Result<(), ClickError> {
        let target = self.s.target(slot, slot_id);
        if matches!(target, CreativeTarget::Picker(_) | CreativeTarget::Destroy) {
            out.push(Out::CreativeSlotClicked);
        }
        let effects = self.s.slot_clicked(self.c, env, target, button, ty)?;
        out.extend(effects.into_iter().map(Out::Effect));
        Ok(())
    }
    fn toggle_bundle(&mut self, env: &Env, i: usize, index: i32) -> Result<(), ClickError> {
        if self.on_inventory_tab() {
            if i == DESTROY_SLOT {
                return Ok(());
            }
            let c = &mut *self.c;
            c.inventory_menu.set_selected_bundle_item_index(&mut c.player, env, i as i32, index).map_err(ClickError::Menu)
        } else {
            self.s.picker.set_selected_bundle_item_index(&mut self.c.player, env, i as i32, index).map_err(ClickError::Menu)
        }
    }
}
