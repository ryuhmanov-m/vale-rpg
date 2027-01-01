//! Чистая таблица стихийных тегов и реакций (мороз по мокрому, вода тушит огонь,
//! огонь по маслу и болотному троллю, свет против тьмы и тьма против света).

use crate::character::gear::is_undead_or_mire;
use saga_ids::locale::tr;
use serde::{Deserialize, Serialize};

/// Стихийный тег заклинания или природной склонности цели.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ElementalTag {
    #[default]
    Neutral,
    Fire,
    Water,
    Frost,
    Air,
    Earth,
    Light,
    Shadow,
}

impl ElementalTag {
    /// Классифицирует заклинание по его идентификатору и школе, заменяя разрозненные строковые проверки в движке.
    pub fn from_spell(spell_id: &str, school: &str) -> Self {
        let short = spell_id.split_once(':').map_or(spell_id, |(_, s)| s);
        if school == "frost" || short.contains("frost") || short.contains("ice") || short.contains("cold") {
            return Self::Frost;
        }
        if school == "fire" || short.contains("fire") || short.contains("flame") || short.contains("burn") || short.contains("ember") {
            return Self::Fire;
        }
        match school {
            "water" => Self::Water,
            "light" => Self::Light,
            "dark" | "shadow" => Self::Shadow,
            "air" => Self::Air,
            "earth" => Self::Earth,
            _ => Self::Neutral,
        }
    }
}

/// Состояние цели в момент стихийного воздействия.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementalTarget {
    pub is_wet: bool,
    pub is_oiled: bool,
    pub is_regenerating_troll: bool,
    pub is_undead_or_mire: bool,
    pub affinity: ElementalTag,
}

impl ElementalTarget {
    /// Определяет стихийный профиль существа по его ID и текущим флагам состояния.
    pub fn from_entity_kind(kind: &str, is_wet: bool, is_oiled: bool) -> Self {
        let short = kind.split_once(':').map_or(kind, |(_, s)| s);
        let is_regenerating_troll = short == "swamp_troll" || short.contains("swamp_troll");
        let undead = is_undead_or_mire(kind);
        Self {
            is_wet,
            is_oiled,
            is_regenerating_troll,
            is_undead_or_mire: undead,
            affinity: if undead { ElementalTag::Shadow } else { ElementalTag::Neutral },
        }
    }
}

/// Вид сработавшей стихийной синергии.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReactionKind {
    #[default]
    None,
    /// Мороз по мокрой цели: +35% урона, замедление и снежинки.
    ShatterFreeze,
    /// Вода намочила цель и потушила огонь вокруг.
    Douse,
    /// Огонь по промасленной цели: вспышка +30% урона и поджог.
    OilFlare,
    /// Огонь по болотному троллю: срыв регенерации.
    CauterizeTroll,
    /// Свет по тьме или нежити: +25% очищающего урона.
    PurifyShadow,
    /// Тьма по светлой цели: +20% искажения.
    EclipseLight,
}

/// Итоговое описание последствий стихийной реакции для исполнения движком.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElementalReaction {
    pub kind: ReactionKind,
    pub damage_mult: f64,
    pub wet_ticks: Option<u64>,
    pub douse_fire: bool,
    pub ignite_ticks: Option<i32>,
    pub slowness: Option<(u32, u32)>,
    pub clear_regeneration: bool,
    pub particle: Option<&'static str>,
    pub action_bar: Option<(&'static str, &'static str)>,
}

impl ElementalReaction {
    pub const NONE: Self = Self {
        kind: ReactionKind::None,
        damage_mult: 1.0,
        wet_ticks: None,
        douse_fire: false,
        ignite_ticks: None,
        slowness: None,
        clear_regeneration: false,
        particle: None,
        action_bar: None,
    };
}

/// Чистая таблица стихийных взаимодействий между тегом воздействия и состоянием цели.
pub fn evaluate_synergy(attack: ElementalTag, target: ElementalTarget) -> ElementalReaction {
    match attack {
        ElementalTag::Frost if target.is_wet => ElementalReaction {
            kind: ReactionKind::ShatterFreeze,
            damage_mult: 1.35,
            slowness: Some((4, 1)),
            particle: Some("minecraft:snowflake"),
            action_bar: Some((tr("Лёд по воде! (+35%)", "Water freezes! (+35%)"), "#8cd0f0")),
            ..ElementalReaction::NONE
        },
        ElementalTag::Water => {
            ElementalReaction { kind: ReactionKind::Douse, wet_ticks: Some(200), douse_fire: true, ..ElementalReaction::NONE }
        }
        ElementalTag::Fire if target.is_oiled && target.is_regenerating_troll => ElementalReaction {
            kind: ReactionKind::OilFlare,
            damage_mult: 1.30,
            ignite_ticks: Some(100),
            clear_regeneration: true,
            particle: Some("minecraft:flame"),
            action_bar: Some((tr("Огонь сбил регенерацию тролля!", "Fire stopped the troll's healing!"), "#e8c872")),
            ..ElementalReaction::NONE
        },
        ElementalTag::Fire if target.is_regenerating_troll => ElementalReaction {
            kind: ReactionKind::CauterizeTroll,
            clear_regeneration: true,
            action_bar: Some((tr("Огонь сбил регенерацию тролля!", "Fire stopped the troll's healing!"), "#e8c872")),
            ..ElementalReaction::NONE
        },
        ElementalTag::Fire if target.is_oiled => ElementalReaction {
            kind: ReactionKind::OilFlare,
            damage_mult: 1.30,
            ignite_ticks: Some(100),
            particle: Some("minecraft:flame"),
            action_bar: Some((tr("Масло вспыхнуло! (+30%)", "Oil ignites! (+30%)"), "#f08030")),
            ..ElementalReaction::NONE
        },
        ElementalTag::Light if target.affinity == ElementalTag::Shadow || target.is_undead_or_mire => ElementalReaction {
            kind: ReactionKind::PurifyShadow,
            damage_mult: 1.25,
            particle: Some("minecraft:end_rod"),
            action_bar: Some((tr("Свет обжигает тьму! (+25%)", "Light burns the darkness! (+25%)"), "#f8e080")),
            ..ElementalReaction::NONE
        },
        ElementalTag::Shadow if target.affinity == ElementalTag::Light => ElementalReaction {
            kind: ReactionKind::EclipseLight,
            damage_mult: 1.20,
            particle: Some("minecraft:sculk_charge_pop"),
            action_bar: Some((tr("Тьма гасит свет! (+20%)", "Darkness snuffs out the light! (+20%)"), "#a070d0")),
            ..ElementalReaction::NONE
        },
        _ => ElementalReaction::NONE,
    }
}
