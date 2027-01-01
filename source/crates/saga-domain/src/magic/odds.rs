//! Чистые расчёты чар: `SpellOdds`, допуск к касту (`CastGate`), списание маны / долга крови,
//! усиление при перерасходе, отдача (`Backlash`), геометрия полёта и рывка.

use crate::character::{intellect_spell_power_mult_for, sorcery_cost_mult_for};
use crate::magic::InnatePolicy;
use saga_content::data::{Focus, Place, Spell};
use saga_content::rules::{Backlash, Rules};
use std::collections::HashMap;

/// Возврат маны при срабатывании «Потока темпа» (убийство или попадание по >=2 целям).
pub const TEMPO_FLOW_MANA_REFUND: f64 = 2.5;

/// Итог предварительной оценки чар: множитель стоимости, шанс, итоговая цена, сложность, мощность и место силы.
#[derive(Clone, Debug, PartialEq)]
pub struct SpellOdds {
    pub factor: f64,
    pub chance: f64,
    pub cost: f64,
    pub difficulty: f64,
    pub power: f64,
    pub place: String,
}

/// Входные параметры оценки шансов и стоимости заклинания (без обращений к `ServerHost`).
#[derive(Clone, Copy, Debug)]
pub struct OddsInput<'a> {
    pub rules: &'a Rules,
    pub spell: &'a Spell,
    pub mastery: f64,
    pub has_gift: bool,
    pub focus: Option<&'a Focus>,
    pub active_places: &'a [&'a Place],
    pub sorcery_level: f64,
    pub intellect_above_base: f64,
}

/// Чистая оценка шанса успеха, расхода маны, сложности и мощности чар
/// с учётом фокуса, дара, мест силы, «Общего колдовства», «Разума» и иннатов.
pub fn evaluate_odds(input: &OddsInput<'_>, innates: &InnatePolicy) -> SpellOdds {
    let (mut factor, mut difficulty, mut power) = (1.0, input.spell.difficulty, 1.0);
    let mut place = String::new();

    if let Some(f) = input.focus {
        let [cost, ease] = if f.school == input.spell.school { f.own } else { f.other };
        factor *= cost;
        difficulty += ease;
    }
    if input.has_gift {
        difficulty -= input.rules.gift_ease;
    }
    for p in input.active_places {
        if p.school.is_empty() || p.school == input.spell.school {
            factor *= p.cost;
            power *= p.power;
            difficulty += p.difficulty;
            if !p.text.is_empty() {
                place = p.text.clone();
            }
        }
    }
    factor *= sorcery_cost_mult_for(input.sorcery_level);
    power *= intellect_spell_power_mult_for(input.intellect_above_base);

    let mut chance = input.rules.chance(input.mastery, difficulty);
    // Веха «Общее колдовство» 50: чары реже срываются.
    let has_sorcery_50 = input.sorcery_level >= 50.0;
    if chance > 0.0 && chance < 1.0 && has_sorcery_50 {
        chance = (chance + 0.12).min(1.0);
    }

    let cost = input.rules.cost(input.spell.mana, input.mastery, difficulty, factor);
    let mut odds = SpellOdds { factor, chance, cost, difficulty, power, place };
    if !innates.is_empty() {
        innates.apply_to_spell_odds(&input.spell.school, input.rules, input.spell.mana, input.mastery, &mut odds);
        if odds.chance > 0.0 && odds.chance < 1.0 && has_sorcery_50 {
            odds.chance = (odds.chance + 0.12).min(1.0);
        }
    }
    odds
}

/// Итог расчёта оплаты чар, роста мастерства и перерасхода маны в долг крови.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastResolution {
    pub price: f64,
    pub new_mana: f64,
    pub new_strain: f64,
    pub overdrew: bool,
    pub triggered_strain: Option<f64>,
    pub new_mastery: f64,
    pub effective_power: f64,
}

/// Рассчитывает списание маны, долг крови (strain), бонус +25% к мощности при перерасходе и рост мастерства.
#[allow(clippy::too_many_arguments)]
pub fn resolve_cast_cost(
    rules: &Rules,
    odds: &SpellOdds,
    mastery: f64,
    has_gift: bool,
    current_mana: f64,
    current_strain: f64,
    success: bool,
    free: bool,
) -> CastResolution {
    let price = odds.cost * if success { 1.0 } else { rules.fail_cost };
    let gifted = if has_gift { rules.gift_lesson } else { 1.0 };
    let new_mastery = (mastery + rules.lesson(mastery, odds.difficulty, success) * gifted).min(rules.mastery_max);

    let mut new_mana = current_mana;
    let mut new_strain = current_strain;
    let mut triggered_strain = None;
    let mut overdrew = false;
    if !free {
        let short = price - current_mana;
        new_mana = (current_mana - price).max(0.0);
        if short > 0.0 {
            new_strain += short;
            triggered_strain = Some(new_strain);
            overdrew = true;
        }
    }
    // Чары, сотворённые «в долг» сверх маны (за счёт крови), наносят +25% к урону/силе.
    let effective_power = odds.power * if overdrew { 1.25 } else { 1.0 };
    CastResolution { price, new_mana, new_strain, overdrew, triggered_strain, new_mastery, effective_power }
}

/// Негативный эффект от отдачи долга крови.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BacklashEffectSpec {
    pub effect_id: &'static str,
    pub seconds: u32,
    pub amplifier: u32,
}

/// Чистое описание последствий отдачи долга крови для применения в движке.
#[derive(Clone, Debug, PartialEq)]
pub struct BacklashOutcome {
    pub tier: Backlash,
    pub damage: f32,
    pub text_key: &'static str,
    pub effects: Vec<BacklashEffectSpec>,
    pub pause_ticks: Option<u64>,
}

/// Рассчитывает расплату за долг крови с учётом вехи «Общее колдовство» 75 и иннатов.
pub fn evaluate_backlash(rules: &Rules, strain: f64, sorcery_level: f64, innates: &InnatePolicy) -> Option<BacklashOutcome> {
    let tier = rules.backlash(strain);
    if tier == Backlash::None {
        return None;
    }
    let softer = sorcery_level >= 75.0;
    let secs = |s: u32| if softer { (s / 2).max(2) } else { s };
    let dmg_mult = innates.strain_damage_mult();

    let (base_damage, text_key, effects, pause_ticks) = match tier {
        Backlash::None => return None,
        Backlash::Bleed => (
            if softer { 1.0 } else { 2.0 },
            "strain_bleed",
            vec![BacklashEffectSpec { effect_id: "weakness", seconds: secs(20), amplifier: 0 }],
            None,
        ),
        Backlash::Faint => (
            if softer { 2.0 } else { 4.0 },
            "strain_faint",
            vec![
                BacklashEffectSpec { effect_id: "blindness", seconds: secs(8), amplifier: 0 },
                BacklashEffectSpec { effect_id: "slowness", seconds: secs(8), amplifier: 4 },
                BacklashEffectSpec { effect_id: "weakness", seconds: secs(40), amplifier: 1 },
            ],
            Some(if softer { 100 } else { 160 }),
        ),
        Backlash::Death => (10_000.0, "strain_faint", Vec::new(), None),
    };
    let damage = if tier == Backlash::Death { base_damage as f32 } else { (base_damage * dmg_mult) as f32 };
    Some(BacklashOutcome { tier, damage, text_key, effects, pause_ticks })
}

/// Решение допуска к касту с учётом `own_cooldown` и `instant_cancel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastGate {
    Allowed,
    CancelAndCast,
    Blocked,
}

pub fn resolve_cast_gate(
    spell: &Spell,
    spell_id: &str,
    now: u64,
    ready_at: u64,
    own_cd: &HashMap<String, (u64, u64)>,
    chant_spell: Option<&str>,
    channeling: bool,
) -> CastGate {
    let on_cooldown = if spell.own_cooldown > 0.0 { own_cd.get(spell_id).is_some_and(|(until, _)| *until > now) } else { ready_at > now };
    if on_cooldown {
        return CastGate::Blocked;
    }
    let busy = chant_spell.is_some() || channeling;
    if !busy {
        return CastGate::Allowed;
    }
    let diff_spell = channeling || chant_spell.is_some_and(|s| s != spell_id);
    if spell.instant_cancel && diff_spell { CastGate::CancelAndCast } else { CastGate::Blocked }
}

/// Переводит секунды в игровые такты (20 тиков/с, не меньше 1).
pub fn ticks(seconds: f64) -> u64 {
    (seconds * 20.0).round().max(1.0) as u64
}

/// Пауза между обычными заклинаниями с учётом вехи «Общее колдовство» 25 (-25% паузы).
pub fn cast_pause_ticks(base_pause_seconds: f64, has_sorcery_25: bool) -> u64 {
    let mult = if has_sorcery_25 { 0.75 } else { 1.0 };
    (base_pause_seconds * mult * 20.0).round().max(1.0) as u64
}

/// Новое время окончания паузы после срабатывания «Потока темпа» (сокращает остаток вдвое).
pub fn tempo_flow_ready_at(now: u64, ready_at: u64) -> u64 {
    if ready_at > now { now + (ready_at - now) / 2 } else { ready_at }
}

/// Число зарядов «Жара клинка»: база 6 + 1 за каждые 10 «Разума» сверх 5.
pub fn fire_blade_charge_count(intellect_above_base: f64) -> u8 {
    let int_bonus = (intellect_above_base.max(0.0) / 10.0).floor() as u8;
    6u8.saturating_add(int_bonus)
}

/// Правая ладонь относительно начала луча.
pub fn palm(dir: [f64; 3]) -> [f64; 3] {
    let flat = dir[0].hypot(dir[2]).max(0.01);
    [dir[0] * 0.4 - dir[2] / flat * 0.45, dir[1] * 0.4 - 0.22, dir[2] * 0.4 + dir[0] / flat * 0.45]
}

/// Вспышка и след выходят из ладони и за пять блоков сходятся с лучом.
pub fn drift(at: [f64; 3], palm_offset: Option<[f64; 3]>, gone: f64) -> [f64; 3] {
    match palm_offset {
        Some(p) => {
            let k = (1.0 - gone / 5.0).max(0.0);
            [at[0] + p[0] * k, at[1] + p[1] * k, at[2] + p[2] * k]
        }
        None => at,
    }
}

/// Горизонтальный вектор ветрового рывка по повороту головы (`yaw_deg`) и вводу WASD (`fwd`, `strafe`).
pub fn dash_velocity(yaw_deg: f64, fwd: f32, strafe: f32) -> [f64; 3] {
    let mut f = if fwd.is_finite() { f64::from(fwd) } else { 0.0 };
    let s = if strafe.is_finite() { f64::from(strafe) } else { 0.0 };
    if f.abs() < 1e-4 && s.abs() < 1e-4 {
        f = 1.0;
    }
    let rad = yaw_deg.to_radians();
    let dx = -rad.sin() * f - rad.cos() * s;
    let dz = rad.cos() * f - rad.sin() * s;
    let len = dx.hypot(dz).max(1e-6);
    let speed = 1.15;
    [dx / len * speed, 0.24, dz / len * speed]
}

/// Возвращает `(уровень_света, длительность_в_тиках)` для огненных/светлых заклинаний, дающих вспышку света в темноте.
pub fn is_flash_spell(id: &str, school: &str) -> Option<(u8, u64)> {
    let short = id.split_once(':').map_or(id, |p| p.1);
    match short {
        "fireball" | "cinder_ring" | "circle" => Some((15, 8)),
        "ember" | "flame" | "blade_heat" => Some((13, 6)),
        "heal" | "mend" | "wisp_light" => Some((12, 6)),
        _ if school == "fire" => Some((13, 6)),
        _ if school == "light" => Some((12, 6)),
        _ => None,
    }
}
