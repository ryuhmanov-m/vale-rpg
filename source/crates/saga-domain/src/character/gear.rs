//! Чистые правила снаряжения, кузнечной подгонки, масел, сетов и боевого контрудара.

use crate::character::skills::{block_riposte_mult_for, stealth_notice_mult_for};
use saga_ids::locale::tr;
use serde::{Deserialize, Serialize};

/// Тип активного масла / настойки на оружии или стрелах.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Oil {
    Swamp,
    Pitch,
    Silver,
}

impl Oil {
    pub fn from_item(id: &str) -> Option<Self> {
        match id {
            "common:oil_swamp" => Some(Self::Swamp),
            "common:oil_pitch" => Some(Self::Pitch),
            "common:oil_silver" => Some(Self::Silver),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Swamp => tr("Болотный яд", "Swamp Venom"),
            Self::Pitch => tr("Огненная смола", "Fire Pitch"),
            Self::Silver => tr("Серебряная мазь", "Silver Salve"),
        }
    }
}

/// Активное масло на клинке / стрелах с оставшимися ударами и сроком действия.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveOil {
    pub kind: Oil,
    pub hits: u8,
    pub until: u64,
}

/// Раздельное хранение кузнечной подгонки: баланс (`light` | `heavy`) и серебрение (`silver`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Temper {
    pub balance: String,
    pub silver: bool,
}

impl Temper {
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if !self.balance.is_empty() {
            parts.push(temper_label(&self.balance));
        }
        if self.silver {
            parts.push(temper_label("silver"));
        }
        parts.join(" · ")
    }
}

pub fn temper_label(kind: &str) -> &'static str {
    match kind {
        "light" => tr("Облегчённый", "Lightened"),
        "heavy" => tr("Утяжелённый", "Weighted"),
        "silver" => tr("Посеребрённый", "Silvered"),
        _ => "",
    }
}

/// Число ударов и длительность в тиках при нанесении масла с учётом «Разума» и вехи алхимии 25.
pub fn oil_application_stats(intellect_alchemy_mult: f64, has_alchemy_25: bool) -> (u8, u64) {
    let milestone_hits: u8 = if has_alchemy_25 { 2 } else { 0 };
    let hits = ((12.0 * intellect_alchemy_mult).round().clamp(12.0, 40.0) as u8).saturating_add(milestone_hits);
    let dur_ticks = (3600.0 * intellect_alchemy_mult).round().max(0.0) as u64;
    (hits, dur_ticks)
}

/// Снимает 1 заряд активного масла, если оно ещё не истекло.
pub fn consume_oil_hit(oil: &mut Option<ActiveOil>, now: u64) -> Option<Oil> {
    let active = oil.as_mut()?;
    if now > active.until || active.hits == 0 {
        *oil = None;
        return None;
    }
    let kind = active.kind;
    active.hits -= 1;
    if active.hits == 0 {
        *oil = None;
    }
    Some(kind)
}

/// Расчёт эффекта «Жара клинка» (ближний бой или стрела):
/// тратит 1 заряд, возвращает `(доп_урон, тики_огня, подпись, срыв_регена_тролля)`.
pub fn consume_fire_blade_charge(charges: &mut u8, kind: &str) -> Option<(f32, i32, &'static str, bool)> {
    if *charges == 0 {
        return None;
    }
    *charges -= 1;
    let troll = kind == "common:swamp_troll";
    let msg = if troll {
        tr("Огонь сбил регенерацию тролля!", "Fire stopped the troll's healing!")
    } else {
        tr("Жар клинка!", "Blade Heat!")
    };
    Some((2.5, 80, msg, troll))
}

/// Дополнительный урон контрудара после удачного парирования.
/// Любое оружие ближнего боя: +25% × `block_riposte_mult`; «Клинок дозорного»: +45% × `block_riposte_mult`.
pub fn riposte_bonus(base_damage: f64, is_warden: bool, block_level: f64) -> f64 {
    let pct = if is_warden { 0.45 } else { 0.25 };
    base_damage * pct * block_riposte_mult_for(block_level)
}

/// Множитель эффективного натяга лука: навык `archery` (до +28% к 75 ур.) + «Остриё ветра» (+20%) + «Ветреная тетива» (+50%).
pub fn bow_draw_mult(archery_lvl: f64, wind_edge: bool, wind_bow: bool) -> f64 {
    let arch = (archery_lvl.max(0.0) / 75.0).min(1.0) * 0.28;
    1.0 + arch + if wind_edge { 0.20 } else { 0.0 } + if wind_bow { 0.50 } else { 0.0 }
}

/// Множитель скорости полёта стрелы: навык `archery` (до +18% к 75 ур.) + «Остриё ветра» (+30%) + «Ветреная тетива» (+25%).
pub fn bow_speed_mult(archery_lvl: f64, wind_edge: bool, wind_bow: bool) -> f64 {
    let arch = (archery_lvl.max(0.0) / 75.0).min(1.0) * 0.18;
    1.0 + arch + if wind_edge { 0.30 } else { 0.0 } + if wind_bow { 0.25 } else { 0.0 }
}

/// Множитель урона лука от типа оружия («Длинный лук») и полного комплекта охотника (4/4).
pub fn bow_damage_gear_mult(main_weapon_id: &str, hunter_full: bool) -> f64 {
    let longbow = if main_weapon_id == "common:bow_long" { 1.22 } else { 1.0 };
    let hunter = if hunter_full { 1.12 } else { 1.0 };
    longbow * hunter
}

/// Множитель восстановления маны от мантий мага (2+) и «Плаща болотника».
pub fn mana_gear_mult(robe_pieces: usize, wears_cloak_mire: bool, is_damp: bool) -> f64 {
    let mut mult = 1.0;
    if robe_pieces >= 2 {
        mult *= 1.35;
    }
    if wears_cloak_mire {
        mult *= if is_damp { 2.0 } else { 1.15 };
    }
    mult
}

/// Множитель дальности, с которой звери чуют героя (охотничий набор + Скрытность + веха 25).
pub fn beast_notice_mult(hunter_pieces: usize, stealth_level: f64, is_sneaking: bool) -> f64 {
    let base = if hunter_pieces >= 2 { 0.65 } else { 1.0 };
    let quiet_run = if !is_sneaking && stealth_level >= 25.0 { 0.80 } else { 1.0 };
    base * stealth_notice_mult_for(stealth_level) * quiet_run
}

/// Скрытный набор (без тяжёлых лат + кинжал или «Нож карманника») для тихих дел среди людей.
pub fn quiet_kit_mods(heavy_pieces: usize, has_pick_knife: bool, hand_is_dagger: bool) -> (f64, i32) {
    let range_mult = if heavy_pieces == 0 && (has_pick_knife || hand_is_dagger) { 0.85 } else { 1.0 };
    let sleight_bonus = i32::from(has_pick_knife);
    (range_mult, sleight_bonus)
}

pub fn is_dagger(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |p| p.1);
    name.contains("dagger") || name.contains("knife")
}

pub fn is_axe(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |p| p.1);
    name.split('_').any(|p| p == "axe")
}

pub fn is_blunt(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |p| p.1);
    name.split('_').any(|p| matches!(p, "mace" | "club" | "hammer" | "flail"))
}

/// Крупный зверь, способный пробить пассивный деревянный щит (медведь, тролль, кабан-секач).
pub fn is_heavy_beast(kind: &str) -> bool {
    let k = kind.split_once(':').map_or(kind, |p| p.1);
    matches!(k, "forest_bear" | "swamp_troll" | "boar") || k.contains("bear") || k.contains("troll") || k.contains("boar")
}

/// Является ли предмет травой / грибом для практики травничества и вехи алхимии 75.
pub fn is_herb_item(id: &str) -> bool {
    let k = id.split_once(':').map_or(id, |p| p.1);
    matches!(
        k,
        "singing_grass"
            | "river_sedge"
            | "swamp_mushroom"
            | "mirror_vine"
            | "stone_lichen"
            | "maple_leaf"
            | "brown_mushroom"
            | "red_mushroom"
            | "glow_lichen"
            | "pale_hanging_moss"
            | "sugar_cane"
    ) || k.contains("herb")
        || k.contains("lichen")
        || k.contains("mushroom")
        || k.contains("sedge")
        || k.contains("grass")
        || k.contains("vine")
}

/// Зелья, настойки, противоядия и бинты (в отличие от обычной еды вроде хлеба/говядины).
pub fn is_alchemy_drink(id: &str) -> bool {
    let k = id.split_once(':').map_or(id, |p| p.1);
    k.contains("potion") || k.contains("brew") || k.contains("elixir") || k.contains("antidote") || k.contains("bandage")
}

pub fn is_undead_or_mire(kind: &str) -> bool {
    let k = kind.split_once(':').map_or(kind, |p| p.1);
    matches!(
        k,
        "zombie"
            | "zombie_villager"
            | "husk"
            | "drowned"
            | "skeleton"
            | "stray"
            | "wither_skeleton"
            | "bogged"
            | "phantom"
            | "swamp_troll"
            | "slime_moss"
            | "fog_rat"
            | "burial_beetle"
            | "swamp_toad"
    )
}

pub fn is_armored_foe(kind: &str) -> bool {
    let k = kind.split_once(':').map_or(kind, |p| p.1);
    matches!(
        k,
        "bandit"
            | "thug"
            | "goblin_brute"
            | "goblin_chief"
            | "dung_beetle"
            | "burial_beetle"
            | "iron_golem"
            | "vindicator"
            | "pillager"
            | "guard1"
            | "guard2"
            | "renata"
            | "valter"
            | "harro"
            | "otto"
            | "herman"
            | "werner"
            | "sven"
            | "egon"
            | "lida"
            | "sigrun"
    )
}

/// Удар со спины: нападающий находится в задней полусфере цели.
pub fn from_behind(victim_yaw_deg: f64, victim_pos: [f64; 3], attacker_pos: [f64; 3]) -> bool {
    let dx = attacker_pos[0] - victim_pos[0];
    let dz = attacker_pos[2] - victim_pos[2];
    let len = dx.hypot(dz);
    if len < 0.05 {
        return false;
    }
    let rad = victim_yaw_deg.to_radians();
    let (fx, fz) = (-rad.sin(), rad.cos());
    (dx * fx + dz * fz) / len < -0.25
}
