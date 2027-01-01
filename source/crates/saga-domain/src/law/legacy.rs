//! Прозрачный кодек совместимости для старых сохранений с плоскими флагами
//! `~fine:*`, `~fined:*`, `~pursuit:*`, `~released:*`, `~warning:*`, `~rumour:*`,
//! `~crime:*`, `~saw:*:*` и `~deferred_day`.

use super::{AreaLawState, JurisdictionRecord, Offence, PursuitStage};
use saga_ids::{AreaId, Gold, NpcId, WorldClock};
use std::collections::BTreeMap;

pub const DEFERRED_DAY_KEY: &str = "~deferred_day";

const AREA_PREFIXES: &[&str] = &["~fine:", "~fined:", "~pursuit:", "~released:", "~warning:", "~rumour:", "~crime:"];

fn is_law_flag(key: &str) -> bool {
    key == DEFERRED_DAY_KEY || key.starts_with("~saw:") || AREA_PREFIXES.iter().any(|p| key.starts_with(p))
}

fn split_saw_key<'a>(rest: &'a str, known_areas: &[String]) -> Option<(&'a str, &'a str)> {
    // 1. Самое длинное совпадение с уже известным округом (корректно для имён с `:`, вроде `vale:village:vale:smith`).
    for area in known_areas {
        if let Some(npc) = rest.strip_prefix(area.as_str()).and_then(|s| s.strip_prefix(':'))
            && !npc.is_empty()
        {
            return Some((&rest[..area.len()], npc));
        }
    }
    // 2. Если округ в ключе без остальных флагов: при `mod:area:mod:npc` (3 двоеточия) делим по 2-му двоеточию.
    let colons: Vec<usize> = rest.match_indices(':').map(|(i, _)| i).collect();
    if colons.len() == 3 {
        let mid = colons[1];
        return Some((&rest[..mid], &rest[mid + 1..]));
    }
    // 3. Иначе делим по первому двоеточию (`v:a` или `area:mod:npc`).
    rest.split_once(':').filter(|(a, n)| !a.is_empty() && !n.is_empty())
}

impl JurisdictionRecord {
    /// Восстанавливает доменную модель правопорядка из плоской карты флагов `State::flags`.
    pub fn from_legacy_flags(flags: &BTreeMap<String, f64>) -> Self {
        Self::from_legacy_flags_with_areas(flags, &[])
    }

    /// То же, но с подсказкой известных округов (для точного разбора осиротевших `~saw:{area}:{npc}`).
    pub fn from_legacy_flags_with_areas(flags: &BTreeMap<String, f64>, hint_areas: &[&str]) -> Self {
        let mut record = Self::default();
        if let Some(&day) = flags.get(DEFERRED_DAY_KEY)
            && day.is_finite()
            && day >= 0.0
        {
            record.deferred_day = Some(day.floor() as u64);
        }

        // Первый проход: все флаги с однозначным суффиксом `{area}`.
        for (key, &val) in flags {
            if let Some(area) = key.strip_prefix("~fine:") {
                record.areas.entry(AreaId::new(area)).or_default().fine = Some(Gold::from_clamped(val));
            } else if let Some(area) = key.strip_prefix("~fined:") {
                record.areas.entry(AreaId::new(area)).or_default().fined_at = Some(WorldClock::from_raw_lossy(val));
            } else if let Some(area) = key.strip_prefix("~pursuit:") {
                record.areas.entry(AreaId::new(area)).or_default().pursuit = PursuitStage::from_legacy(val);
            } else if let Some(area) = key.strip_prefix("~released:") {
                if val > 0.0 {
                    record.areas.entry(AreaId::new(area)).or_default().released = true;
                }
            } else if let Some(area) = key.strip_prefix("~warning:") {
                record.areas.entry(AreaId::new(area)).or_default().warning_at = Some(WorldClock::from_raw_lossy(val));
            } else if let Some(area) = key.strip_prefix("~rumour:") {
                record.areas.entry(AreaId::new(area)).or_default().rumour_at = Some(WorldClock::from_raw_lossy(val));
            } else if let Some(area) = key.strip_prefix("~crime:") {
                if val.is_finite() && val >= 0.0 {
                    record.areas.entry(AreaId::new(area)).or_default().last_crime = Offence::from_code(val as u8);
                }
            }
        }

        // Второй проход: `~saw:{area}:{npc}` с учётом уже найденных и подсказанных округов (длиннейшие первыми).
        let mut known_areas: Vec<String> =
            record.areas.keys().map(|a| a.as_str().to_owned()).chain(hint_areas.iter().map(|&s| s.to_owned())).collect();
        known_areas.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        known_areas.dedup();

        for (key, &val) in flags {
            if let Some(rest) = key.strip_prefix("~saw:")
                && val > 0.0
                && let Some((area, npc)) = split_saw_key(rest, &known_areas)
            {
                record.areas.entry(AreaId::new(area)).or_default().witnesses.insert(NpcId::new(npc));
            }
        }

        record
    }

    /// Записывает состояние правопорядка обратно в плоские флаги `State::flags`,
    /// не затрагивая остальные (сюжетные/системные) флаги героя.
    pub fn write_legacy_flags(&self, flags: &mut BTreeMap<String, f64>) {
        flags.retain(|k, _| !is_law_flag(k));
        if let Some(day) = self.deferred_day {
            flags.insert(DEFERRED_DAY_KEY.into(), day as f64);
        }
        for (area, entry) in &self.areas {
            write_area_flags(area.as_str(), entry, flags);
        }
    }
}

fn write_area_flags(area: &str, entry: &AreaLawState, flags: &mut BTreeMap<String, f64>) {
    if let Some(fine) = entry.fine {
        flags.insert(format!("~fine:{area}"), fine.amount());
    }
    if let Some(fined_at) = entry.fined_at {
        flags.insert(format!("~fined:{area}"), fined_at.ticks());
    }
    if let Some(pursuit) = entry.pursuit.to_legacy() {
        flags.insert(format!("~pursuit:{area}"), pursuit);
    }
    if entry.released {
        flags.insert(format!("~released:{area}"), 1.0);
    }
    if let Some(warning_at) = entry.warning_at {
        flags.insert(format!("~warning:{area}"), warning_at.ticks());
    }
    if let Some(rumour_at) = entry.rumour_at {
        flags.insert(format!("~rumour:{area}"), rumour_at.ticks());
    }
    if let Some(crime) = entry.last_crime {
        flags.insert(format!("~crime:{area}"), f64::from(crime.code()));
    }
    for witness in &entry.witnesses {
        flags.insert(format!("~saw:{area}:{witness}"), 1.0);
    }
}

/// Очищает все legacy-флаги правопорядка для одного округа (не трогая `~deferred_day`).
pub fn clear_area_legacy_flags(flags: &mut BTreeMap<String, f64>, area: &str) {
    let saw_prefix = format!("~saw:{area}:");
    flags.retain(|k, _| !k.starts_with(&saw_prefix));
    for name in ["rumour", "crime", "fine", "fined", "pursuit", "warning", "released"] {
        flags.remove(&format!("~{name}:{area}"));
    }
}
