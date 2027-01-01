//! Типизированная точка расширения для иннатов (врождённых/природных свойств) героя.
//! Позволяет новым иннатам модифицировать `BodyModifiers`, `SpellOdds`, запас маны и отдачу
//! долга крови без правок игрового движка.

use crate::character::BodyModifiers;
use crate::magic::SpellOdds;
use saga_content::rules::Rules;
use serde::{Deserialize, Serialize};

/// Атомарный эффект инната на чистую доменную модель персонажа и магии.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum InnateEffect {
    /// Аддитивная поправка к атрибуту тела (`minecraft:max_health`, `minecraft:armor`, `minecraft:movement_speed` и т.д.).
    BodyAttributeDelta { attribute: String, delta: f64 },
    /// Поправка к множителям урона и скорости оружия (в тысячных, например `+50` = +5%).
    WeaponSkillDelta { damage_permille: i32, speed_permille: i32 },
    /// Влияние инната на параметры сотворения чар (для конкретной школы или для всех школ при `school: None`).
    SpellAffinity { school: Option<String>, cost_mult: f64, power_mult: f64, difficulty_delta: f64, chance_bonus: f64 },
    /// Постоянная прибавка к максимальной мане.
    ManaMaxBonus(f64),
    /// Множитель урона по здоровью от долга крови (например, `0.5` — вдвое мягче).
    StrainDamageMult(f64),
}

/// Описание одного инната персонажа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InnateSpec {
    pub id: String,
    pub name: String,
    pub effects: Vec<InnateEffect>,
}

/// Политика активных иннатов персонажа. По умолчанию пустая — поведение игры не меняется.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InnatePolicy {
    pub active: Vec<InnateSpec>,
}

impl InnatePolicy {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn with_innate(mut self, spec: InnateSpec) -> Self {
        self.active.push(spec);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub fn effects(&self) -> impl Iterator<Item = &InnateEffect> {
        self.active.iter().flat_map(|spec| spec.effects.iter())
    }

    /// Применяет все телесные эффекты активных иннатов к `BodyModifiers`.
    pub fn apply_to_body(&self, body: &mut BodyModifiers) {
        for effect in self.effects() {
            match effect {
                InnateEffect::BodyAttributeDelta { attribute, delta } => {
                    *body.attributes.entry(attribute.clone()).or_default() += *delta;
                }
                InnateEffect::WeaponSkillDelta { damage_permille, speed_permille } => {
                    body.skill_damage = body.skill_damage.saturating_add(*damage_permille);
                    body.skill_speed = body.skill_speed.saturating_add(*speed_permille);
                }
                _ => {}
            }
        }
    }

    /// Применяет все магические эффекты активных иннатов к `SpellOdds`.
    pub fn apply_to_spell_odds(&self, school: &str, rules: &Rules, base_mana: f64, mastery: f64, odds: &mut SpellOdds) {
        let mut touched = false;
        let mut extra_chance = 0.0;
        for effect in self.effects() {
            if let InnateEffect::SpellAffinity { school: target, cost_mult, power_mult, difficulty_delta, chance_bonus } = effect
                && target.as_deref().is_none_or(|s| s == school)
            {
                touched = true;
                odds.factor = (odds.factor * cost_mult).max(0.05);
                odds.power = (odds.power * power_mult).max(0.0);
                odds.difficulty += *difficulty_delta;
                extra_chance += *chance_bonus;
            }
        }
        if touched {
            let base_chance = rules.chance(mastery, odds.difficulty);
            // Если иннат снизил сложность или дал прямой бонус к шансу, пересчитываем итоговый шанс и цену.
            odds.chance = if base_chance > 0.0 || extra_chance > 0.0 { (base_chance + extra_chance).clamp(0.0, 1.0) } else { 0.0 };
            odds.cost = rules.cost(base_mana, mastery, odds.difficulty, odds.factor);
        }
    }

    /// Суммарная прибавка к максимальному запасу маны от активных иннатов.
    pub fn mana_max_bonus(&self) -> f64 {
        self.effects()
            .filter_map(|e| match e {
                InnateEffect::ManaMaxBonus(v) => Some(*v),
                _ => None,
            })
            .sum()
    }

    /// Совокупный множитель урона от долга крови (`1.0`, если подходящих иннатов нет).
    pub fn strain_damage_mult(&self) -> f64 {
        self.effects()
            .filter_map(|e| match e {
                InnateEffect::StrainDamageMult(m) => Some((*m).max(0.0)),
                _ => None,
            })
            .fold(1.0, |acc, m| acc * m)
    }
}
