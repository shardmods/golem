//! The container screens whose own `mouseClicked` acts before the slots: `EnchantmentScreen`
//! (three options), `StonecutterScreen` (recipe grid + scroller), `LoomScreen` (pattern grid +
//! scroller), `BeaconScreen` (power, confirm and cancel buttons). Their clicks call
//! `menu.clickMenuButton` locally and send `ServerboundContainerButtonClickPacket`
//! (`handleInventoryButtonClick`), or `ServerboundSetBeaconPacket`.

use super::screens::{ContainerUi, Extra, Screen};
use crate::client::Client;
use golem_menu::screen::MouseEv;
use golem_menu::MenuKind;
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::Serverbound;

/// Scroll state of the stonecutter / loom grids.
#[derive(Clone, Debug, Default)]
pub struct GridUi {
    /// `startIndex` (stonecutter) / `startRow` (loom)
    pub start: i32,
    pub scroll_offs: f32,
    pub scrolling: bool,
}

/// `BeaconScreen`: the selected effects (network ids) and the buttons' `active` flags as the
/// last `updateButtons()` left them.
#[derive(Clone, Debug, Default)]
pub struct BeaconUi {
    pub primary: Option<i32>,
    pub secondary: Option<i32>,
    levels: i32,
}

fn rect(x: f64, y: f64, rx: i32, ry: i32, w: i32, h: i32) -> bool {
    x >= rx as f64 && y >= ry as f64 && x < (rx + w) as f64 && y < (ry + h) as f64
}

/// `menu.clickMenuButton(player, id)`, then `handleInventoryButtonClick(containerId, id)`.
fn button(c: &mut Client, id: i32) -> bool {
    let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return false };
    match cont.click_menu_button(env, id) {
        Ok(true) => {
            let cid = cont.menu().container_id;
            let effects = cont.take_effects();
            for e in effects {
                super::apply_effect(c, e);
            }
            super::send_button_click(c, cid, id);
            true
        }
        Ok(false) => false,
        Err(e) => {
            c.inventory.mismatch(format!("clickMenuButton({id}): the game would throw here: {e}"));
            false
        }
    }
}

/// The station's own `mouseClicked` part; `true` when it consumed the click.
pub(crate) fn mouse_clicked(c: &mut Client, x: f64, y: f64, ev: &MouseEv) -> bool {
    let Screen::Container(ui) = &c.inventory.screen else { return false };
    let (l, t) = (ui.left, ui.top);
    let Some(cont) = c.inventory.cont.as_ref() else { return false };
    let menu = cont.menu();
    match (&ui.extra, menu.kind) {
        (Extra::Enchantment, _) => {
            for i in 0..3 {
                if rect(x, y, l + 60, t + 14 + 19 * i, 108, 19) && button(c, i) {
                    return true;
                }
            }
            false
        }
        (Extra::Stonecutter(g), _) => {
            // displayRecipes = menu.hasInputItem()
            let display = menu.has_item(&cont.player, 0) && menu.stonecutter_recipes > 0;
            if !display {
                return false;
            }
            let start = g.start;
            for index in start..start + 12 {
                let p = index - start;
                if rect(x, y, l + 52 + p % 4 * 16, t + 14 + p / 4 * 18, 16, 18) && button(c, index) {
                    return true;
                }
            }
            if rect(x, y, l + 119, t + 9, 12, 54) {
                if let Screen::Container(ui) = &mut c.inventory.screen {
                    if let Extra::Stonecutter(g) = &mut ui.extra {
                        g.scrolling = true;
                    }
                }
            }
            false
        }
        (Extra::Loom(g), _) => {
            // displayPatterns: banner and dye present, fewer than 6 layers, something selectable
            let banner = menu.item(&cont.player, 0);
            let layers = match banner.get(golem_item::Kind::BannerPatterns, c.v) {
                Some(golem_item::Value::BannerPatterns(v)) => v.len(),
                _ => 0,
            };
            let display = !banner.is_empty() && menu.has_item(&cont.player, 1) && layers < 6 && !menu.loom_patterns.is_empty();
            if !display {
                return false;
            }
            let start = g.start;
            for row in 0..4 {
                for column in 0..4 {
                    let index = (row + start) * 4 + column;
                    if rect(x, y, l + 60 + column * 14, t + 13 + row * 14, 14, 14) && button(c, index) {
                        return true;
                    }
                }
            }
            if rect(x, y, l + 119, t + 9, 12, 56) {
                if let Screen::Container(ui) = &mut c.inventory.screen {
                    if let Extra::Loom(g) = &mut ui.extra {
                        g.scrolling = true;
                    }
                }
            }
            false
        }
        (Extra::Beacon(_), _) => beacon_clicked(c, x, y, ev),
        _ => false,
    }
}

/// `mouseReleased`: the scrollers stop.
pub(crate) fn mouse_released(ui: &mut ContainerUi) {
    match &mut ui.extra {
        Extra::Stonecutter(g) | Extra::Loom(g) => g.scrolling = false,
        _ => {}
    }
}

fn stonecutter_rows(n: i32) -> i32 {
    (n + 4 - 1) / 4 - 3
}
fn loom_rows(n: i32) -> i32 {
    (n + 3) / 4 - 4
}

/// `mouseDragged` while a scroller is held; `true` when consumed.
pub(crate) fn mouse_dragged(c: &mut Client, y: f64) -> bool {
    let Some(cont) = c.inventory.cont.as_ref() else { return false };
    let (recipes, patterns) = (cont.menu().stonecutter_recipes, cont.menu().loom_patterns.len() as i32);
    let input = cont.menu().has_item(&cont.player, 0);
    let Screen::Container(ui) = &mut c.inventory.screen else { return false };
    let top = ui.top;
    match &mut ui.extra {
        Extra::Stonecutter(g) if g.scrolling && input && recipes > 12 => {
            let (ys, ys2) = ((top + 14) as f32, (top + 14 + 54) as f32);
            g.scroll_offs = ((y as f32 - ys - 7.5) / (ys2 - ys - 15.0)).clamp(0.0, 1.0);
            g.start = ((g.scroll_offs * stonecutter_rows(recipes) as f32) as f64 + 0.5) as i32 * 4;
            true
        }
        Extra::Loom(g) if g.scrolling && loom_rows(patterns) > 0 => {
            let (ys, ys2) = ((top + 13) as f32, (top + 13 + 56) as f32);
            g.scroll_offs = ((y as f32 - ys - 7.5) / (ys2 - ys - 15.0)).clamp(0.0, 1.0);
            g.start = (((g.scroll_offs * loom_rows(patterns) as f32) as f64 + 0.5) as i32).max(0);
            true
        }
        _ => false,
    }
}

/// `mouseScrolled` after `super` (a bundle under the cursor) declined.
pub(crate) fn mouse_scrolled(c: &mut Client, sy: f64) {
    let Some(cont) = c.inventory.cont.as_ref() else { return };
    let (recipes, patterns) = (cont.menu().stonecutter_recipes, cont.menu().loom_patterns.len() as i32);
    let input = cont.menu().has_item(&cont.player, 0);
    let Screen::Container(ui) = &mut c.inventory.screen else { return };
    match &mut ui.extra {
        Extra::Stonecutter(g) if input && recipes > 12 => {
            let rows = stonecutter_rows(recipes);
            g.scroll_offs = (g.scroll_offs - (sy as f32) / rows as f32).clamp(0.0, 1.0);
            g.start = ((g.scroll_offs * rows as f32) as f64 + 0.5) as i32 * 4;
        }
        Extra::Loom(g) if loom_rows(patterns) > 0 => {
            let rows = loom_rows(patterns);
            g.scroll_offs = (g.scroll_offs - (sy as f32) / rows as f32).clamp(0.0, 1.0);
            g.start = ((g.scroll_offs * rows as f32 + 0.5) as i32).max(0);
        }
        _ => {}
    }
}

// ───────────────────────────── beacon ─────────────────────────────

/// `BeaconBlockEntity.BEACON_EFFECTS` by tier.
const BEACON_EFFECTS: [&[&str]; 4] = [&["speed", "haste"], &["resistance", "jump_boost"], &["strength"], &["regeneration"]];

fn effect_id(c: &Client, name: &str) -> i32 {
    golem::data::get(c.v).registry_id("minecraft:mob_effect", &format!("minecraft:{name}")).map(|x| x as i32).unwrap_or(-1)
}

/// The beacon's buttons: (x, y, kind) with kind = power(effect, primary, tier) / upgrade /
/// confirm / cancel (`BeaconScreen.init`).
enum BeaconButton {
    Power { effect: i32, primary: bool, tier: i32 },
    Upgrade,
    Confirm,
    Cancel,
}

fn beacon_buttons(c: &Client, l: i32, t: i32) -> Vec<(i32, i32, BeaconButton)> {
    let mut out = Vec::new();
    for tier in 0..3 {
        let list = BEACON_EFFECTS[tier];
        let count = list.len() as i32;
        let total = count * 22 + (count - 1) * 2;
        for (ci, e) in list.iter().enumerate() {
            out.push((l + 76 + ci as i32 * 24 - total / 2, t + 22 + tier as i32 * 25, BeaconButton::Power { effect: effect_id(c, e), primary: true, tier: tier as i32 }));
        }
    }
    let count = BEACON_EFFECTS[3].len() as i32 + 1;
    let total = count * 22 + (count - 1) * 2;
    for (ci, e) in BEACON_EFFECTS[3].iter().enumerate() {
        out.push((l + 167 + ci as i32 * 24 - total / 2, t + 47, BeaconButton::Power { effect: effect_id(c, e), primary: false, tier: 3 }));
    }
    out.push((l + 167 + (count - 1) * 24 - total / 2, t + 47, BeaconButton::Upgrade));
    out.push((l + 164, t + 107, BeaconButton::Confirm));
    out.push((l + 190, t + 107, BeaconButton::Cancel));
    out
}

/// `BeaconScreen`'s data listener: `primary`/`secondary` from the menu's data slots 1 and 2
/// (`BeaconMenu.decodeEffect`: id + 1, 0 = none).
pub(crate) fn beacon_data_changed(c: &mut Client) {
    let Some(cont) = c.inventory.cont.as_ref() else { return };
    let m = cont.menu();
    if m.kind != MenuKind::Beacon {
        return;
    }
    let dec = |v: i32| if v == 0 { None } else { Some(v - 1) };
    let (p, s, levels) = (dec(m.data.get(1).copied().unwrap_or(0)), dec(m.data.get(2).copied().unwrap_or(0)), m.data.first().copied().unwrap_or(0));
    if let Screen::Container(ui) = &mut c.inventory.screen {
        if let Extra::Beacon(b) = &mut ui.extra {
            b.primary = p;
            b.secondary = s;
            b.levels = levels;
        }
    }
}

/// `containerTick` -> `updateButtons()`: the levels the buttons' `active` flags follow.
pub(crate) fn beacon_tick(c: &mut Client) {
    let levels = c.inventory.cont.as_ref().map(|k| k.menu().data.first().copied().unwrap_or(0)).unwrap_or(0);
    if let Screen::Container(ui) = &mut c.inventory.screen {
        if let Extra::Beacon(b) = &mut ui.extra {
            b.levels = levels;
        }
    }
}

fn beacon_clicked(c: &mut Client, x: f64, y: f64, ev: &MouseEv) -> bool {
    let Screen::Container(ui) = &c.inventory.screen else { return false };
    let Extra::Beacon(b) = &ui.extra else { return false };
    let (primary, secondary, levels) = (b.primary, b.secondary, b.levels);
    let has_payment = c.inventory.cont.as_ref().is_some_and(|k| k.menu().has_item(&k.player, 0));
    for (bx, by, kind) in beacon_buttons(c, ui.left, ui.top) {
        // isActive (visible && active) for the hit test
        let active = match &kind {
            BeaconButton::Power { tier, .. } => *tier < levels,
            BeaconButton::Upgrade => primary.is_some() && 3 < levels,
            BeaconButton::Confirm => has_payment && primary.is_some(),
            BeaconButton::Cancel => true,
        };
        if !active || !rect(x, y, bx, by, 22, 22) {
            continue;
        }
        if ev.button != 0 {
            return true;
        }
        match kind {
            BeaconButton::Power { effect, primary: is_primary, .. } => {
                let selected = if is_primary { primary == Some(effect) } else { secondary == Some(effect) };
                if !selected {
                    if let Screen::Container(ui) = &mut c.inventory.screen {
                        if let Extra::Beacon(b) = &mut ui.extra {
                            if is_primary {
                                b.primary = Some(effect);
                                if b.secondary != Some(effect) {
                                    b.secondary = None;
                                }
                            } else {
                                b.secondary = Some(effect);
                            }
                        }
                    }
                }
            }
            BeaconButton::Upgrade => {
                // BeaconUpgradePowerButton: a secondary of the primary's effect
                if secondary != primary {
                    if let Screen::Container(ui) = &mut c.inventory.screen {
                        if let Extra::Beacon(b) = &mut ui.extra {
                            b.secondary = primary;
                        }
                    }
                }
            }
            BeaconButton::Confirm => {
                c.send(Serverbound::Play(SP::SetBeacon(sb::SetBeacon { primary, secondary })));
                super::screens::close_container(c);
            }
            BeaconButton::Cancel => super::screens::close_container(c),
        }
        return true;
    }
    false
}
