//! Дежурство, тревога и помощь мирным жителям. Вызывается из обычной смены жителя раз в секунду.
use super::*;
use crate::law::{Offence, district, inside, visible};
use crate::rules::DAY;
use crate::state::FALLEN;
use saga_protocol::locale::is_ru;

/// Сколько тактов (~25 с) мирный житель помнит случайный удар от конкретного игрока.
pub const ACCIDENTAL_HIT_WARN_TICKS: u64 = 500;

/// Короткие живые одёргивания при первом случайном ударе по мирному жителю.
fn accidental_hit_lines() -> &'static [&'static str] {
    if is_ru() {
        &["Осторожнее!", "Куда руками машешь?!", "Аккуратней, дурень!", "Глаза разуй!"]
    } else {
        &["Careful!", "Watch where you swing that thing!", "Easy, you fool!", "Open your eyes!"]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NpcWarn {
    pub at: u64,
    pub until: u64,
    pub from_sweep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitReaction {
    /// Первый случайный удар: предупреждение без паники, тревоги и виры.
    Warn { speak: bool },
    /// Повторный удар в окне предупреждения: полная реакция (вира + тревога).
    Escalated,
    /// Житель уже в бою/враждебен (или удар смертельный): обычная полная реакция.
    Hostile,
}

pub fn evaluate_resident_hit(peaceful: bool, lethal: bool, prev: Option<NpcWarn>, now: u64) -> (HitReaction, Option<NpcWarn>) {
    if lethal {
        return (HitReaction::Hostile, None);
    }
    if let Some(w) = prev
        && now < w.until
    {
        if w.from_sweep && now <= w.at.saturating_add(2) {
            return (HitReaction::Warn { speak: false }, Some(NpcWarn { from_sweep: false, ..w }));
        }
        return (HitReaction::Escalated, None);
    }
    if !peaceful {
        return (HitReaction::Hostile, None);
    }
    (HitReaction::Warn { speak: true }, Some(NpcWarn { at: now, until: now.saturating_add(ACCIDENTAL_HIT_WARN_TICKS), from_sweep: false }))
}

#[derive(Clone, Copy)]
pub(super) struct Chase {
    target: EntityRef,
    bow: bool,
    on_floor: bool,
}

/// Дозорный должен успеть встать между зверем и бегущим героем.
/// Если зверь уже добрался до героя или миновал дозорного, тот догоняет его как обычно.
fn blocks_path(guard: [f64; 3], beast: [f64; 3], hero: [f64; 3]) -> bool {
    let gap = distance(beast, hero);
    let reach = distance(guard, beast);
    reach <= strike::REACH && (guard[1] - beast[1]).abs() <= 1.15 && reach < gap && distance(guard, hero) < gap
}

fn morning(clock: f64) -> f64 {
    ((clock / DAY).floor() + 1.0) * DAY
}

fn eye([x, y, z]: [f64; 3]) -> [f64; 3] {
    [x, y + 1.1, z]
}

impl Engine {
    pub fn nearby_people(&self, host: &dyn ServerHost, at: [f64; 3], radius: f64) -> Vec<(String, EntityRef, [f64; 3])> {
        // Сначала проверяем последнюю известную точку. У далёких жителей игру не спрашиваем.
        let candidates: Vec<_> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, p)| {
                let e = p.entity?;
                (p.down == 0 && distance(p.last, at) < radius + 6.0).then(|| (id.clone(), e))
            })
            .collect();
        let mut out: Vec<_> = candidates
            .into_iter()
            .filter_map(|(id, e)| {
                let pos = e.position(host)?;
                (distance(at, pos) <= radius && e.is_alive(host) == Some(true)).then_some((id, e, pos))
            })
            .collect();
        out.sort_by(|a, b| distance(a.2, at).total_cmp(&distance(b.2, at)));
        out
    }

    /// Каждый преследователь замечает защитника отдельно. Пока дозорный
    /// занят одним волком, второй тоже может столкнуться с ним у ворот.
    pub(crate) fn guard_in_way(&self, host: &dyn ServerHost, beast: EntityRef, at: [f64; 3], hero: [f64; 3]) -> Option<EntityRef> {
        let lib = self.lib();
        let now = self.now();
        for (id, guard, pos) in self.nearby_people(host, at, strike::REACH) {
            let Some(area) = lib.npcs.get(&id).and_then(|n| n.guard.as_ref()).and_then(|g| lib.areas.get(&g.area)) else { continue };
            if blocks_path(pos, at, hero)
                && inside(&lib, area, at)
                && self.person(&id, |p| p.battle > 0 && now.saturating_sub(p.battle) <= 20)
                && !self.staggered(guard)
                && !self.talking(guard)
                && visible(host, guard, beast.eye_position(host)?)
            {
                return Some(guard);
            }
        }
        None
    }

    fn resident_name(&self, entity: u32) -> Option<String> {
        self.people.lock().unwrap().iter().find(|(_, p)| p.entity.is_some_and(|e| e.id() == entity)).map(|(id, _)| id.clone())
    }

    pub(super) fn is_peaceful_resident(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        n: &Npc,
        me: &Person,
        victim: u32,
        now: u64,
    ) -> bool {
        if me.down != 0
            || me.fright.is_some_and(|f| f.active(now))
            || me.chasing.is_some()
            || (me.battle > 0 && now <= me.battle + 120)
            || self.live(p.uuid(), |l| l.foes.as_ref().is_some_and(|f| f.contains(&victim)))
        {
            return false;
        }
        if let Some(g) = &n.guard {
            let s = state::load(host, p.uuid());
            if crate::law::fine(&s, &g.area, self.clock(host, p)) > 0.0 {
                return false;
            }
        }
        true
    }

    pub(super) fn turn_toward_player(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        id: &str,
        e: EntityRef,
        seated: Option<[f64; 4]>,
        now: u64,
    ) {
        let Some(target) = p.entity().eye_position(host).or_else(|| p.entity().position(host)) else { return };
        if let Some(at) = e.position(host) {
            if let Some(seat) = seated {
                let turn = (facing(at, target) - seat[3] + 540.0).rem_euclid(360.0) - 180.0;
                e.set_head_yaw(host, (seat[3] + turn.clamp(-75.0, 75.0)) as f32);
            } else {
                let yaw = facing(at, target) as f32;
                e.set_rotation(host, yaw, 0.0);
                let _ = e.set_body_yaw(host, yaw);
                e.set_head_yaw(host, yaw);
                if let Some(m) = host.mob(e) {
                    m.look_at(host, target);
                }
            }
        }
        self.person(id, |m| m.facing_until = m.facing_until.max(now + 60));
    }

    pub(super) fn scold_resident(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        id: &str,
        n: &Npc,
        e: EntityRef,
        seated: Option<[f64; 4]>,
        now: u64,
    ) {
        self.turn_toward_player(host, p, id, e, seated, now);
        let lines = accidental_hit_lines();
        let pick = ((self.roll() * lines.len() as f64) as usize).min(lines.len() - 1);
        let line = lines[pick];
        let _ = p.tell(host, colored(&format!("{}: {line}", n.name), "#edcb90"));
    }

    /// Возвращает `true`, если удар обработан как первое случайное задевание мирного жителя
    /// (без тревоги, виры, паники и боевых эффектов оружия).
    pub fn hit_person(&self, host: &mut dyn ServerHost, players: &[PlayerRef], victim: u32, attacker: u32, damage: f32) -> bool {
        if self.is_follower(victim) {
            return false;
        }
        let Some(id) = self.resident_name(victim) else { return false };
        let lib = self.lib();
        let Some(n) = lib.npcs.get(&id) else { return false };
        let me = self.person(&id, |m| m.clone());
        if me.down != 0 {
            return false;
        }
        let Some(p) = players.iter().find(|p| p.entity().id() == attacker) else {
            if let Some(e) = me.entity {
                self.wake_person(host, e);
                self.hurt_voice(host, &id, e);
            }
            return false;
        };
        if self.duel_hit(host, *p, victim) {
            if let Some(e) = me.entity {
                self.wake_person(host, e);
                self.hurt_voice(host, &id, e);
            }
            return false;
        }
        let now = self.now();
        let lethal = me
            .entity
            .is_some_and(|e| e.is_alive(host) == Some(false) || host.living(e).and_then(|l| l.health(host)).is_some_and(|h| h <= 0.0));
        let peaceful = self.is_peaceful_resident(host, *p, n, &me, victim, now);
        let prev = self.live(p.uuid(), |l| l.npc_hit_warn.get(&id).copied());
        let (reaction, next_warn) = evaluate_resident_hit(peaceful, lethal, prev, now);
        self.live(p.uuid(), |l| {
            match next_warn {
                Some(w) => {
                    l.npc_hit_warn.insert(id.clone(), w);
                }
                None => {
                    l.npc_hit_warn.remove(&id);
                }
            }
            if l.npc_hit_warn.len() > 32 {
                l.npc_hit_warn.retain(|_, w| now < w.until);
            }
        });
        match reaction {
            HitReaction::Warn { speak } => {
                if let Some(e) = me.entity {
                    self.wake_person(host, e);
                    if damage > 0.0
                        && let Some(l) = host.living(e)
                    {
                        l.heal(host, damage);
                    }
                    let seated = me.seated.map(|(s, _)| s);
                    if speak {
                        self.scold_resident(host, *p, &id, n, e, seated, now);
                    } else {
                        self.turn_toward_player(host, *p, &id, e, seated, now);
                    }
                }
                true
            }
            HitReaction::Escalated => {
                if let Some(e) = me.entity {
                    self.wake_person(host, e);
                    self.hurt_voice(host, &id, e);
                }
                if let Some(area) = district(&lib, n, me.last) {
                    self.offence_confirmed(host, *p, area, &id, Offence::Blow);
                }
                if let Some(e) = me.entity {
                    self.alarm(host, *p, e, Some(&id));
                }
                false
            }
            HitReaction::Hostile => {
                if let Some(e) = me.entity {
                    self.wake_person(host, e);
                    self.hurt_voice(host, &id, e);
                }
                if let Some(area) = district(&lib, n, me.last) {
                    self.offence(host, *p, area, &id, Offence::Blow);
                }
                if let Some(e) = me.entity {
                    self.alarm(host, *p, e, Some(&id));
                }
                false
            }
        }
    }

    pub fn fallen(&self, host: &mut dyn ServerHost, e: EntityRef, attacker: u32) -> bool {
        let Some(id) = self.resident_name(e.id()) else { return false };
        let lib = self.lib();
        let Some(n) = lib.npcs.get(&id) else { return false };
        let at = self.person(&id, |m| m.last);
        let Some(area) = district(&lib, n, at) else { return false };
        self.hurt_voice(host, &id, e);
        if let Some(p) = host.players().server_players().into_iter().find(|p| p.entity().id() == attacker) {
            self.offence(host, p, area, &id, Offence::Killing);
            self.alarm(host, p, e, None);
        }
        let clock = e.level(host).and_then(|l| l.day_time(host)).unwrap_or(0) as f64;
        if n.guard.is_some()
            && let Ok(mut fallen) = FALLEN.get(host, Holder::Level)
        {
            fallen[&id] = morning(clock).into();
            let _ = FALLEN.set(host, Holder::Level, fallen);
        }
        // Смертельный удар засчитан. Тело остаётся ненадолго, добычи с жителей нет.
        if let Some(l) = host.living(e) {
            l.set_health(host, 1.0);
        }
        if let Some(m) = host.mob(e) {
            m.stop(host);
        }
        e.set_invulnerable(host, true);
        e.set_pose(host, Pose::Sleeping, true);
        self.person(&id, |m| {
            m.down = self.now() + if n.guard.is_some() { 60 } else { 200 };
            m.seated = None;
            m.asleep = None;
            m.fright = None;
        });
        true
    }

    pub fn down(&self, e: EntityRef) -> bool {
        self.protects(e.id(), 0) || self.people.lock().unwrap().values().any(|m| m.entity == Some(e) && m.down != 0)
    }

    pub(super) fn resting(&self, host: &mut dyn ServerHost, id: &str, n: &Npc, clock: f64) -> bool {
        if n.guard.is_none() {
            return false;
        }
        let Ok(mut all) = FALLEN.get(host, Holder::Level) else { return true };
        let Some(till) = all[id].as_f64() else { return false };
        if clock < till && clock >= till - DAY {
            return true;
        }
        if let Some(map) = all.as_object_mut() {
            map.remove(id);
        }
        let _ = FALLEN.set(host, Holder::Level, all);
        false
    }

    pub(super) fn ready_person(&self, host: &mut dyn ServerHost, e: EntityRef, npc: &Npc, at: [f64; 3]) {
        if npc.child || district(&self.lib(), npc, at).is_none() {
            return;
        }
        e.add_tag(host, "saga.law");
        if npc.guard.is_some() {
            e.add_tag(host, "saga.guard");
        }
        e.set_invulnerable(host, false);
        if let Some(l) = host.living(e) {
            l.set_attribute_base(host, "minecraft:max_health", npc.health);
            l.set_health(host, npc.health as f32);
        }
    }

    pub(super) fn equip_resident(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef, want: &str) {
        if self.person(id, |p| p.weapon != want)
            && let Some(l) = host.living(e)
        {
            // Урон стражника задаёт npc.damage. Если оставить на его мече
            // прибавки для игрока, Horizon каждый такт заново ищет common:*
            // в ванильном реестре свойств и получает UnknownEntity.
            let item = Identifier::parse(want).ok().and_then(|key| host.item_key(&key)).map(|key| {
                let mut stack = ItemStack::of(key);
                let patch = Compound::from([("minecraft:attribute_modifiers".into(), Tag::List(Vec::new()))]);
                let _ = stack.set_components(patch);
                stack
            });
            if l.set_equipment(host, EquipmentSlot::MainHand, item).is_ok() {
                self.person(id, |p| p.weapon = want.to_owned());
            }
        }
    }

    pub(super) fn duty(&self, host: &mut dyn ServerHost, players: &Seen, id: &str, n: &Npc, e: EntityRef, at: [f64; 3]) -> bool {
        let now = self.now();
        let (down, fright) = self.person(id, |p| {
            p.chasing = None;
            (p.down, p.fright)
        });
        if down > now || self.staggered(e) {
            return true;
        }
        if down != 0 {
            if n.guard.is_some() {
                e.discard(host);
                self.person(id, |m| *m = Person { last_uuid: m.last_uuid, ..Person::default() });
                return true;
            }
            e.set_pose(host, Pose::Standing, false);
            e.set_invulnerable(host, false);
            if let Some(l) = host.living(e) {
                l.set_health(host, n.health as f32);
            }
            self.person(id, |p| p.down = 0);
        }
        if let Some(fright) = fright {
            if fright.active(now) {
                return true;
            }
            if let Some(mob) = host.mob(e) {
                mob.stop(host);
            }
            self.person(id, |p| p.fright = None);
        }
        let lib = self.lib();
        let Some(area) = district(&lib, n, at) else { return false };
        let Some(bounds) = lib.areas.get(area) else { return false };
        let Some(mob) = host.mob(e) else { return false };
        let Some(level) = e.level(host) else { return false };
        let reach = n.guard.as_ref().map_or(8.0, |g| g.reach.min(64.0));
        if nearest(players, at).is_none_or(|(_, far)| far > reach + 24.0) {
            return false;
        }
        if n.guard.is_some() {
            for &(p, here) in players {
                let far = distance(here, at);
                if far > reach
                    || !inside(&lib, bounds, here)
                    || p.entity().is_alive(host) != Some(true)
                    || p.is_spectator(host) != Some(false)
                {
                    continue;
                }
                if let Some(fight) = self.pursuit(host, p, area, far, here) {
                    if !fight && far < 3.5 && visible(host, e, eye(here)) && !crate::law::holding_weapon(host, p) {
                        mob.stop(host);
                        self.demand(host, p, id, e, true);
                    } else {
                        self.confront(host, id, n, e, at, p.entity(), here, fight);
                    }
                    return true;
                }
            }
        }
        let enemies = level.entities_in(host, at.map(|x| x - reach), at.map(|x| x + reach)).unwrap_or_default();
        let threat = enemies
            .into_iter()
            .filter_map(|other| {
                if other == e || self.is_follower(other.id()) || other.is_alive(host) != Some(true) {
                    return None;
                }
                let kind = other.kind(host)?;
                let name = kind.id(host);
                let hostile = lib
                    .beast_of(&name)
                    .filter(|(_, b)| !b.entity.is_empty())
                    .map_or_else(|| kind.category(host) == Some(MobCategory::Monster), |(_, b)| b.hostile);
                if !hostile || is_person(host, &name) {
                    return None;
                }
                let there = other.position(host)?;
                let far = distance(at, there);
                (far <= reach && inside(&lib, bounds, there) && visible(host, e, eye(there))).then_some((other, there, far))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if n.guard.is_some() {
            if let Some((other, there, _)) = threat {
                self.confront(host, id, n, e, at, other, there, true);
                return true;
            }
            if self.person(id, |p| now > p.battle + 120) {
                mob.living().heal(host, 2.0);
            }
        } else if threat.is_some() {
            let refuge = n
                .home
                .as_ref()
                .and_then(|s| lib.point(s))
                .or_else(|| {
                    self.nearby_people(host, at, 40.0)
                        .into_iter()
                        .find(|(k, _, _)| lib.npcs.get(k).is_some_and(|x| x.guard.is_some()))
                        .map(|t| t.2)
                })
                .or_else(|| n.at.as_ref().and_then(|s| lib.point(s)));
            if let Some(home) = refuge {
                self.rush(host, id, e, home, 0.64);
                return true;
            }
        }
        false
    }

    pub fn bar_way(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef, to: [f64; 3], here: [f64; 3]) {
        if self.talking(e) {
            return;
        }
        self.rush(host, id, e, to, 0.85);
        if let Some(m) = host.mob(e) {
            m.look_at(host, eye(here));
        }
        self.person(id, |p| p.post_until = self.now() + 40);
    }

    pub(super) fn rush(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef, to: [f64; 3], pace: f64) {
        self.get_up(host, id, e);
        if let Some(m) = host.mob(e) {
            m.move_to(host, to, pace);
        }
    }

    pub(super) fn get_up(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef) {
        self.wake_person(host, e);
        let seat = self.person(id, |p| {
            p.destination = None;
            p.tries = 0;
            p.job.clear();
            p.walking = true;
            p.awake = true;
            p.seated.take()
        });
        if let Some((_, from)) = seat {
            align_pose(host, e, from);
        }
        if let Some(m) = host.mob(e) {
            m.set_navigation_ticks(host, true);
        }
        self.pose(host, e, false);
    }

    /// За секунду между решениями стражник пробегает несколько блоков. Остановить его
    /// нужно до того, как он займёт клетку героя или полезет за ним на мебель.
    pub(super) fn brake(&self, host: &mut dyn ServerHost) {
        let chasing: Vec<_> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, p)| {
                let chase = p.chasing?;
                Some((id.clone(), p.entity?, chase))
            })
            .collect();
        for (id, e, Chase { target, bow, on_floor }) in chasing {
            let Some(mob) = host.mob(e) else { continue };
            let (Some(at), Some(there)) = (e.position(host), target.position(host)) else { continue };
            let d = distance(at, there);
            if d > (if bow { bow::RANGE } else { 7. }) || !target.eye_position(host).is_some_and(|eye| visible(host, e, eye)) {
                continue;
            }
            if d < 2.5 || bow && bow::Shot::clear(host, e, target).is_some() {
                mob.stop(host);
                mob.look_at(host, eye(there));
                self.person(&id, |p| p.chasing = None);
            } else if !on_floor && d <= 7. && self.approach(host, mob, at, there) {
                // Увидел цель, только когда миновал дверь. Дальше идём по полу.
                self.person(&id, |p| p.chasing = Some(Chase { target, bow, on_floor: true }));
            }
        }
    }

    /// В комнате к кровати или сундуку подходим по полу. Штатный поиск пути к
    /// самой цели разрешает забраться на мебель, даже если можно ударить снизу.
    fn approach(&self, host: &mut dyn ServerHost, mob: MobRef, at: [f64; 3], there: [f64; 3]) -> bool {
        let Some(level) = mob.entity().level(host) else {
            return false;
        };
        if (at[1] - there[1]).abs() >= 1.25 {
            return false;
        }
        let y = at[1].min(there[1]).floor();
        // По ровному полу прямо или с одним поворотом. Обрывы, длинные
        // обходы и лестницы оставляем обычному навигатору.
        let flat = |a: [f64; 3], b: [f64; 3]| {
            let steps = distance(a, b).ceil().max(1.) as i32;
            [0.2, 1.7].iter().all(|h| {
                level.clip(host, [a[0], y + h, a[2]], [b[0], y + h, b[2]], ClipBlock::Collider, ClipFluid::None).is_some_and(|c| c.miss)
            }) && (1..=steps).all(|i| {
                let t = f64::from(i) / f64::from(steps);
                self.footing(host, level, [(a[0] + (b[0] - a[0]) * t).floor() as i32, y as i32, (a[2] + (b[2] - a[2]) * t).floor() as i32])
            })
        };
        let angle = (at[2] - there[2]).atan2(at[0] - there[0]);
        for turn in [0_f64, 45., -45., 90., -90.] {
            let (sin, cos) = (angle + turn.to_radians()).sin_cos();
            let x = (there[0] + 1.8 * cos).floor() + 0.5;
            let z = (there[2] + 1.8 * sin).floor() + 0.5;
            let end = [x, y, z];
            if !(1.55..=strike::REACH - 0.15).contains(&distance(end, there))
                || !self.footing(host, level, end.map(|v| v.floor() as i32))
                || level.line_of_sight(host, eye(end), eye(there)) != Some(true)
                // У жителей отключены взаимные толчки. Не выбирать уже занятое место.
                || level.entities_in(host, [x - 0.45, y, z - 0.45], [x + 0.45, y + 1.8, z + 0.45]).is_some_and(|near| {
                    near.into_iter().any(|e| e != mob.entity() && host.living(e).is_some() && e.is_alive(host) == Some(true))
                })
            {
                continue;
            }
            if flat(at, end) {
                return mob.move_to_path(host, vec![PathNode::new(end)], 0.6).is_ok();
            }
            for via in [[at[0].floor() + 0.5, y, z], [x, y, at[2].floor() + 0.5]] {
                if flat(at, via) && flat(via, end) {
                    return mob.move_to_path(host, vec![PathNode::new(via), PathNode::new(end)], 0.6).is_ok();
                }
            }
        }
        false
    }

    fn confront(
        &self,
        host: &mut dyn ServerHost,
        id: &str,
        npc: &Npc,
        e: EntityRef,
        at: [f64; 3],
        other: EntityRef,
        there: [f64; 3],
        fight: bool,
    ) {
        let Some(m) = host.mob(e) else { return };
        let first = self.person(id, |p| {
            let was = p.battle;
            p.battle = self.now();
            was
        });
        self.get_up(host, id, e);
        let at = e.position(host).unwrap_or(at);
        if fight {
            self.equip_resident(host, id, e, &npc.weapon);
        }
        let item = m.living().hand_item(host, Hand::Main).map_or(String::new(), |s| s.item().id(host));
        let bow = fight && bow::bow(&item);
        let d = distance(at, there);
        let shoot = bow && d > strike::REACH && d <= bow::RANGE && bow::Shot::clear(host, e, other).is_some();
        let aim = other.eye_position(host).unwrap_or_else(|| eye(there));
        let seen = visible(host, e, aim);
        if (d > strike::REACH && !shoot) || !seen {
            let on_floor = seen && d <= 7. && self.approach(host, m, at, there);
            self.person(id, |p| p.chasing = Some(Chase { target: other, bow, on_floor }));
            if !on_floor {
                m.move_to(host, there, 0.6);
            }
            return;
        }
        m.stop(host);
        m.look_at(host, aim);
        e.set_rotation(host, facing(at, there) as f32, 0.0);
        if !fight {
            return;
        }
        let Some(start) = e.level(host).and_then(|l| l.game_time(host)) else { return };
        if !shoot {
            m.living().swing(host, Hand::Main, true);
        }
        self.windup_voice(host, id, e);
        self.strikes.lock().unwrap().push(Strike {
            blow: strike::Blow::Guard { id: id.into(), damage: npc.damage as f32, shoot, provoke: first + 40 < self.now() },
            attacker: e,
            target: other,
            hit: start + if shoot { bow::DRAW } else { 8 },
            start,
            item,
            stance: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guard_can_intercept_only_a_close_pursuer_before_it_passes() {
        let guard = [0., 70., 0.];
        let hero = [-5., 70., 0.];
        assert!(blocks_path(guard, [2., 70., 0.5], hero));
        assert!(!blocks_path(guard, [4., 70., 0.], hero));
        assert!(!blocks_path(guard, [-1., 70., 0.], hero));
        assert!(!blocks_path(guard, [1., 72., 0.], hero));
        assert!(!blocks_path(guard, [1., 70., 0.], [0.5, 70., 0.]));
    }

    #[test]
    fn guard_returns_at_dawn() {
        assert_eq!(morning(18_000.0), 24_000.0);
        assert_eq!(morning(24_000.0), 48_000.0);
    }

    #[test]
    fn first_accidental_hit_warns_and_second_hit_escalates() {
        // Первый случайный удар по мирному — предупреждение на 500 тактов, без паники и виры.
        let (r1, w1) = evaluate_resident_hit(true, false, None, 100);
        assert_eq!(r1, HitReaction::Warn { speak: true });
        assert_eq!(w1, Some(NpcWarn { at: 100, until: 600, from_sweep: false }));

        // Повторный удар в пределах окна предупреждения — полная реакция.
        let (r2, w2) = evaluate_resident_hit(true, false, w1, 250);
        assert_eq!(r2, HitReaction::Escalated);
        assert_eq!(w2, None);

        // По истечении окна (500 тактов) новый случайный удар снова даёт предупреждение.
        let (r_late, w_late) = evaluate_resident_hit(true, false, w1, 600);
        assert_eq!(r_late, HitReaction::Warn { speak: true });
        assert_eq!(w_late, Some(NpcWarn { at: 600, until: 1100, from_sweep: false }));

        // Удар тем же взмахом, что уже одёрнул через sweep — не дублирует реплику и не поднимает тревогу.
        let sweep_warn = Some(NpcWarn { at: 100, until: 600, from_sweep: true });
        let (r_same, w_same) = evaluate_resident_hit(true, false, sweep_warn, 101);
        assert_eq!(r_same, HitReaction::Warn { speak: false });
        assert_eq!(w_same, Some(NpcWarn { at: 100, until: 600, from_sweep: false }));

        // Но второй удар после этого взмаха — уже эскалация, даже если житель уже успел испугаться.
        let (r_next, w_next) = evaluate_resident_hit(false, false, w_same, 120);
        assert_eq!(r_next, HitReaction::Escalated);
        assert_eq!(w_next, None);

        // Враждебный или смертельный удар — сразу полная реакция без предупреждения.
        assert_eq!(evaluate_resident_hit(false, false, None, 100), (HitReaction::Hostile, None));
        assert_eq!(evaluate_resident_hit(true, true, None, 100), (HitReaction::Hostile, None));
    }

    #[test]
    fn escalated_second_hit_charges_fine_without_second_warning() {
        let e = Engine::default();
        let lib = Library::read([
            ("a:story/main".into(), br#"{"title":"Test"}"#.as_slice()),
            ("a:area/village".into(), r#"{"name":"Подлужье","at":[0,64,0],"radius":40,"law":true}"#.as_bytes()),
            ("a:npc/lorenz".into(), r#"{"name":"Лоренц","area":"a:village"}"#.as_bytes()),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        e.set_test_lib(lib);

        let mut host = mod_api::testing::FakeHost::new();
        host.join(1, 10);
        let server: &mut dyn ServerHost = &mut host;
        let player = server.player(1).unwrap();
        let npc = e.lib().npcs["a:lorenz"].clone();
        let mut person = Person::default();

        // Мирный Лоренц сначала считается мирным; если он уже в бою или в списке врагов — нет.
        assert!(e.is_peaceful_resident(server, player, &npc, &person, 20, 100));
        person.battle = 50;
        assert!(!e.is_peaceful_resident(server, player, &npc, &person, 20, 100));
        person.battle = 0;
        e.live(1, |l| l.foes = Some(vec![20]));
        assert!(!e.is_peaceful_resident(server, player, &npc, &person, 20, 100));
        e.live(1, |l| l.foes = Some(vec![]));

        // Подтверждённое повторное нарушение (`skip_warning = true`) сразу вешает виру 20 з.
        let mut s = state::State::default();
        assert_eq!(crate::law::charge_with(&mut s, "a:village", 0.0, Offence::Blow, true), 20.0);
        assert_eq!(crate::law::fine(&s, "a:village", 0.0), 20.0);
    }
}
