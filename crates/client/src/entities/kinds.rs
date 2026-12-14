//! What the client needs to know about each entity type: which Java class implements it and
//! the per-class behaviour switches (`getInterpolation`, `isPushable`, `canBeCollidedWith`,
//! `isPickable`, who runs `pushEntities`, ...).
//!
//! The table is derived from the extracted game data (`golem::data`: every entity type with its
//! Java class and the class hierarchy), so a class test here is the same `instanceof` vanilla does.

use golem::data::{self, GameData};
use golem::version::Version;
use golem_math::Vec3;
use golem_sim::player::Dimensions;
use std::sync::OnceLock;

/// Facts dumped from the real game per version by `crates/client/golden` (`GenEntityFacts`):
/// class chain, synched data accessors, flags and dimensions/attachments per pose of a freshly
/// created entity of every type.
const FACTS: [&str; 3] = [
    include_str!("../../data/entity_facts_26.1.2.txt"),
    include_str!("../../data/entity_facts_26.2.txt"),
    include_str!("../../data/entity_facts_26.3.txt"),
];

/// `EntityDimensions` of one pose, with its attachment points (unrotated).
#[derive(Clone, Debug)]
pub struct PoseFacts {
    pub dimensions: Dimensions,
    /// `EntityAttachment.PASSENGER` points.
    pub passengers: Vec<Vec3>,
    /// `EntityAttachment.VEHICLE` point 0.
    pub vehicle: Vec3,
}

/// One synched data accessor.
#[derive(Clone, Copy, Debug)]
pub struct Accessor {
    pub owner: &'static str,
    pub field: &'static str,
    pub id: u8,
}

#[derive(Clone, Debug, Default)]
struct TypeFacts {
    classes: Vec<&'static str>,
    accessors: Vec<Accessor>,
    flags: Vec<(&'static str, &'static str)>,
    poses: Vec<Option<PoseFacts>>,
    baby_poses: Vec<Option<PoseFacts>>,
}

fn hex_f32(s: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(s, 16).unwrap_or(0))
}
fn hex_f64(s: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(s, 16).unwrap_or(0))
}
fn hex_vec3(s: &str) -> Vec3 {
    let mut it = s.split(',').map(hex_f64);
    Vec3::new(it.next().unwrap_or(0.0), it.next().unwrap_or(0.0), it.next().unwrap_or(0.0))
}

fn parse_facts(text: &'static str) -> Vec<TypeFacts> {
    let mut out: Vec<TypeFacts> = Vec::new();
    let mut cur: Option<usize> = None;
    for line in text.lines() {
        let mut w = line.split(' ');
        match w.next() {
            Some("type") => {
                let id: usize = w.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let _name = w.next();
                if out.len() <= id {
                    out.resize(id + 1, TypeFacts::default());
                }
                out[id].classes = w.filter(|c| *c != "?").collect();
                cur = Some(id);
            }
            Some("acc") => {
                let (Some(i), Some(owner), Some(field), Some(id)) = (cur, w.next(), w.next(), w.next()) else { continue };
                out[i].accessors.push(Accessor { owner, field, id: id.parse().unwrap_or(255) });
            }
            Some("flags") => {
                let Some(i) = cur else { continue };
                out[i].flags = w.filter_map(|kv| kv.split_once('=')).collect();
            }
            Some(tag @ ("pose" | "babypose")) => {
                let Some(i) = cur else { continue };
                let ord: usize = w.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let rest: Vec<&str> = w.collect();
                if poses_of(&mut out[i], tag).len() <= ord {
                    poses_of(&mut out[i], tag).resize(ord + 1, None);
                }
                if rest.len() < 6 || rest[0] == "error" {
                    continue;
                }
                let (width, height, eye) = (hex_f32(rest[0]), hex_f32(rest[1]), hex_f32(rest[2]));
                let fixed = rest[3] == "true";
                let passengers = rest[4].strip_prefix("passengers=").unwrap_or("");
                let vehicle = rest[5].strip_prefix("vehicle=").unwrap_or("");
                poses_of(&mut out[i], tag)[ord] = Some(PoseFacts {
                    dimensions: Dimensions { width, height, eye_height: eye, fixed },
                    passengers: passengers.split(';').filter(|s| !s.is_empty()).map(hex_vec3).collect(),
                    vehicle: hex_vec3(vehicle),
                });
            }
            _ => {}
        }
    }
    out
}

fn poses_of<'a>(f: &'a mut TypeFacts, tag: &str) -> &'a mut Vec<Option<PoseFacts>> {
    if tag == "babypose" { &mut f.baby_poses } else { &mut f.poses }
}

/// The Java class family an entity belongs to, as far as behaviour differs on the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The local player (lives in `golem_sim::LocalPlayer`; the store only keeps its slot).
    LocalPlayer,
    /// `RemotePlayer`.
    RemotePlayer,
    /// Any other `LivingEntity` without special client-side rules.
    Living,
    /// `ArmorStand`: not pushable, pushes nothing but minecarts.
    ArmorStand,
    /// `Bat`: neither pushes nor is pushed.
    Bat,
    /// `Parrot`: does not push players.
    Parrot,
    /// `EnderDragon`: `aiStep` is replaced wholesale, no `pushEntities`.
    EnderDragon,
    /// `Shulker`: hard collider, no interpolation of position.
    Shulker,
    /// `AbstractBoat` (boats, rafts and their chest variants).
    Boat,
    /// `AbstractMinecart`.
    Minecart,
    /// `ExperienceOrb`.
    ExperienceOrb,
    /// `FishingHook`.
    FishingHook,
    /// `Display` (block/item/text display).
    Display,
    /// `ItemEntity`.
    Item,
    /// Everything else (`Entity` subclasses with no interpolation: projectiles, falling
    /// blocks, TNT, item frames, ...).
    Other,
}

/// Per entity type facts.
#[derive(Clone, Debug)]
pub struct TypeInfo {
    pub name: &'static str,
    pub kind: Kind,
    /// `instanceof LivingEntity`
    pub living: bool,
    /// `instanceof Mob`
    pub mob: bool,
    /// `instanceof AgeableMob` (`DATA_BABY_ID`)
    pub ageable: bool,
    /// `instanceof Animal` (boat seat offset)
    pub animal: bool,
    /// `instanceof AbstractHorse`
    pub horse: bool,
    /// `EntityType.getDimensions()`
    pub dimensions: Dimensions,
    /// `EntityType.updateInterval()`
    pub update_interval: i32,
    /// Java class id (`GameData::class_name`).
    pub class: u32,
    /// `isPickable()` is constantly true for this non-living class (`Interaction`,
    /// `ShulkerBullet`, `EndCrystal`, `BlockAttachedEntity`, redirectable projectiles) or
    /// `!isRemoved()` (`FallingBlockEntity`, `PrimedTnt`).
    pub pickable_other: bool,
    /// `getPickRadius()`: 1.0 for pickable projectiles (`EntityTypeTags.REDIRECTABLE_PROJECTILE`).
    pub pick_radius: f32,
    /// Java class chain, most derived first (simple names), from the real game.
    pub classes: Vec<&'static str>,
    /// Every synched data accessor of the class chain.
    pub accessors: Vec<Accessor>,
    /// Dimensions and attachments per `Pose` ordinal of a default-state entity.
    pub poses: Vec<Option<PoseFacts>>,
    /// The same for the baby variant (`setBaby(true)`), where the class has one.
    pub baby_poses: Vec<Option<PoseFacts>>,
    /// `isAttackable()` of a default-state entity.
    pub attackable: bool,
    /// `canSprint()`
    pub can_sprint: bool,
    /// `getInterpolation().interpolationSteps` of a fresh entity (`None`: no handler).
    pub interp: Option<i32>,
    /// 26.3: the handler is a `SteppedInterpolationHandler` (living entities).
    pub interp_stepped: bool,
}

impl TypeInfo {
    /// A fresh entity's interpolation handler (`None`: no handler).
    pub fn new_interpolation(&self) -> Option<super::entity::Interpolation> {
        let steps = self.interpolation_steps()?;
        Some(if self.interp_stepped { super::entity::Interpolation::new_stepped(steps) } else { super::entity::Interpolation::new(steps) })
    }

    /// `Entity.getInterpolation() != null` with its `interpolationSteps`.
    pub fn interpolation_steps(&self) -> Option<i32> {
        if !self.classes.is_empty() {
            return self.interp;
        }
        match self.kind {
            // LivingEntity: new InterpolationHandler(this) (3 steps). LocalPlayer inherits it.
            Kind::Living | Kind::RemotePlayer | Kind::LocalPlayer | Kind::ArmorStand | Kind::Bat | Kind::Parrot | Kind::EnderDragon => Some(3),
            // Shulker.getInterpolation() returns null.
            Kind::Shulker => None,
            Kind::Boat => Some(3),
            // OldMinecartBehavior: new InterpolationHandler(minecart, this::onInterpolation)
            Kind::Minecart => Some(3),
            Kind::ExperienceOrb | Kind::FishingHook => Some(3),
            // Display: new InterpolationHandler(this, 0); the length follows DATA_POS_ROT_INTERPOLATION_DURATION_ID
            Kind::Display => Some(0),
            Kind::Item | Kind::Other => None,
        }
    }

    /// `instanceof <class>` by simple class name.
    pub fn is(&self, class: &str) -> bool {
        self.classes.iter().any(|c| *c == class)
    }

    /// Id of the accessor declared as `<owner>.<field>`.
    pub fn acc(&self, owner: &str, field: &str) -> Option<u8> {
        self.accessors.iter().find(|a| a.owner == owner && a.field == field).map(|a| a.id)
    }

    /// Facts of a pose (falls back to the standing pose).
    pub fn pose(&self, pose: i32) -> Option<&PoseFacts> {
        self.poses.get(pose as usize).and_then(|p| p.as_ref()).or_else(|| self.poses.first().and_then(|p| p.as_ref()))
    }

    /// Facts of a pose of the baby variant.
    pub fn baby_pose(&self, pose: i32) -> Option<&PoseFacts> {
        self.baby_poses.get(pose as usize).and_then(|p| p.as_ref()).or_else(|| self.baby_poses.first().and_then(|p| p.as_ref()))
    }
}

pub struct Types {
    pub infos: Vec<TypeInfo>,
    pub player: u32,
}

impl Types {
    fn build(d: &'static GameData, facts_text: &'static str) -> Types {
        let mut facts = parse_facts(facts_text);
        let class = |name: &str| d.class_id(name);
        let is_a = |c: u32, anc: Option<u32>| anc.map(|a| d.class_extends(c, a)).unwrap_or(false);
        let living = class("LivingEntity");
        let mob = class("Mob");
        let ageable = class("AgeableMob");
        let animal = class("Animal");
        let horse = class("AbstractHorse");
        let kinds: [(Option<u32>, Kind); 12] = [
            (class("Player"), Kind::RemotePlayer),
            (class("ArmorStand"), Kind::ArmorStand),
            (class("Bat"), Kind::Bat),
            (class("Parrot"), Kind::Parrot),
            (class("EnderDragon"), Kind::EnderDragon),
            (class("Shulker"), Kind::Shulker),
            (class("AbstractBoat"), Kind::Boat),
            (class("AbstractMinecart"), Kind::Minecart),
            (class("ExperienceOrb"), Kind::ExperienceOrb),
            (class("FishingHook"), Kind::FishingHook),
            (class("Display"), Kind::Display),
            (class("ItemEntity"), Kind::Item),
        ];
        let mut infos = Vec::with_capacity(d.entity_types().len());
        for t in d.entity_types() {
            let c = t.class;
            let is_living = t.is_living() || is_a(c, living);
            let mut kind = if is_living { Kind::Living } else { Kind::Other };
            for (anc, k) in kinds {
                if is_a(c, anc) {
                    kind = k;
                    break;
                }
            }
            let type_id = infos.len() as u32;
            let redirectable = is_a(c, class("Projectile")) && d.vanilla_tag_contains("entity_type", "redirectable_projectile", type_id);
            let pickable_other = redirectable
                || ["Interaction", "ShulkerBullet", "EndCrystal", "BlockAttachedEntity", "FallingBlockEntity", "PrimedTnt"].iter().any(|n| is_a(c, class(n)));
            let dimensions = if t.fixed() { Dimensions::fixed(t.width, t.height, t.eye_height) } else { Dimensions::scalable(t.width, t.height, t.eye_height) };
            let f = if (type_id as usize) < facts.len() { std::mem::take(&mut facts[type_id as usize]) } else { TypeFacts::default() };
            let flag = |k: &str| f.flags.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
            infos.push(TypeInfo {
                attackable: flag("attackable") != Some("false"),
                can_sprint: flag("canSprint") == Some("true"),
                interp: flag("interp").and_then(|s| s.strip_prefix("stepped:").unwrap_or(s).parse().ok()),
                interp_stepped: flag("interp").is_some_and(|s| s.starts_with("stepped:")),
                classes: f.classes,
                accessors: f.accessors,
                poses: f.poses,
                baby_poses: f.baby_poses,
                name: t.name,
                kind,
                living: is_living,
                mob: is_a(c, mob),
                ageable: is_a(c, ageable),
                animal: is_a(c, animal),
                horse: is_a(c, horse),
                dimensions,
                update_interval: t.update_interval as i32,
                class: c,
                pickable_other,
                pick_radius: if redirectable { 1.0 } else { 0.0 },
            });
        }
        let player = d.entity_type_id("minecraft:player").or_else(|| d.entity_type_id("player")).unwrap_or(0);
        Types { infos, player }
    }

    pub fn get(v: Version) -> &'static Types {
        static TABLES: [OnceLock<Types>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        TABLES[v.idx()].get_or_init(|| Types::build(data::get(v), FACTS[v.idx()]))
    }

    pub fn info(&self, type_id: i32) -> Option<&TypeInfo> {
        self.infos.get(usize::try_from(type_id).ok()?)
    }
}
