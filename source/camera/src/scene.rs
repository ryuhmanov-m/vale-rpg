//! Что из блоков вокруг мешает камере. Стены, пол, закрытые двери и окна — да; трава, ограды,
//! фонари, открытые двери — нет; листва — отдельно, она мягкая.
use crate::rig::{Box6, Boxes, V3};
use crate::tune::WATER_GAP;
use mod_api::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub enum Matter {
    Nothing,
    Leaves,
    Wall,
}

struct Block {
    seen: u32,
    matter: Matter,
    boxes: Vec<[f64; 6]>,
}

/// Память о блоках: снаружи не чаще раза в полсекунды спрашиваем про каждый.
#[derive(Default)]
pub struct Scene {
    blocks: HashMap<[i32; 3], Block>,
    tick: u32,
    bounds: Option<([i32; 3], [i32; 3])>,
}

/// С какого размера памяти забывать старое, по скольку за такт и когда забывать скорее.
const TRIM_FROM: usize = 8000;
const TRIM_STEP: usize = 256;
const TRIM_HARD: usize = 16000;

const THIN: &[&str] = &[
    "fence",
    "chain",
    "lantern",
    "torch",
    "ladder",
    "vine",
    "sign",
    "banner",
    "button",
    "lever",
    "potted",
    "flower_pot",
    "candle",
    "_rod",
    "bamboo",
    "sapling",
    "scaffolding",
    "cobweb",
    "bell",
    "head",
    "skull",
    "campfire",
    "carpet",
    "rail",
    "pressure_plate",
    "iron_bars",
    "azalea",
    "dripstone",
    "dripleaf",
    "coral",
    "cactus",
    "sugar_cane",
    "cocoa",
];

pub fn matter(name: &str, open: bool) -> Matter {
    let name = name.split_once(':').map_or(name, |n| n.1);
    if name.contains("leaves") || name.contains("mushroom_block") || name == "mushroom_stem" {
        Matter::Leaves
    } else if (open && name.ends_with("door")) || THIN.iter().any(|t| name.contains(t)) {
        Matter::Nothing
    } else {
        Matter::Wall
    }
}

/// Смотрим именно под объективом: за плечом уже может быть берег.
/// Высота жидкости дана от дна блока, в полном столбе ищем верхнюю ячейку.
fn surface(eye: V3, camera: V3, water: impl Fn([i32; 3]) -> Option<f64>) -> Option<f64> {
    if camera[1] >= eye[1] + WATER_GAP {
        return None;
    }
    let mut at = camera.map(|v| v.floor() as i32);
    let mut height = match water(at) {
        Some(height) => height,
        None if camera[1] - f64::from(at[1]) < WATER_GAP => {
            at[1] -= 1;
            water(at)?
        }
        None => return None,
    };
    let head = eye.map(|v| v.floor() as i32);
    if water(head).is_some_and(|h| f64::from(head[1]) + h > eye[1]) {
        return None;
    }
    while height >= 1. && at[1] < head[1] {
        at[1] += 1;
        height = water(at)?;
    }
    let top = f64::from(at[1]) + height;
    (top <= eye[1] && top + WATER_GAP > camera[1]).then_some(top)
}

pub fn water_surface(host: &dyn ClientHost, level: LevelRef, eye: V3, camera: V3) -> Option<f64> {
    surface(eye, camera, |at| {
        let fluid = level.fluid_state(host, at)?;
        if fluid.is_empty() || !matches!(fluid.fluid.id(host).as_str(), "minecraft:water" | "minecraft:flowing_water") {
            return None;
        }
        level.fluid_height(host, at).map(f64::from)
    })
}

impl Scene {
    pub fn tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.bounds = None;
        self.trim();
    }

    /// Забываем понемногу и только давно не нужное. Прежняя полная очистка на бегу заставляла
    /// в одном кадре заново спрашивать игру про все блоки вокруг, и кадр зависал вместе с мышью.
    fn trim(&mut self) {
        let len = self.blocks.len();
        if len <= TRIM_FROM {
            return;
        }
        // Стены для `wall` живут до 76 тактов; при переполнении берём и посвежее.
        let stale = if len > TRIM_HARD { 24 } else { 100 };
        let (tick, mut left) = (self.tick, TRIM_STEP);
        self.blocks.retain(|_, b| {
            if left > 0 && tick.wrapping_sub(b.seen) > stale {
                left -= 1;
                return false;
            }
            true
        });
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    #[cfg(test)]
    fn remember(&mut self, at: [i32; 3], seen: u32) {
        self.blocks.insert(at, Block { seen, matter: Matter::Nothing, boxes: Vec::new() });
    }

    pub fn forget(&mut self) {
        self.bounds = None;
        self.blocks.clear();
    }

    fn block(&mut self, host: &dyn ClientHost, level: LevelRef, at: [i32; 3]) -> &Block {
        // Срок у соседей разный, чтобы не перечитывать всё в одном кадре.
        let life = 8 + ((at[0] * 7 + at[1] * 13 + at[2] * 5) & 7) as u32;
        let tick = self.tick;
        let old = self.blocks.get(&at).is_none_or(|b| tick.wrapping_sub(b.seen) > life);
        if old {
            let boxes = host.block_collision(at);
            let matter = if boxes.is_empty() {
                Matter::Nothing
            } else {
                let name = level.block(host, at).map(|b| b.id(host).to_string()).unwrap_or_default();
                let open = name.ends_with("door") && level.block_property(host, at, "open").as_deref() == Some("true");
                matter(&name, open)
            };
            self.blocks.insert(at, Block { seen: tick, matter, boxes });
        }
        &self.blocks[&at]
    }

    /// Стена ли это. Крыши и стены вокруг меняются редко: спрашиваем про каждый блок раз в три секунды.
    pub fn wall(&mut self, host: &dyn ClientHost, level: LevelRef, at: [i32; 3]) -> bool {
        let spread = ((at[0] * 7 + at[1] * 13 + at[2] * 5) & 31) as u32;
        if let Some(b) = self.blocks.get(&at)
            && self.tick.wrapping_sub(b.seen) < 45 + spread
        {
            return b.matter == Matter::Wall;
        }
        self.block(host, level, at).matter == Matter::Wall
    }

    /// Стены и листва в коробке `from`–`to`.
    pub fn boxes(&mut self, host: &dyn ClientHost, level: LevelRef, from: [f64; 3], to: [f64; 3], out: &mut Boxes) {
        let (lo, hi) = (from.map(|v| v.floor() as i32), to.map(|v| v.floor() as i32));
        // До следующего такта блоки те же. При переходе через грань обновляем сразу.
        if self.bounds == Some((lo, hi)) {
            return;
        }
        self.bounds = Some((lo, hi));
        out.solid.clear();
        out.leaves.clear();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let at = [x, y, z];
                    let matter = self.block(host, level, at).matter;
                    if matter == Matter::Nothing {
                        continue;
                    }
                    let [x, y, z] = at.map(f64::from);
                    let list = if matter == Matter::Leaves { &mut out.leaves } else { &mut out.solid };
                    list.extend(
                        self.blocks[&at].boxes.iter().map(|b| -> Box6 { [b[0] + x, b[1] + y, b[2] + z, b[3] + x, b[4] + y, b[5] + z] }),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_dry_eye_keeps_the_lens_above_water() {
        let water = |[x, y, _]: [i32; 3]| match (x, y) {
            (0, -1) => Some(0.89),
            (0, ..=-2) => Some(1.),
            _ => None,
        };
        let eye = [0., 0.02, 0.];
        let top = Some(-1. + 0.89);
        assert_eq!(surface(eye, [0., -2.4, -3.], water), top);
        assert_eq!(surface(eye, [0., 0.01, -3.], water), top);
        assert_eq!(surface([0., -0.12, 0.], [0., -1.4, -3.], water), None);
        assert_eq!(surface(eye, [1., -0.7, -3.], water), None);
        assert_eq!(surface(eye, [0., 0.05, -3.], water), None);
    }

    #[test]
    fn memory_is_trimmed_bit_by_bit_and_keeps_what_is_in_use() {
        let mut s = Scene::default();
        for i in 0..9000 {
            s.remember([i, 0, 0], 0);
        }
        for i in 0..1000 {
            s.remember([i, 1, 0], 200);
        }
        s.tick = 200;
        s.tick();
        assert_eq!(s.len(), 10000 - TRIM_STEP, "не больше шага за такт, без лавины");
        for _ in 0..40 {
            s.tick();
        }
        assert!((TRIM_FROM - TRIM_STEP..=TRIM_FROM).contains(&s.len()), "{}", s.len());
        assert!((0..1000).all(|i| s.blocks.contains_key(&[i, 1, 0])), "свежее остаётся");
        // Всё свежее — не трогаем вовсе.
        let mut s = Scene::default();
        for i in 0..9000 {
            s.remember([i, 0, 0], 0);
        }
        s.tick();
        assert_eq!(s.len(), 9000);
    }

    #[test]
    fn foliage_and_thin_things_are_not_walls() {
        for thin in ["minecraft:oak_fence", "minecraft:lantern", "minecraft:ladder", "minecraft:potted_poppy"] {
            assert!(matter(thin, false) == Matter::Nothing, "{thin}");
        }
        assert!(matter("minecraft:oak_leaves", false) == Matter::Leaves);
        assert!(matter("minecraft:oak_door", true) == Matter::Nothing && matter("minecraft:oak_door", false) == Matter::Wall);
        assert!(matter("minecraft:stone", false) == Matter::Wall && matter("minecraft:glass_pane", false) == Matter::Wall);
    }
}
