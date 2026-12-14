//! Spot checks of known truths for every version, plus full cross-checks of ids against Mojang's
//! own `--reports` output (`ref/gen/<ver>/out/reports`, not checked in: those tests say so and
//! pass vacuously when the reports are absent).

use super::*;
use serde_json::Value;

const UNIT: Aabb = Aabb { min: [0.0; 3], max: [1.0; 3] };

fn report(ver: Ver, file: &str) -> Option<Value> {
    let path = format!("{}/../ref/gen/{}/out/reports/{file}", env!("CARGO_MANIFEST_DIR"), ver.game_version());
    match std::fs::read(&path) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).expect("report is valid JSON")),
        Err(_) => {
            eprintln!("SKIPPED: {path} not present, cannot cross-check against the game's report");
            None
        }
    }
}

fn each(mut f: impl FnMut(&'static GameData)) {
    for ver in Ver::ALL {
        f(get(ver));
    }
}

#[test]
fn version_metadata() {
    for (ver, id, protocol) in [(Ver::V26_1, "26.1.2", 775), (Ver::V26_2, "26.2", 776), (Ver::V26_3, "26.3", 777)] {
        let d = get(ver);
        assert_eq!(d.version_id, id);
        assert_eq!(d.protocol_version, protocol);
        assert_eq!(d.series, "main");
        let json: Value = serde_json::from_str(d.version_json).unwrap();
        assert_eq!(json["protocol_version"], protocol);
        assert_eq!(json["world_version"], d.world_version);
        assert_eq!(Ver::from(crate::version::Version::from(ver)), ver);
        assert_eq!(crate::version::Version::from(ver).protocol() as u32, protocol);
    }
    assert!(get(Ver::V26_1).world_version < get(Ver::V26_2).world_version);
    assert!(get(Ver::V26_2).world_version < get(Ver::V26_3).world_version);
}

#[test]
fn registries_match_report() {
    each(|d| {
        let Some(report) = report(d.ver, "registries.json") else { return };
        let report = report.as_object().unwrap();
        let mut checked = 0;
        for (reg_name, reg) in report {
            let ours = d.registry(reg_name).unwrap_or_else(|| panic!("{}: registry {reg_name} missing", d.version_id));
            let entries = reg["entries"].as_object().unwrap();
            assert_eq!(ours.len(), entries.len(), "{} {reg_name}", d.version_id);
            for (name, e) in entries {
                let id = e["protocol_id"].as_u64().unwrap() as u32;
                assert_eq!(ours.id(name), Some(id), "{} {reg_name} {name}", d.version_id);
                assert_eq!(ours.name_of(id), Some(name.as_str()));
                checked += 1;
            }
            // registry-of-registries ids too
            let rid = reg["protocol_id"].as_u64().unwrap() as usize;
            assert_eq!(d.registries()[rid].name, reg_name);
        }
        assert_eq!(d.registries().len(), report.len(), "{}: registry count", d.version_id);
        assert!(checked > 5000);
    });
}

#[test]
fn block_states_match_report() {
    each(|d| {
        let Some(report) = report(d.ver, "blocks.json") else { return };
        let report = report.as_object().unwrap();
        assert_eq!(report.len(), d.num_blocks());
        let mut total = 0;
        for (name, b) in report {
            let block_id = d.block_id(name).unwrap();
            let block = d.block(block_id);
            assert_eq!(block.name, name);
            // property names and value lists, in order
            let props = d.block_props(block);
            match b.get("properties") {
                Some(p) => {
                    let p = p.as_object().unwrap();
                    assert_eq!(p.len(), props.len(), "{name}");
                    for prop in props {
                        let want: Vec<&str> = p[prop.name].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
                        assert_eq!(d.prop_values(prop), &want[..], "{name}.{}", prop.name);
                    }
                }
                None => assert!(props.is_empty(), "{name}"),
            }
            let states = b["states"].as_array().unwrap();
            assert_eq!(states.len() as u32, block.num_states, "{name}");
            for st in states {
                let id = st["id"].as_u64().unwrap() as u32;
                assert!((block.first_state..block.first_state + block.num_states).contains(&id));
                assert_eq!(d.state(id).block as u32, block_id, "{name} state {id}");
                assert_eq!(st.get("default").is_some_and(|v| v == true), id == block.default_state, "{name} default");
                let mut n = 0;
                for (k, v) in d.state_props(id) {
                    assert_eq!(st["properties"][k].as_str(), Some(v), "{name} state {id} {k}");
                    n += 1;
                }
                assert_eq!(n, st.get("properties").map_or(0, |p| p.as_object().unwrap().len()));
                total += 1;
            }
        }
        assert_eq!(total, d.num_states(), "{}: state count", d.version_id);
    });
}

#[test]
fn basic_blocks() {
    each(|d| {
        let v = d.version_id;
        // air
        let air = d.default_state("minecraft:air").unwrap();
        assert_eq!(air, 0);
        let s = d.state(air);
        assert!(s.flags.is_air() && s.flags.is_replaceable() && !s.flags.is_solid() && s.flags.has_no_fluid());
        assert!(d.collision_boxes(air).is_empty() && d.collision_shape(air).is_empty_instance());
        assert_eq!(s.collision_shape, 0);
        for name in ["cave_air", "void_air"] {
            assert!(d.state(d.default_state(name).unwrap()).flags.is_air());
        }

        // stone: full cube, the Shapes.block() instance
        let stone = d.default_state("stone").unwrap();
        assert_eq!(stone, 1, "{v}");
        let s = d.state(stone);
        assert_eq!(d.collision_boxes(stone), &[UNIT]);
        assert_eq!(d.outline_boxes(stone), &[UNIT]);
        assert_eq!((s.collision_shape, s.outline_shape), (1, 1));
        assert!(d.collision_shape(stone).is_block_instance());
        assert!(s.flags.is_solid() && s.flags.is_collision_full_block() && s.flags.is_suffocating());
        assert!(s.flags.is_redstone_conductor() && s.flags.can_occlude() && s.flags.is_solid_render());
        assert!(s.flags.requires_correct_tool() && s.flags.has_collision() && !s.flags.is_air());
        assert!(!s.flags.is_collision_dynamic() && !s.flags.is_outline_dynamic());
        assert_eq!(s.flags.blocks_motion(), d.has_blocks_motion());
        assert_eq!((s.friction, s.speed_factor, s.jump_factor), (0.6, 1.0, 1.0));
        assert_eq!(s.destroy_speed, 1.5);
        assert_eq!(d.state_block(stone).explosion_resistance, 6.0);
        assert_eq!(s.push_reaction(), PushReaction::Normal);
        assert_eq!(s.light_dampening, 15);
        let x = d.state_extra(stone);
        for dir in [Direction::Down, Direction::Up, Direction::North, Direction::South, Direction::West, Direction::East] {
            assert!(x.is_face_sturdy(dir, SupportType::Full));
        }
        assert!(d.class_is(d.state_block(stone).class, "Block"));
        assert_eq!(d.item(d.state_block(stone).item.unwrap()).name, "minecraft:stone");

        // slabs
        let slab = d.block_id("stone_slab").unwrap();
        let bottom = d.find_state(slab, &[("type", "bottom")]).unwrap();
        let top = d.find_state(slab, &[("type", "top")]).unwrap();
        let double = d.find_state(slab, &[("type", "double")]).unwrap();
        assert_eq!(d.collision_boxes(bottom), &[Aabb { min: [0.0; 3], max: [1.0, 0.5, 1.0] }]);
        assert_eq!(d.collision_boxes(top), &[Aabb { min: [0.0, 0.5, 0.0], max: [1.0; 3] }]);
        assert_eq!(d.collision_boxes(double), &[UNIT]);
        assert_eq!(d.state_prop(bottom, "waterlogged"), Some("false"));
        assert!(d.state(bottom).flags.has_no_fluid());
        let wl = d.find_state(slab, &[("type", "bottom"), ("waterlogged", "true")]).unwrap();
        assert!(d.state_fluid(wl).is_source() && d.fluid(d.state_fluid(wl).fluid as u32).name == "minecraft:water");
        assert!(d.state_extra(top).is_face_sturdy(Direction::Up, SupportType::Full));
        assert!(!d.state_extra(top).is_face_sturdy(Direction::Down, SupportType::Full));
        assert_eq!(d.find_state(slab, &[("type", "sideways")]), None);
        assert!(d.class_is(d.block(slab).class, "SlabBlock"));

        // friction / speed / jump
        let st = |n: &str| d.state(d.default_state(n).unwrap());
        assert_eq!(st("ice").friction, 0.98);
        assert_eq!(st("packed_ice").friction, 0.98);
        assert_eq!(st("blue_ice").friction, 0.989);
        assert_eq!(st("slime_block").friction, 0.8);
        assert_eq!(st("soul_sand").speed_factor, 0.4);
        assert_eq!(st("honey_block").speed_factor, 0.4);
        assert_eq!(st("honey_block").jump_factor, 0.5);
        assert_eq!(st("dirt").friction, 0.6);

        // soul sand and honey are shorter than a block: exact fractions of 16
        let soul = d.default_state("soul_sand").unwrap();
        assert_eq!(d.collision_boxes(soul), &[Aabb { min: [0.0; 3], max: [1.0, 0.875, 1.0] }]);
        assert_eq!(d.outline_boxes(soul), &[UNIT]);
        let honey = d.default_state("honey_block").unwrap();
        assert_eq!(d.collision_boxes(honey), &[Aabb { min: [0.0625, 0.0, 0.0625], max: [0.9375, 0.9375, 0.9375] }]);

        // hardness
        assert_eq!(st("bedrock").destroy_speed, -1.0);
        assert_eq!(st("obsidian").destroy_speed, 50.0);
        assert_eq!(d.block_by_name("obsidian").unwrap().explosion_resistance, 1200.0);
        assert_eq!(st("glowstone").light_emission, 15);
        assert_eq!(st("torch").light_emission, 14);
        // obsidian is immovable by a piston special case, not by its push reaction
        // (26.3 turned that special case into an IMMOVEABLE push reaction)
        let obsidian = if d.ver >= Ver::V26_3 { PushReaction::Block } else { PushReaction::Normal };
        assert_eq!(st("obsidian").push_reaction(), obsidian, "{v}");
        assert_eq!(st("piston_head").push_reaction(), PushReaction::Block);
        assert_eq!(st("anvil").push_reaction(), PushReaction::Block);
        assert_eq!(st("white_glazed_terracotta").push_reaction(), PushReaction::PushOnly);
        assert_eq!(st("torch").push_reaction(), PushReaction::Destroy);

        // classes used for special-cased behaviour
        for (block, class) in [
            ("slime_block", "SlimeBlock"),
            ("honey_block", "HoneyBlock"),
            ("bubble_column", "BubbleColumnBlock"),
            ("cobweb", "WebBlock"),
            ("sweet_berry_bush", "SweetBerryBushBlock"),
            ("powder_snow", "PowderSnowBlock"),
            ("scaffolding", "ScaffoldingBlock"),
            ("ladder", "LadderBlock"),
            ("oak_trapdoor", "TrapDoorBlock"),
            ("iron_door", "DoorBlock"),
            ("oak_fence_gate", "FenceGateBlock"),
            ("red_bed", "BedBlock"),
            ("soul_sand", "SoulSandBlock"),
            ("magma_block", "MagmaBlock"),
            ("cactus", "CactusBlock"),
            ("water", "LiquidBlock"),
        ] {
            let b = d.block_by_name(block).unwrap_or_else(|| panic!("{v}: {block}"));
            assert_eq!(d.class_name(b.class), class, "{v}: {block}");
            assert!(d.class_is(b.class, "Block"));
        }
        assert!(!d.class_is(d.block_by_name("stone").unwrap().class, "SlabBlock"));
    });
}

#[test]
fn fences_and_large_shapes() {
    each(|d| {
        let fence = d.default_state("oak_fence").unwrap();
        let s = d.state(fence);
        assert!(s.flags.has_large_collision());
        assert_eq!(d.collision_boxes(fence), &[Aabb { min: [0.375, 0.0, 0.375], max: [0.625, 1.5, 0.625] }]);
        assert_eq!(d.outline_boxes(fence), &[Aabb { min: [0.375, 0.0, 0.375], max: [0.625, 1.0, 0.625] }]);
        // the voxel form agrees with the box list
        let shape = d.collision_shape(fence);
        assert_eq!(shape.coords(1).first(), Some(&0.0));
        assert_eq!(shape.coords(1).last(), Some(&1.5));
        let [nx, ny, nz] = shape.size();
        assert!((0..nx).any(|x| (0..ny).any(|y| (0..nz).any(|z| shape.is_full(x, y, z)))));

        // stairs: several boxes
        let stairs = d.default_state("oak_stairs").unwrap();
        assert!(d.collision_boxes(stairs).len() >= 2);

        // every shape: boxes are non-degenerate and are exactly the full voxels
        for id in 0..d.num_shapes() as u16 {
            let sh = d.shape(id);
            let [nx, ny, nz] = sh.size();
            let (xs, ys, zs) = (sh.coords(0), sh.coords(1), sh.coords(2));
            let mut voxel_volume = 0.0;
            for x in 0..nx {
                for y in 0..ny {
                    for z in 0..nz {
                        if sh.is_full(x, y, z) {
                            let (x, y, z) = (x as usize, y as usize, z as usize);
                            voxel_volume += (xs[x + 1] - xs[x]) * (ys[y + 1] - ys[y]) * (zs[z + 1] - zs[z]);
                        }
                    }
                }
            }
            let mut box_volume = 0.0;
            for b in sh.aabbs() {
                assert!((0..3).all(|i| b.min[i] < b.max[i]), "shape {id}");
                box_volume += (0..3).map(|i| b.max[i] - b.min[i]).product::<f64>();
            }
            assert!((voxel_volume - box_volume).abs() < 1e-9, "shape {id}: {voxel_volume} vs {box_volume}");
            assert_eq!(sh.is_empty(), voxel_volume == 0.0);
        }
        assert!(d.shape(0).is_empty() && d.shape(0).is_empty_instance());
        assert_eq!(d.shape(1).aabbs(), &[UNIT]);
    });
}

#[test]
fn fluids() {
    each(|d| {
        let names: Vec<_> = d.fluids().iter().map(|f| f.name).collect();
        assert_eq!(
            names,
            ["minecraft:empty", "minecraft:flowing_water", "minecraft:water", "minecraft:flowing_lava", "minecraft:lava"]
        );
        assert!(d.fluid_state(0).is_empty() && d.fluid_state(0).amount == 0);
        let water_fluid = d.registry_id("fluid", "water").unwrap();
        assert_eq!(d.fluid(water_fluid).source, water_fluid);
        assert_eq!(d.fluid(d.fluid(water_fluid).flowing).name, "minecraft:flowing_water");
        assert_eq!(d.fluid(d.fluid(water_fluid).flowing).source, water_fluid);
        assert_eq!(d.item(d.fluid(water_fluid).bucket_item.unwrap()).name, "minecraft:water_bucket");

        let water = d.block_id("water").unwrap();
        assert_eq!(d.block(water).num_states, 16);
        for level in 0..16u32 {
            let state = d.find_state(water, &[("level", &level.to_string())]).unwrap();
            let s = d.state(state);
            let f = d.state_fluid(state);
            assert!(s.flags.is_liquid() && s.flags.is_replaceable() && !s.flags.has_no_fluid() && !s.flags.is_solid());
            assert!(d.collision_boxes(state).is_empty());
            assert!(s.flags.collision_depends_on_context(), "liquids collide for some contexts");
            assert_eq!(f.is_source(), level == 0, "level {level}");
            assert_eq!(f.is_falling(), level >= 8, "level {level}");
            let amount = if level == 0 || level >= 8 { 8 } else { 8 - level };
            assert_eq!(f.amount as u32, amount, "level {level}");
            assert_eq!(f.own_height, amount as f32 / 9.0, "level {level}");
            assert_eq!(d.fluid(d.fluid(f.fluid as u32).source).name, "minecraft:water");
            // round trip through createLegacyBlock (all falling levels share one fluid state -> level 8)
            let legacy = if level > 8 { d.find_state(water, &[("level", "8")]).unwrap() } else { state };
            assert_eq!(f.legacy_block_state, legacy, "level {level}");
        }
        assert_eq!(d.state(d.default_state("lava").unwrap()).light_emission, 15);
        assert_eq!(d.fluid(d.registry_id("fluid", "lava").unwrap()).explosion_resistance, 100.0);
    });
}

#[test]
fn dynamic_shapes_are_flagged() {
    each(|d| {
        let v = d.version_id;
        let flags = |n: &str| d.state(d.default_state(n).unwrap_or_else(|| panic!("{v}: {n}"))).flags;

        let f = flags("scaffolding");
        assert!(f.collision_depends_on_context() && f.outline_depends_on_context() && f.has_dynamic_shape());
        let f = flags("powder_snow");
        assert!(f.collision_depends_on_context() && !f.outline_depends_on_context());
        for n in ["shulker_box", "red_shulker_box"] {
            assert!(flags(n).collision_depends_on_level() && flags(n).outline_depends_on_level(), "{n}");
        }
        assert!(flags("moving_piston").collision_depends_on_level());
        assert!(flags("light").outline_depends_on_context() && !flags("light").is_collision_dynamic());

        for n in ["bamboo", "pointed_dripstone"] {
            let f = flags(n);
            assert!(f.collision_depends_on_pos() && f.outline_depends_on_pos() && f.has_offset(), "{n}");
        }
        let bamboo = d.block_by_name("bamboo").unwrap();
        assert_eq!(bamboo.offset_type, OffsetType::Xz);
        assert_eq!(bamboo.max_horizontal_offset, 0.25);
        // stored bamboo collision is the un-offset base: centred 3x3 pixel column
        assert_eq!(
            d.collision_boxes(bamboo.default_state),
            &[Aabb { min: [0.40625, 0.0, 0.40625], max: [0.59375, 1.0, 0.59375] }]
        );
        let dripstone = d.block_by_name("pointed_dripstone").unwrap();
        assert_eq!(dripstone.offset_type, OffsetType::Xz);
        assert_eq!(dripstone.max_horizontal_offset, 0.125);
        // flowers: offset outline, no collision
        let poppy = d.block_by_name("poppy").unwrap();
        assert_eq!(poppy.offset_type, OffsetType::Xz);
        let f = d.state(poppy.default_state).flags;
        assert!(f.outline_depends_on_pos() && !f.is_collision_dynamic() && !f.has_collision());
        assert_eq!(d.block_by_name("stone").unwrap().offset_type, OffsetType::None);
        assert_eq!(d.block_by_name("short_grass").unwrap().offset_type, OffsetType::Xyz);

        // the set of blocks with a non-static collision shape is small and known
        let mut dynamic: Vec<&str> = d
            .blocks()
            .iter()
            .filter(|b| (b.first_state..b.first_state + b.num_states).any(|s| d.state(s).flags.is_collision_dynamic()))
            .map(|b| b.name.strip_prefix("minecraft:").unwrap())
            .filter(|n| !n.ends_with("shulker_box"))
            .collect();
        dynamic.sort();
        let mut want = vec!["bamboo", "lava", "moving_piston", "pointed_dripstone", "powder_snow", "scaffolding", "water"];
        if d.ver >= Ver::V26_2 {
            want.push("sulfur_spike");
        }
        want.sort();
        assert_eq!(dynamic, want, "{v}");
        assert_eq!(d.blocks().iter().filter(|b| b.name.ends_with("shulker_box")).count(), 17);

        // per-shape dependence bits agree with the hot flags
        for s in 0..d.num_states() as u32 {
            let (f, x) = (d.state(s).flags, d.state_extra(s));
            let c = x.shape_deps(ShapeKind::Collision);
            assert_eq!(
                (c.context(), c.level(), c.pos()),
                (f.collision_depends_on_context(), f.collision_depends_on_level(), f.collision_depends_on_pos())
            );
            let o = x.shape_deps(ShapeKind::Outline);
            assert_eq!(
                (o.context(), o.level(), o.pos()),
                (f.outline_depends_on_context(), f.outline_depends_on_level(), f.outline_depends_on_pos())
            );
            assert_eq!(f.is_collision_full_block(), d.collision_boxes(s) == [UNIT]);
        }
    });
}

#[test]
fn suffocation_and_tag_rules() {
    each(|d| {
        let stone = d.default_state("stone").unwrap();
        let glass = d.default_state("glass").unwrap();
        let slab = d.default_state("stone_slab").unwrap();
        assert!(d.state(stone).flags.is_suffocating());
        assert!(!d.state(glass).flags.is_suffocating());
        assert!(!d.state(slab).flags.is_suffocating());
        if d.ver < Ver::V26_3 {
            // no flag is tag driven before 26.3
            assert!(d.states().iter().all(|s| s.tag_rule == 0));
            assert!(d.has_blocks_motion() && !d.view_blocking_takes_near_plane());
            assert_eq!(d.resolve_flags(stone, |_| false), d.state(stone).flags);
        } else {
            assert!(!d.has_blocks_motion() && d.view_blocking_takes_near_plane());
            // suffocation = in #causes_suffocation && full collision shape
            let rule = d.tag_rule(stone);
            assert_eq!(rule.len(), 1);
            assert_eq!(rule[0].0, "minecraft:causes_suffocation");
            assert!(rule[0].1 & StateFlags::SUFFOCATING != 0);
            assert!(!d.resolve_flags(stone, |_| false).is_suffocating());
            assert!(d.resolve_flags(stone, |t| t == "minecraft:causes_suffocation").is_suffocating());
            // a slab can never suffocate, tag or not
            assert!(d.tag_rule(slab).is_empty());
            // stored bits equal the rule applied to the vanilla tags, for every state
            for s in 0..d.num_states() as u32 {
                let block = d.state(s).block as u32;
                let resolved = d.resolve_flags(s, |t| d.vanilla_tag_contains("block", t, block));
                assert_eq!(resolved, d.state(s).flags, "state {s}");
            }
        }
    });
}

#[test]
fn entities_and_attributes() {
    each(|d| {
        let player_id = d.entity_type_id("player").unwrap();
        let p = d.entity_type(player_id);
        assert_eq!((p.width, p.height, p.eye_height), (0.6, 1.8, 1.62));
        assert!(!p.fixed() && p.is_living() && !p.can_summon());
        assert_eq!(p.client_tracking_range, 32);
        assert_eq!(p.update_interval, 2);
        assert_eq!(d.mob_category_name(p.category), "MISC");
        assert_eq!(d.class_name(p.class), "Player");
        assert!(d.class_is(p.class, "LivingEntity") && d.class_is(p.class, "Entity"));
        assert!(d.class_is(d.entity_type_by_name("zombie").unwrap().class, "Monster"));
        assert_eq!(d.class_name(d.entity_type_by_name("item").unwrap().class), "ItemEntity");

        let z = d.entity_type_by_name("zombie").unwrap();
        assert_eq!((z.width, z.height, z.eye_height), (0.6, 1.95, 1.74));
        assert_eq!(d.mob_category_name(z.category), "MONSTER");
        let item = d.entity_type_by_name("item").unwrap();
        assert_eq!((item.width, item.height), (0.25, 0.25));
        assert!(!item.is_living());
        assert!(d.default_attributes(d.entity_type_id("item").unwrap()).is_none());
        let boat = d.entity_type_by_name("oak_boat").unwrap();
        assert_eq!((boat.width, boat.height), (1.375, 0.5625));

        let attr = |n: &str| d.attribute_id(n).unwrap_or_else(|| panic!("{}: attribute {n}", d.version_id));
        let speed = d.attribute(attr("movement_speed"));
        assert_eq!((speed.default, speed.min, speed.max), (0.7, 0.0, 1024.0));
        assert!(speed.client_syncable);
        let gravity = d.attribute(attr("gravity"));
        assert_eq!((gravity.default, gravity.min, gravity.max), (0.08, -1.0, 1.0));
        assert_eq!(d.attribute(attr("step_height")).default, 0.6);

        // the player's DefaultAttributes
        let pa = |n: &str| d.default_attribute(player_id, attr(n)).unwrap_or_else(|| panic!("player has no {n}"));
        assert_eq!(pa("movement_speed"), 0.1f32 as f64, "player speed is the float 0.1 widened");
        assert_eq!(pa("max_health"), 20.0);
        assert_eq!(pa("attack_damage"), 1.0);
        assert_eq!(pa("attack_speed"), 4.0);
        assert_eq!(pa("block_interaction_range"), 4.5);
        assert_eq!(pa("entity_interaction_range"), 3.0);
        assert_eq!(pa("gravity"), 0.08);
        assert_eq!(pa("step_height"), 0.6);
        assert_eq!(pa("jump_strength"), 0.42f32 as f64);
        assert_eq!(pa("safe_fall_distance"), 3.0);
        assert_eq!(pa("sneaking_speed"), 0.3);
        assert_eq!(pa("scale"), 1.0);
        let attrs = d.default_attributes(player_id).unwrap();
        assert!(attrs.windows(2).all(|w| w[0].0 < w[1].0));

        // effects
        let speed_fx = d.effect(d.effect_id("speed").unwrap());
        assert_eq!(speed_fx.category, EffectCategory::Beneficial);
        let m = d.effect_modifiers(speed_fx);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].attribute, attr("movement_speed"));
        assert_eq!((m[0].amount, m[0].operation), (0.2f32 as f64, Operation::AddMultipliedTotal));
        assert_eq!(m[0].id, "minecraft:effect.speed");
        let slow = d.effect(d.effect_id("slowness").unwrap());
        assert_eq!(slow.category, EffectCategory::Harmful);
        assert_eq!(d.effect_modifiers(slow)[0].amount, -0.15f32 as f64);
        assert!(d.effect(d.effect_id("instant_health").unwrap()).instantaneous);
        assert!(!speed_fx.instantaneous);
        assert!(d.effect_modifiers(d.effect(d.effect_id("jump_boost").unwrap())).iter().any(|m| m.attribute == attr("safe_fall_distance")));
    });
}

#[test]
fn items() {
    each(|d| {
        assert_eq!(d.item_id("air"), Some(0));
        let stone = d.item_by_name("stone").unwrap();
        assert_eq!((stone.max_stack_size, stone.max_damage), (64, 0));
        assert_eq!(stone.block, d.block_id("stone"));
        assert_eq!(d.class_name(stone.class), "BlockItem");
        let pick = d.item_by_name("diamond_pickaxe").unwrap();
        assert_eq!((pick.max_stack_size, pick.max_damage), (1, 1561));
        assert_eq!(pick.block, None);
        assert_eq!(d.item_by_name("ender_pearl").unwrap().max_stack_size, 16);
        assert_eq!(d.item_by_name("elytra").unwrap().max_damage, 432);
        assert!(d.class_is(d.item_by_name("water_bucket").unwrap().class, "BucketItem"));

        // network bytes of simple components are the game's own encoding
        let comp = |item: &Item, name: &str| {
            let id = d.registry_id("data_component_type", name).unwrap();
            d.item_component(item, id).copied()
        };
        assert_eq!(comp(stone, "max_stack_size").unwrap().network_bytes, Some(&[64u8][..]));
        assert_eq!(comp(pick, "max_stack_size").unwrap().network_bytes, Some(&[1u8][..]));
        // VarInt(1561) = 0x99 0x0c
        assert_eq!(comp(pick, "max_damage").unwrap().network_bytes, Some(&[0x99u8, 0x0c][..]));
        assert_eq!(comp(pick, "damage").unwrap().network_bytes, Some(&[0u8][..]));
        assert!(comp(stone, "max_damage").is_none());
        assert!(comp(pick, "tool").unwrap().network_bytes.is_some());
        // music discs reference the data-driven jukebox_song registry: flagged, not guessed
        let disc = d.item_by_name("music_disc_13").unwrap();
        assert_eq!(comp(disc, "jukebox_playable").unwrap().network_bytes, None);
        for item in d.items() {
            let c = d.item_components(item);
            assert!(c.windows(2).all(|w| w[0].type_id < w[1].type_id), "{}", item.name);
            assert!(!c.is_empty() || item.name == "minecraft:air", "{}", item.name);
        }
        // block <-> item links are consistent
        for (id, item) in d.items().iter().enumerate() {
            if let Some(b) = item.block {
                assert!(d.block(b).item.is_some(), "{}", item.name);
                if d.block(b).item == Some(id as u32) {
                    continue;
                }
                // several items may place one block (e.g. seeds, signs), never the other way round
                assert!(d.item(d.block(b).item.unwrap()).block.is_some());
            }
        }
    });
}

#[test]
fn vanilla_tags() {
    each(|d| {
        let block = |n: &str| d.block_id(n).unwrap();
        let climbable = d.tag("minecraft:block", "minecraft:climbable").unwrap();
        for n in ["ladder", "vine", "scaffolding", "twisting_vines", "cave_vines"] {
            assert!(climbable.contains(&block(n)), "{n}");
        }
        assert!(!climbable.contains(&block("stone")));
        assert!(d.vanilla_tag_contains("block", "climbable", block("ladder")));
        assert!(d.tag("block", "fall_damage_resetting").unwrap().contains(&block("sweet_berry_bush")));
        assert!(d.tag("block", "fall_damage_resetting").unwrap().contains(&block("ladder")), "nested #climbable resolved");
        let water = d.tag("fluid", "water").unwrap();
        assert_eq!(water.len(), 2);
        assert!(water.contains(&d.registry_id("fluid", "flowing_water").unwrap()));
        assert!(d.tag("item", "planks").unwrap().contains(&d.item_id("oak_planks").unwrap()));
        assert!(d.tag("entity_type", "skeletons").unwrap().contains(&d.entity_type_id("skeleton").unwrap()));
        assert!(d.tag("block", "no_such_tag").is_none());
        for reg in ["minecraft:block", "minecraft:item", "minecraft:fluid", "minecraft:entity_type"] {
            assert!(d.tagged_registries().any(|r| r == reg), "{reg}");
            let size = d.registry(reg).unwrap().len() as u32;
            for tag in d.tag_names(reg) {
                let ids = d.tag(reg, tag).unwrap();
                assert!(ids.iter().all(|&i| i < size), "{reg} {tag}");
                let mut sorted = ids.to_vec();
                sorted.sort();
                sorted.dedup();
                assert_eq!(sorted.len(), ids.len(), "{reg} {tag} has duplicates");
            }
        }
        if d.ver >= Ver::V26_3 {
            assert!(d.tag("block", "causes_suffocation").unwrap().contains(&block("stone")));
        }
    });
}

#[test]
fn versions_differ_where_expected() {
    let (a, b, c) = (get(Ver::V26_1), get(Ver::V26_2), get(Ver::V26_3));
    assert!(a.num_states() < b.num_states() && b.num_states() < c.num_states());
    assert!(a.block_id("sulfur_spike").is_none() && b.block_id("sulfur_spike").is_some());
    // ids shift between versions: never share a table
    assert_eq!(a.block_id("stone"), c.block_id("stone"));
    assert_ne!(a.item_registry().len(), c.item_registry().len());
}

#[test]
fn hot_lookup_is_cheap() {
    // not a benchmark, just proof the hot path is a plain indexed load on a 32-byte record
    let d = get(Ver::V26_3);
    let n = d.num_states() as u32;
    let mut acc = 0usize;
    let mut solid = 0u32;
    for i in 0..2_000_000u32 {
        let s = i.wrapping_mul(2654435761) % n;
        solid += d.state(s).flags.is_solid() as u32;
        acc += d.collision_boxes(s).len();
    }
    assert!(acc > 0 && solid > 0);
}
