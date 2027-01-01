//! Один звук контакта за взмах. Выбор материала и чередование дублей ведёт сервер.
use crate::server::item_id;
use mod_api::*;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Blade,
    Shield,
    Body,
    Metal,
    Cloth,
    Stone,
    Wood,
}

impl Sound {
    pub fn impact(self, heavy: bool) -> (f32, f32) {
        if heavy {
            return (1.05, 0.82);
        }
        match self {
            Self::Body => (0.96, 0.92),
            Self::Wood | Self::Cloth => (0.9, 0.94),
            _ => (0.9, 0.98),
        }
    }

    pub fn next(self, sets: &mut u8) -> String {
        let bit = 1 << (self as u8);
        *sets ^= bit;
        let name = match self {
            Self::Blade => "parry.blade",
            Self::Shield => "parry.shield",
            Self::Body => "hit.body",
            Self::Metal => "hit.metal",
            Self::Cloth => "hit.cloth",
            Self::Stone => "hit.stone",
            Self::Wood => "hit.wood",
        };
        format!("common:{name}.{}", if *sets & bit != 0 { "a" } else { "b" })
    }
}

fn armour(id: &str) -> Sound {
    if id.is_empty() {
        Sound::Body
    } else if ["guard_", "plate_", "iron_", "chainmail_", "golden_", "diamond_", "netherite_", "copper_"]
        .iter()
        .any(|prefix| id.split(':').next_back().unwrap_or(id).starts_with(prefix))
    {
        Sound::Metal
    } else {
        Sound::Cloth
    }
}

pub fn target(host: &dyn Host, e: EntityRef) -> Sound {
    if let Some(l) = host.living(e) {
        for slot in [EquipmentSlot::Chest, EquipmentSlot::Legs] {
            let sound = armour(&item_id(host, l.equipment(host, slot)));
            if sound != Sound::Body {
                return sound;
            }
        }
    }
    // У жителей одежда нарисована на самой модели.
    if e.tags(host).is_some_and(|tags| tags.iter().any(|s| s == "saga.guard")) {
        Sound::Metal
    } else if e.kind(host).is_some_and(|k| host.entity_type_in_tag(&k.id(host), "common:people") || k.id(host) == "common:bandit") {
        Sound::Cloth
    } else {
        Sound::Body
    }
}

fn surface(id: &str, tag: impl Fn(&str) -> bool) -> Option<Sound> {
    let name = id.split(':').next_back()?;
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    if has(&["carpet", "wool", "banner"]) || name.ends_with("_bed") {
        Some(Sound::Cloth)
    } else if has(&["iron_", "gold_block", "copper", "chain", "anvil", "netherite_block", "cauldron", "lantern", "bell"])
        && !name.ends_with("_ore")
    {
        Some(Sound::Metal)
    } else if has(&[
        "oak_",
        "spruce_",
        "acacia_",
        "cherry_",
        "mangrove_",
        "birch_",
        "jungle_",
        "bamboo_",
        "planks",
        "wood",
        "barrel",
        "chest",
        "crimson_",
        "warped_",
    ]) || tag("minecraft:mineable/axe")
    {
        Some(Sound::Wood)
    } else if has(&["stone", "brick", "deepslate", "andesite", "granite", "diorite", "obsidian"]) || tag("minecraft:mineable/pickaxe") {
        Some(Sound::Stone)
    } else {
        None
    }
}

pub fn wall(host: &dyn Host, level: LevelRef, me: EntityRef, eye: [f64; 3], reach: f32) -> Option<(Sound, [f64; 3])> {
    let dir = me.view_vector(host)?;
    let end = std::array::from_fn(|i| eye[i] + dir[i] * f64::from(reach));
    let hit = level.clip(host, eye, end, ClipBlock::Collider, ClipFluid::None)?;
    if hit.miss || hit.world_border || hit.inside {
        return None;
    }
    let block = level.block(host, hit.block)?;
    Some((surface(&block.id(host), |tag| host.block_in_tag(block, tag) == Some(true))?, hit.location))
}

pub const BACK: (&str, f32, f32) = ("minecraft:entity.player.attack.crit", 0.68, 1.18);
pub const SWEEP: &str = "minecraft:entity.player.attack.sweep";
pub fn sweep(heavy: bool) -> (f32, f32) {
    if heavy { (0.5, 0.72) } else { (0.32, 1.05) }
}

// Player.attack выдаёт второй звук у ног бьющего. Узнаём наш взмах по его
// звуку на высоте глаз. У других бойцов и у ванильных взмахов звук остаётся.
#[derive(Default)]
pub struct Swings(Vec<([f64; 3], u8)>);
pub static SWINGS: Mutex<Swings> = Mutex::new(Swings(Vec::new()));
impl Swings {
    pub fn tick(&mut self) {
        self.0.retain_mut(|(_, ticks)| {
            *ticks -= 1;
            *ticks > 0
        });
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn duplicate(&mut self, id: &str, at: [f64; 3], volume: f32, pitch: f32) -> bool {
        if (id, volume, pitch) == BACK {
            return false;
        }
        if id == SWEEP && [sweep(true), sweep(false)].contains(&(volume, pitch)) {
            self.0.push((at, 2));
        }
        matches!(id.strip_prefix("minecraft:entity.player.attack."), Some("strong" | "weak" | "crit" | "knockback" | "nodamage"))
            && self
                .0
                .iter()
                .any(|(eye, _)| (at[0] - eye[0]).abs() < 0.2 && (at[2] - eye[2]).abs() < 0.2 && (0.15..=2.1).contains(&(eye[1] - at[1])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_bit_per_material_and_per_fighter() {
        let mut a = 0;
        assert_eq!(Sound::Blade.next(&mut a), "common:parry.blade.a");
        assert_eq!(Sound::Shield.next(&mut a), "common:parry.shield.a");
        assert_eq!(Sound::Blade.next(&mut a), "common:parry.blade.b");
        assert_eq!(Sound::Blade.next(&mut 0), "common:parry.blade.a");
        assert_eq!(Sound::Blade.next(&mut a), "common:parry.blade.a");
    }
    #[test]
    fn the_material_is_at_the_contact() {
        for id in ["guard_chest", "plate_legs", "chainmail_chestplate", "iron_chestplate"] {
            assert_eq!(armour(id), Sound::Metal);
        }
        for id in ["robe_legs", "hunter_chest", "work_chest", "leather_leggings"] {
            assert_eq!(armour(id), Sound::Cloth);
        }
        assert_eq!(armour(""), Sound::Body);
        for (id, m) in [("iron_door", Sound::Metal), ("oak_stairs", Sound::Wood), ("black_wool", Sound::Cloth), ("stone", Sound::Stone)] {
            assert_eq!(surface(id, |_| false), Some(m));
        }
        assert_eq!(surface("air", |_| false), None);
    }
    #[test]
    fn only_our_swing_replaces_the_default_contact() {
        let mut s = Swings::default();
        let id = "minecraft:entity.player.attack.strong";
        let at = [0., 1.62, 0.];
        assert!(!s.duplicate(SWEEP, at, 1., 1.));
        assert!(!s.duplicate(id, [0.; 3], 1., 1.));
        assert!(!s.duplicate(SWEEP, at, 0.32, 1.05));
        assert!(s.duplicate(id, [0.; 3], 1., 1.));
        assert!(!s.duplicate(BACK.0, [0.; 3], BACK.1, BACK.2));
        assert!(!s.duplicate(id, [1., 0., 0.], 1., 1.));
        assert!(!s.duplicate("minecraft:entity.player.hurt", [0.; 3], 1., 1.));
        s.tick();
        s.tick();
        assert!(!s.duplicate(id, [0.; 3], 1., 1.));
    }
}
