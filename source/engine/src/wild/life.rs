//! Покой, испуг и бой. У занятого зверя оставляем навигацию, поиск цели включаем после тревоги.
use super::*;
use crate::data::Activity;
use crate::play::{along, look};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Life {
    job: Option<Activity>,
    until: u64,
    route: usize,
    mate: Option<EntityRef>,
    work: Option<[f64; 3]>,
    shown: String,
    hand: String,
    bark: u64,
    spoke_until: u64,
    startled: Option<u64>,
    fighting: bool,
    pursuit: pursuit::Pursuit,
    dawn: night::Dawn,
    limp: u8,
    fleeing: bool,
    /// Такт следующего пересчёта маршрута бегства или обычной прогулки.
    flee_at: u64,
    walk_at: u64,
    /// Первый рывок при испуге оленя/жука, когда существо стоит на земле.
    hop_pending: bool,
    /// Бежит только от чар, потом вернётся в бой.
    spooked: bool,
    dropped: bool,
}

fn notices(notice: f64, front: bool, quiet: bool, asleep: bool) -> f64 {
    if asleep { 1.5 } else { notice / if front { 1. } else { 3. } / if quiet { 2. } else { 1. } }
}

fn footsteps(radius: f64, notice: f64, sprint: bool, asleep: bool) -> f64 {
    if sprint && !asleep { radius.max(notice * 0.7) } else { radius }
}

/// В ночном дозоре смотрят по сторонам, на следу чуют и со спины.
/// Пригнувшегося героя ищут как обычно. Видимость и снаряжение учитываем и здесь.
fn patrol_radius(detect: f64, notice: f64, job: &str, sneaking: bool) -> f64 {
    if sneaking {
        return detect;
    }
    let fraction = match job {
        "sniff" => 0.85,
        "watch" => 0.65,
        _ => return detect,
    };
    detect.max(notice * fraction)
}

fn herd_panic(mood: &str, hostile: bool, damage: f64, struck: bool) -> bool {
    !struck && mood == "timid" && !hostile && damage <= 0.
}

// От прыжка оленя срывается всё стадо. Кабан рядом должен сам почуять
// героя и дать ему отойти. Удар и боевой клич по-прежнему поднимают бойцов.
fn hears_alarm(from: [f64; 3], radius: f64, panic: bool, at: [f64; 3], mood: &str) -> bool {
    (!panic || mood == "timid") && distance(from, at) <= radius
}

fn is_deer(beast: &Beast) -> bool {
    beast.entity.contains("deer")
}

fn is_beetle(beast: &Beast) -> bool {
    beast.entity.contains("dung_beetle")
}

/// Дальность, с которой зверь замечает героя. Олени чуткие к шагам стоящего игрока со всех сторон,
/// но в приседе к ним по-прежнему можно подкрасться.
fn beast_notice_dist(den_notice: f64, notice_mult: f64, ahead: bool, sneak: bool, asleep: bool, deer: bool) -> f64 {
    if deer {
        let base = den_notice.max(8.5) * notice_mult;
        if !sneak {
            if asleep {
                (base * 0.55).max(3.5)
            } else if ahead {
                base
            } else {
                base * 0.85
            }
        } else {
            notices(base, ahead, true, asleep)
        }
    } else {
        notices(den_notice * notice_mult, ahead, sneak, asleep)
    }
}

/// Решает, обращается ли зверь в бегство при тревоге или вступает в схватку:
/// - ранение ниже `flee` или страх от чар всегда гонят прочь;
/// - мирные пугливые звери (олени, жуки) всегда убегают;
/// - трусливый враждебный моб (`goblin_runt`, `timid`) при подходе бежит (и роняет вещь),
///   но при прямом ударе (`was_hit`) выше порога ранения огрызается и атакует в ответ.
fn should_flee(mood: &str, hostile: bool, damage: f64, low: bool, spook: bool, was_hit: bool) -> bool {
    if low || spook {
        return true;
    }
    if mood == "timid" {
        return !(was_hit && hostile && damage > 0.0);
    }
    false
}

/// Ищет реальную точку на земле дальше от источника опасности, обходя склоны, деревья и воду.
fn find_flee_goal(host: &dyn ServerHost, level: LevelRef, at: [f64; 3], danger: [f64; 3], distances: &[f64]) -> Option<[f64; 3]> {
    let base_angle = (at[2] - danger[2]).atan2(at[0] - danger[0]);
    let cur_far = distance(at, danger);
    let mut fallback = None;
    for &dist in distances {
        for deg in [0.0_f64, 35.0, -35.0, 70.0, -70.0, 110.0, -110.0, 145.0, -145.0] {
            let angle = base_angle + deg.to_radians();
            let x = at[0] + angle.cos() * dist;
            let z = at[2] + angle.sin() * dist;
            let top = at[1] + 5.0;
            let Some(hit) = level.clip(host, [x, top, z], [x, at[1] - 6.0, z], ClipBlock::Collider, ClipFluid::Any).filter(|h| !h.miss)
            else {
                continue;
            };
            let y = hit.location[1];
            if top - y < 0.2 {
                continue;
            }
            let cell = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
            if level.fluid_height(host, cell).is_some_and(|h| h > 0.0) {
                continue;
            }
            let candidate = [x, y, z];
            if distance(candidate, danger) > cur_far + 1.5 {
                return Some(candidate);
            }
            if fallback.is_none() {
                fallback = Some(candidate);
            }
        }
    }
    fallback
}

fn face(e: EntityRef, host: &mut dyn ServerHost, at: [f64; 3], to: [f64; 3], away: bool) {
    let yaw = (at[0] - to[0]).atan2(to[2] - at[2]).to_degrees() as f32 + if away { 180. } else { 0. };
    e.set_rotation(host, yaw, 0.);
    e.set_head_yaw(host, yaw);
}

fn work_at(host: &dyn ServerHost, e: EntityRef, home: [f64; 3], pattern: &str) -> Option<[f64; 3]> {
    if pattern.is_empty() {
        return None;
    }
    let level = e.level(host)?;
    let [x, y, z] = home.map(|x| x.floor() as i32);
    let only = [pattern.to_owned()];
    // Ищем лишь при смене занятия, от центра кольцами по полу и на уровне рук.
    for r in 0i32..=10 {
        for i in -r..=r {
            for k in -r..=r {
                if i.abs().max(k.abs()) != r || i * i + k * k > 100 {
                    continue;
                }
                for j in [0, 1, -1, 2, -2] {
                    let at = [x + i, y + j, z + k];
                    if let Some(b) = level.block(host, at)
                        && matches(&only, &b.id(host))
                    {
                        return Some(at.map(|n| n as f64 + 0.5));
                    }
                }
            }
        }
    }
    None
}

impl Life {
    fn pose(&mut self, host: &mut dyn ServerHost, e: EntityRef, what: &str) {
        if self.shown == what {
            return;
        }
        self.shown = what.into();
        let name = if what.is_empty() { "stop" } else { what };
        if host.mods().get("saga_moves").is_some() {
            e.run_command_silent(host, &format!("saga_moves hold {name}"), PermissionLevel::Gamemasters);
        }
    }
    fn equip(&mut self, host: &mut dyn ServerHost, e: EntityRef, hand: &str) {
        if hand == self.hand {
            return;
        }
        if let Some(l) = host.living(e) {
            let item = Identifier::parse(hand).ok().and_then(|id| host.item_key(&id)).map(ItemStack::of);
            if l.set_equipment(host, EquipmentSlot::MainHand, item).is_ok() {
                self.hand = hand.into();
            }
        }
    }
    fn settle(&mut self, host: &mut dyn ServerHost, e: EntityRef, beast: &Beast) {
        if self.spoke_until > 0 {
            e.set_custom_name_visible(host, false);
            let _ = e.set_custom_name(host, (!beast.name.is_empty()).then(|| Text::literal(&beast.name)));
            self.spoke_until = 0;
        }
    }
}

impl Engine {
    /// Страх берёт зверей из логовищ, чьё полное здоровье не выше `health`.
    pub(crate) fn scare(&self, host: &dyn ServerHost, e: EntityRef, health: f64, ticks: u64) -> bool {
        let ours = self.beasts.lock().unwrap().iter().any(|b| b.entity == e);
        let weak = host.living(e).and_then(|l| l.max_health(host)).is_some_and(|h| f64::from(h) <= health);
        if ours && weak {
            self.scared.lock().unwrap().insert(e.id(), self.now() + ticks);
        }
        ours && weak
    }

    pub(crate) fn life_report(&self) -> BTreeMap<u32, String> {
        self.life
            .lock()
            .unwrap()
            .iter()
            .map(|(id, l)| {
                (
                    *id,
                    if l.dawn.active() {
                        "dawn".into()
                    } else if l.pursuit.returning.is_some() {
                        "return".into()
                    } else if l.fleeing {
                        "flee".into()
                    } else if l.fighting {
                        "battle".into()
                    } else {
                        l.shown.clone()
                    },
                )
            })
            .collect()
    }
    pub(crate) fn life_tick(&self, host: &mut dyn ServerHost, players: &Seen, now: u64) {
        if now % 4 != 3 && self.alerted.lock().unwrap().is_empty() {
            return;
        }
        let lib = self.lib();
        let all = self.beasts.lock().unwrap().clone();
        let scared = {
            let mut all = self.scared.lock().unwrap();
            all.retain(|_, until| *until > now);
            all.clone()
        };
        let mut lives = std::mem::take(&mut *self.life.lock().unwrap());
        lives.retain(|id, _| all.iter().any(|b| b.entity.id() == *id));
        let hit_alarm = std::mem::take(&mut *self.alerted.lock().unwrap());
        let mut alarm: BTreeSet<_> = hit_alarm.keys().copied().collect();
        let mut groups = BTreeMap::<&str, Vec<EntityRef>>::new();
        let mut shouts = Vec::new();
        let mut steps = BTreeMap::new();
        let dark = players.first().is_some_and(|(p, _)| night::abroad(self.clock(host, *p)));
        for b in &all {
            let (Some(den), Some(beast)) = (lib.dens.get(&b.den), lib.beasts.get(&b.beast)) else { continue };
            let busy = !den.life.is_empty() || !den.mood.is_empty();
            if b.entity.is_alive(host) != Some(true) {
                continue;
            }
            if night::nocturnal(den, beast) && (!dark || lives.get(&b.entity.id()).is_some_and(|life| life.dawn.active())) {
                if let Some(home) = lib.point(&den.at) {
                    let life = lives.entry(b.entity.id()).or_default();
                    if !life.dawn.active() {
                        self.strikes.lock().unwrap().retain(|strike| strike.attacker != b.entity);
                        self.cancel_aim(b.entity);
                        life.pose(host, b.entity, "");
                    }
                    life.dawn.retreat(host, players, b.entity, home, now);
                }
                continue;
            }
            if !busy
                && beast.attacks.is_empty()
                && b.entity.classification(host) != Some(MobCategory::Monster)
                && !beast.hostile
                && beast.flee == 0.
                && !scared.contains_key(&b.entity.id())
                && !lives.contains_key(&b.entity.id())
            {
                continue;
            }
            let e = b.entity;
            let Some(at) = e.position(host) else { continue };
            let Some(&(p, here)) = players.iter().min_by(|a, b| distance(a.1, at).total_cmp(&distance(b.1, at))) else { continue };
            let far = distance(at, here);
            if far > VANISH {
                continue;
            }
            let Some(mob) = host.mob(e) else { continue };
            let life = lives.entry(e.id()).or_default();
            if hit_alarm.contains_key(&e.id()) {
                life.pursuit.hit(now);
            }
            if let Some(home) = lib.point(&den.at)
                && life.pursuit.returning.is_some()
            {
                let interrupt = hit_alarm.contains_key(&e.id())
                    || scared.contains_key(&e.id())
                    || (life.pursuit.approached_again(far) && p.is_spectator(host) == Some(false) && p.is_creative(host) != Some(true));
                if life.pursuit.walk_back(host, mob, home, now, interrupt) {
                    continue;
                }
                if !busy {
                    mob.set_no_ai(host, false);
                    mob.set_navigation_ticks(host, false);
                }
                if interrupt {
                    alarm.insert(e.id());
                }
            }
            if !busy && mob.target(host).is_some_and(|t| t.entity() == p.entity()) {
                life.fighting = true;
            }
            life.limp = crate::hero::adjust_pace(host, mob.living(), life.limp, true);
            if life.spoke_until > 0 && now >= life.spoke_until {
                life.settle(host, e, beast);
            }
            if self.aiming(e) {
                continue;
            }
            let low = beast.flee > 0.
                && mob.living().health(host).is_some_and(|h| h <= beast.flee as f32 * mob.living().max_health(host).unwrap_or(1.));
            let panic = herd_panic(&den.mood, beast.hostile, beast.damage.unwrap_or_default(), hit_alarm.contains_key(&e.id()));
            if alarm.contains(&e.id()) {
                shouts.push((at, den.alarm, panic));
            }
            if !busy || life.fighting || life.fleeing || low || scared.contains_key(&e.id()) {
                continue;
            }
            let startled = life.startled;
            if alarm.contains(&e.id()) {
                continue;
            }
            if let Some(until) = startled {
                if now < until {
                    continue;
                }
                if den.mood == "wary" && far > den.notice {
                    life.startled = None;
                    life.pose(host, e, "");
                } else {
                    alarm.insert(e.id());
                    shouts.push((at, den.alarm, panic));
                    continue;
                }
            }
            let dir = look(e.rotation(host).unwrap_or_default());
            let ahead = (here[0] - at[0]) * dir[0] + (here[2] - at[2]) * dir[2] >= 0.;
            let asleep = life.job.as_ref().is_some_and(|a| a.job == "sleep");
            let deer = is_deer(beast);
            // Снаряжение и шаг общие для всех зверей, которые видят этого героя в том же такте.
            let &(scent, sneak, sprint) = &*steps.entry(p.uuid()).or_insert_with(|| {
                (
                    self.beast_notice_mult(host, p),
                    p.entity().is_shift_key_down(host) == Some(true),
                    p.entity().is_sprinting(host) == Some(true),
                )
            });
            let detect = beast_notice_dist(den.notice, scent, ahead, sneak, asleep, deer);
            let mut detect = footsteps(detect, den.notice * scent, sprint && !sneak, asleep);
            if den.night == Some(true)
                && beast.hostile
                && let Some(job) = &life.job
            {
                detect = patrol_radius(detect, den.notice * scent, &job.job, sneak);
            }
            if far <= detect
                && p.is_creative(host) != Some(true)
                && p.is_spectator(host) == Some(false)
                && p.entity().is_alive(host) == Some(true)
                && p.entity().eye_position(host).is_some_and(|eye| crate::law::visible(host, e, eye))
            {
                if deer {
                    // Олени не замирают на месте: сразу срываются и отпрыгивают прочь.
                    life.hop_pending = true;
                    alarm.insert(e.id());
                    shouts.push((at, den.alarm, panic));
                } else {
                    mob.stop(host);
                    face(e, host, at, here, false);
                    life.startled = Some(now + (den.startle * 20.) as u64);
                    life.pose(host, e, if den.mood == "wary" { "taunt" } else { "startle" });
                }
                continue;
            }
            if life.job.is_none() || now >= life.until {
                if let Some(job) = life.job.take().and_then(|j| j.then).filter(|a| self.check(host, p, &a.conds)) {
                    self.assign(host, life, e, *job, lib.point(&den.at).unwrap_or(at), now);
                } else {
                    life.pose(host, e, "");
                    life.equip(host, e, "");
                    groups.entry(&b.den).or_default().push(e);
                }
            }
        }
        // Одно решение на всю группу, одна продолжительность для пары.
        for (id, mut free) in groups {
            let den = &lib.dens[id];
            let Some(home) = lib.point(&den.at) else { continue };
            let p = players.iter().min_by(|a, b| distance(a.1, home).total_cmp(&distance(b.1, home))).unwrap().0;
            let choices: Vec<_> = den.life.iter().filter(|a| self.check(host, p, &a.conds)).collect();
            while !free.is_empty() {
                let possible: Vec<_> = choices.iter().copied().filter(|a| a.count <= free.len()).collect();
                let Some(job) = possible.get((self.roll() * possible.len() as f64) as usize) else { break };
                let group = free.split_off(free.len() - job.count);
                let mut until = 0;
                for (i, &e) in group.iter().enumerate() {
                    let state = lives.get_mut(&e.id()).unwrap();
                    self.assign(host, state, e, (*job).clone(), home, now);
                    if i == 0 {
                        until = state.until;
                    }
                    state.until = until;
                    state.mate = (group.len() > 1).then(|| group[(i + 1) % group.len()]);
                }
            }
        }
        for b in &all {
            let e = b.entity;
            let Some(l) = lives.get_mut(&e.id()) else { continue };
            let (Some(den), Some(beast), Some(at), Some(mob)) =
                (lib.dens.get(&b.den), lib.beasts.get(&b.beast), e.position(host), host.mob(e))
            else {
                continue;
            };
            let Some(&(p, here)) = players.iter().min_by(|a, b| distance(a.1, at).total_cmp(&distance(b.1, at))) else { continue };
            let far = distance(at, here);
            if l.dawn.active() || l.pursuit.returning.is_some() || far > VANISH || self.aiming(e) {
                continue;
            }
            let quiet = !den.life.is_empty() || !den.mood.is_empty();
            let was_hit = hit_alarm.contains_key(&e.id());
            let raised = alarm.contains(&e.id()) || shouts.iter().any(|&(pos, r, panic)| hears_alarm(pos, r, panic, at, &den.mood));
            let low = beast.flee > 0.
                && mob.living().health(host).is_some_and(|h| h <= beast.flee as f32 * mob.living().max_health(host).unwrap_or(1.));
            let spook = scared.contains_key(&e.id());
            if l.spooked && !spook {
                // Страх прошёл: снова в драку, если не ранен и не из пугливых.
                l.spooked = false;
                if !low && den.mood != "timid" {
                    (l.fleeing, l.fighting) = (false, true);
                    mob.stop(host);
                    mob.set_no_ai(host, false);
                    mob.set_navigation_ticks(host, false);
                    let target = host.living(p.entity());
                    mob.set_target(host, target);
                }
            }
            if raised && !spook || (low || spook) && !l.fleeing {
                if den.mood == "timid"
                    && !l.dropped
                    && !l.hand.is_empty()
                    && let Some(stack) = mob.living().hand_item(host, Hand::Main)
                {
                    l.equip(host, e, "");
                    if l.hand.is_empty() {
                        let _ = e.spawn_at_location(host, stack, 0.5);
                        l.dropped = true;
                    }
                }
                let want_flee = should_flee(&den.mood, beast.hostile, beast.damage.unwrap_or(0.0), low, spook, was_hit);
                if want_flee && (!l.fleeing || was_hit) && (is_deer(beast) || is_beetle(beast)) {
                    l.hop_pending = true;
                }
                l.spooked = spook;
                l.fleeing = want_flee;
                l.fighting = !l.fleeing;
                l.flee_at = 0;
                l.startled = None;
                l.job = None;
                l.settle(host, e, beast);
                l.pose(host, e, "");
                let bow = if !l.fleeing && beast.attacks.iter().any(crate::play::bow_attack) {
                    den.life.iter().map(|job| job.hand.as_str()).find(|id| crate::people::is_bow(id)).unwrap_or_default()
                } else {
                    ""
                };
                l.equip(host, e, bow);
                if l.fleeing {
                    mob.set_target(host, None);
                    mob.set_no_ai(host, true);
                    mob.set_navigation_ticks(host, true);
                    self.strikes.lock().unwrap().retain(|s| s.attacker != e);
                } else {
                    mob.set_no_ai(host, false);
                    mob.set_navigation_ticks(host, false);
                    // Удар защитника не должен снова натравливать зверя на героя.
                    // Окрик стаи не перебивает уже начавшийся поединок со стражем.
                    let by = hit_alarm.get(&e.id()).copied().or_else(|| mob.target(host).map(|t| t.entity().id()));
                    let defender = by
                        .filter(|&id| self.is_townsman(id) || self.is_follower(id))
                        .and_then(|id| host.entity(id))
                        .filter(|&t| !self.down(t) && t.is_alive(host) == Some(true) && t.level(host) == e.level(host));
                    if let Some(t) = defender {
                        let target = host.living(t);
                        mob.set_target(host, target);
                    } else if p.is_creative(host) != Some(true) && p.is_spectator(host) == Some(false) {
                        let target = host.living(p.entity());
                        mob.set_target(host, target);
                    }
                }
            }
            if l.fleeing {
                let deer = is_deer(beast);
                let beetle = is_beetle(beast);
                let calm_dist = if deer { 24.0 } else { 18.0 };
                if !spook && !low && far > calm_dist && mob.is_done(host) != Some(false) {
                    l.fleeing = false;
                    l.flee_at = 0;
                    l.hop_pending = false;
                    if !quiet {
                        mob.set_no_ai(host, false);
                        mob.set_navigation_ticks(host, false);
                    }
                    continue;
                }
                // После удара моба подбрасывает: ждём приземления, иначе навигатор отвергает любой путь.
                let grounded = e.on_ground(host) != Some(false);
                if grounded && (raised || now >= l.flee_at || mob.is_done(host) != Some(false)) {
                    let away = std::array::from_fn(|i| if i == 1 { 0. } else { (at[i] - here[i]) / far.max(0.1) });
                    if l.hop_pending {
                        l.hop_pending = false;
                        if deer {
                            e.push(host, [away[0] * 0.42, 0.30, away[2] * 0.42]);
                        } else if beetle {
                            e.push(host, [away[0] * 0.25, 0.14, away[2] * 0.25]);
                        }
                    }
                    let speed = if deer {
                        1.55
                    } else if beetle {
                        1.5
                    } else if low {
                        1.22
                    } else {
                        1.4
                    };
                    let goal = e
                        .level(host)
                        .and_then(|lvl| find_flee_goal(host, lvl, at, here, &[12.0, 9.0, 6.0]))
                        .unwrap_or_else(|| along(at, away, 10.));
                    face(e, host, at, goal, false);
                    let moved = mob.move_to(host, goal, speed);
                    if !moved {
                        if beast.hostile && beast.damage.unwrap_or(0.0) > 0.0 && !spook && far < 5.0 {
                            l.fleeing = false;
                            l.fighting = true;
                            mob.set_no_ai(host, false);
                            mob.set_navigation_ticks(host, false);
                            if p.is_creative(host) != Some(true) && p.is_spectator(host) == Some(false) {
                                let target = host.living(p.entity());
                                mob.set_target(host, target);
                            }
                            continue;
                        }
                        e.push(host, [away[0] * 0.3, 0.18, away[2] * 0.3]);
                    }
                    l.flee_at = now + 12;
                }
                continue;
            }
            if l.fighting || !quiet {
                let target = mob.target(host).map(|t| t.entity());
                let valid =
                    p.is_creative(host) != Some(true) && p.is_spectator(host) == Some(false) && p.entity().is_alive(host) == Some(true);
                if l.fighting && target.is_none_or(|t| t == p.entity()) {
                    let home = lib.point(&den.at).unwrap_or(at);
                    let shadow = quiet
                        && far > den.notice * 0.9
                        && (p.entity().is_shift_key_down(host) == Some(true) || self.is_night(host, p))
                        && crate::mastery::has_milestone(&state::load(host, p.uuid()), "stealth", 75);
                    let seen = far < 5. || mob.living().has_line_of_sight(host, p.entity()) == Some(true);
                    if !valid || l.pursuit.escape(now, far, distance(at, home), den, seen, shadow) {
                        l.fighting = false;
                        l.startled = None;
                        l.job = None;
                        self.strikes.lock().unwrap().retain(|s| s.attacker != e);
                        l.pursuit.recall(host, mob, now);
                        mob.move_to(host, home, 0.95);
                        continue;
                    }
                    if target.is_some()
                        && self.is_safe(at)
                        && let Some(guard) = self.guard_in_way(host, e, at, here)
                        && let Some(defender) = host.living(guard)
                    {
                        mob.stop(host);
                        mob.set_target(host, Some(defender));
                        continue;
                    }
                    // На коротком разрыве видимости стая ищет героя, но не преследует его через весь лес.
                    if target.is_none() && seen {
                        let t = host.living(p.entity());
                        mob.set_target(host, t);
                    }
                }
                if let Some(t) = target {
                    if self.try_ranged(host, p, e, t, &beast.attacks, false) {
                        continue;
                    }
                    // Пока тянется за следующей стрелой, лучник удерживает
                    // позицию. Потерял просвет или подпустил вплотную — двигается.
                    if l.fighting
                        && crate::people::is_bow(&l.hand)
                        && let Some(to) = t.position(host)
                        && beast.attacks.iter().any(|a| crate::play::bow_attack(a) && (a.range[0]..=a.range[1]).contains(&distance(at, to)))
                        && crate::people::Shot::clear(host, e, t).is_some()
                    {
                        mob.stop(host);
                        mob.set_no_ai(host, true);
                        mob.set_navigation_ticks(host, false);
                        face(e, host, at, to, false);
                        continue;
                    }
                }
                if l.fighting && mob.no_ai(host) == Some(true) {
                    mob.set_no_ai(host, false);
                    mob.set_navigation_ticks(host, false);
                }
                continue;
            }
            if l.startled.is_some() {
                continue;
            }
            let Some(job) = l.job.clone() else { continue };
            let buddy = l.mate.and_then(|m| m.position(host));
            let goal = l
                .work
                .or_else(|| job.at.get(l.route).and_then(|s| lib.point(s)))
                .or_else(|| if matches!(job.job.as_str(), "squabble" | "dice") { buddy } else { None });
            if let Some(goal) = goal {
                let close = if l.work.is_some() || buddy == Some(goal) { 2.2 } else { 1.1 };
                if distance(at, goal) > close {
                    if now >= l.walk_at || mob.is_done(host) != Some(false) {
                        mob.move_to(host, goal, 0.7);
                        l.walk_at = now + 20;
                    }
                    l.pose(host, e, if job.job == "carry" { "carry" } else { "" });
                    continue;
                }
                mob.stop(host);
                if job.at.len() > 1 {
                    l.route = (l.route + 1) % job.at.len();
                }
            }
            if let Some(to) = buddy.or(goal) {
                face(e, host, at, to, job.job == "sulk");
            }
            l.pose(host, e, &job.job);
            if job.job == "practice" && now % 80 == 0 {
                self.spark(host, e, "");
            }
            if !job.barks.is_empty() && far < 20. && now >= l.bark {
                let text = &job.barks[(self.roll() * job.barks.len() as f64) as usize];
                let _ = e.set_custom_name(host, Some(Text::literal(text)));
                e.set_custom_name_visible(host, true);
                l.spoke_until = now + 50;
                // Соседи говорят вразнобой.
                l.bark = now + 110 + (self.roll() * 80.) as u64;
            }
        }
        *self.life.lock().unwrap() = lives;
    }

    fn assign(&self, host: &mut dyn ServerHost, l: &mut Life, e: EntityRef, job: Activity, home: [f64; 3], now: u64) {
        let [lo, hi] = job.seconds;
        l.until = now + ((lo + (hi - lo) * self.roll()) * 20.) as u64;
        l.route = 0;
        l.work = work_at(host, e, job.at.first().and_then(|s| self.lib().point(s)).unwrap_or(home), &job.block);
        l.equip(host, e, &job.hand);
        l.bark = l.bark.max(now + (self.roll() * 70.) as u64);
        l.job = Some(job);
    }

    pub(crate) fn spark(&self, host: &mut dyn ServerHost, e: EntityRef, school: &str) {
        let lib = self.lib();
        let particle = lib.schools.get(school).map(|s| s.gather.as_str()).filter(|s| !s.is_empty()).unwrap_or("minecraft:enchanted_hit");
        e.run_command_silent(
            host,
            &format!("execute at @s anchored eyes positioned ^-0.3 ^-0.35 ^0.8 run particle {particle} ~ ~ ~ 0.1 0.1 0.1 0.02 5 force"),
            PermissionLevel::Gamemasters,
        );
        crate::sound::world(host, e, "common:magic.cast", 0.35);
    }
}

#[test]
fn deer_panic_does_not_skip_the_boars_warning() {
    let (at, near) = ([0., 70., 0.], [4., 70., 0.]);
    let rustle = herd_panic("timid", false, 0., false);
    let shot = herd_panic("timid", false, 0., true);
    assert!(hears_alarm(at, 10., rustle, near, "timid"));
    assert!(!hears_alarm(at, 10., rustle, near, "wary"));
    assert!(!hears_alarm(at, 10., rustle, near, ""));
    assert!(hears_alarm(at, 10., shot, near, "wary"));
    assert!(!hears_alarm(at, 3., shot, near, "wary"));
    assert!(!herd_panic("timid", true, 1., false));
}

#[test]
fn asleep_behind_and_sneaking() {
    assert_eq!(notices(12., true, false, false), 12.);
    assert_eq!(notices(12., false, false, false), 4.);
    assert_eq!(notices(12., false, true, false), 2.);
    assert_eq!(notices(12., true, true, true), 1.5);
    assert!(footsteps(4., 12., true, false) > 8.);
    assert_eq!(footsteps(2., 12., false, false), 2.);
    assert_eq!(footsteps(1.5, 12., true, true), 1.5);
}

#[test]
fn patrols_can_notice_a_passer_by_without_giving_up_stealth_or_sleep() {
    let rear = notices(16., false, false, false);
    assert!(patrol_radius(rear, 16., "sniff", false) > 13.);
    assert!(patrol_radius(rear, 16., "watch", false) > 10.);
    assert_eq!(patrol_radius(16., 16., "watch", false), 16.);
    assert_eq!(patrol_radius(1.5, 16., "sleep", false), 1.5);
    assert_eq!(patrol_radius(rear, 16., "groom", false), rear);
    for job in ["sniff", "watch"] {
        let hidden = notices(16., false, true, false);
        assert_eq!(patrol_radius(hidden, 16., job, true), hidden);
        assert!(patrol_radius(rear, 16. * 0.65, job, false) < 9.);
    }
}

#[test]
fn deer_hears_standing_player_from_any_side_while_stealth_allows_stalking() {
    // Стоящий игрок (не в приседе): олень чует спереди на 8.5+ и со спины на 7.2+ блоков.
    assert!(beast_notice_dist(7.0, 1.0, true, false, false, true) >= 8.5);
    assert!(beast_notice_dist(7.0, 1.0, false, false, false, true) >= 7.0);
    // В приседе можно подкрасться заметно ближе.
    assert!(beast_notice_dist(7.0, 1.0, true, true, false, true) < 5.0);
    assert!(beast_notice_dist(7.0, 1.0, false, true, false, true) < 2.0);
}

#[test]
fn timid_and_hostile_and_fox_flee_rules_behave_distinctly() {
    // Олень и навозный жук (мирные, timid) всегда бегут — и при подходе, и при ударе.
    assert!(should_flee("timid", false, 0.0, false, false, false));
    assert!(should_flee("timid", false, 0.0, false, false, true));
    // Мелкий гоблин (hostile, damage > 0, timid): при подходе бежит (smoke.py: роняет палку),
    // при ударе с высоким HP огрызается, при ранении (low) убегает.
    assert!(should_flee("timid", true, 1.0, false, false, false));
    assert!(!should_flee("timid", true, 1.0, false, false, true));
    assert!(should_flee("timid", true, 1.0, true, false, true));
    // Лиса (mood == "", damage: 1, flee: 0.5): сначала кусает, а после ранения (low) убегает!
    assert!(!should_flee("", false, 1.0, false, false, false));
    assert!(should_flee("", false, 1.0, true, false, true));
}
