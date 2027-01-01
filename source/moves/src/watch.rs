//! Время удара людей и зверей ведёт сервер. Повтор той же записи не начинает замах заново.
use crate::cast;
use crate::clip::clip;
use mod_api::serde_json::{self, Value};
use mod_api::*;
use saga_protocol::attachments::SWINGS as SWINGS_KEY;
use saga_protocol::{SwingDto, SwingKind};

const fn record(mod_id: &'static str, name: &'static str) -> OwnerAttachmentType<Compound> {
    OwnerAttachmentType::new(mod_id, name, Compound::new, AttachmentCodec { encode: |c| Ok(c.clone()), decode: |c| Ok(c.clone()) })
}

pub static ARCHERS: OwnerAttachmentType<Compound> = record("saga_moves", "archers");
static SWINGS: OwnerAttachmentType<Compound> = record(SWINGS_KEY.namespace, SWINGS_KEY.name);
/// Пробы команды `saga_moves swing`. Запись движка чужому моду на сервере не принадлежит, поэтому своя.
pub static TRIALS: OwnerAttachmentType<Compound> = record("saga_moves", "trials");

fn rows(host: &mut dyn ClientHost, me: PlayerRef, key: &OwnerAttachmentType<Compound>) -> Option<Vec<Value>> {
    let Some(data) = key.get_existing(host, me.uuid()).ok()? else { return Some(vec![]) };
    let Some(Tag::String(text)) = data.get(&"json".into()) else { return Some(vec![]) };
    serde_json::from_str(&text.to_string().ok()?).ok()
}

#[derive(Clone, Debug)]
pub struct Swing {
    pub npc: u32,
    pub target: Option<u32>,
    pub start: i64,
    pub hit: i64,
    pub item: String,
    pub aim: Option<[f32; 2]>,
    pub released: bool,
    pub name: &'static str,
    /// Сколько весит удар зверя: 0 мелкий, 1 обычный, 2 тяжёлый.
    pub heft: u8,
}

impl Swing {
    fn read(row: &Value) -> Option<Self> {
        let dto = SwingDto::from_value(row)?;
        if !matches!(dto.hit.checked_sub(dto.start), Some(1..=40)) {
            return None;
        }
        let item = row.get("item")?.as_str()?;
        let name = match dto.kind {
            SwingKind::Beast => "beast_strike",
            SwingKind::Shoot if item.contains("bow") => "bow_shoot",
            SwingKind::Punch | SwingKind::Cut if item.contains("bow") => "bow_punch",
            SwingKind::Cut if item.contains("staff") || item.contains("spear") => "staff_1",
            SwingKind::Cut if item.contains("dagger") => "dagger_1",
            SwingKind::Cut => "sword_1",
            SwingKind::Chop => "axe_1",
            SwingKind::Thrust if item.contains("staff") || item.contains("spear") => "staff_2",
            SwingKind::Thrust if item.contains("dagger") => "dagger_2",
            SwingKind::Thrust => "sword_thrust",
            SwingKind::Punch => "fist_2",
            SwingKind::Throw => "throw",
            SwingKind::Cast | SwingKind::Shoot => return None,
        };
        let aim = dto.aim.filter(|a| a.iter().all(|n| n.is_finite()));
        let released = name == "bow_shoot" && dto.released == Some(true);
        let heft = dto.heft.unwrap_or(1).min(2);
        Some(Self {
            npc: dto.npc.raw(),
            target: dto.target.map(|id| id.raw()),
            start: dto.start,
            hit: dto.hit,
            item: dto.item,
            name,
            aim,
            released,
            heft,
        })
    }

    /// В той же записи видны и схватки соседей. Они не мешают герою собирать травы.
    fn threatens(&self, hero: u32, now: i64) -> bool {
        self.npc != hero && self.target == Some(hero) && now <= self.hit.saturating_add(2)
    }

    /// Модель меняется вместе с рукой. В такт спуска у лука уже нет стрелы.
    pub fn pull(&self, tick: i64) -> Option<u8> {
        if self.name != "bow_shoot" || self.released || tick < self.start || tick >= self.hit {
            return None;
        }
        let fraction = (tick - self.start) as f32 / (self.hit - self.start) as f32;
        crate::gear::pull(fraction)
    }

    /// Отметка hit точно на серверном такте. После долгого натяжения тетиву отпускают быстро.
    pub fn moment(&self, tick: i64, partial: f32) -> Option<f32> {
        self.moment_for(self.name, tick, partial)
    }

    /// У разных тел свой размах и своя отметка в файле. Срок удара общий.
    pub fn moment_for(&self, name: &str, tick: i64, partial: f32) -> Option<f32> {
        let c = clip(name)?;
        let hit = c.mark("hit")?;
        let left = tick.saturating_sub(self.hit) as f32 + partial;
        let duration = (self.hit - self.start) as f32;
        let recover = if matches!(name, "bow_shoot" | "throw") { (c.length - hit) * 20. } else { duration };
        if left < 0. {
            Some(hit * (1. + left / duration).max(0.))
        } else if left < recover {
            Some(hit + (c.length - hit) * left / recover)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub struct Battle {
    pub swing: Option<Swing>,
    /// Между двумя укусами зверь ещё смотрит на того, кого атаковал.
    pub target: Option<u32>,
    last: Option<i64>,
    pub ready: bool,
    pub beast: bool,
    pub tick: i64,
}

impl Battle {
    /// Отсутствие записи до попадания — отмена. После попадания даём руке закончить движение.
    pub fn update(&mut self, now: i64, row: Option<Swing>) -> bool {
        self.tick = now;
        if let Some(s) = row {
            // Часы клиента могут обгонять появление стрелы на пару тактов.
            if s.released {
                self.tick = s.hit;
            } else if s.name == "bow_shoot" && now <= s.hit.saturating_add(2) {
                self.tick = now.min(s.hit - 1);
            }
            if self.last.is_none_or(|t| t < s.start) && now <= s.hit {
                self.last = Some(s.start);
                self.target = s.target;
                self.beast = s.name == "beast_strike";
                self.swing = Some(s);
                self.ready = true;
                return true;
            }
            // Угол уточняется каждый такт. Поворот цели не начинает натяжение заново.
            if let Some(old) = &mut self.swing
                && old.start == s.start
                && !old.released
            {
                old.aim = s.aim;
                old.released = s.released;
            }
        } else if self.swing.as_ref().is_some_and(|s| now < s.hit && !s.released) {
            self.swing = None;
            return true;
        }
        let was = self.ready;
        if let Some(s) = &self.swing
            && s.released
        {
            self.tick = self.tick.max(s.hit);
        }
        let finished = self.swing.as_ref().is_some_and(|s| s.moment(now, 0.).is_none());
        if finished {
            self.swing = None;
        }
        self.ready = self.swing.is_some() || self.last.is_some_and(|t| now.saturating_sub(t) < 24);
        finished || was != self.ready
    }
}

pub fn tick(host: &mut dyn ClientHost) {
    let Some(me) = host.local_player() else { return };
    let Some(now) = host.level(host.dimension()).and_then(|l| l.game_time(host)) else { return };
    let Some(mut all) = rows(host, me, &SWINGS) else { return };
    all.extend(rows(host, me, &ARCHERS).unwrap_or_default());
    all.extend(rows(host, me, &TRIALS).unwrap_or_default());
    let (mut list, mut casts, mut threatened) = (Vec::new(), Vec::new(), false);
    for row in &all {
        if let Some(c) = cast::Row::read(row) {
            let hero = me.entity().id();
            if c.who == hero {
                casts.push(c);
            } else if crate::lifetime::watch(host, c.who) {
                threatened |= row["target"].as_u64() == Some(hero.into()) && now <= c.hit + 2;
                crate::crowd::casts(c.who);
                casts.push(c);
            }
            continue;
        }
        let Some(s) = Swing::read(row) else { continue };
        if crate::lifetime::watch(host, s.npc) {
            threatened |= s.threatens(me.entity().id(), now);
            list.push(s);
        }
    }
    if threatened {
        crate::client::CLIENT.lock().unwrap().threatened();
    }
    cast::tick(now, &casts);
    crate::crowd::battle(now, list);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(kind: &str, item: &str) -> Swing {
        Swing::read(&serde_json::json!({"npc":1,"target":2,"kind":kind,"item":item,"start":50000000,"hit":50000008})).unwrap()
    }
    #[test]
    fn only_a_current_attack_on_me_takes_priority_over_gathering() {
        let mut s = row("beast", "");
        assert!(s.threatens(2, s.start));
        assert!(s.threatens(2, s.hit + 2));
        assert!(!s.threatens(2, s.hit + 3));
        assert!(!s.threatens(3, s.start));
        s.target = None;
        assert!(!s.threatens(2, s.start));
    }
    #[test]
    fn one_signal_one_hit_even_after_a_late_or_repeated_packet() {
        for (kind, item) in [
            ("cut", "common:sword_guard"),
            ("thrust", "common:dagger"),
            ("chop", "common:axe_wood"),
            ("punch", ""),
            ("punch", "common:bow_hunter"),
            ("shoot", "common:bow_hunter"),
            ("beast", ""),
        ] {
            let mut b = Battle::default();
            let s = row(kind, item);
            assert!(b.update(s.start + 3, Some(s.clone())));
            assert!(!b.update(s.start + 4, Some(s.clone())));
            assert!(!b.update(s.hit, None));
            let hit = clip(s.name).unwrap().mark("hit").unwrap();
            assert!(s.moment(s.hit - 1, 0.99).unwrap() < hit);
            assert_eq!(b.swing.as_ref().unwrap().moment(s.hit, 0.), Some(hit));
            assert!(s.moment(s.hit, 0.01).unwrap() > hit);
            assert!(b.update(s.hit + 8, None) && b.swing.is_none() && b.ready);
            assert!(b.update(s.start + 24, None) && !b.ready);
        }
    }
    #[test]
    fn only_a_ranged_attack_draws_the_string() {
        let mut s = row("shoot", "common:bow_hunter");
        s.hit = s.start + 14;
        assert_eq!(s.pull(s.start), None);
        for (i, k) in [(4, 0), (7, 1), (12, 2)] {
            assert_eq!(s.pull(s.start + i), Some(k));
        }
        assert_eq!(s.pull(s.hit), None);
        let b = row("punch", "common:bow_hunter");
        assert_eq!(b.name, "bow_punch");
        assert_eq!(b.pull(b.hit - 1), None);
    }

    /// Бросок — свой взмах с вещью в руке, а чары идут не через удары.
    #[test]
    fn a_throw_and_the_weight_of_a_beast_are_read_from_the_record() {
        let s = row("throw", "minecraft:bowl");
        assert_eq!((s.name, s.item.as_str(), s.heft), ("throw", "minecraft:bowl", 1));
        assert!(clip("throw").unwrap().mark("hit").is_some());
        for (heft, now) in [(0, 0), (2, 2), (9, 2)] {
            let row = serde_json::json!({"npc":1,"kind":"beast","body":"forest_bear","heft":heft,"item":"","start":0,"hit":16});
            assert_eq!(Swing::read(&row).unwrap().heft, now);
        }
        let cast = serde_json::json!({"npc":1,"kind":"cast","school":"fire","item":"","start":0,"hit":16});
        assert!(Swing::read(&cast).is_none());
    }

    #[test]
    fn tracking_changes_direction_without_restarting_the_draw() {
        let mut b = Battle::default();
        let mut row = serde_json::json!({"npc":1,"kind":"shoot","item":"common:bow_hunter","start":100,"hit":114});
        let read = |row: &Value| Swing::read(row).unwrap();
        assert_eq!(read(&row).aim, None);
        row["aim"] = serde_json::json!([170., 10.]);
        assert!(b.update(100, Some(read(&row))));
        row["aim"] = serde_json::json!([-175., -16.]);
        assert!(!b.update(114, Some(read(&row))));
        let shot = b.swing.as_ref().unwrap();
        assert_eq!(shot.aim, Some([-175., -16.]));
        assert!(shot.pull(b.tick).is_some());
        assert!(!b.update(115, None));
        assert!(b.swing.as_ref().unwrap().pull(b.tick).is_none());
    }

    #[test]
    fn release_uses_the_flight_angle_even_when_the_clock_is_a_tick_behind() {
        let mut b = Battle::default();
        let mut r = serde_json::json!({"npc":1,"kind":"shoot","item":"common:bow_hunter","start":100,"hit":114,"aim":[4.,8.]});
        assert!(b.update(100, Swing::read(&r)));
        r["aim"] = serde_json::json!([8., 9.]);
        r["released"] = Value::Bool(true);
        assert!(!b.update(113, Swing::read(&r)));
        let shot = b.swing.as_ref().unwrap();
        assert_eq!(shot.aim, Some([8., 9.]));
        assert_eq!(b.tick, 114);
        assert!(shot.pull(113).is_none());
        assert!(!b.update(114, None));
        assert!(b.update(122, None) && b.swing.is_none());
    }

    #[test]
    fn cancelled_swing_does_not_restart() {
        let mut b = Battle::default();
        let s = row("cut", "common:sword_guard");
        assert!(b.update(s.start, Some(s.clone())));
        assert!(b.update(s.start + 4, None));
        assert!(!b.update(s.start + 5, Some(s)));
        assert!(b.swing.is_none() && b.ready);
    }
}

#[test]
fn impact_uses_the_duration_sent_by_the_server() {
    for ticks in [-1, 0, 1, 6, 8, 12, 40, 41] {
        let swing = Swing::read(&serde_json::json!({"npc":1,"kind":"beast","item":"","start":900,"hit":900+ticks}));
        if !(1..=40).contains(&ticks) {
            assert!(swing.is_none());
            continue;
        }
        let s = swing.unwrap();
        let hit = clip(s.name).unwrap().mark("hit").unwrap();
        assert_eq!(s.moment(s.start, 0.), Some(0.));
        assert_eq!(s.moment(s.start + ticks / 2, (ticks % 2) as f32 * 0.5), Some(hit * 0.5));
        assert_eq!(s.moment(s.hit, 0.), Some(hit));
        assert_eq!(s.moment(s.hit + ticks, 0.), None);
        let mut battle = Battle::default();
        for t in s.start..s.hit {
            battle.update(t, Some(s.clone()));
        }
        battle.update(s.hit, None);
        assert!(battle.ready && battle.swing.is_some());
        battle.update(s.hit + ticks, None);
        assert!(battle.swing.is_none());
    }
}
