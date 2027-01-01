//! Типизированные идентификаторы и базовые Value Objects вселенной Saga.
//! Не зависит от Horizon SDK и сериализуется прозрачно в прежний JSON-формат.

pub mod locale;

use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;

/// Число тиков в одних игровых сутках Minecraft / Horizon.
pub const TICKS_PER_DAY: f64 = 24_000.0;

/// Ошибка нарушения доменного инварианта в базовых типах и контекстах.
#[derive(Clone, Debug, PartialEq)]
pub enum DomainError {
    NonFiniteNumber,
    NegativeGold(f64),
    InsufficientGold { have: f64, need: f64 },
    InvalidAmount(f64),
    EmptyIdentifier(&'static str),
    InvariantViolation(&'static str),
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteNumber => write!(f, "number must be finite"),
            Self::NegativeGold(v) => write!(f, "gold cannot be negative: {v}"),
            Self::InsufficientGold { have, need } => write!(f, "insufficient gold: have {have}, need {need}"),
            Self::InvalidAmount(v) => write!(f, "invalid amount: {v}"),
            Self::EmptyIdentifier(kind) => write!(f, "{kind} identifier cannot be empty"),
            Self::InvariantViolation(msg) => write!(f, "domain invariant violated: {msg}"),
        }
    }
}

impl std::error::Error for DomainError {}

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn try_new(value: impl Into<String>) -> Result<Self, DomainError> {
                let s = value.into();
                if s.is_empty() {
                    return Err(DomainError::EmptyIdentifier(stringify!($name)));
                }
                Ok(Self(s))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }

            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }

        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                self.0 == *other
            }
        }
    };
}

string_id!(StoryId);
string_id!(ItemId);
string_id!(SpellId);
string_id!(SchoolId);
string_id!(StatId);
string_id!(SkillId);
string_id!(QuestId);
string_id!(SceneId);
string_id!(NpcId);
string_id!(AreaId);
string_id!(HospitalId);
string_id!(DenId);
string_id!(BeastId);
string_id!(SpotId);
string_id!(FlagId);

/// Идентификатор игрока (UUID в виде `u128`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub u128);

impl PlayerId {
    pub const fn new(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u128 {
        self.0
    }
}

impl From<u128> for PlayerId {
    fn from(value: u128) -> Self {
        Self(value)
    }
}

impl From<PlayerId> for u128 {
    fn from(value: PlayerId) -> Self {
        value.0
    }
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Числовой идентификатор сущности в мире (`EntityRef::id`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub u32);

impl EntityId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for EntityId {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

impl From<EntityId> for u32 {
    fn from(value: EntityId) -> Self {
        value.0
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Монотонный такт сервера (20 тактов в секунду).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GameTick(pub u64);

impl GameTick {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn saturating_add(self, ticks: u64) -> Self {
        Self(self.0.saturating_add(ticks))
    }

    pub const fn saturating_sub(self, ticks: u64) -> Self {
        Self(self.0.saturating_sub(ticks))
    }

    pub const fn elapsed_since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

impl From<u64> for GameTick {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<GameTick> for u64 {
    fn from(value: GameTick) -> Self {
        value.0
    }
}

impl fmt::Display for GameTick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Время игрового мира в тиках (0 тиков — 6:00 первого дня, сутки = 24000 тиков).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct WorldClock(f64);

impl WorldClock {
    pub fn new(ticks: f64) -> Result<Self, DomainError> {
        if !ticks.is_finite() {
            return Err(DomainError::NonFiniteNumber);
        }
        Ok(Self(if ticks == 0.0 { 0.0 } else { ticks }))
    }

    /// Для граничного слоя: неконечное значение приводится к `0.0`.
    pub fn from_raw_lossy(ticks: f64) -> Self {
        if ticks.is_finite() { Self(if ticks == 0.0 { 0.0 } else { ticks }) } else { Self(0.0) }
    }

    pub const fn ticks(self) -> f64 {
        self.0
    }

    /// Номер игрового дня (0-based: День 1 = 0, День 4 = 3).
    pub fn day_index(self) -> u64 {
        (self.0 / TICKS_PER_DAY).floor().max(0.0) as u64
    }

    /// Час суток `[0.0, 24.0)`: 0 тиков соответствуют 6:00 утра.
    pub fn hour(self) -> f64 {
        (self.0.rem_euclid(TICKS_PER_DAY) / 1000.0 + 6.0) % 24.0
    }

    /// Ярмарочный день: каждый 4-й день (День 4, 8, 12… — `day_index >= 3 && day_index % 4 == 3`).
    pub fn is_fair_day(self) -> bool {
        let day = self.day_index();
        day >= 3 && day % 4 == 3
    }

    /// Полных суток, прошедших с момента `earlier` (не меньше 0).
    pub fn full_days_since(self, earlier: Self) -> f64 {
        ((self.0 - earlier.0) / TICKS_PER_DAY).floor().max(0.0)
    }

    /// Разница в тиках с момента `earlier` (не меньше 0).
    pub fn elapsed_since(self, earlier: Self) -> f64 {
        (self.0 - earlier.0).max(0.0)
    }
}

impl TryFrom<f64> for WorldClock {
    type Error = DomainError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<WorldClock> for f64 {
    fn from(value: WorldClock) -> Self {
        value.0
    }
}

impl Eq for WorldClock {}

impl PartialOrd for WorldClock {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WorldClock {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Количество золота. Гарантированно конечное и неотрицательное (`>= 0.0`, без `NaN`/`Inf`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Gold(f64);

impl Gold {
    pub const ZERO: Self = Self(0.0);

    pub fn new(amount: f64) -> Result<Self, DomainError> {
        if !amount.is_finite() {
            return Err(DomainError::NonFiniteNumber);
        }
        if amount < 0.0 {
            return Err(DomainError::NegativeGold(amount));
        }
        Ok(Self(if amount == 0.0 { 0.0 } else { amount }))
    }

    /// Приводит произвольное `f64` к безопасному значению золота (`NaN`/`Inf`/отрицательное → `0.0`).
    pub fn from_clamped(amount: f64) -> Self {
        if !amount.is_finite() || amount <= 0.0 { Self::ZERO } else { Self(amount) }
    }

    pub const fn amount(self) -> f64 {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0.0
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, DomainError> {
        Self::new(self.0 + rhs.0)
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, DomainError> {
        if self.0 < rhs.0 {
            return Err(DomainError::InsufficientGold { have: self.0, need: rhs.0 });
        }
        Self::new((self.0 - rhs.0).max(0.0))
    }

    pub fn saturating_sub(self, rhs: Self) -> Self {
        Self::from_clamped(self.0 - rhs.0)
    }
}

impl TryFrom<f64> for Gold {
    type Error = DomainError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Gold> for f64 {
    fn from(value: Gold) -> Self {
        value.0
    }
}

impl Eq for Gold {}

impl PartialOrd for Gold {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Gold {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl fmt::Display for Gold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_string_ids_are_transparent_in_serde() {
        let ids = (
            StoryId::new("vale:main"),
            ItemId::new("common:sword_iron"),
            SpellId::new("common:fireball"),
            SchoolId::new("fire"),
            StatId::new("strength"),
            SkillId::new("sword"),
            QuestId::new("vale:bread"),
            SceneId::new("vale:intro"),
            NpcId::new("vale:smith"),
            AreaId::new("vale:village"),
            HospitalId::new("vale:village_hospital"),
            DenId::new("vale:wolf_den"),
            BeastId::new("common:grey_wolf"),
            SpotId::new("village/smithy"),
            FlagId::new("met_elder"),
        );

        assert_eq!(ids.0, "vale:main");
        assert_eq!(ids.1.as_str(), "common:sword_iron");
        assert_eq!(StoryId::try_new(""), Err(DomainError::EmptyIdentifier("StoryId")));
        assert_eq!(StoryId::try_new("vale:main").unwrap(), ids.0);

        let raw = serde_json::to_string(&ids.9).unwrap();
        assert_eq!(raw, "\"vale:village\"");
        let parsed: AreaId = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, ids.9);
    }

    #[test]
    fn numeric_ids_and_game_tick_round_trip() {
        let player = PlayerId::new(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        let entity = EntityId::new(42);
        let tick = GameTick::new(100);

        assert_eq!(serde_json::to_string(&entity).unwrap(), "42");
        assert_eq!(serde_json::from_str::<EntityId>("42").unwrap(), entity);
        assert_eq!(serde_json::from_str::<PlayerId>(&serde_json::to_string(&player).unwrap()).unwrap(), player);

        assert_eq!(tick.saturating_add(50), GameTick::new(150));
        assert_eq!(tick.saturating_sub(200), GameTick::new(0));
        assert_eq!(GameTick::new(145).elapsed_since(tick), 45);
        assert_eq!(GameTick::new(80).elapsed_since(tick), 0);
    }

    #[test]
    fn world_clock_computes_day_hour_and_fair_day() {
        let dawn = WorldClock::new(0.0).unwrap();
        assert_eq!(dawn.day_index(), 0);
        assert!((dawn.hour() - 6.0).abs() < 1e-9);
        assert!(!dawn.is_fair_day());

        let noon = WorldClock::new(6_000.0).unwrap();
        assert_eq!(noon.day_index(), 0);
        assert!((noon.hour() - 12.0).abs() < 1e-9);

        let midnight = WorldClock::new(18_000.0).unwrap();
        assert!((midnight.hour() - 0.0).abs() < 1e-9);

        let day4 = WorldClock::new(3.0 * TICKS_PER_DAY + 500.0).unwrap();
        assert_eq!(day4.day_index(), 3);
        assert!(day4.is_fair_day());
        assert_eq!(day4.full_days_since(dawn), 3.0);

        let day5 = WorldClock::new(4.0 * TICKS_PER_DAY).unwrap();
        assert!(!day5.is_fair_day());

        let day8 = WorldClock::new(7.0 * TICKS_PER_DAY).unwrap();
        assert!(day8.is_fair_day());

        assert_eq!(WorldClock::new(f64::NAN), Err(DomainError::NonFiniteNumber));
        assert_eq!(WorldClock::new(f64::INFINITY), Err(DomainError::NonFiniteNumber));
        assert_eq!(WorldClock::from_raw_lossy(f64::NAN), WorldClock::new(0.0).unwrap());
    }

    #[test]
    fn gold_enforces_non_negative_finite_invariants() {
        assert_eq!(Gold::new(0.0).unwrap(), Gold::ZERO);
        assert_eq!(Gold::new(-0.0).unwrap().amount().to_bits(), 0.0_f64.to_bits());
        assert_eq!(Gold::new(-1.0), Err(DomainError::NegativeGold(-1.0)));
        assert_eq!(Gold::new(f64::NAN), Err(DomainError::NonFiniteNumber));
        assert_eq!(Gold::new(f64::INFINITY), Err(DomainError::NonFiniteNumber));
        assert_eq!(Gold::new(f64::NEG_INFINITY), Err(DomainError::NonFiniteNumber));

        let g1 = Gold::new(40.0).unwrap();
        let g2 = Gold::new(15.0).unwrap();
        assert_eq!(g1.checked_add(g2).unwrap(), Gold::new(55.0).unwrap());
        assert_eq!(g1.checked_sub(g2).unwrap(), Gold::new(25.0).unwrap());
        assert_eq!(g2.checked_sub(g1), Err(DomainError::InsufficientGold { have: 15.0, need: 40.0 }));
        assert_eq!(g2.saturating_sub(g1), Gold::ZERO);
        assert_eq!(Gold::new(f64::MAX).unwrap().checked_add(Gold::new(f64::MAX).unwrap()), Err(DomainError::NonFiniteNumber));

        assert_eq!(Gold::from_clamped(-10.0), Gold::ZERO);
        assert_eq!(Gold::from_clamped(f64::NAN), Gold::ZERO);
        assert_eq!(Gold::from_clamped(f64::INFINITY), Gold::ZERO);
        assert_eq!(Gold::from_clamped(12.5), Gold::new(12.5).unwrap());

        assert_eq!(serde_json::to_string(&g1).unwrap(), "40.0");
        assert_eq!(serde_json::from_str::<Gold>("40.0").unwrap(), g1);
        assert!(serde_json::from_str::<Gold>("-5.0").is_err());
    }
}
