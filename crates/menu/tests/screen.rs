//! Behavioural tests of the glue and the screen-input layer (these have no JVM reference; the
//! click semantics underneath are covered by `golden.rs`).

use golem::version::Version;
use golem_item::{HashedStack, ItemStack, Reg};
use golem_menu::screen::{ContainerScreen, Key, Mouse, Out, Target};
use golem_menu::{ClickPacket, ClickType, Containers, Effect, Env};

fn item(env: &Env, name: &str, n: i32) -> ItemStack {
    ItemStack::new(env.regs.id(Reg::ITEM, name).unwrap(), n)
}

fn clicks(out: &[Out]) -> Vec<&ClickPacket> {
    out.iter().filter_map(|o| if let Out::Click(p) = o { Some(p) } else { None }).collect()
}

/// A 9x3 chest (menu type id looked up by name) with container id 5.
fn chest(env: &Env) -> Containers {
    let mut c = Containers::new(env);
    let id = golem::data::get(env.version).registry_id("minecraft:menu", "minecraft:generic_9x3").unwrap() as i32;
    assert!(c.handle_open_screen(env, 5, id));
    assert_eq!(c.menu().slots.len(), 63);
    c
}

#[test]
fn pickup_place_and_packet_contents() {
    for v in Version::ALL {
        let env = Env::vanilla(v);
        let mut c = chest(env);
        let mut items = vec![ItemStack::EMPTY; 63];
        items[0] = item(env, "stone", 10);
        c.handle_container_content(env, 5, 42, items, ItemStack::EMPTY).unwrap();
        let mut s = ContainerScreen::new();
        let out = s.click(&mut c, env, Target::Slot(0), Mouse::Left, false).unwrap();
        let p = clicks(&out);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].container_id, p[0].state_id, p[0].slot, p[0].button, p[0].click_type), (5, 42, 0, 0, ClickType::Pickup));
        assert_eq!(p[0].changed_slots, vec![(0, HashedStack::Empty)]);
        assert_eq!(p[0].carried, HashedStack::create(&item(env, "stone", 10), &env.regs).unwrap());
        // right click places one
        let out = s.click(&mut c, env, Target::Slot(3), Mouse::Right, false).unwrap();
        let p = clicks(&out);
        assert_eq!((p.len(), p[0].slot, p[0].button, p[0].click_type), (1, 3, 1, ClickType::Pickup));
        assert_eq!(c.menu().carried.count, 9);
        assert_eq!(c.menu().item(&c.player, 3).count, 1);
        // a click naming another container is ignored
        assert_eq!(c.handle_container_input(env, 9, 0, 0, ClickType::Pickup).unwrap(), None);
    }
}

#[test]
fn drag_double_click_shift_and_keys() {
    let env = Env::vanilla(Version::V26_3);
    let mut c = chest(env);
    let mut items = vec![ItemStack::EMPTY; 63];
    items[10] = item(env, "stone", 5);
    items[11] = item(env, "stone", 7);
    c.handle_container_content(env, 5, 1, items, item(env, "stone", 9)).unwrap();
    let mut s = ContainerScreen::new();
    // left-drag over three empty slots: start, three adds, end; 3 each
    let out = s.drag(&mut c, env, &[0, 1, 2], Mouse::Left).unwrap();
    let p = clicks(&out);
    assert_eq!(p.iter().map(|x| (x.slot, x.button, x.click_type)).collect::<Vec<_>>(), vec![
        (-999, 0, ClickType::QuickCraft),
        (0, 1, ClickType::QuickCraft),
        (1, 1, ClickType::QuickCraft),
        (2, 1, ClickType::QuickCraft),
        (-999, 2, ClickType::QuickCraft)
    ]);
    assert!((0..3).all(|i| c.menu().item(&c.player, i).count == 3));
    assert!(c.menu().carried.is_empty());
    // double click: pickup, then PICKUP_ALL gathers the like stacks
    let out = s.double_click(&mut c, env, Target::Slot(0), false).unwrap();
    let p = clicks(&out);
    assert_eq!(p.iter().map(|x| x.click_type).collect::<Vec<_>>(), vec![ClickType::Pickup, ClickType::PickupAll]);
    assert_eq!(c.menu().carried.count, 3 + 3 + 3 + 5 + 7);
    // put it down, shift-click it into the player inventory
    s.click(&mut c, env, Target::Slot(20), Mouse::Left, false).unwrap();
    let out = s.click(&mut c, env, Target::Slot(20), Mouse::Left, true).unwrap();
    assert_eq!(clicks(&out)[0].click_type, ClickType::QuickMove);
    assert_eq!(c.inventory().items[8].count, 21);
    // hotbar key 3 over chest slot 4 swaps, F swaps with the offhand, ctrl+Q throws the stack
    s.set_hovered(&mut c, env, Some(4)).unwrap();
    let out = s.key_pressed(&mut c, env, Key::Hotbar(8)).unwrap();
    assert_eq!((clicks(&out)[0].button, clicks(&out)[0].click_type), (8, ClickType::Swap));
    assert_eq!(c.menu().item(&c.player, 4).count, 21);
    let out = s.key_pressed(&mut c, env, Key::SwapOffhand).unwrap();
    assert_eq!(clicks(&out)[0].button, 40);
    assert_eq!(c.inventory().get(40).count, 21);
    s.set_hovered(&mut c, env, Some(4)).unwrap();
    assert!(s.key_pressed(&mut c, env, Key::Drop { ctrl: true }).unwrap().is_empty(), "empty slot: no packet");
    c.handle_container_set_slot(env, 5, 2, 4, item(env, "dirt", 4), None).unwrap();
    let out = s.key_pressed(&mut c, env, Key::Drop { ctrl: true }).unwrap();
    // handleContainerInput is entered first, then the prediction drops, then the packet
    assert!(matches!(&out[0], Out::Input { slot: 4, button: 1, ty: ClickType::Throw, .. }));
    assert!(matches!(&out[1], Out::Effect(Effect::Drop { stack, thrown: true }) if stack.count == 4));
    assert_eq!((clicks(&out)[0].button, clicks(&out)[0].click_type, clicks(&out)[0].state_id), (1, ClickType::Throw, 2));
}

#[test]
fn clientbound_handlers() {
    let env = Env::vanilla(Version::V26_2);
    let mut c = chest(env);
    c.handle_set_player_inventory(3, item(env, "stone", 2));
    assert_eq!(c.menu().item(&c.player, 27 + 27 + 3).count, 2, "hotbar slot 3 through the chest menu");
    c.handle_container_set_slot(env, 0, 9, 36 + 3, item(env, "stone", 6), None).unwrap();
    assert_eq!((c.inventory().items[3].count, c.inventory_menu.state_id), (6, 9));
    c.handle_set_cursor_item(item(env, "dirt", 1), false);
    assert_eq!(c.menu().carried.count, 1);
    c.handle_set_held_slot(4);
    assert_eq!(c.ensure_has_sent_carried_item(), Some(4));
    assert_eq!(c.ensure_has_sent_carried_item(), None);
    c.handle_container_set_data(5, 0, 1).unwrap_err();
    assert_eq!(c.close_container(), 5);
    assert!(!c.has_container_open());
    assert_eq!(c.menu().container_id, 0);
    // creative screen: opening it broadcasts every inventory-menu slot that changed since the last broadcast
    c.player.instabuild = true;
    c.set_creative_screen(env, true);
    let fx = c.take_effects();
    assert_eq!(fx, vec![Effect::CreativeSet { slot: 39, stack: item(env, "stone", 6) }]);
}
