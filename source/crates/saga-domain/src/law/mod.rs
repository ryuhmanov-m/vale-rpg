//! Bounded Context: Правопорядок, вира, розыск, отсрочка ареста и распространение слухов.
//! Вся бизнес-логика чистая и детерминированная — без `ServerHost` и побочных эффектов.

pub mod legacy;

use crate::events::DomainEvent;
use saga_ids::{AreaId, Gold, NpcId, TICKS_PER_DAY, WorldClock};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// На сколько золотых вира тает за каждые полные игровые сутки.
pub const FINE_DECAY_PER_DAY: f64 = 10.0;

/// Вид проступка. Коды 1..=4 совпадают с исторической записью в `~crime:{area}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Offence {
    Theft = 1,
    Blow = 2,
    Killing = 3,
    Entry = 4,
}

impl Offence {
    pub const fn code(self) -> u8 {
        self as u8
    }

    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Theft),
            2 => Some(Self::Blow),
            3 => Some(Self::Killing),
            4 => Some(Self::Entry),
            _ => None,
        }
    }

    /// Базовая прибавка к вире за проступок.
    pub fn fine_amount(self) -> Gold {
        let raw = match self {
            Self::Theft => 10.0,
            Self::Entry => 15.0,
            Self::Blow => 20.0,
            Self::Killing => 60.0,
        };
        Gold::from_clamped(raw)
    }

    /// Ключ подтипа реплик слухов (`hearsay_{key}`, `refuse_{key}`).
    pub const fn rumour_key(self) -> &'static str {
        match self {
            Self::Theft => "theft",
            Self::Blow => "blow",
            Self::Killing => "killing",
            Self::Entry => "entry",
        }
    }
}

/// Стадия преследования стражей в конкретном округе.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PursuitStage {
    #[default]
    None = 0,
    Summon = 1,
    Fight = 2,
}

impl PursuitStage {
    pub fn from_legacy(value: f64) -> Self {
        if value == 1.0 {
            Self::Summon
        } else if value == 2.0 {
            Self::Fight
        } else {
            Self::None
        }
    }

    pub const fn to_legacy(self) -> Option<f64> {
        match self {
            Self::None => None,
            Self::Summon => Some(1.0),
            Self::Fight => Some(2.0),
        }
    }
}

/// Состояние правопорядка героя в одном округе.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AreaLawState {
    pub fine: Option<Gold>,
    pub fined_at: Option<WorldClock>,
    pub pursuit: PursuitStage,
    pub released: bool,
    pub warning_at: Option<WorldClock>,
    pub rumour_at: Option<WorldClock>,
    pub last_crime: Option<Offence>,
    pub witnesses: BTreeSet<NpcId>,
}

/// Итог регистрации проступка: либо первое предупреждение, либо выписанная вира.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffenceOutcome {
    Warned,
    Charged { total_fine: Gold, stage: PursuitStage },
}

impl OffenceOutcome {
    pub fn fine_amount(self) -> Gold {
        match self {
            Self::Warned => Gold::ZERO,
            Self::Charged { total_fine, .. } => total_fine,
        }
    }
}

/// Таяние виры со временем: `-10` золотых за каждые полные игровые сутки.
pub fn decay_fine(base: Gold, fined_at: WorldClock, now: WorldClock) -> Gold {
    let days = now.full_days_since(fined_at);
    Gold::from_clamped(base.amount() - days * FINE_DECAY_PER_DAY)
}

/// Детерминированная задержка слуха (3000..=24000 тиков) для конкретного жителя (FNV-1a).
pub fn rumour_delay(npc_id: &str) -> f64 {
    let h = npc_id.bytes().fold(2_166_136_261u32, |a, b| (a ^ u32::from(b)).wrapping_mul(16_777_619));
    3000.0 + f64::from(h % 21_001)
}

/// Агрегат правопорядка одного героя по всем округам мира.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JurisdictionRecord {
    pub areas: BTreeMap<AreaId, AreaLawState>,
    /// Номер игровых суток последнего послабления (отсрочки ареста): не более одного в сутки на всего героя.
    pub deferred_day: Option<u64>,
}

impl JurisdictionRecord {
    pub fn area(&self, area: &AreaId) -> Option<&AreaLawState> {
        self.areas.get(area)
    }

    pub fn pursuit_stage(&self, area: &AreaId) -> PursuitStage {
        self.areas.get(area).map_or(PursuitStage::None, |a| a.pursuit)
    }

    pub fn is_released(&self, area: &AreaId) -> bool {
        self.areas.get(area).is_some_and(|a| a.released)
    }

    pub fn last_crime(&self, area: &AreaId) -> Option<Offence> {
        self.areas.get(area).and_then(|a| a.last_crime)
    }

    /// Действующая вира в округе с учётом суточного таяния.
    pub fn effective_fine(&self, area: &AreaId, clock: WorldClock) -> Gold {
        let Some(entry) = self.areas.get(area) else {
            return Gold::ZERO;
        };
        let Some(base) = entry.fine else {
            return Gold::ZERO;
        };
        let fined_at = entry.fined_at.unwrap_or_default();
        decay_fine(base, fined_at, clock)
    }

    /// Враждебна ли стража округа: бой, либо оклик при оружии в руках и ненулевой вире.
    pub fn is_hostile_guard(&self, area: &AreaId, clock: WorldClock, holding_weapon: bool) -> bool {
        let stage = self.pursuit_stage(area);
        (stage == PursuitStage::Fight || (stage == PursuitStage::Summon && holding_weapon)) && !self.effective_fine(area, clock).is_zero()
    }

    /// Округа, в которых сейчас есть активное преследование (`Summon` или `Fight`).
    pub fn pursued_areas(&self) -> impl Iterator<Item = &AreaId> {
        self.areas.iter().filter(|(_, state)| state.pursuit != PursuitStage::None).map(|(id, _)| id)
    }

    /// Знает ли житель о проступке героя в округе (стража, прямой свидетель или уже дошёл слух).
    pub fn resident_knows_crime(&self, area: &AreaId, npc_id: &NpcId, is_guard: bool, clock: WorldClock) -> bool {
        if is_guard {
            return true;
        }
        let Some(entry) = self.areas.get(area) else {
            return true;
        };
        if entry.witnesses.contains(npc_id) {
            return true;
        }
        entry.rumour_at.is_none_or(|t| clock.ticks() >= t.ticks() + rumour_delay(npc_id.as_str()))
    }

    /// Регистрирует проступок: при первом ударе за сутки без активной виры (если не `skip_warning`)
    /// выносит предупреждение; иначе начисляет виру, обновляет розыск и добавляет свидетелей.
    pub fn record_offence(
        &mut self,
        area: &AreaId,
        clock: WorldClock,
        what: Offence,
        skip_warning: bool,
        witnesses: &[NpcId],
        events: &mut Vec<DomainEvent>,
    ) -> OffenceOutcome {
        let due = self.effective_fine(area, clock);
        if !skip_warning
            && what == Offence::Blow
            && due.is_zero()
            && self.areas.get(area).and_then(|e| e.warning_at).is_none_or(|t| clock.ticks() >= t.ticks() + TICKS_PER_DAY)
        {
            self.areas.entry(area.clone()).or_default().warning_at = Some(clock);
            events.push(DomainEvent::OffenceWarned { area: area.clone(), offence: what, clock });
            return OffenceOutcome::Warned;
        }

        if due.is_zero() {
            self.areas.remove(area);
        }

        let entry = self.areas.entry(area.clone()).or_default();
        entry.rumour_at.get_or_insert(clock);
        entry.last_crime = Some(what);

        let stage = entry.pursuit;
        let fight = !due.is_zero() && (stage == PursuitStage::Fight || (stage == PursuitStage::Summon && what != Offence::Theft));
        entry.released = false;
        entry.pursuit = if fight { PursuitStage::Fight } else { PursuitStage::Summon };

        let total_fine = Gold::from_clamped(due.amount() + what.fine_amount().amount());
        entry.fine = Some(total_fine);
        entry.fined_at = Some(clock);
        for w in witnesses {
            if !w.is_empty() {
                entry.witnesses.insert(w.clone());
            }
        }

        let new_stage = entry.pursuit;
        events.push(DomainEvent::FineCharged { area: area.clone(), offence: what, total_fine, stage: new_stage });
        OffenceOutcome::Charged { total_fine, stage: new_stage }
    }

    /// Проверяет, доступно ли разовое суточное послабление (отсрочка ареста при нехватке золота).
    pub fn can_defer(&self, area: &AreaId, clock: WorldClock, player_gold: Gold, asked: Gold) -> bool {
        self.pursuit_stage(area) == PursuitStage::Summon
            && player_gold < asked
            && self.effective_fine(area, clock) == asked
            && self.deferred_day.is_none_or(|day| day < clock.day_index())
    }

    /// Применяет отсрочку ареста: снимает текущую погоню, помечает `released` и тратит суточный лимит героя.
    pub fn defer_arrest(
        &mut self,
        area: &AreaId,
        clock: WorldClock,
        player_gold: Gold,
        asked: Gold,
        events: &mut Vec<DomainEvent>,
    ) -> bool {
        if !self.can_defer(area, clock, player_gold, asked) {
            return false;
        }
        if let Some(entry) = self.areas.get_mut(area) {
            entry.pursuit = PursuitStage::None;
            entry.released = true;
        }
        let day = clock.day_index();
        self.deferred_day = Some(day);
        events.push(DomainEvent::ArrestDeferred { area: area.clone(), day });
        true
    }

    /// Оплата полной действующей виры в округе.
    pub fn pay_fine(
        &mut self,
        area: &AreaId,
        clock: WorldClock,
        player_gold: &mut Gold,
        asked: Gold,
        events: &mut Vec<DomainEvent>,
    ) -> bool {
        let amount = self.effective_fine(area, clock);
        if amount.is_zero() || amount != asked {
            return false;
        }
        let Ok(remaining) = player_gold.checked_sub(amount) else {
            return false;
        };
        *player_gold = remaining;
        self.areas.remove(area);
        events.push(DomainEvent::FinePaid { area: area.clone(), paid: amount });
        events.push(DomainEvent::Pardoned { area: area.clone() });
        true
    }

    /// Переводит преследование в округе в стадию открытого боя (при отказе платить, побеге или прорыве ворот).
    pub fn escalate_to_fight(&mut self, area: &AreaId, events: &mut Vec<DomainEvent>) {
        let entry = self.areas.entry(area.clone()).or_default();
        entry.pursuit = PursuitStage::Fight;
        events.push(DomainEvent::PursuitEscalated { area: area.clone(), stage: PursuitStage::Fight });
    }

    /// Полное прощение / очистка долга в округе (не сбрасывает суточный лимит `deferred_day`).
    pub fn pardon(&mut self, area: &AreaId, events: &mut Vec<DomainEvent>) {
        if self.areas.remove(area).is_some() {
            events.push(DomainEvent::Pardoned { area: area.clone() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(s: &str) -> AreaId {
        AreaId::new(s)
    }

    fn npc(s: &str) -> NpcId {
        NpcId::new(s)
    }

    fn clock(t: f64) -> WorldClock {
        WorldClock::new(t).unwrap()
    }

    fn gold(g: f64) -> Gold {
        Gold::new(g).unwrap()
    }

    #[test]
    fn first_blow_warns_once_per_day_and_skip_warning_charges_immediately() {
        let mut law = JurisdictionRecord::default();
        let mut events = Vec::new();
        let v = area("vale:village");

        // Первый удар без активной виры — предупреждение.
        let r1 = law.record_offence(&v, clock(100.0), Offence::Blow, false, &[npc("vale:smith")], &mut events);
        assert_eq!(r1, OffenceOutcome::Warned);
        assert_eq!(law.effective_fine(&v, clock(100.0)), Gold::ZERO);
        assert!(matches!(events.last(), Some(DomainEvent::OffenceWarned { .. })));

        // Повторный удар в те же сутки — вира 20 и Summon.
        let r2 = law.record_offence(&v, clock(105.0), Offence::Blow, false, &[npc("vale:smith")], &mut events);
        assert_eq!(r2, OffenceOutcome::Charged { total_fine: gold(20.0), stage: PursuitStage::Summon });
        assert_eq!(law.effective_fine(&v, clock(105.0)), gold(20.0));
        assert!(law.resident_knows_crime(&v, &npc("vale:smith"), false, clock(105.0)));

        // Прощение и новые сутки: предупреждение снова работает.
        law.pardon(&v, &mut events);
        let r3 = law.record_offence(&v, clock(TICKS_PER_DAY + 200.0), Offence::Blow, false, &[], &mut events);
        assert_eq!(r3, OffenceOutcome::Warned);

        // На следующие сутки снова предупреждение, а с skip_warning — сразу вира.
        let r4 = law.record_offence(&v, clock(2.0 * TICKS_PER_DAY + 200.0), Offence::Blow, true, &[], &mut events);
        assert_eq!(r4, OffenceOutcome::Charged { total_fine: gold(20.0), stage: PursuitStage::Summon });
    }

    #[test]
    fn fine_decays_by_10_per_full_day_and_never_goes_negative() {
        let base = gold(35.0);
        let t0 = clock(500.0);
        assert_eq!(decay_fine(base, t0, clock(500.0)), gold(35.0));
        assert_eq!(decay_fine(base, t0, clock(500.0 + TICKS_PER_DAY - 1.0)), gold(35.0));
        assert_eq!(decay_fine(base, t0, clock(500.0 + TICKS_PER_DAY)), gold(25.0));
        assert_eq!(decay_fine(base, t0, clock(500.0 + 3.0 * TICKS_PER_DAY)), gold(5.0));
        assert_eq!(decay_fine(base, t0, clock(500.0 + 4.0 * TICKS_PER_DAY)), Gold::ZERO);
        // Часы в прошлом не увеличивают штраф.
        assert_eq!(decay_fine(base, t0, clock(0.0)), gold(35.0));
    }

    #[test]
    fn pursuit_escalation_rules_match_offence_severity() {
        let mut law = JurisdictionRecord::default();
        let mut events = Vec::new();
        let t = area("vale:town");

        // Кража -> Summon (10).
        let r1 = law.record_offence(&t, clock(0.0), Offence::Theft, false, &[], &mut events);
        assert_eq!(r1, OffenceOutcome::Charged { total_fine: gold(10.0), stage: PursuitStage::Summon });

        // Повторная кража во время Summon остаётся Summon (20).
        let r2 = law.record_offence(&t, clock(10.0), Offence::Theft, false, &[], &mut events);
        assert_eq!(r2, OffenceOutcome::Charged { total_fine: gold(20.0), stage: PursuitStage::Summon });

        // Убийство во время Summon эскалирует в Fight (80).
        let r3 = law.record_offence(&t, clock(20.0), Offence::Killing, false, &[], &mut events);
        assert_eq!(r3, OffenceOutcome::Charged { total_fine: gold(80.0), stage: PursuitStage::Fight });

        // Даже кража во время Fight оставляет Fight (90).
        let r4 = law.record_offence(&t, clock(30.0), Offence::Theft, false, &[], &mut events);
        assert_eq!(r4, OffenceOutcome::Charged { total_fine: gold(90.0), stage: PursuitStage::Fight });

        // Оружие в руках делает Summon враждебным, Fight враждебен всегда, при нулевой вире — нет.
        let v = area("vale:village");
        law.record_offence(&v, clock(0.0), Offence::Entry, false, &[], &mut events);
        assert!(!law.is_hostile_guard(&v, clock(0.0), false));
        assert!(law.is_hostile_guard(&v, clock(0.0), true));
        assert!(law.is_hostile_guard(&t, clock(30.0), false));
        assert!(!law.is_hostile_guard(&v, clock(2.0 * TICKS_PER_DAY), true));
    }

    #[test]
    fn defer_arrest_works_once_per_day_globally_across_areas() {
        let mut law = JurisdictionRecord::default();
        let mut events = Vec::new();
        let v = area("v");
        let t = area("t");

        law.record_offence(&v, clock(0.0), Offence::Entry, false, &[], &mut events);
        // Нельзя отложить с неверной суммой или при достаточном золоте.
        assert!(!law.defer_arrest(&v, clock(1.0), Gold::ZERO, gold(14.0), &mut events));
        assert!(!law.defer_arrest(&v, clock(1.0), gold(15.0), gold(15.0), &mut events));
        // Без золота — можно.
        assert!(law.defer_arrest(&v, clock(1.0), Gold::ZERO, gold(15.0), &mut events));
        assert_eq!(law.pursuit_stage(&v), PursuitStage::None);
        assert!(law.is_released(&v));
        assert_eq!(law.effective_fine(&v, clock(2.0)), gold(15.0));

        // Новый проступок сбрасывает released и снова вызывает стражу (Summon, не Fight, т.к. stage был None).
        let next = law.record_offence(&v, clock(3.0), Offence::Blow, false, &[], &mut events);
        assert_eq!(next, OffenceOutcome::Charged { total_fine: gold(35.0), stage: PursuitStage::Summon });
        assert!(!law.is_released(&v));
        // Повторно в тот же день отсрочка запрещена.
        assert!(!law.defer_arrest(&v, clock(4.0), Gold::ZERO, gold(35.0), &mut events));

        // Даже после прощения в `v` и нового преступления в `t` в те же сутки отсрочка запрещена.
        law.pardon(&v, &mut events);
        law.record_offence(&t, clock(5.0), Offence::Killing, false, &[], &mut events);
        assert!(!law.defer_arrest(&t, clock(TICKS_PER_DAY - 1.0), Gold::ZERO, gold(60.0), &mut events));
        // На следующие сутки — разрешена, а спустя 5 тиков штраф уже подтаял на 10.
        assert!(law.defer_arrest(&t, clock(TICKS_PER_DAY), Gold::ZERO, gold(60.0), &mut events));
        assert_eq!(law.effective_fine(&t, clock(TICKS_PER_DAY + 5.0)), gold(50.0));
    }

    #[test]
    fn pay_fine_checks_exact_amount_and_clears_debt() {
        let mut law = JurisdictionRecord::default();
        let mut events = Vec::new();
        let v = area("v");
        let mut purse = gold(40.0);

        law.record_offence(&v, clock(0.0), Offence::Blow, false, &[], &mut events);
        law.record_offence(&v, clock(2.0), Offence::Blow, false, &[], &mut events);
        assert_eq!(law.effective_fine(&v, clock(TICKS_PER_DAY + 2.0)), gold(10.0));

        // Устаревшая сумма (20 вместо 10) отклоняется.
        assert!(!law.pay_fine(&v, clock(TICKS_PER_DAY + 2.0), &mut purse, gold(20.0), &mut events));
        assert_eq!(purse, gold(40.0));

        // Точная сумма (10) списывается один раз и гасит долг.
        assert!(law.pay_fine(&v, clock(TICKS_PER_DAY + 2.0), &mut purse, gold(10.0), &mut events));
        assert_eq!(purse, gold(30.0));
        assert!(!law.pay_fine(&v, clock(TICKS_PER_DAY + 2.0), &mut purse, gold(10.0), &mut events));
        assert_eq!(law.effective_fine(&v, clock(TICKS_PER_DAY + 2.0)), Gold::ZERO);
    }

    #[test]
    fn rumours_spread_deterministically_from_witnesses_to_residents() {
        let mut law = JurisdictionRecord::default();
        let mut events = Vec::new();
        let v = area("vale:village");
        let witness = npc("vale:a");
        let other = npc("vale:b");

        law.record_offence(&v, clock(20.0), Offence::Killing, false, &[witness.clone()], &mut events);
        assert!(law.resident_knows_crime(&v, &witness, false, clock(20.0)));
        assert!(law.resident_knows_crime(&v, &other, true, clock(20.0)));
        assert_ne!(rumour_delay("vale:a"), rumour_delay("vale:b"));

        let d = rumour_delay("vale:b");
        assert!(!law.resident_knows_crime(&v, &other, false, clock(19.0 + d)));
        assert!(law.resident_knows_crime(&v, &other, false, clock(20.0 + d)));

        let mut purse = gold(100.0);
        assert!(law.pay_fine(&v, clock(21.0), &mut purse, gold(60.0), &mut events));
        assert!(law.areas.is_empty());
        assert!(law.resident_knows_crime(&v, &npc("vale:old"), false, clock(21.0)));
    }

    #[test]
    fn legacy_flags_round_trip_golden_including_namespaced_ids_and_unrelated_flags() {
        let mut legacy = BTreeMap::from([
            ("met_elder".to_string(), 1.0),
            ("~gate:vale:town".to_string(), 1.0),
            ("~deferred_day".to_string(), 2.0),
            ("~fine:vale:village".to_string(), 35.0),
            ("~fined:vale:village".to_string(), 48_120.0),
            ("~pursuit:vale:village".to_string(), 1.0),
            ("~rumour:vale:village".to_string(), 48_000.0),
            ("~crime:vale:village".to_string(), 2.0),
            ("~saw:vale:village:vale:smith".to_string(), 1.0),
            ("~saw:vale:village:vale:baker".to_string(), 1.0),
            ("~fine:vale:town".to_string(), 15.0),
            ("~fined:vale:town".to_string(), 50_000.0),
            ("~released:vale:town".to_string(), 1.0),
            ("~rumour:vale:town".to_string(), 50_000.0),
            ("~crime:vale:town".to_string(), 4.0),
            ("~warning:probe:watch".to_string(), 1200.0),
        ]);

        let snapshot = legacy.clone();
        let record = JurisdictionRecord::from_legacy_flags(&legacy);

        assert_eq!(record.deferred_day, Some(2));
        assert_eq!(record.effective_fine(&area("vale:village"), clock(48_120.0)), gold(35.0));
        assert_eq!(record.pursuit_stage(&area("vale:village")), PursuitStage::Summon);
        assert_eq!(record.last_crime(&area("vale:village")), Some(Offence::Blow));
        assert!(record.resident_knows_crime(&area("vale:village"), &npc("vale:smith"), false, clock(48_000.0)));
        assert!(record.resident_knows_crime(&area("vale:village"), &npc("vale:baker"), false, clock(48_000.0)));

        assert_eq!(record.pursuit_stage(&area("vale:town")), PursuitStage::None);
        assert!(record.is_released(&area("vale:town")));
        assert_eq!(record.last_crime(&area("vale:town")), Some(Offence::Entry));
        assert_eq!(record.area(&area("probe:watch")).unwrap().warning_at, Some(clock(1200.0)));

        // Записываем обратно и сверяем 1-в-1 с исходной картой флагов.
        record.write_legacy_flags(&mut legacy);
        assert_eq!(legacy, snapshot);

        // Помилование одного округа не трогает посторонние флаги, другие округа и `~deferred_day`.
        let mut record = record;
        let mut events = Vec::new();
        record.pardon(&area("vale:village"), &mut events);
        record.write_legacy_flags(&mut legacy);

        assert_eq!(legacy.get("met_elder"), Some(&1.0));
        assert_eq!(legacy.get("~gate:vale:town"), Some(&1.0));
        assert_eq!(legacy.get("~deferred_day"), Some(&2.0));
        assert!(!legacy.contains_key("~fine:vale:village"));
        assert!(!legacy.contains_key("~saw:vale:village:vale:smith"));
        assert_eq!(legacy.get("~fine:vale:town"), Some(&15.0));
        assert_eq!(legacy.get("~released:vale:town"), Some(&1.0));
    }
}
