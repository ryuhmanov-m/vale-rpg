//! Жители: движок сам ставит их у точек, водит по расписанию и убирает, когда рядом никого.
//! В сохранение мира жители не попадают, поэтому двойников и пропаж не бывает.
//! Каждого трогаем раз в секунду, и только если рядом есть игрок.
mod bow;
pub(crate) use bow::{Shot, bow as is_bow};
mod follow;
pub use follow::Follower;
mod fear;
mod footwork;
mod street;
mod strike;
mod travel;
pub use strike::{Melee, Strike};
mod voice;
pub use voice::Calls;
mod watch;
use crate::data::*;
use crate::hero::hour;
use crate::play::{Ctx, Engine, colored, distance, note, npc_tag, quoted};
use crate::state;
use mod_api::*;
use saga_protocol::locale::tr;
pub use watch::NpcWarn;

/// Команда жителей в самой игре: только чтобы не сталкивались.
pub const TEAM: &str = "saga.people";
const APPEAR: f64 = 96.0;
const VANISH: f64 = 128.0;
/// Ближе этого житель смотрит на героя и может заговорить.
const NOTICE: f64 = 6.0;
const PACE: f64 = 0.4;

#[derive(Clone, Default)]
pub struct Person {
    entity: Option<EntityRef>,
    // Даже после ухода: при сохранении Horizon ещё помнит номер прежнего тела.
    last_uuid: Option<u128>,
    walking: bool,
    post_until: u64,
    facing_until: u64,
    stealth_look_at: u64,
    stealth_remark_at: u64,
    patrol: Option<(f64, usize, u64)>,
    /// Сидит: место на скамье и клетка, откуда сел.
    seated: Option<([f64; 4], [f64; 4])>,
    /// Спит: место на кровати и клетка, откуда лёг.
    asleep: Option<([f64; 4], [f64; 4])>,
    /// Занятие, если дошёл до места, и движение, которое показываем сейчас.
    job: String,
    breather: Option<&'static str>,
    shown: String,
    shown_at: u64,
    /// Ноги и шея работают только у тех, кому они сейчас нужны.
    awake: bool,
    pub(crate) tries: u32,
    /// Цель текущего пути и разовое поручение из сцены.
    destination: Option<[f64; 3]>,
    order: Option<[f64; 4]>,
    departure: travel::Departure,
    retry_at: u64,
    last: [f64; 3],
    /// Своё место у точки: какое по счёту, для какого занятия и где вышло.
    place: Option<([f64; 4], usize, String, Place)>,
    bark_at: u64,
    spark_at: u64,
    down: u64,
    fright: Option<fear::Fright>,
    battle: u64,
    chasing: Option<watch::Chase>,
    wind_bit: bool,
    hurt_at: Option<u64>,
    hurt_ready: u64,
    weapon: String,
    chat_at: u64,
    roaming: Option<([f64; 3], u64)>,
}

/// Где стоять и, если место сидячее или спальное, где сидеть/лежать.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    stand: [f64; 4],
    seat: Option<[f64; 4]>,
    bed: Option<[f64; 4]>,
}

pub type Seen = Vec<(PlayerRef, [f64; 3])>;

fn nearest(players: &Seen, at: [f64; 3]) -> Option<(PlayerRef, f64)> {
    players.iter().map(|(p, here)| (*p, distance(*here, at))).min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Подходящая смена в этот час с учётом условий `day[].if` (берётся последняя подходящая по времени и условиям).
pub fn active_shift<'a>(npc: &'a Npc, hour: f64, mut ok: impl FnMut(&[crate::cond::Cond]) -> bool) -> Option<&'a Hour> {
    let matching: Vec<&Hour> = npc.day.iter().filter(|d| ok(&d.conds)).collect();
    matching.iter().rev().copied().find(|d| d.from <= hour).or_else(|| matching.last().copied())
}

/// Где житель должен быть в этот час и чем занят (с учётом условий смен).
pub fn post_for<'a>(npc: &'a Npc, hour: f64, ok: impl FnMut(&[crate::cond::Cond]) -> bool) -> Option<(&'a Spot, &'a str)> {
    active_shift(npc, hour, ok).map(|d| (&d.at, d.job.as_str())).or(npc.at.as_ref().map(|a| (a, "")))
}

/// Где житель должен быть в этот час и чем занят (без проверки условий — для статических проверок).
pub fn post(npc: &Npc, hour: f64) -> Option<(&Spot, &str)> {
    post_for(npc, hour, |_| true)
}

/// Разные жесты короткой передышки по профессии/занятию и инструменту в руке (вместо одного зевка всем).
pub fn breather_pose(id: &str, job: &str, weapon: &str, now: u64) -> &'static str {
    let variants: &[&str] = if crate::law::armed(weapon) {
        &["watch", "lean"]
    } else {
        match job {
            "hammer" => &["warm", "watch", "drink"],
            "stir" => &["drink", "watch", "warm"],
            "count" => &["watch", "scratch", "lean"],
            "polish" | "whittle" => &["watch", "lean", "scratch"],
            "sweep" | "dig" => &["lean", "watch", "yawn"],
            _ => &["watch", "lean", "yawn"],
        }
    };
    let cycle = (now / 1100).wrapping_add(person_uuid(id) as u64) as usize;
    variants[cycle % variants.len()]
}

/// Гостям, которые ищут скамью, не нужно выстраиваться впереди хозяина заведения.
fn turn_at(lib: &Library, id: &str, spot: [f64; 4], hour: f64) -> usize {
    let own = post(&lib.npcs[id], hour).is_some_and(|(_, job)| job == "sit");
    lib.neighbours[&spot_key(spot)]
        .iter()
        .filter(|other| {
            let Some((at, job)) = post(&lib.npcs[*other], hour) else {
                return false;
            };
            (job == "sit", other.as_str()) < (own, id) && lib.at(at) == Some(spot)
        })
        .count()
}

// В корчме и за обедом торговец разговаривает с соседями, но товар не расхваливает.
fn calls_out(job: &str, seller: bool) -> bool {
    job != "sleep" && !(seller && matches!(job, "sit" | "eat" | "drink" | "yawn"))
}

/// Куда смотрит тот, кто стоит в `a` и повёрнут к `b`.
fn facing(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).atan2(b[2] - a[2]).to_degrees()
}

/// Сесть или встать можно лишь с соседней клетки. Старое место у кровати не должно
/// возвращать туда человека, которого уже оттолкнули или увели.
fn beside_pose(at: [f64; 3], [x, y, z, _]: [f64; 4]) -> bool {
    (at[0] - x).hypot(at[2] - z) <= 1.6 && (at[1] - y).abs() <= 1.25
}

fn align_pose(host: &mut dyn ServerHost, e: EntityRef, to: [f64; 4]) -> bool {
    e.position(host).is_some_and(|at| beside_pose(at, to)) && e.teleport_to(host, [to[0], to[1], to[2]], Some([to[3] as f32, 0.0]))
}

/// Места вокруг точки кольцами: 6 в двух шагах, 12 в четырёх, дальше по 18.
fn ring([x, y, z, _]: [f64; 4], n: usize) -> [f64; 4] {
    let (row, i, of) = match n {
        0 => return [x, y, z, 0.0],
        1..=6 => (1.0, n - 1, 6),
        7..=18 => (2.0, n - 7, 12),
        _ => (3.0 + ((n - 19) / 18) as f64, (n - 19) % 18, 18),
    };
    let turn = i as f64 / of as f64 * std::f64::consts::TAU;
    let (dx, dz) = (turn.cos() * row * 2.2, turn.sin() * row * 2.2);
    // Середина клетки: дорога ведёт именно туда, на край клетки житель не дойдёт.
    [(x + dx).floor() + 0.5, y, (z + dz).floor() + 0.5, dx.atan2(-dz).to_degrees()]
}

/// В тесном помещении начинаем со стороны посетителей перед прилавком.
fn neighbours([x, y, z, yaw]: [f64; 4]) -> impl Iterator<Item = [f64; 4]> {
    let angle = yaw.to_radians();
    [2., 1., 3.].into_iter().flat_map(move |r| {
        [0., 45., -45., 90., -90., 135., -135., 180.].into_iter().map(move |a: f64| {
            let (s, c) = (angle + a.to_radians()).sin_cos();
            let at = [(x - s * r).floor() + 0.5, y, (z + c * r).floor() + 0.5];
            [at[0], y, at[2], facing(at, [x, y, z])]
        })
    })
}

/// Люди сделаны на основе чудовища, но чудовищами не считаются.
pub fn is_person(host: &dyn Host, kind: &str) -> bool {
    host.entity_type_in_tag(kind, "common:people")
}

/// Номер первого появления. Сюжет узнаёт жителя по неизменному тегу npc_tag.
fn person_uuid(id: &str) -> u128 {
    // FNV-1a: одинаково при каждом запуске.
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for b in id.bytes() {
        h = (h ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    h
}

impl Person {
    fn set_job(&mut self, id: &str, job: &str, weapon: &str, lantern: bool, now: u64) {
        self.job = if self.walking || matches!(job, "sit" | "sleep") { String::new() } else { job.to_string() };
        // Короткий жест не заменяет само занятие, в том числе у стражника с рабочим топором.
        let pause = if matches!(job, "hammer" | "whittle") && weapon.split([':', '_']).any(|part| part == "axe") { 4 } else { 9 };
        self.breather = (!lantern && is_work_job(&self.job) && ((now / 20).wrapping_add(person_uuid(id) as u64) % 55) >= 55 - pause)
            .then(|| breather_pose(id, job, weapon, now));
    }

    fn leave_world(&mut self, departure: travel::Departure) {
        if self.entity.take().is_some() {
            self.departure = departure;
        }
        self.destination = None;
        self.walking = false;
        self.tries = 0;
    }

    fn patrol(&mut self, shift: &Hour, now: u64) -> usize {
        let (from, i, until) = self.patrol.get_or_insert((shift.from, 0, 0));
        if *from != shift.from || *i >= shift.walk.len() {
            (*from, *i, *until) = (shift.from, 0, 0);
        } else if *until != 0 && now >= *until {
            *i = (*i + 1) % shift.walk.len();
            *until = 0;
        }
        *i
    }

    fn next_uuid(&self, id: &str) -> u128 {
        self.last_uuid.map_or_else(|| person_uuid(id), |old| old.wrapping_add(1))
    }
}

impl Engine {
    /// Обновляем уже существующих жителей и зверей только после смены словаря.
    /// Не держим замки во время вызовов Horizon.
    pub fn refresh_names(&self, host: &mut dyn ServerHost) {
        let lib = self.lib();
        let mut names: Vec<(EntityRef, &str)> =
            self.people.lock().unwrap().iter().filter_map(|(id, person)| Some((person.entity?, lib.npcs.get(id)?.name.as_str()))).collect();
        names.extend(self.beasts.lock().unwrap().iter().filter_map(|b| Some((b.entity, lib.beasts.get(&b.beast)?.name.as_str()))));
        for live in self.live.lock().unwrap().values_mut() {
            // Спутник-человек уже есть среди жителей. Приручённый зверь
            // не относится ни к одной из нор.
            if let Some(friend) = &live.companion
                && let Some(id) = friend.id.strip_prefix("beast:")
                && let Some(beast) = lib.beasts.get(id)
            {
                names.push((friend.entity, &beast.name));
            }
            for (_, _, speaker, text) in &mut live.heard_lines {
                *speaker = crate::locale::saved(speaker);
                *text = crate::locale::saved(text);
            }
        }
        for (entity, name) in names {
            let _ = entity.set_custom_name(host, (!name.is_empty()).then(|| Text::literal(name)));
        }
    }

    pub fn hear_blow(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef, target: [f64; 3]) {
        self.distract_person(host, id, e, target, 20);
    }

    pub fn distract_person(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef, target: [f64; 3], ticks: u64) {
        if self.talking(e) || self.person(id, |p| p.chasing.is_some()) {
            return;
        }
        if let Some(at) = e.position(host) {
            e.set_head_yaw(host, facing(at, target) as f32);
            self.person(id, |p| p.facing_until = self.now() + ticks);
        }
        if let Some(m) = host.mob(e) {
            m.look_at(host, target);
        }
    }

    /// Естественная реакция жителя на крадущегося героя в зоне настороженности (`alert == 2`):
    /// поворот головы в сторону шороха (не ломая сон, разговор и работу) и редкая тихая реплика.
    pub(crate) fn stealth_react_resident(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        id: &str,
        e: EntityRef,
        target: [f64; 3],
        now: u64,
        player_in_combat: bool,
    ) -> crate::crime::StealthReaction {
        if self.is_gone(host, player, id) {
            return crate::crime::StealthReaction { should_look: false, should_remark: false };
        }
        let talking = self.talking(e);
        let asleep_pose = e.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping"));
        let in_duel = crate::duel::is_target(player.uuid(), e.id());
        let player_remark_ready_at = self.live(player.uuid(), |l| l.stealth_remark_at);
        let (check, seated) = self.person(id, |p| {
            let awake = !asleep_pose && p.asleep.is_none() && p.down == 0;
            let resident_talking = talking || p.job == "talk";
            let resident_in_combat =
                in_duel || p.chasing.is_some() || p.fright.is_some_and(|f| f.active(now)) || (p.battle > 0 && now <= p.battle + 120);
            (
                crate::crime::StealthReactionCheck {
                    alert: 2,
                    is_crouching: true,
                    resident_awake: awake,
                    resident_talking,
                    resident_in_combat,
                    player_in_combat,
                    now,
                    look_ready_at: p.stealth_look_at,
                    remark_ready_at: p.stealth_remark_at,
                    player_remark_ready_at,
                },
                p.seated.map(|(seat, _)| seat),
            )
        });
        let reaction = crate::crime::evaluate_stealth_reaction(check);
        if reaction.should_look {
            if let Some(at) = e.position(host) {
                if let Some(seat) = seated {
                    let turn = (facing(at, target) - seat[3] + 540.0).rem_euclid(360.0) - 180.0;
                    e.set_head_yaw(host, (seat[3] + turn.clamp(-75.0, 75.0)) as f32);
                } else {
                    e.set_head_yaw(host, facing(at, target) as f32);
                    if let Some(m) = host.mob(e) {
                        m.look_at(host, target);
                    }
                }
            }
            self.person(id, |p| {
                p.facing_until = p.facing_until.max(now + crate::crime::STEALTH_LOOK_HOLD);
                p.stealth_look_at = now + crate::crime::STEALTH_LOOK_COOLDOWN;
            });
        }
        if reaction.should_remark {
            let span = crate::crime::STEALTH_REMARK_MAX_COOLDOWN - crate::crime::STEALTH_REMARK_MIN_COOLDOWN;
            let cd = crate::crime::STEALTH_REMARK_MIN_COOLDOWN + (self.roll() * (span + 1) as f64) as u64;
            self.person(id, |p| p.stealth_remark_at = now + cd);
            self.live(player.uuid(), |l| l.stealth_remark_at = now + crate::crime::STEALTH_PLAYER_REMARK_COOLDOWN);
            let lines = crate::crime::stealth_alert_lines();
            let pick = ((self.roll() * lines.len() as f64) as usize).min(lines.len() - 1);
            let who = self.lib().npcs.get(id).map_or(tr("Житель", "Villager"), |n| n.name.as_str()).to_string();
            let _ = player.tell(host, colored(&format!("{who}: "), "#e8c872").append(colored(lines[pick], "#c8c8c8")));
        }
        reaction
    }

    pub fn talking(&self, e: EntityRef) -> bool {
        self.live.lock().unwrap().values().any(|l| l.partner.as_ref().is_some_and(|w| w.1 == e))
    }

    pub fn is_resident_entity(&self, e: EntityRef) -> bool {
        self.people.lock().unwrap().values().any(|p| p.entity == Some(e))
    }

    pub fn wake_person(&self, host: &mut dyn ServerHost, e: EntityRef) {
        let from = self.people.lock().unwrap().values_mut().find(|p| p.entity == Some(e)).and_then(|p| {
            let (_, from) = p.asleep.take()?;
            p.tries = 0;
            p.destination = None;
            p.job.clear();
            Some(from)
        });
        if let Some(from) = from {
            e.set_pose(host, Pose::Standing, false);
            align_pose(host, e, from);
        }
    }

    /// Сначала прерываем работу или сон, затем поворачиваемся к собеседнику.
    /// У сидящего разворачивается только голова, корпус остаётся на скамье.
    pub(crate) fn face_partner(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, e: EntityRef) {
        self.pause_for_talk(host, e);
        let seat = self.person(id, |p| p.seated.map(|(seat, _)| seat));
        self.turn_toward_player(host, player, id, e, seat, self.now());
    }

    fn pause_for_talk(&self, host: &mut dyn ServerHost, e: EntityRef) {
        self.wake_person(host, e);
        if let Some(m) = host.mob(e) {
            m.stop(host);
        }
        if let Some(p) = self.people.lock().unwrap().values_mut().find(|p| p.entity == Some(e)) {
            p.walking = false;
            p.destination = None;
            p.tries = 0;
            p.chasing = None;
        }
    }

    pub fn resident(&self, host: &dyn ServerHost, id: &str) -> Option<EntityRef> {
        let e = self.people.lock().unwrap().get(id)?.entity?;
        (e.is_alive(host) == Some(true)).then_some(e)
    }

    /// Проверяет, жив ли житель `id`, находится ли в пределах `radius` от точки `point` и не спит / не сидит в корчме.
    pub fn npc_working_near(&self, host: &dyn ServerHost, id: &str, point: [f64; 3], radius: f64) -> bool {
        let (e, ok_state) = {
            let people = self.people.lock().unwrap();
            let Some(p) = people.get(id) else { return false };
            let active =
                p.down == 0 && p.asleep.is_none() && p.seated.is_none() && !matches!(p.job.as_str(), "sleep" | "sit" | "drink" | "eat");
            (p.entity, active)
        };
        if !ok_state {
            return false;
        }
        let Some(e) = e else { return false };
        if e.is_alive(host) != Some(true) {
            return false;
        }
        e.position(host).is_some_and(|at| distance(at, point) <= radius)
    }

    /// Персонаж без расписания приходит из действия npc или с загруженным участком.
    pub fn recognize(&self, host: &dyn ServerHost, kind: &str, entity: u32) {
        let lib = self.lib();
        let Some(candidates) = lib.scripted.get(kind) else { return };
        let Some(e) = host.entity(entity) else { return };
        let Some(tags) = e.tags(host) else { return };
        let Some(id) = candidates.iter().find(|id| tags.contains(&npc_tag(id))) else { return };
        let Some(at) = e.position(host) else { return };
        self.person(id, |p| {
            p.entity = Some(e);
            p.last = at;
        });
    }

    pub fn reposition(&self, host: &mut dyn ServerHost, id: &str, at: [f64; 3]) {
        let old = self.person(id, |p| {
            p.last = at;
            p.walking = false;
            p.destination = None;
            p.tries = 0;
            p.awake = false;
            p.fright.take().and(p.entity)
        });
        if let Some(mob) = old.and_then(|e| host.mob(e)) {
            mob.stop(host);
            mob.set_navigation_ticks(host, false);
        }
    }

    fn person<T>(&self, id: &str, f: impl FnOnce(&mut Person) -> T) -> T {
        f(self.people.lock().unwrap().entry(id.to_string()).or_default())
    }

    pub fn people(&self, host: &mut dyn ServerHost, players: &Seen, now: u64) {
        // Работаем только в чётных фазах тика (0 и 2), не пересекаясь с логовами (фаза 1) и ИИ зверей (фаза 3).
        if now % 2 != 0 {
            return;
        }
        let lib = self.lib();
        let slot = ((now / 2) % 10) as usize;
        let mut spawned = 0usize;
        for bucket in [slot * 2, slot * 2 + 1] {
            if let Some(ids) = lib.residents.get(bucket) {
                for id in ids {
                    self.tend(host, &lib, players, id, &lib.npcs[id], now, &mut spawned);
                }
            }
        }
        self.brake(host);
        if now % 4 == 0 {
            self.doors(host, now);
        }
    }

    fn tend(&self, host: &mut dyn ServerHost, lib: &Library, players: &Seen, id: &str, npc: &Npc, now: u64, spawned: &mut usize) {
        if self.live.lock().unwrap().values().any(|l| l.companion.as_ref().is_some_and(|a| a.id == id)) {
            return;
        }
        let Some((first, _)) = players.first() else { return };
        let clock = self.clock(host, *first);
        let hour = hour(clock);
        let shift = active_shift(npc, hour, |conds| self.check(host, *first, conds));
        let Some((mut stop, job)) = shift.map(|d| (&d.at, d.job.as_str())).or(npc.at.as_ref().map(|a| (a, ""))) else { return };
        if let Some(e) = self.person(id, |p| p.entity)
            && self.talking(e)
        {
            self.pause_for_talk(host, e);
            return self.pose(host, e, false);
        }
        if let Some(d) = shift.filter(|d| !d.walk.is_empty()) {
            stop = &d.walk[self.person(id, |p| p.patrol(d, now))];
        } else {
            self.person(id, |p| p.patrol = None);
        }
        let order = self.person(id, |p| p.order);
        let Some(spot) = order.or_else(|| lib.at(stop)) else { return };
        let night_rest = (hour >= 22.0 || hour < 6.0)
            && npc.guard.is_none()
            && job.is_empty()
            && shift.is_none_or(|d| d.walk.is_empty() && d.with.is_empty());
        let job = if order.is_some() {
            ""
        } else if night_rest {
            "sleep"
        } else if self.has_moves(host) {
            job
        } else {
            ""
        };
        // Далеко от всех и самого жителя нет — делать нечего. При быстром беге подгружаем не больше 2 новых жителей за тик.
        let (absent, retry_at) = self.person(id, |p| {
            p.departure.forget_if_distant(players.iter().map(|&(_, at)| at));
            (p.entity.is_none(), p.retry_at)
        });
        if absent && (*spawned >= 2 || now < retry_at || nearest(players, [spot[0], spot[1], spot[2]]).is_none_or(|n| n.1 >= APPEAR)) {
            return;
        }
        let turn = if order.is_some() { 0 } else { turn_at(lib, id, spot, hour) };
        let place = self.place(host, id, spot, turn, job, now);
        let to = place.stand;
        let goal = [to[0], to[1], to[2]];
        let me = self.person(id, |p| p.clone());
        let found = me.entity.and_then(|e| Some((e, e.position(host)?))).filter(|(e, _)| e.is_alive(host) == Some(true));
        let Some((e, at)) = found else {
            if me.entity.is_some() {
                self.person(id, |p| p.leave_world(travel::Departure::Check(p.last)));
            }
            if *spawned >= 2 || self.resting(host, id, npc, clock) {
                return;
            }
            if let Some((p, _)) = players.iter().find(|(p, at)| distance(*at, goal) < APPEAR && !self.is_gone(host, *p, id)) {
                *spawned += 1;
                self.settle(host, *p, id, npc, to);
            }
            return;
        };
        let Some((player, far)) = nearest(players, at) else { return };
        self.person(id, |p| p.last = at);
        let tries = travel::stalled(&me, at, goal);
        if travel::can_unload(host, e, at, goal, far, nearest(players, goal).is_some_and(|(_, d)| d < APPEAR), tries) && e.discard(host) {
            self.person(id, |p| p.leave_world(travel::Departure::OutOfSight));
            return;
        }
        if self.duel_tick(host, players, id, e, at) {
            return;
        }
        if self.duty(host, players, id, npc, e, at) {
            return;
        }
        if now < me.post_until {
            return;
        }
        let casting = shift.filter(|d| d.job == "cast").map(|d| format!("cast_{}", d.school));
        let job = casting.as_deref().filter(|_| !job.is_empty()).unwrap_or(job);
        let weapon = shift.and_then(|d| d.weapon.as_ref()).unwrap_or(&npc.weapon);
        let carrying_lantern = matches!(weapon.as_str(), "minecraft:lantern" | "common:lantern" | "minecraft:soul_lantern");
        let job = if carrying_lantern && matches!(job, "yawn" | "drink" | "eat") { "watch" } else { job };
        self.equip_resident(host, id, e, weapon);
        let Some(mob) = host.mob(e) else { return };
        let busy = self.talking(e);
        let with = shift.map_or("", |d| d.with.as_str());
        let can_call = !npc.barks.is_empty() && calls_out(job, !npc.sell.is_empty());
        if !busy
            && job != "sleep"
            && me.asleep.is_none()
            && order.is_none()
            && far < 30.0
            && self.street(host, id, npc, e, at, spot, hour, player, far, now, with)
        {
            return;
        }
        if let Some((bed, _)) = me.asleep {
            if !busy && place.bed == Some(bed) && beside_pose(at, bed) {
                self.person(id, |p| p.last = at);
                return;
            }
            self.wake_person(host, e);
            return self.pose(host, e, false);
        }
        if let Some((seat, from)) = me.seated {
            if busy || place.seat == Some(seat) && beside_pose(at, seat) {
                let sees =
                    player.entity().position(host).is_some_and(|here| crate::law::visible(host, e, [here[0], here[1] + 1.2, here[2]]));
                if far >= NOTICE || !sees {
                    if now >= me.facing_until {
                        e.set_head_yaw(host, seat[3] as f32);
                    }
                } else if !busy && can_call && now >= me.bark_at {
                    self.bark(host, player, id, npc, now);
                }
                self.person(id, |p| p.last = at);
                return self.pose(host, e, false);
            }
            // Час вышел: встаёт и в следующий раз пойдёт.
            align_pose(host, e, from);
            self.person(id, |p| (p.seated, p.job) = (None, String::new()));
            return self.pose(host, e, false);
        }
        let flat = distance([at[0], 0.0, at[2]], [goal[0], 0.0, goal[2]]);
        let sitting = place.bed.is_some() || place.seat.is_some();
        let tolerance = if sitting || (me.walking && tries < 3) { 0.6 } else { 1.2 };
        let away = flat > tolerance
            || (at[1] - goal[1]).abs() > 0.65
            || flat > 0.6
                && !e
                    .level(host)
                    .is_some_and(|l| l.line_of_sight(host, [at[0], at[1] + 1., at[2]], [goal[0], goal[1] + 1., goal[2]]) == Some(true));
        let walking = away && !busy;
        if !walking && order.is_some() {
            self.person(id, |p| p.order = None);
        } else if !walking && let Some(d) = shift {
            self.person(id, |p| {
                if let Some((_, _, until)) = &mut p.patrol
                    && *until == 0
                {
                    *until = now.saturating_add((20. * d.pause) as u64);
                }
            });
        }
        let awake = walking || far < NOTICE + 2.0;
        if awake != me.awake {
            mob.set_navigation_ticks(host, awake);
        }
        if walking {
            let changed = !me.walking || me.destination != Some(goal);
            if changed || tries % 3 == 0 && (tries > 0 || mob.is_done(host) != Some(false)) {
                if changed || tries > 0 {
                    mob.stop(host);
                }
                self.walk(host, mob, at, goal, tries, PACE);
            }
        } else if me.walking {
            mob.stop(host);
        }
        let sees_player = !walking
            && far < NOTICE
            && player.entity().position(host).is_some_and(|here| crate::law::visible(host, e, [here[0], here[1] + 1.2, here[2]]));
        if !walking && now >= me.facing_until {
            if sees_player
                && !busy
                && with.is_empty()
                && job != "sleep"
                && let Some(here) = player.entity().position(host)
            {
                // Живые глаза: прохожий мягко провожает героя взглядом, только если видит его (не сквозь дверь).
                let want = facing(at, here);
                let delta = (want - to[3] + 540.0).rem_euclid(360.0) - 180.0;
                if delta.abs() <= 75.0 {
                    e.set_head_yaw(host, (to[3] + delta) as f32);
                }
            } else if (!sees_player || far >= NOTICE) && (me.walking || me.awake) {
                e.set_rotation(host, to[3] as f32, 0.0);
                e.set_head_yaw(host, to[3] as f32);
            }
        }
        if !walking && !busy && sees_player && can_call && now >= me.bark_at {
            self.bark(host, player, id, npc, now);
        }
        // Естественный ритм работы: короткая передышка каждые ~50 секунд с разными жестами по профессии.
        self.person(id, |p| {
            (p.walking, p.awake, p.last) = (walking, awake, at);
            p.destination = walking.then_some(goal);
            p.tries = if walking { tries } else { 0 };
            p.set_job(id, job, weapon, carrying_lantern, now);
        });
        if let Some(bed) = place.bed.filter(|_| !walking && !busy)
            && align_pose(host, e, bed)
        {
            mob.set_navigation_ticks(host, false);
            e.set_pose(host, Pose::Sleeping, true);
            self.person(id, |p| (p.asleep, p.awake) = (Some((bed, to)), false));
        } else if let Some(seat) = place.seat.filter(|_| !walking && !busy)
            && align_pose(host, e, seat)
        {
            // Ноги согнуты, поэтому тело ниже пола; своих движений у сидящего нет, и он не проваливается.
            mob.set_navigation_ticks(host, false);
            e.set_head_yaw(host, seat[3] as f32);
            self.person(id, |p| (p.seated, p.awake) = (Some((seat, to)), false));
        } else if !job.is_empty() && !walking && !busy && now >= me.facing_until {
            e.set_rotation(host, to[3] as f32, 0.0);
        }
        if !walking
            && !with.is_empty()
            && let Some(friend) = self.resident(host, with)
            && !self.talking(friend)
            && let Some(other) = friend.position(host)
            && distance(at, other) < 6.
        {
            for (who, body, a, b) in [(id, e, at, other), (with, friend, other, at)] {
                if self.person(who, |p| p.walking || p.seated.is_some() || p.chasing.is_some()) {
                    continue;
                }
                let yaw = facing(a, b) as f32;
                body.set_rotation(host, yaw, 0.);
                body.set_head_yaw(host, yaw);
                self.person(who, |p| {
                    p.facing_until = now + 21;
                    if p.job.is_empty() || p.job == "talk" {
                        // Один говорит, другой слушает, затем меняются.
                        p.job = if (who == id.min(with)) == (now / 60 % 2 == 0) { "talk".into() } else { String::new() };
                    }
                });
                if body != e {
                    self.pose(host, body, false);
                }
            }
        }
        if !busy && !walking && far <= 32. && now >= me.spark_at && (casting.is_some() || job == "practice") {
            self.spark(host, e, shift.map_or("", |s| &s.school));
            self.person(id, |p| p.spark_at = now + 100 + (self.roll() * 81.) as u64);
        }
        self.pose(host, e, false);
    }

    /// Сидит ли этот житель.
    pub fn is_seated(&self, e: EntityRef) -> bool {
        self.people.lock().unwrap().values().any(|p| p.entity == Some(e) && p.seated.is_some())
    }

    /// Разговор начался или кончился: показать движение заново, когда мод движений уже отозвался сам.
    pub fn show_again(&self, e: EntityRef) {
        self.gestures.lock().unwrap().push((self.now() + 2, e));
    }

    pub fn gestures(&self, host: &mut dyn ServerHost, now: u64) {
        let due: Vec<EntityRef> = {
            let mut all = self.gestures.lock().unwrap();
            let (due, rest) = all.drain(..).partition(|g: &(u64, EntityRef)| g.0 <= now);
            *all = rest;
            due.into_iter().map(|g: (u64, EntityRef)| g.1).collect()
        };
        for e in due {
            self.pose(host, e, true);
        }
    }

    /// Показывает, чем житель занят: сидит, говорит, работает. Без мода движений не делает ничего.
    fn pose(&self, host: &mut dyn ServerHost, e: EntityRef, again: bool) {
        if !self.has_moves(host) || e.is_alive(host) != Some(true) {
            return;
        }
        let (busy, talks) =
            self.live.lock().unwrap().values().filter(|l| l.partner.as_ref().is_some_and(|w| w.1 == e)).fold((false, false), |a, l| {
                (true, a.1 || matches!(l.window, Some((_, crate::windows::Window::Talk { .. } | crate::windows::Window::Fine { .. }))))
            });
        let what = {
            let people = self.people.lock().unwrap();
            let person = people.values().find(|p| p.entity == Some(e));
            let what = match &person {
                Some(p) if p.asleep.is_some() => "",
                Some(p) if p.seated.is_some() => "sit",
                _ if talks => "talk",
                Some(p) if !busy && !p.job.is_empty() => p.breather.unwrap_or(&p.job),
                _ => "",
            }
            .to_string();
            // При подходе игрока или потере команды повторяем рабочую позу, даже если смена та же.
            let same =
                person.is_some_and(|p| p.shown == what && !(is_work_job(&what) && p.awake && self.now().saturating_sub(p.shown_at) >= 100));
            if same && !again {
                return;
            }
            what
        };
        let cmd = if what.is_empty() { "stop" } else { &what };
        if e.run_command_silent(host, &format!("saga_moves hold {cmd}"), PermissionLevel::Gamemasters)
            && let Some(p) = self.people.lock().unwrap().values_mut().find(|p| p.entity == Some(e))
        {
            p.shown = what;
            p.shown_at = self.now();
        }
    }
}

/// Комфортное расстояние между стоящими жителями, чтобы не лезть вплотную за спину на чужую рабочую точку.
const PERSONAL_SPACE: f64 = 1.65;
/// Запасной минимальный зазор для очень тесных помещений, если места с `PERSONAL_SPACE` не нашлось.
const TIGHT_SPACE: f64 = 0.95;

/// Блоки мебели, прилавков и бочек, на которые жителям нельзя запрыгивать при выборе точки стояния или прогулки.
pub(super) fn is_furniture_support(block_id: &str, slab_top: bool) -> bool {
    let name = block_id.strip_prefix("minecraft:").unwrap_or(block_id);
    if name.ends_with("_slab") {
        return slab_top;
    }
    name.ends_with("_bed")
        || name.ends_with("_fence")
        || name.ends_with("_fence_gate")
        || name.ends_with("_wall")
        || name.ends_with("_trapdoor")
        || name.ends_with("_stairs")
        || matches!(name, "common:tavern_table" | "common:hen_nest")
        || name.ends_with("_shulker_box")
        || matches!(
            name,
            "barrel"
                | "chest"
                | "trapped_chest"
                | "ender_chest"
                | "shulker_box"
                | "crafting_table"
                | "smithing_table"
                | "fletching_table"
                | "cartography_table"
                | "enchanting_table"
                | "loom"
                | "lectern"
                | "scaffolding"
                | "anvil"
                | "chipped_anvil"
                | "damaged_anvil"
                | "grindstone"
                | "stonecutter"
                | "brewing_stand"
                | "composter"
                | "cauldron"
                | "water_cauldron"
                | "lava_cauldron"
                | "powder_snow_cauldron"
                | "furnace"
                | "blast_furnace"
                | "smoker"
                | "campfire"
                | "soul_campfire"
                | "decorated_pot"
                | "jukebox"
                | "note_block"
                | "beehive"
                | "bee_nest"
                | "bookshelf"
                | "chiseled_bookshelf"
        )
}

fn is_work_job(job: &str) -> bool {
    matches!(job, "hammer" | "stir" | "count" | "sweep" | "polish" | "whittle" | "dig")
}

fn spot_has_clearance(point: [f64; 4], taken: &[[f64; 4]], min_dist: f64) -> bool {
    taken.iter().all(|other| (point[0] - other[0]).hypot(point[2] - other[2]) >= min_dist)
}

/// Место жителя у точки: у наковальни, на свободной скамье или просто рядом с остальными.
impl Engine {
    fn place(&self, host: &dyn ServerHost, id: &str, spot: [f64; 4], turn: usize, job: &str, now: u64) -> Place {
        let first = self.person(id, |p| p.entity.is_none());
        let search = first || now % 200 < 20;
        let known = self.person(id, |p| p.place.clone()).filter(|(s, t, j, place)| {
            *s == spot
                && j == job
                && !first
                && (place.seat.is_some() || place.bed.is_some() || (*t == turn && !(matches!(job, "sit" | "sleep") && search)))
        });
        if let Some((.., place)) = known {
            let crowded =
                search && place.seat.is_none() && place.bed.is_none() && !is_work_job(job) && self.crowded_by_other(id, place.stand, job);
            if !crowded {
                return place;
            }
        }
        // Поиск не дёшев: раз в десять секунд, пока не найдётся.
        let found = match job {
            "sit" if search => self.bench(host, id, spot),
            "sleep" if search => self.bunk(host, id, spot),
            "hammer" if turn == 0 && search => self.anvil(host, spot),
            _ => None,
        };
        let place = found.or_else(|| self.stand(host, id, spot, turn).map(|stand| Place { stand, seat: None, bed: None }));
        self.person(id, |p| p.place = place.map(|v| (spot, turn, job.to_string(), v)));
        place.unwrap_or(Place { stand: spot, seat: None, bed: None })
    }

    fn crowded_by_other(&self, id: &str, stand: [f64; 4], job: &str) -> bool {
        let own_work = is_work_job(job);
        self.people.lock().unwrap().iter().any(|(other, p)| {
            if other == id || p.entity.is_none() {
                return false;
            }
            let dest = p.place.as_ref().map_or([p.last[0], p.last[1], p.last[2], 0.0], |(_, _, _, pl)| pl.seat.unwrap_or(pl.stand));
            if (dest[1] - stand[1]).abs() >= 1.5 {
                return false;
            }
            if (dest[0] - stand[0]).hypot(dest[2] - stand[2]) >= PERSONAL_SPACE - 0.1 {
                return false;
            }
            let other_work = p.place.as_ref().is_some_and(|(_, _, j, _)| is_work_job(j)) || is_work_job(&p.job);
            (other_work && !own_work) || (other_work == own_work && other.as_str() < id)
        })
    }

    /// Можно ли встать в клетке: пол есть, ноги и голова свободны.
    fn footing(&self, host: &dyn ServerHost, level: LevelRef, at: [i32; 3]) -> bool {
        let [x, y, z] = [f64::from(at[0]) + 0.5, f64::from(at[1]), f64::from(at[2]) + 0.5];
        // Вода мешает стоять, но не может быть опорой. Иначе в поиске
        // двора житель выходит на поверхность реки и тут же проваливается.
        level.clip(host, [x, y + 1.8, z], [x, y + 0.1, z], ClipBlock::Collider, ClipFluid::Any).is_some_and(|h| h.miss)
            && level.clip(host, [x, y + 0.5, z], [x, y - 0.5, z], ClipBlock::Collider, ClipFluid::None).is_some_and(|h| !h.miss)
    }

    /// Можно ли стоять в клетке, не залезая на прилавки, столы, бочки и прочую мебель.
    pub(super) fn standable(&self, host: &dyn ServerHost, level: LevelRef, at: [i32; 3]) -> bool {
        if !self.footing(host, level, at) {
            return false;
        }
        let is_furniture_at = |pos: [i32; 3]| {
            let Some(block) = level.block(host, pos) else { return false };
            let id = block.id(host);
            let slab_top = id.ends_with("_slab") && level.block_property(host, pos, "type").as_deref() == Some("top");
            is_furniture_support(&id, slab_top)
        };
        let below = [at[0], at[1] - 1, at[2]];
        !is_furniture_at(at) && !is_furniture_at(below)
    }

    /// Свободная клетка рядом с блоком, ближайшая к точке.
    fn beside(&self, host: &dyn ServerHost, level: LevelRef, at: [i32; 3], spot: [f64; 4]) -> Option<[f64; 3]> {
        let pick = |only_floor: bool| {
            [[1, 0], [-1, 0], [0, 1], [0, -1]]
                .into_iter()
                .map(|[x, z]| [at[0] + x, at[1], at[2] + z])
                .filter(|c| if only_floor { self.standable(host, level, *c) } else { self.footing(host, level, *c) })
                .map(|c| [f64::from(c[0]) + 0.5, spot[1], f64::from(c[2]) + 0.5])
                .min_by(|a, b| distance(*a, [spot[0], spot[1], spot[2]]).total_cmp(&distance(*b, [spot[0], spot[1], spot[2]])))
        };
        pick(true).or_else(|| pick(false))
    }

    /// Блоки на высоте точки от ближних к дальним.
    fn around(&self, host: &dyn ServerHost, level: LevelRef, spot: [f64; 4], radius: i32, fits: impl Fn(&str) -> bool) -> Vec<[i32; 3]> {
        let [x, y, z] = [spot[0], spot[1], spot[2]].map(|n| n.floor() as i32);
        let mut found = Vec::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let at = [x + dx, y, z + dz];
                if level.block(host, at).is_some_and(|b| fits(&b.id(host))) {
                    found.push((dx * dx + dz * dz, at));
                }
            }
        }
        found.sort();
        found.into_iter().map(|f| f.1).collect()
    }

    fn anvil(&self, host: &dyn ServerHost, spot: [f64; 4]) -> Option<Place> {
        let level = host.level("minecraft:overworld")?;
        let mut all = self
            .around(host, level, spot, 4, |b| b.ends_with("anvil") || matches!(b, "minecraft:smithing_table" | "minecraft:crafting_table"));
        // Наковальня важнее верстака, даже если дальше.
        all.sort_by_key(|at| !level.block(host, *at).is_some_and(|b| b.id(host).ends_with("anvil")));
        all.into_iter().find_map(|at| {
            let [x, y, z] = self.beside(host, level, at, spot)?;
            let yaw = facing([x, y, z], [f64::from(at[0]) + 0.5, y, f64::from(at[2]) + 0.5]);
            Some(Place { stand: [x, y, z, yaw], seat: None, bed: None })
        })
    }

    /// Свободная кровать поблизости, чтобы житель ночью спал, а не стоял у двери.
    fn bunk(&self, host: &dyn ServerHost, id: &str, spot: [f64; 4]) -> Option<Place> {
        let level = host.level("minecraft:overworld")?;
        if !level.is_loaded(host, [spot[0].floor() as i32, spot[1].floor() as i32, spot[2].floor() as i32]) {
            return None;
        }
        let taken: Vec<[f64; 4]> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter(|(other, p)| *other != id && p.entity.is_some())
            .filter_map(|(_, p)| p.asleep.map(|v| v.0).or_else(|| p.place.as_ref()?.3.bed))
            .collect();
        self.around(host, level, spot, 7, |b| b.ends_with("_bed")).into_iter().find_map(|at| {
            if level.block_property(host, at, "part").as_deref() != Some("head") {
                return None;
            }
            let yaw = match level.block_property(host, at, "facing")?.as_str() {
                "north" => 180.0,
                "south" => 0.0,
                "west" => 90.0,
                _ => -90.0,
            };
            let bed = [f64::from(at[0]) + 0.5, f64::from(at[1]) + 0.56, f64::from(at[2]) + 0.5, yaw];
            if taken.contains(&bed) {
                return None;
            }
            let [x, y, z] = self.beside(host, level, at, spot)?;
            Some(Place { stand: [x, y, z, facing([x, y, z], [bed[0], y, bed[2]])], seat: None, bed: Some(bed) })
        })
    }

    /// Скамьи и стулья — деревянные ступени, за которыми нет продолжения лестницы.
    fn bench(&self, host: &dyn ServerHost, id: &str, spot: [f64; 4]) -> Option<Place> {
        let level = host.level("minecraft:overworld")?;
        if !level.is_loaded(host, [spot[0].floor() as i32, spot[1].floor() as i32, spot[2].floor() as i32]) {
            return None;
        }
        let taken: Vec<[f64; 4]> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter(|(other, p)| *other != id && p.entity.is_some())
            .filter_map(|(_, p)| p.seated.map(|v| v.0).or_else(|| p.place.as_ref()?.3.seat))
            .collect();
        let wood = |b: &str| {
            b.ends_with("_stairs") && !b.contains("stone") && !b.contains("brick") && !b.contains("andesite") && !b.contains("tile")
        };
        self.around(host, level, spot, 7, wood).into_iter().find_map(|at| {
            if level.block_property(host, at, "half").as_deref() != Some("bottom") {
                return None;
            }
            let (back, yaw) = match level.block_property(host, at, "facing")?.as_str() {
                "north" => ([0, -1], 0.0),
                "south" => ([0, 1], 180.0),
                "west" => ([-1, 0], -90.0),
                _ => ([1, 0], 90.0),
            };
            let stairs = |c: [i32; 3]| level.block(host, c).is_some_and(|b| b.id(host).ends_with("_stairs"));
            let next = [at[0] + back[0], at[1], at[2] + back[1]];
            let above = [at[0], at[1] + 1, at[2]];
            if stairs([next[0], next[1] + 1, next[2]]) || stairs(above) || self.footing(host, level, [next[0], next[1] + 1, next[2]]) {
                return None;
            }
            let seat = [f64::from(at[0]) + 0.5, spot[1] - 0.2, f64::from(at[2]) + 0.5, yaw];
            if taken.contains(&seat) {
                return None;
            }
            let [x, y, z] = self.beside(host, level, at, spot)?;
            Some(Place { stand: [x, y, z, facing([x, y, z], [seat[0], y, seat[2]])], seat: Some(seat), bed: None })
        })
    }

    /// Не хватило скамей или на пути мебель — ищем свободный пол в том же помещении,
    /// избегая прилавков/столов/бочек и не влезая вплотную на чужую занятую точку.
    fn stand(&self, host: &dyn ServerHost, id: &str, spot: [f64; 4], turn: usize) -> Option<[f64; 4]> {
        let level = host.level("minecraft:overworld")?;
        let [x, y, z, _] = spot;
        let spot_cell = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
        if !level.is_loaded(host, spot_cell) {
            return None;
        }
        let taken: Vec<[f64; 4]> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter(|(other, p)| *other != id && p.entity.is_some())
            .filter_map(|(_, p)| {
                let dest = p.place.as_ref().map_or([p.last[0], p.last[1], p.last[2], 0.0], |(_, _, _, pl)| pl.seat.unwrap_or(pl.stand));
                ((dest[1] - y).abs() < 1.5).then_some(dest)
            })
            .collect();
        if turn == 0 && spot_has_clearance(spot, &taken, PERSONAL_SPACE) && self.standable(host, level, spot_cell) {
            return Some(spot);
        }
        let turn = turn.max(1);
        let clear = |p: [f64; 4], h: f64| level.line_of_sight(host, [x, y + h, z], [p[0], y + h, p[2]]) == Some(true);
        let pick = |min_dist: f64| {
            let free = |p: [f64; 4]| {
                spot_has_clearance(p, &taken, min_dist)
                    && clear(p, 1.6)
                    && self.standable(host, level, [p[0].floor() as i32, y.floor() as i32, p[2].floor() as i32])
            };
            (0..4)
                .map(|n| ring(spot, turn + 7 * n))
                .find(|p| clear(*p, 0.6) && free(*p))
                .or_else(|| neighbours(spot).find(|p| clear(*p, 0.6) && free(*p)))
                .or_else(|| neighbours(spot).find(|p| free(*p)))
        };
        pick(PERSONAL_SPACE)
            .or_else(|| if turn == 0 && spot_has_clearance(spot, &taken, TIGHT_SPACE) { Some(spot) } else { pick(TIGHT_SPACE) })
    }

    /// Поворачивают голову только те, кто рядом: список уже отобран.
    pub fn glances(&self, host: &mut dyn ServerHost, players: &Seen) {
        let sitting: Vec<(EntityRef, [f64; 4])> =
            self.people.lock().unwrap().values().filter_map(|p| Some((p.entity?, p.seated?.0))).collect();
        for (e, seat) in sitting {
            let at = [seat[0], seat[1], seat[2]];
            if let Some((player, far)) = nearest(players, at)
                && far < NOTICE
                && let Some(eye) = player.entity().position(host)
                && crate::law::visible(host, e, [eye[0], eye[1] + 1.2, eye[2]])
            {
                // Сидит на месте, поворачивает только голову и не дальше плеча (только если видит героя).
                let turn = (facing(at, eye) - seat[3] + 540.0).rem_euclid(360.0) - 180.0;
                e.set_head_yaw(host, (seat[3] + turn.clamp(-60.0, 60.0)) as f32);
            }
        }
        let awake: Vec<(EntityRef, [f64; 3])> = self
            .people
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.awake && !p.walking && p.asleep.is_none() && self.now() >= p.facing_until)
            .filter_map(|p| Some((p.entity?, p.last)))
            .collect();
        for (e, at) in awake {
            if let Some((player, far)) = nearest(players, at)
                && far < NOTICE
                && let (Some(mob), Some(eye)) = (host.mob(e), player.entity().eye_position(host))
                && crate::law::visible(host, e, eye)
            {
                mob.look_at(host, eye);
            }
        }
    }

    fn bark(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, npc: &Npc, now: u64) {
        let quiet = self.live(player.uuid(), |l| l.busy() || l.bark_at > now);
        if quiet || self.is_gone(host, player, id) {
            return;
        }
        let pick = ((self.roll() * npc.barks.len() as f64) as usize).min(npc.barks.len() - 1);
        let wait = (self.roll() * 1200.0) as u64;
        self.person(id, |p| p.bark_at = now + 1200 + wait);
        self.live(player.uuid(), |l| l.bark_at = now + 160);
        let ctx = self.story_ctx(host, player);
        let text = self.fill(host, &ctx, &npc.barks[pick]);
        let _ = player.tell(host, colored(&format!("{}: ", npc.name), "#e8c872").append(colored(&text, "#c8c8c8")));
    }

    fn settle(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, npc: &Npc, [x, y, z, yaw]: [f64; 4]) -> bool {
        let Some(level) = host.level("minecraft:overworld") else { return false };
        // Ещё живого находим по последнему номеру. Если прежний уже ушёл,
        // он мог остаться в таблице Horizon до сохранения, его номер не повторяем.
        let previous = self.person(id, |p| p.last_uuid).unwrap_or_else(|| person_uuid(id));
        let current = level.entity_by_uuid(host, EntityUuid(previous));
        let (n, found, at) = if let Some(e) = current.filter(|e| e.is_alive(host) == Some(true)) {
            let Some(at) = e.position(host) else { return false };
            let _ = e.set_custom_name(host, Some(Text::literal(&npc.name)));
            (previous, Some(e), at)
        } else {
            let now = self.now();
            let (retry, old) = self.person(id, |p| {
                let previous = if p.entity.is_some() { travel::Departure::Check(p.last) } else { p.departure };
                (p.retry_at, previous)
            });
            if now < retry {
                return false;
            }
            self.person(id, |p| p.retry_at = now + 60);
            let goal = [x, y, z];
            let Some(at @ [x, y, z]) = self.arrival_point(host, level, goal, old) else { return false };
            let yaw = if at == goal { yaw } else { facing(at, goal) };
            let n = self.person(id, |p| p.next_uuid(id));
            let part = |i: u32| (n >> (96 - 32 * i)) as u32 as i32;
            let ctx = self.story_ctx(host, player);
            let comma = if npc.nbt.is_empty() { "" } else { "," };
            let line = format!(
                "summon {} {x} {y} {z} {{UUID:[I;{},{},{},{}],Tags:[\"saga.npc\",\"{}\"],CustomName:{},NoAI:1b,Silent:1b,Invulnerable:1b,PersistenceRequired:1b,Rotation:[{yaw}f,0f]{comma}{}}}",
                npc.entity,
                part(0),
                part(1),
                part(2),
                part(3),
                npc_tag(id),
                quoted(&npc.name),
                npc.nbt
            );
            self.command(host, &ctx, &line);
            (n, level.entity_by_uuid(host, EntityUuid(n)), at)
        };
        let Some(e) = found else {
            // Не засорять журнал каждую секунду.
            if self.person(id, |p| std::mem::replace(&mut p.tries, 1)) == 0 {
                note(host, &format!("житель {id} не появился, проверь entity и nbt"));
            }
            return false;
        };
        e.set_saved(host, false);
        e.run_command_silent(host, &format!("team join {TEAM} @s"), PermissionLevel::Gamemasters);
        if let Some(mob) = host.mob(e) {
            mob.set_can_open_doors(host, true);
            mob.set_can_pass_doors(host, true);
            mob.set_can_float(host, true);
            mob.living().set_attribute_base(host, "minecraft:movement_speed", 0.5);
            mob.living().set_attribute_base(host, "minecraft:follow_range", 64.0);
        }
        self.ready_person(host, e, npc, at);
        self.person(id, |p| {
            *p = Person {
                entity: Some(e),
                last_uuid: Some(n),
                last: at,
                order: p.order,
                bark_at: p.bark_at,
                place: p.place.take(),
                ..Person::default()
            }
        });
        true
    }

    /// Действия `npc` и `npc_gone` для жителей.
    pub fn move_resident(&self, host: &mut dyn ServerHost, ctx: &Ctx, id: &str, npc: &Npc, to: Option<[f64; 4]>) {
        let Some(to) = to else { return };
        self.person(id, |p| {
            p.order = Some(to);
            p.fright = None;
            p.destination = None;
            p.tries = 0;
        });
        if let Some(e) = self.resident(host, id) {
            if let Some(mob) = host.mob(e) {
                mob.stop(host);
            }
        } else {
            self.settle(host, ctx.player, id, npc, to);
        }
    }

    pub fn dismiss(&self, host: &mut dyn ServerHost, ctx: &Ctx, id: &str) {
        // Фигура общая, а ушёл житель только для одного героя.
        if let Some(e) = self.resident(host, id) {
            if let Some(at) = e.position(host)
                && host.players().server_players().into_iter().any(|p| {
                    p != ctx.player
                        && p.level(host) == e.level(host)
                        && p.entity().position(host).is_some_and(|here| distance(here, at) < VANISH)
                        && !self.is_gone(host, p, id)
                })
            {
                return;
            }
            e.discard(host);
        }
        self.person(id, |p| {
            p.leave_world(travel::Departure::Check(p.last));
            p.order = None;
        });
    }

    /// Убирает всех заспавненных жителей без дропа и сбрасывает их состояние для «Новой игры».
    /// `last_uuid` сохраняем, чтобы повторный спавн не конфликтовал с таблицей UUID Horizon.
    pub fn reset_people_for_new_game(&self, host: &mut dyn ServerHost) {
        let mut to_discard = Vec::new();
        {
            let mut people = self.people.lock().unwrap();
            for (id, p) in people.iter_mut() {
                if let Some(e) = p.entity.take() {
                    to_discard.push(e);
                }
                let keep_uuid = p.last_uuid.or_else(|| Some(person_uuid(id)));
                *p = Person { last_uuid: keep_uuid, ..Person::default() };
            }
        }
        for e in to_discard {
            if e.is_alive(host) == Some(true) {
                e.discard(host);
            }
        }
    }

    fn is_gone(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) -> bool {
        state::load(host, player.uuid()).flag(&format!("~gone:{id}")) > 0.0
    }

    /// Идущие открывают двери перед собой и закрывают за собой.
    fn doors(&self, host: &mut dyn ServerHost, now: u64) {
        let Some(level) = host.level("minecraft:overworld") else { return };
        let walkers: Vec<EntityRef> = self.people.lock().unwrap().values().filter(|p| p.walking).filter_map(|p| p.entity).collect();
        for e in walkers {
            let (Some(at), Some(v)) = (e.position(host), e.rotation(host)) else { continue };
            let yaw = f64::from(v[0]).to_radians();
            for ahead in [0.0, 0.9] {
                let cell = [at[0] - yaw.sin() * ahead, at[1] + 0.1, at[2] + yaw.cos() * ahead].map(|x| x.floor() as i32);
                let Some(state) = level.block_state(host, cell) else { continue };
                let id = state.block().id(host);
                if !id.ends_with("_door") || id == "minecraft:iron_door" {
                    continue;
                }
                let mut doors = self.doors.lock().unwrap();
                let known = doors.iter_mut().find(|d| d.0 == cell);
                if let Some(d) = known {
                    d.1 = now + 30;
                    continue;
                }
                drop(doors);
                if level.block_property(host, cell, "open").as_deref() == Some("false") {
                    self.swing(host, level, cell, true);
                    self.doors.lock().unwrap().push((cell, now + 30));
                }
            }
        }
        let due: Vec<[i32; 3]> = {
            let mut doors = self.doors.lock().unwrap();
            let due = doors.iter().filter(|d| d.1 <= now).map(|d| d.0).collect();
            doors.retain(|d| d.1 > now);
            due
        };
        for cell in due {
            self.swing(host, level, cell, false);
        }
    }

    pub fn swing(&self, host: &mut dyn ServerHost, level: LevelRef, cell: [i32; 3], open: bool) {
        for dy in [0, 1, -1] {
            let at = [cell[0], cell[1] + dy, cell[2]];
            let Some(state) = level.block_state(host, at).filter(|s| s.block().id(host).ends_with("_door")) else { continue };
            let next = {
                let meta = host.block_states();
                state.with(&meta, "open", if open { "true" } else { "false" })
            };
            if let Ok(next) = next {
                let _ = level.set_block(host, at, next, BlockUpdateFlags::CLIENTS);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traders_do_not_hawk_goods_over_dinner() {
        assert!(!calls_out("sleep", false));
        for rest in ["sit", "drink", "eat", "yawn"] {
            assert!(!calls_out(rest, true));
        }
        assert!(calls_out("sit", false));
        assert!(calls_out("count", true));
        assert!(calls_out("talk", true));
    }

    #[test]
    fn the_day_goes_round_midnight() {
        let at = |n: &str| Spot::Named(n.into());
        let text = r#"{"name":"К","at":"x","day":[{"from":6,"at":"work"},{"from":20,"at":"home"}]}"#;
        let lib = Library::read([("a:npc/k".to_string(), text.as_bytes())]);
        let npc = &lib.npcs["a:k"];
        assert_eq!(post(npc, 7.0), Some((&at("work"), "")));
        assert_eq!(post(npc, 21.0), Some((&at("home"), "")));
        assert_eq!(post(npc, 3.0), Some((&at("home"), "")));
        // Восточнее точки — лицом на запад.
        assert_eq!(ring([0.0, 64.0, 0.0, 0.0], 1), [2.5, 64.0, 0.5, 90.0]);
        assert_ne!(person_uuid("a:k"), person_uuid("a:l"));
    }

    #[test]
    fn full_benches_do_not_move_the_innkeeper_or_put_guests_in_the_counter() {
        let visitor = r#"{"name":"Гость","at":[1,70,1],"day":[{"from":19,"at":[-121.5,70,31.5,90],"do":"sit"}]}"#;
        let keeper = r#"{"name":"Хозяйка","at":[-121.5,70,31.5,90]}"#;
        let lib = Library::read([
            ("a:npc/a".to_string(), visitor.as_bytes()),
            ("a:npc/c".to_string(), visitor.as_bytes()),
            ("a:npc/z".to_string(), keeper.as_bytes()),
        ]);
        let bar = [-121.5, 70., 31.5, 90.];
        assert_eq!(turn_at(&lib, "a:z", bar, 20.), 0);
        assert_eq!(turn_at(&lib, "a:a", bar, 20.), 1);
        assert_eq!(turn_at(&lib, "a:c", bar, 20.), 2);
        // Зал к западу от стойки, рядом с ней стоит кто-то ещё.
        let mut places = neighbours(bar).filter(|p| p[0] < -122.5);
        assert_eq!(places.next(), Some([-123.5, 70., 31.5, -90.]));
        assert!(places.any(|p| p[2] != bar[2]));
    }

    #[test]
    fn returning_people_get_a_new_body_number() {
        let mut p = Person::default();
        let first = p.next_uuid("a:k");
        assert_eq!(first, person_uuid("a:k"));
        p.last_uuid = Some(first);
        let second = p.next_uuid("a:k");
        assert_ne!(second, first);
        p.last_uuid = Some(second);
        assert!(![first, second].contains(&p.next_uuid("a:k")));
    }

    #[test]
    fn conditional_npc_day_shift_selects_latest_matching_shift() {
        let text = r#"{
            "name":"Ким",
            "at":"home",
            "day":[
                {"from":8,"at":"market","do":"count"},
                {"from":8,"at":"fair_stall","do":"talk","if":["fair_day"]},
                {"from":10,"at":"workshop","do":"whittle","if":["eight_lines_done"]},
                {"from":20,"at":"home"}
            ]
        }"#;
        let spots = r#"{"home":[0,64,0],"market":[5,64,0],"fair_stall":[10,64,0],"workshop":[15,64,0]}"#;
        let lib = Library::read([("a:spots/all".to_string(), spots.as_bytes()), ("a:npc/kim".to_string(), text.as_bytes())]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let npc = &lib.npcs["a:kim"];

        // Обычный день в 9:00 → market
        assert_eq!(post_for(npc, 9.0, |cs| cs.is_empty()), Some((&Spot::Named("market".into()), "count")));
        // Ярмарочный день в 9:00 → fair_stall
        assert_eq!(post_for(npc, 9.0, |cs| cs.iter().all(|c| c.name == "fair_day")), Some((&Spot::Named("fair_stall".into()), "talk")));
        // После «Восьми линий» в 11:00 → workshop
        assert_eq!(
            post_for(npc, 11.0, |cs| cs.iter().all(|c| c.name == "eight_lines_done")),
            Some((&Spot::Named("workshop".into()), "whittle"))
        );
        // Разные позы передышки для разных профессий
        assert_ne!(breather_pose("a:smith", "hammer", "", 0), "yawn");
        assert!(matches!(breather_pose("a:guard", "hammer", "common:sword_guard", 0), "watch" | "lean"));
    }

    #[test]
    fn furniture_blocks_are_rejected_and_personal_space_avoids_crowding() {
        // Прилавки (верхние полублоки, бочки), столы, верстаки, заборы — нельзя вставать сверху.
        assert!(is_furniture_support("minecraft:spruce_slab", true));
        assert!(is_furniture_support("minecraft:barrel", false));
        assert!(is_furniture_support("minecraft:crafting_table", false));
        assert!(is_furniture_support("minecraft:oak_fence", false));
        assert!(is_furniture_support("minecraft:chest", false));
        assert!(is_furniture_support("minecraft:anvil", false));
        // Обычный пол и нижние дорожные полублоки — можно стоять.
        assert!(!is_furniture_support("minecraft:spruce_planks", false));
        assert!(!is_furniture_support("minecraft:cobblestone", false));
        assert!(!is_furniture_support("minecraft:spruce_slab", false));
        assert!(!is_furniture_support("minecraft:grass_block", false));

        // Кузнец на [-105.5, 70, 56.5]; точка Йоста [-106.5, 70, 57.5] (1.41 блока) слишком близка.
        let torm = [[-105.5, 70.0, 56.5, -180.0]];
        assert!(!spot_has_clearance([-106.5, 70.0, 57.5, -90.0], &torm, PERSONAL_SPACE));
        assert!(spot_has_clearance([-107.5, 70.0, 56.5, -90.0], &torm, PERSONAL_SPACE));
    }
}

#[test]
fn growing_village() {
    let mut files = Vec::new();
    for i in 0..150 {
        files.push((format!("a:npc/n{i}"), format!(r#"{{"name":"X","at":[{},64,0]}}"#, i / 2)));
    }
    for i in 0..100 {
        files.push((format!("a:den/d{i}"), r#"{"beast":"wolf","at":[0,64,0]}"#.into()));
    }
    for i in 0..500 {
        files.push((format!("a:scene/s{i}"), r#"{"nodes":{"start":{"text":"Привет"}}}"#.into()));
    }
    let lib = Library::read(files.iter().map(|(k, s)| (k.clone(), s.as_bytes())));
    assert_eq!((lib.npcs.len(), lib.dens.len(), lib.scenes.len()), (150, 100, 500));
    let start = std::time::Instant::now();
    let mut total = 0;
    for now in 0..400 {
        for (i, (id, npc)) in lib.npcs.iter().filter(|(_, n)| n.at.is_some()).enumerate() {
            if (i + now) % 20 != 0 {
                continue;
            }
            let hour = std::hint::black_box(7.0);
            let spot = lib.at(post(npc, hour).unwrap().0).unwrap();
            total += lib
                .npcs
                .iter()
                .take_while(|(other, _)| *other != id)
                .filter(|(_, n)| post(n, hour).and_then(|s| lib.at(s.0)) == Some(spot))
                .count();
        }
        total += lib.dens.iter().enumerate().filter(|(i, _)| (i + now) % 40 == 0).count();
    }
    assert_eq!(total, 2500);
    let before = start.elapsed();
    let start = std::time::Instant::now();
    let mut indexed = 0;
    for now in 0..400 {
        for id in &lib.residents[now % 20] {
            let hour = std::hint::black_box(7.0);
            let spot = lib.at(post(&lib.npcs[id], hour).unwrap().0).unwrap();
            indexed += turn_at(&lib, id, spot, hour);
        }
        indexed += lib.lairs[now % 40].len();
    }
    assert_eq!(indexed, total);
    eprintln!("400 тактов, распределение жителей и нор: {before:?} → {:?}", start.elapsed());
}

#[test]
fn patrol_waits_for_arrival_and_wraps() {
    let v = r#"{"name":"А","at":[1,2,3],"day":[{"from":8,"walk":[[1,2,3],[2,2,3]],"pause":4}]}"#;
    let lib = Library::read([("t:npc/a".to_string(), v.as_bytes())]);
    let shift = &lib.npcs["t:a"].day[0];
    let mut p = Person::default();
    assert_eq!(p.patrol(shift, 1), 0);
    assert_eq!(p.patrol(shift, 500), 0);
    p.patrol.as_mut().unwrap().2 = 580;
    assert_eq!(p.patrol(shift, 579), 0);
    assert_eq!(p.patrol(shift, 580), 1);
    p.patrol.as_mut().unwrap().2 = 670;
    assert_eq!(p.patrol(shift, 670), 0);
}
