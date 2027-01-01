//! Bounded Context: Персонаж — характеристики, прогрессия, слабость, сон, 13 практических навыков,
//! вехи, сеты брони, подгонка оружия и итоговые модификаторы тела (`BodyModifiers`).
//! Вся математика чистая и детерминированная, без `mod_api` и побочных эффектов.

pub mod gear;
pub mod skills;
pub mod workmanship;

use crate::magic::InnatePolicy;
use saga_content::data::Stat;
use saga_content::rules::{DAY, Rules};
use saga_ids::WorldClock;
use saga_ids::locale::{is_ru, tr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use gear::{
    ActiveOil, Oil, Temper, beast_notice_mult, bow_damage_gear_mult, bow_draw_mult, bow_speed_mult, consume_fire_blade_charge,
    consume_oil_hit, from_behind, is_alchemy_drink, is_armored_foe, is_axe, is_blunt, is_dagger, is_heavy_beast, is_herb_item,
    is_undead_or_mire, mana_gear_mult, oil_application_stats, quiet_kit_mods, riposte_bonus, temper_label,
};
pub use skills::{
    GainReport, MilestoneDef, SKILLS, SkillDef, alchemy_mult_for, archery_bonus_for, block_riposte_mult_for, bonus_text, cap_of,
    find_skill, gain_practice, grade_name, has_milestone, is_merged_legacy_skill, is_trophy_item, legacy_skill_for, lockpick_bonus_for,
    pickpocket_bonus_for, practice_value, rank_label, skill_level, skill_level_f, sorcery_cost_mult_for, sorcery_mana_bonus_for,
    stealth_backstab_mult_for, stealth_notice_mult_for, step_amount, trade_price_for, unarmed_bonus_for, unlock_from_lesson,
    weapon_damage_mult, weapon_damage_mult_for, weapon_speed_mult, weapon_speed_mult_for, weapon_style,
};

/// На двух пятых здоровья ещё бежим в полный шаг, при последней десятой
/// теряем пятую часть скорости. Герой и преследователь подчиняются одному правилу.
pub fn injury_slowdown(hp: f32, max: f32) -> u8 {
    if max <= 0. || !max.is_finite() || hp <= 0. || !hp.is_finite() {
        return 0;
    }
    ((0.4 - hp / max) * (20. / 0.3)).clamp(0., 20.).round() as u8
}

#[test]
fn injury_penalty_depends_on_remaining_fraction_not_level_or_absolute_wounds() {
    assert_eq!([100., 41., 40., 25., 10., 1.].map(|hp| injury_slowdown(hp, 100.)), [0, 0, 0, 10, 20, 20]);
    assert_eq!(injury_slowdown(7., 28.), injury_slowdown(14., 56.));
    assert_eq!(injury_slowdown(28., 28.), 0);
    assert_eq!(injury_slowdown(1., 0.), 0);
}

/// Итоговый снимок модификаторов тела героя, вычисленный чистым доменом
/// из характеристик, уровня, слабости, сетов брони, подгонки оружия, навыков и иннатов.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BodyModifiers {
    pub attributes: BTreeMap<String, f64>,
    /// Слабость в сотых долях (0..=100).
    pub wound: i32,
    /// Активно ли «Остриё ветра» (+20% к скорости атаки).
    pub wind_edge: bool,
    /// Множитель урона от практического навыка оружия (в тысячных сверх 1.0).
    pub skill_damage: i32,
    /// Множитель скорости атаки от практического навыка оружия (в тысячных сверх 1.0).
    pub skill_speed: i32,
}

/// Описание надетого снаряжения и активных состояний для расчёта `BodyModifiers`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BodyEquipment<'a> {
    /// Количество лёгких рабочих/магических вещей (`work_chest`, `robe_chest`, `robe_legs`).
    pub light_clothes_armor: usize,
    pub wears_cloak_mire: bool,
    /// Число вещей тяжёлого комплекта (`guard_` + `plate_`).
    pub heavy_set_pieces: usize,
    /// Надет ли полный комплект охотника (4/4).
    pub hunter_full: bool,
    /// Есть ли «Перстень тяжёлой руки».
    pub has_ring_ironhand: bool,
    /// ID предмета в правой руке.
    pub main_hand_id: &'a str,
    /// Баланс подгонки правой руки (`""` | `"light"` | `"heavy"`).
    pub main_balance: &'a str,
    /// ID предмета в левой руке.
    pub off_hand_id: &'a str,
    /// Является ли предмет в левой руке оружием ближнего боя.
    pub off_hand_is_melee: bool,
    /// Баланс подгонки левой руки (`""` | `"light"` | `"heavy"`).
    pub off_balance: &'a str,
    /// Активно ли заклинание «Остриё ветра».
    pub wind_edge: bool,
}

/// Выученное значение характеристики без учёта слабости.
pub fn stat_value(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>, name: &str) -> f64 {
    stats.get(name).copied().unwrap_or_else(|| stat_defs.get(name).map_or(0.0, |x| x.start))
}

/// Единицы «Разума» сверх базового значения 5.
pub fn intellect_above_base(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>) -> f64 {
    (stat_value(stat_defs, stats, "intellect") - 5.0).max(0.0)
}

/// Ускорение естественной регенерации маны от «Разума» (+4% за единицу сверх 5, до +120%).
pub fn intellect_mana_regen_mult_for(above_base: f64) -> f64 {
    1.0 + (above_base.max(0.0) * 0.04).min(1.20)
}

/// Ускорение естественной регенерации маны от «Разума».
pub fn intellect_mana_regen_mult(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>) -> f64 {
    intellect_mana_regen_mult_for(intellect_above_base(stat_defs, stats))
}

/// Усиление урона и силы чар от «Разума» (+1.5% за единицу сверх 5).
pub fn intellect_spell_power_mult_for(above_base: f64) -> f64 {
    1.0 + above_base.max(0.0) * 0.015
}

/// Усиление урона и силы чар от «Разума».
pub fn intellect_spell_power_mult(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>) -> f64 {
    intellect_spell_power_mult_for(intellect_above_base(stat_defs, stats))
}

/// Усиление зелий, бинтов и длительности/зарядов масел от «Разума» (+1.5% за единицу сверх 5).
pub fn intellect_alchemy_mult_for(above_base: f64) -> f64 {
    1.0 + above_base.max(0.0) * 0.015
}

/// Усиление зелий, бинтов и длительности/зарядов масел от «Разума».
pub fn intellect_alchemy_mult(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>) -> f64 {
    intellect_alchemy_mult_for(intellect_above_base(stat_defs, stats))
}

/// Максимальная мана героя с учётом правил, бонусов, статов, «Общего колдовства», иннатов и слабости.
pub fn mana_max_with_innates(
    stat_defs: &BTreeMap<String, Stat>,
    rules: &Rules,
    stats: &BTreeMap<String, f64>,
    practices: &BTreeMap<String, f64>,
    mana_bonus: f64,
    wound: f64,
    innates: &InnatePolicy,
) -> f64 {
    let grown: f64 = stat_defs.iter().map(|(id, x)| x.mana * stat_value(stat_defs, stats, id)).sum();
    let sorcery = sorcery_mana_bonus_for(skill_level_f(practices, "sorcery"));
    let innate_mana = innates.mana_max_bonus();
    ((rules.mana_max + mana_bonus + grown + sorcery + innate_mana) * (1.0 - wound)).max(0.0).round()
}

/// Максимальная мана героя без дополнительных иннатов.
pub fn mana_max(
    stat_defs: &BTreeMap<String, Stat>,
    rules: &Rules,
    stats: &BTreeMap<String, f64>,
    practices: &BTreeMap<String, f64>,
    mana_bonus: f64,
    wound: f64,
) -> f64 {
    mana_max_with_innates(stat_defs, rules, stats, practices, mana_bonus, wound, &InnatePolicy::empty())
}

/// Во сколько раз сильнее стрелы героя (статы + слабость + практический навык `archery`).
pub fn arrow_mult(stat_defs: &BTreeMap<String, Stat>, stats: &BTreeMap<String, f64>, practices: &BTreeMap<String, f64>, wound: f64) -> f64 {
    let part = |x: &Stat| if x.skill { 1.0 } else { 1.0 - wound };
    1.0 + stat_defs.iter().map(|(id, x)| x.arrow * stat_value(stat_defs, stats, id) * part(x)).sum::<f64>()
        + archery_bonus_for(skill_level_f(practices, "archery"))
}

/// Базовый расчёт тела героя только от уровня, характеристик и слабости.
pub fn compute_base_body(
    stat_defs: &BTreeMap<String, Stat>,
    rules: &Rules,
    level: u32,
    stats: &BTreeMap<String, f64>,
    wound: f64,
) -> BodyModifiers {
    let mut attributes = BTreeMap::from([("minecraft:max_health".to_string(), f64::from(level) * rules.health_per_level)]);
    for (id, x) in stat_defs {
        let full = stat_value(stat_defs, stats, id);
        // Умения — это знание рук, их слабость не отнимает. Здоровье режется целиком отдельно.
        let now = if x.skill { full } else { full * (1.0 - wound) };
        for (name, n) in &x.attributes {
            *attributes.entry(name.clone()).or_default() += n * if name == "minecraft:max_health" { full } else { now };
        }
        *attributes.entry("minecraft:max_health".into()).or_default() += x.health * full;
    }
    BodyModifiers { attributes, wound: (wound * 100.0).round() as i32, wind_edge: false, skill_damage: 0, skill_speed: 0 }
}

/// Полный расчёт модификаторов тела героя: статы, слабость (квантованная по сотой доле),
/// комплекты одежды/брони, кузнечная подгонка, практические навыки оружия, «Остриё ветра» и иннаты.
#[allow(clippy::too_many_arguments)]
pub fn compute_body_modifiers(
    stat_defs: &BTreeMap<String, Stat>,
    rules: &Rules,
    level: u32,
    stats: &BTreeMap<String, f64>,
    practices: &BTreeMap<String, f64>,
    wound: f64,
    equip: &BodyEquipment<'_>,
    innates: &InnatePolicy,
) -> BodyModifiers {
    // Ступенями по сотой доле: незачем менять тело каждую секунду.
    let quantized_wound = (wound * 100.0).ceil() / 100.0;
    let mut body = compute_base_body(stat_defs, rules, level, stats, quantized_wound);
    for key in ["minecraft:attack_speed", "minecraft:attack_damage", "minecraft:movement_speed", "minecraft:knockback_resistance"] {
        body.attributes.entry(key.into()).or_default();
    }
    *body.attributes.entry("minecraft:armor".into()).or_default() += equip.light_clothes_armor as f64;
    if equip.wears_cloak_mire {
        *body.attributes.entry("minecraft:armor".into()).or_default() += 3.0;
    }
    // Связка тяжёлой брони (стража или латы): 2+ — стойкость и +2 HP, полный комплект 4/4 — ещё +2 брони и +2 HP.
    if equip.heavy_set_pieces >= 2 {
        *body.attributes.entry("minecraft:knockback_resistance".into()).or_default() += 0.25;
        *body.attributes.entry("minecraft:max_health".into()).or_default() += 2.0;
    }
    if equip.heavy_set_pieces >= 4 {
        *body.attributes.entry("minecraft:armor".into()).or_default() += 2.0;
        *body.attributes.entry("minecraft:max_health".into()).or_default() += 2.0;
    }
    if equip.hunter_full {
        *body.attributes.entry("minecraft:movement_speed".into()).or_default() += 0.008;
    }
    // «Перстень тяжёлой руки»: чуть тяжелее шаг (-6% скорости), зато мощнее кулаки и тяжёлое оружие.
    if equip.has_ring_ironhand {
        *body.attributes.entry("minecraft:movement_speed".into()).or_default() -= 0.006;
    }
    // Кузнечная подгонка оружия в правой и левой руке (`light` / `heavy`).
    match equip.main_balance {
        "light" => {
            *body.attributes.entry("minecraft:attack_speed".into()).or_default() += 0.45;
            *body.attributes.entry("minecraft:attack_damage".into()).or_default() -= 0.8;
        }
        "heavy" => {
            *body.attributes.entry("minecraft:attack_speed".into()).or_default() -= 0.35;
            *body.attributes.entry("minecraft:attack_damage".into()).or_default() += 1.8;
        }
        _ => {}
    }
    if equip.off_hand_is_melee {
        match equip.off_balance {
            "light" => {
                *body.attributes.entry("minecraft:attack_speed".into()).or_default() += 0.25;
                *body.attributes.entry("minecraft:attack_damage".into()).or_default() -= 0.4;
            }
            "heavy" => {
                *body.attributes.entry("minecraft:attack_speed".into()).or_default() -= 0.15;
                *body.attributes.entry("minecraft:attack_damage".into()).or_default() += 1.0;
            }
            _ => {}
        }
    }
    // Плавная прогрессия урона и скорости атаки по навыку текущего оружия (0 → 100+).
    let style = weapon_style(equip.main_hand_id, equip.off_hand_id);
    let (skill_dmg_mult, skill_spd_mult) =
        if style == "unarmed" { (1.0, 1.0) } else { (weapon_damage_mult(practices, style), weapon_speed_mult(practices, style)) };
    body.skill_damage = ((skill_dmg_mult - 1.0) * 1000.0).round() as i32;
    body.skill_speed = ((skill_spd_mult - 1.0) * 1000.0).round() as i32;
    // Веха одноручного оружия 25: быстрее серия и отклик.
    if style == "onehand" && has_milestone(practices, "onehand", 25) {
        *body.attributes.entry("minecraft:attack_speed".into()).or_default() += 0.12;
    }
    body.wind_edge = equip.wind_edge;
    innates.apply_to_body(&mut body);
    body
}

/// Начисление опыта с расчётом нового уровня, остатка опыта и полученных очков обучения.
pub fn apply_xp_gain(rules: &Rules, level: u32, xp: f64, gain: f64) -> (u32, f64, u32, f64) {
    let (new_level, new_xp) = rules.grow(level, (xp + gain).max(0.0));
    let up = new_level.saturating_sub(level);
    let added_points = f64::from(up) * rules.points_per_level;
    (new_level, new_xp, up, added_points)
}

/// Здоровье после сна: прибавляет ровно +50% от максимума, не превышая `max`.
pub fn sleep_health_after(current: f32, max: f32) -> f32 {
    if max <= 0.0 {
        return current.max(0.0);
    }
    (current.max(0.0) + max * 0.5).min(max)
}

/// Номер игрового дня (0-based: День 1 = 0, День 4 = 3).
pub fn day_index(clock: f64) -> u64 {
    WorldClock::from_raw_lossy(clock).day_index()
}

/// Ярмарочный день: каждый 4-й день (День 4, 8, 12… т.е. `day >= 3 && day % 4 == 3`).
pub fn is_fair_day(clock: f64) -> bool {
    WorldClock::from_raw_lossy(clock).is_fair_day()
}

/// Час суток: 0 тиков — шесть утра.
pub fn hour(clock: f64) -> f64 {
    (clock.rem_euclid(DAY) / 1000.0 + 6.0) % 24.0
}

/// Читаемая подпись дня и времени суток для дневника («День 3, вечер»).
pub fn when_label(clock: f64) -> String {
    let day = day_index(clock) + 1;
    let h = hour(clock);
    let part = if (5.0..11.0).contains(&h) {
        tr("утро", "morning")
    } else if (11.0..17.0).contains(&h) {
        tr("день", "daytime")
    } else if (17.0..22.0).contains(&h) {
        tr("вечер", "evening")
    } else {
        tr("ночь", "night")
    };
    format!("{} {day}, {part}", tr("День", "Day"))
}

fn tenths(n: f64) -> String {
    let value = format!("{n:.1}");
    if is_ru() { value.replace('.', ",") } else { value }
}

/// Компактное форматирование числа для интерфейса (целое, если дробная часть < 0.05).
pub fn clean_number(n: f64) -> String {
    if n.fract().abs() < 0.05 { format!("{n:.0}") } else { tenths(n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use saga_content::data::Subject;

    #[test]
    fn skill_text_follows_language_without_changing_progress() {
        use saga_ids::locale::set_russian;
        let mut practices = BTreeMap::new();
        for russian in [false, true] {
            set_russian(russian);
            for skill in SKILLS {
                let bonus = bonus_text(skill.id, 31.0);
                let texts = [skill.name(), skill.about(), skill.teacher_hint(), &bonus];
                for text in texts.into_iter().chain(skill.milestones.iter().map(|m| m.text())) {
                    assert!(!text.trim().is_empty(), "{}", skill.id);
                    assert_eq!(text.chars().any(|c| ('А'..='я').contains(&c)), russian, "{text}");
                    assert_eq!(text.chars().any(|c| c.is_ascii_alphabetic()), !russian, "{text}");
                }
            }
            let report = gain_practice(&mut practices, &BTreeMap::new(), &mut BTreeMap::new(), &BTreeMap::new(), "archery", 1.2);
            let (name, level) = report.leveled[0];
            assert_eq!(name, if russian { "Стрельба из лука" } else { "Archery" });
            assert_eq!(level, if russian { 2 } else { 1 });
            assert_eq!(practices.len(), 1);
            assert_eq!(clean_number(2.5), if russian { "2,5" } else { "2.5" });
            assert_eq!(bonus_text("archery", 1.0), if russian { "+0,8% к урону стрелами" } else { "+0.8% arrow damage" });
        }
    }

    #[test]
    fn equipment_and_effect_labels_follow_language_without_rewriting_saved_values() {
        use crate::magic::{ElementalTag, ElementalTarget, evaluate_synergy};
        use saga_ids::locale::{finish, set_russian};

        let temper = Temper { balance: "heavy".into(), silver: true };
        let make = workmanship::variant("common:sword_guard", 2).unwrap();
        let saved = serde_json::to_string(&temper).unwrap();
        set_russian(false);
        assert_eq!(finish(make.name), "Fine edge");
        assert_eq!(temper.label(), "Weighted · Silvered");
        assert_eq!(Oil::Pitch.label(), "Fire Pitch");
        assert_eq!(when_label(2.0 * DAY + 13000.0), "Day 3, evening");
        assert_eq!(grade_name(2), "Adept");
        assert_eq!(rank_label(40), "Journeyman (threshold 40)");
        let target = ElementalTarget { is_oiled: true, ..Default::default() };
        assert_eq!(evaluate_synergy(ElementalTag::Fire, target).action_bar, Some(("Oil ignites! (+30%)", "#f08030")));
        set_russian(true);
        assert_eq!(finish(make.name), "Тонкая заточка");
        assert_eq!(temper.label(), "Утяжелённый · Посеребрённый");
        assert_eq!(serde_json::to_string(&temper).unwrap(), saved);
    }

    fn test_stats_defs() -> BTreeMap<String, Stat> {
        let mut defs = BTreeMap::new();
        for (id, name, start) in [
            ("strength", "Сила", 10.0),
            ("agility", "Ловкость", 5.0),
            ("endurance", "Выносливость", 5.0),
            ("intellect", "Разум", 5.0),
            ("perception", "Зоркость", 5.0),
            ("speech", "Речь", 5.0),
        ] {
            defs.insert(
                id.into(),
                Stat {
                    name: name.into(),
                    about: String::new(),
                    skill: false,
                    start,
                    max: 100.0,
                    attributes: if id == "strength" { BTreeMap::from([("minecraft:attack_damage".into(), 0.1)]) } else { BTreeMap::new() },
                    mana: if id == "intellect" { 2.0 } else { 0.0 },
                    health: if id == "strength" { 1.0 } else { 0.0 },
                    arrow: 0.0,
                },
            );
        }
        defs.insert(
            "sword".into(),
            Stat {
                name: "Меч".into(),
                about: String::new(),
                skill: true,
                start: 2.0,
                max: 3.0,
                attributes: BTreeMap::from([("minecraft:attack_speed".into(), 0.5)]),
                mana: 0.0,
                health: 0.0,
                arrow: 0.0,
            },
        );
        defs
    }

    #[test]
    fn weapon_damage_and_speed_curves_grow_monotonically_from_0_to_100() {
        // Инвариант: новичок на 0 ур. не убивает свинью (10 HP) сильным ударом Ржавого меча (4.75 * 1.8).
        let d0 = weapon_damage_mult_for("onehand", 0.0);
        let s0 = weapon_speed_mult_for("onehand", 0.0);
        assert!((d0 - 0.66).abs() < 1e-9);
        assert!((s0 - 0.72).abs() < 1e-9);
        assert!(4.75 * d0 * 1.8 < 10.0);
        assert!(4.75 * d0 * 1.8 * 1.4 < 10.0);

        // Безоружный стиль не получает штрафа атрибутов.
        assert_eq!(weapon_damage_mult_for("unarmed", 0.0), 1.0);
        assert_eq!(weapon_speed_mult_for("unarmed", 0.0), 1.0);

        // Строгая монотонность 0 → 100 для всех 4 боевых стилей оружия.
        for style in ["onehand", "twohand", "dual", "polearm"] {
            let mut prev_d = 0.0;
            let mut prev_s = 0.0;
            for lvl in 0..=100 {
                let d = weapon_damage_mult_for(style, f64::from(lvl));
                let sp = weapon_speed_mult_for(style, f64::from(lvl));
                assert!(d > prev_d, "{style} damage did not grow at {lvl}: {prev_d} -> {d}");
                assert!(sp > prev_s, "{style} speed did not grow at {lvl}: {prev_s} -> {sp}");
                prev_d = d;
                prev_s = sp;
            }
            assert!(weapon_damage_mult_for(style, 36.0) >= 0.99);
            assert!((weapon_speed_mult_for(style, 40.0) - 1.0).abs() < 1e-9);
            assert!(weapon_damage_mult_for(style, 100.0) >= 1.50);
            assert!((weapon_speed_mult_for(style, 100.0) - 1.15).abs() < 1e-9);
            // Потолок скорости 1.22 при сверхвысоких уровнях.
            assert!((weapon_speed_mult_for(style, 300.0) - 1.22).abs() < 1e-9);
        }
    }

    #[test]
    fn milestones_25_50_75_and_soft_caps_and_cross_training_work() {
        let defs = test_stats_defs();
        let mut practices = BTreeMap::new();
        let mut caps = BTreeMap::new();
        let mut stats = BTreeMap::new();

        // Два клинка попутно качают Одноручное оружие и каждые 5 уровней поднимают Ловкость.
        for _ in 0..80 {
            gain_practice(&mut practices, &caps, &mut stats, &defs, "dual", 0.14);
        }
        assert!(skill_level(&practices, "dual") >= 5);
        assert!(practice_value(&practices, "onehand") > 2.0);
        assert!(stat_value(&defs, &stats, "agility") >= 6.0);

        // Мягкий порог учителя (20 -> 40) замедляет практику примерно втрое до обучения.
        let mut p_capped = BTreeMap::from([("onehand".to_string(), 20.0)]);
        let mut p_taught = p_capped.clone();
        let mut caps_taught = BTreeMap::new();
        unlock_from_lesson(&mut p_taught, &mut caps_taught, &Subject::Stat("sword".into()), 1.0);
        let before_t = practice_value(&p_taught, "onehand");
        gain_practice(&mut p_capped, &caps, &mut BTreeMap::new(), &defs, "onehand", 1.0);
        gain_practice(&mut p_taught, &caps_taught, &mut BTreeMap::new(), &defs, "onehand", 1.0);
        assert!(practice_value(&p_taught, "onehand") - before_t > (practice_value(&p_capped, "onehand") - 20.0) * 2.5);

        // Без жёсткого потолка на 100+.
        practices.insert("onehand".into(), 100.0);
        caps.insert("onehand".into(), 80);
        gain_practice(&mut practices, &caps, &mut stats, &defs, "onehand", 2.0);
        assert!(practice_value(&practices, "onehand") > 100.0);

        // Вехи 25 / 50 / 75.
        practices.insert("onehand".into(), 24.9);
        assert!(!has_milestone(&practices, "onehand", 25));
        let d24 = weapon_damage_mult(&practices, "onehand");
        practices.insert("onehand".into(), 25.0);
        assert!(has_milestone(&practices, "onehand", 25));
        assert!(weapon_damage_mult(&practices, "onehand") > d24 + 0.05);

        assert!((block_riposte_mult_for(25.0) - (1.3 * 1.2)).abs() < 1e-9);
        assert!((stealth_backstab_mult_for(50.0) - 1.55).abs() < 1e-9);
        assert!(trade_price_for(25.0, 5.0, 100.0, false, "common:wolf_pelt") > trade_price_for(25.0, 5.0, 100.0, false, "minecraft:bread"));
        assert!(trade_price_for(75.0, 10.0, 100.0, true, "minecraft:bread") < trade_price_for(0.0, 5.0, 100.0, true, "minecraft:bread"));
    }

    #[test]
    fn sleep_always_adds_half_max_health_and_clamps_to_max() {
        for max in [10.0_f32, 20.0, 24.0, 32.0] {
            for cur in [0.0_f32, 2.0, max * 0.3, max * 0.6, max] {
                let after = sleep_health_after(cur, max);
                let expected = (cur + max * 0.5).min(max);
                assert!((after - expected).abs() < 1e-5, "cur={cur}, max={max}, after={after}");
                assert!(after <= max + 1e-5 && after >= cur);
            }
        }
        assert_eq!(sleep_health_after(-5.0, 20.0), 10.0);
        assert_eq!(sleep_health_after(5.0, 0.0), 5.0);
    }

    #[test]
    fn wound_weakness_and_body_modifiers_and_sets_match_rules() {
        let defs = test_stats_defs();
        let rules = Rules::default();
        let stats = BTreeMap::from([("intellect".to_string(), 15.0)]);
        let practices = BTreeMap::from([("onehand".to_string(), 25.0), ("sorcery".to_string(), 20.0)]);

        // Слабость 50%: стат режется вдвое, умение (sword) остаётся целым, здоровье режется отдельно.
        let base = compute_base_body(&defs, &rules, 3, &stats, 0.5);
        assert!((base.attributes["minecraft:attack_damage"] - 0.5).abs() < 1e-9);
        assert!((base.attributes["minecraft:attack_speed"] - 1.0).abs() < 1e-9);
        assert!((base.attributes["minecraft:max_health"] - 16.0).abs() < 1e-9);
        assert_eq!(base.wound, 50);

        // Полный расчёт с тяжёлым комплектом (4/4), лёгким мечом и вехой onehand 25.
        let equip = BodyEquipment {
            light_clothes_armor: 1,
            wears_cloak_mire: true,
            heavy_set_pieces: 4,
            hunter_full: true,
            has_ring_ironhand: true,
            main_hand_id: "common:sword_iron",
            main_balance: "light",
            off_hand_id: "",
            off_hand_is_melee: false,
            off_balance: "",
            wind_edge: true,
        };
        let full = compute_body_modifiers(&defs, &rules, 3, &stats, &practices, 0.0, &equip, &InnatePolicy::empty());
        assert_eq!(full.attributes["minecraft:armor"], 6.0); // 1 cloth + 3 cloak + 2 heavy(4)
        assert_eq!(full.attributes["minecraft:knockback_resistance"], 0.25);
        assert_eq!(full.attributes["minecraft:max_health"], 20.0); // 16 + 2 + 2
        assert!((full.attributes["minecraft:movement_speed"] - 0.002).abs() < 1e-9); // +0.008 hunter - 0.006 ironhand
        assert!((full.attributes["minecraft:attack_speed"] - 1.57).abs() < 1e-9); // 1.0 sword + 0.45 light + 0.12 milestone 25
        assert!(full.wind_edge);
        assert_eq!(full.skill_damage, ((weapon_damage_mult_for("onehand", 25.0) - 1.0) * 1000.0).round() as i32);
        assert_eq!(full.skill_speed, ((weapon_speed_mult_for("onehand", 25.0) - 1.0) * 1000.0).round() as i32);

        // Максимальная мана: 100 + 15*2 + 6(sorcery 20) = 136; при слабости 50% -> 68.
        assert_eq!(mana_max(&defs, &rules, &stats, &practices, 0.0, 0.0), 136.0);
        assert_eq!(mana_max(&defs, &rules, &stats, &practices, 0.0, 0.5), 68.0);
    }

    #[test]
    fn intellect_and_riposte_invariants() {
        let defs = test_stats_defs();
        let mut stats = BTreeMap::new();
        assert_eq!(intellect_mana_regen_mult(&defs, &stats), 1.0);
        assert_eq!(intellect_spell_power_mult(&defs, &stats), 1.0);
        assert_eq!(intellect_alchemy_mult(&defs, &stats), 1.0);

        stats.insert("intellect".into(), 15.0);
        assert!((intellect_mana_regen_mult(&defs, &stats) - 1.40).abs() < 1e-9);
        assert!((intellect_spell_power_mult(&defs, &stats) - 1.15).abs() < 1e-9);
        assert!((intellect_alchemy_mult(&defs, &stats) - 1.15).abs() < 1e-9);

        stats.insert("intellect".into(), 80.0);
        assert!((intellect_mana_regen_mult(&defs, &stats) - 2.20).abs() < 1e-9);

        // Контрудар: +25% для обычного оружия, +45% для Клинка дозорного, рост с вехой Блока 25.
        let normal = riposte_bonus(8.0, false, 0.0);
        let warden = riposte_bonus(8.0, true, 0.0);
        assert!((normal - 2.0).abs() < 1e-9);
        assert!((warden - 3.6).abs() < 1e-9);
        assert!(riposte_bonus(8.0, false, 25.0) > normal * 1.5);
    }

    #[test]
    fn gear_sets_oils_bows_and_xp_progression_hold_invariants() {
        // Инвариант луков: при archery=0 без баффов ровно 1.0, к 75 ур. +28% натяг / +18% скорость.
        assert!((bow_draw_mult(0.0, false, false) - 1.0).abs() < 1e-9);
        assert!((bow_speed_mult(0.0, false, false) - 1.0).abs() < 1e-9);
        assert!((bow_draw_mult(75.0, false, false) - 1.28).abs() < 1e-9);
        assert!((bow_speed_mult(75.0, false, false) - 1.18).abs() < 1e-9);
        assert!((bow_draw_mult(0.0, true, true) - 1.70).abs() < 1e-9);
        assert!((bow_speed_mult(0.0, true, true) - 1.55).abs() < 1e-9);

        // Регенерация маны от сета мага и Плаща болотника (сухо vs сыро).
        assert!((mana_gear_mult(0, false, false) - 1.0).abs() < 1e-9);
        assert!((mana_gear_mult(2, false, false) - 1.35).abs() < 1e-9);
        assert!((mana_gear_mult(2, true, false) - 1.35 * 1.15).abs() < 1e-9);
        assert!((mana_gear_mult(2, true, true) - 1.35 * 2.0).abs() < 1e-9);

        // Заметность для зверей и скрытный набор.
        assert!((beast_notice_mult(2, 25.0, false) - (0.65 * 0.90 * 0.80)).abs() < 1e-9);
        assert_eq!(quiet_kit_mods(0, true, false), (0.85, 1));
        assert_eq!(quiet_kit_mods(2, true, true), (1.0, 1));

        // Масла и Жар клинка: длительность, заряды и списание.
        assert_eq!(oil_application_stats(1.0, false), (12, 3600));
        assert_eq!(oil_application_stats(1.0, true), (14, 3600));
        let mut oil = Some(ActiveOil { kind: Oil::Silver, hits: 1, until: 100 });
        assert_eq!(consume_oil_hit(&mut oil, 50), Some(Oil::Silver));
        assert!(oil.is_none());

        let mut charges = 1u8;
        assert_eq!(consume_fire_blade_charge(&mut charges, "common:swamp_troll"), Some((2.5, 80, "Огонь сбил регенерацию тролля!", true)));
        assert_eq!(consume_fire_blade_charge(&mut charges, "common:grey_wolf"), None);

        // Прогрессия опыта и календарь.
        let rules = Rules::default();
        assert_eq!(apply_xp_gain(&rules, 0, 0.0, 350.0), (2, 50.0, 2, 20.0));
        assert!(!is_fair_day(0.0));
        assert!(is_fair_day(3.0 * DAY + 500.0));
        assert_eq!(when_label(2.0 * DAY + 13000.0), "День 3, вечер");
        assert_eq!(SKILLS.len(), 13);
    }
}
