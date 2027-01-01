//! Вид из глаз: кисть с предплечьем держит вещь и рисует удар. Поставлен отдельно от тела со стороны.
use crate::clip::{Clip, FIRST, clip};
use crate::draw::{Grip, Order, item, put};
use crate::eyes::{hands, same_time};
use crate::fight::{MIDDLE, RULES, any};
use crate::rig::{Melt, N, Place, Pose};
use crate::server::{item_id, tier};
use mod_api::*;
use std::sync::{LazyLock, Mutex};

static ME: LazyLock<Mutex<First>> = LazyLock::new(Mutex::default);

struct ActiveMeal {
    kind: &'static str,
    item: String,
    until: u64,
}

#[derive(Default)]
struct First {
    who: Option<u32>,
    ticks: u64,
    last: f32,
    act: Option<Act>,
    casting: Option<(i64, &'static str)>,
    hold: Option<(&'static str, f32)>,
    /// Что держал до этого и до какого времени: чары продолжаются с той позы, на которой замерли.
    held: Option<(&'static str, f32)>,
    using: Option<(&'static str, f32)>,
    /// Временная еда или питьё из сумки (команда `saga_moves meal`).
    meal: Option<ActiveMeal>,
    /// Вещь, которую ещё видно. Выбор на панели может уже измениться.
    item: String,
    stack: Option<ItemStack>,
    /// Насколько опущена рука при смене вещи. 1 — целиком за краем.
    lowered: f32,
    shield: bool,
    occupied: bool,
    other: Option<&'static str>,
    /// До какого времени пустые руки подняты.
    alert: f32,
    key: (usize, usize, usize, usize, usize, bool),
    count: usize,
    shown: Option<Pose>,
    melt: Melt,
    /// Присел ли, и плавная доля.
    crouch: bool,
    low: f32,
    pace: Pace,
}

/// При ходьбе движется сам хват. Взгляд и отметка попадания остаются на месте.
#[derive(Default, Clone)]
struct Pace {
    place: Option<[f64; 3]>,
    speed: f32,
    heading: f32,
    sprint: bool,
    phase: f32,
    flight: crate::legs::Flight,
    airborne: bool,
    rising: bool,
    walk: f32,
    run: f32,
}

impl Pace {
    fn track(&mut self, here: Option<[f64; 3]>, sprint: bool) {
        let last = std::mem::replace(&mut self.place, here);
        self.speed = here.zip(last).map_or(0., |(p, q)| (p[0] - q[0]).hypot(p[2] - q[2]) as f32 * 20.);
        // Перенос в другую точку мира не добавляет шаг.
        if self.speed > 14. {
            self.speed = 0.;
        }
        if self.speed > 0.1
            && let Some((p, q)) = here.zip(last)
        {
            self.heading = (q[0] - p[0]).atan2(p[2] - q[2]) as f32;
        }
        self.sprint = sprint;
    }

    fn advance(&mut self, dt: f32) {
        self.flight.advance(dt, !self.airborne, self.rising, self.phase, self.speed);
        let step = self.speed / crate::legs::stride(self.speed, 0.);
        self.phase = (self.phase + step * dt * (1. - self.flight.weight)).fract();
        let weight = crate::rig::ease(self.speed / 3.8);
        self.walk += (weight - self.walk) * (1. - (-14. * dt).exp());
        self.run += (if self.sprint { weight } else { 0. } - self.run) * (1. - (-9. * dt).exp());
    }

    fn jump_lift(&self) -> f32 {
        let flight = self.flight;
        flight.weight * (crate::rig::ease(flight.descent / 0.16) - 0.55) - flight.land()[7] * 0.38
    }

    fn carry(&self, p: &mut Pose, rest: &str) {
        let k = match rest {
            "rest_sword" | "rest_learn" | "rest_fine" => 1.,
            "rest_raw" => 0.85,
            "rest_dagger" => 0.82,
            "rest_axe" => 0.55,
            "rest_map" => 0.45,
            "rest_fist" => {
                let k = 0.48 * (1. - self.flight.weight);
                let (walk, run) = (self.walk * k, self.run * k);
                let (lag, reach) = (std::f32::consts::TAU * self.phase).sin_cos();
                let lift = 2. * reach * reach - 1.;
                p[0] += walk * 0.24 * lag + run * 0.35 * lag;
                p[1] += walk * (0.22 * lift - 0.18) + run * (0.35 * reach - 0.45);
                p[2] += (0.45 * walk + 0.9 * run) * reach;
                if p[10] >= -17.0 {
                    p[9] += walk * 0.24 * lag + run * 0.35 * lag;
                    p[10] += walk * (0.22 * lift - 0.18) + run * (-0.35 * reach - 0.45);
                    p[11] -= (0.45 * walk + 0.9 * run) * reach;
                }
                return;
            }
            _ => return,
        };
        let k = k * (1. - self.flight.weight);
        let (walk, run) = (self.walk * k, self.run * k);
        let (lag, reach) = (std::f32::consts::TAU * self.phase).sin_cos();
        let lift = 2. * reach * reach - 1.;
        p[0] += walk * 0.26 * lag + run * (0.32 * lag - 0.35);
        p[1] += walk * (0.16 * lift - 0.16) + run * (0.47 * reach + 0.15 * lift - 0.92);
        p[2] += (0.38 * walk + 1.09 * run) * reach;
        p[6] += walk * (1.55 * lag - 2.6) + run * (3.7 * lag - 13.);
        p[7] += walk * (2.35 * lag - 3.) + run * (4.2 * lag - 16.);
        p[8] += walk * 1.85 * reach + run * (4.6 * reach - 11.);
    }
}

struct Act {
    clip: &'static Clip,
    /// Движение со стороны: по нему идёт время удара.
    body: &'static Clip,
    t: f32,
    speed: f32,
    bite: f32,
    last: f32,
    /// Чары по записи: время задаёт cast.rs.
    charge: Option<f32>,
}

fn first(name: &str) -> Option<&'static Clip> {
    FIRST.get(name)
}

pub fn order(who: u32, what: &Order) {
    let mut me = ME.lock().unwrap();
    if me.who != Some(who) {
        return;
    }
    let now = me.ticks as f32 / 20.;
    match what {
        Order::Play { clip: name, speed } => {
            let Some(body) = clip(name) else { return };
            let Some(shown) = first(body.first.as_deref().unwrap_or(name)) else { return };
            let read = shown.mark("hold").filter(|_| me.held.is_some_and(|(n, till)| n == *name && now < till + 0.4));
            me.act = Some(Act {
                clip: shown,
                body,
                t: read.map_or(crate::cast::late(name), |h| h / shown.length * body.length),
                speed: *speed,
                bite: 0.0,
                last: now,
                charge: None,
            });
            me.count += 1;
            if !matches!(*name, "eat" | "drink" | "bed_rise") {
                me.alert = now + 3.5;
            }
        }
        Order::Hold(name) => {
            let had = me.hold.is_some();
            if let Some((old, _)) = me.hold {
                me.held = Some((old, now));
            }
            me.hold = name.filter(|n| FIRST.contains_key(n)).map(|n| (n, now));
            if me.hold.is_some() || had {
                me.alert = now + 2.0;
            }
        }
        Order::Bite(time) => {
            if let Some(a) = &mut me.act {
                a.bite = a.body.bite(a.t, a.speed, *time);
            }
        }
        Order::Flinch { .. } => {}
    }
}

pub fn meal(who: u32, kind: Option<&'static str>, item: String, ticks: u16) {
    let mut me = ME.lock().unwrap();
    if me.who.is_some_and(|id| id != who) {
        return;
    }
    match kind {
        Some(k) if ticks > 0 && !item.is_empty() => {
            me.meal = Some(ActiveMeal { kind: k, item, until: me.ticks + u64::from(ticks) });
        }
        _ => {
            me.meal = None;
        }
    }
}

pub fn tick(host: &dyn ClientHost) {
    let mut me = ME.lock().unwrap();
    me.ticks += 1;
    if me.meal.as_ref().is_some_and(|m| me.ticks >= m.until) {
        me.meal = None;
    }
    let hero = host.local_player().map(|p| p.entity());
    let first = host.camera_type().is_first_person();
    if !first || me.who != hero.map(|e| e.id()) {
        me.hide();
        me.pace = Pace::default();
    }
    if first {
        let walking = hero.filter(|e| e.vehicle(host).is_none() && e.pose(host).is_some_and(|p| matches!(p, "standing" | "crouching")));
        me.pace.airborne = !host.local_is_on_ground() && walking.is_some_and(|e| e.is_in_water(host) != Some(true));
        if walking.is_none() {
            me.pace.flight = Default::default();
        }
        me.pace.rising = walking.is_some_and(|e| e.velocity(host).is_some_and(|v| v[1] > 0.02));
        me.pace.track(walking.and_then(|e| e.position(host)), walking.is_some_and(|e| e.is_sprinting(host) == Some(true)));
    }
    me.who = hero.map(|e| e.id());
    me.crouch = hero.and_then(|e| e.pose(host)).is_some_and(|p| p.eq_ignore_ascii_case("crouching"));
}

pub fn forget_one(id: u32) {
    if ME.lock().unwrap().who == Some(id) {
        forget();
    }
}

pub fn forget() {
    WORN.lock().unwrap().clear();
    *ME.lock().unwrap() = First::default();
}

impl Act {
    /// При том же движении плеча короткое лезвие приходится подводить к цели иначе.
    /// Название стойки уже учитывает выбор вещи в этом кадре, в том числе при смене в замахе.
    fn view(&self, rest: &str, occupied: bool) -> &'static Clip {
        // Левый удар под фонарём не виден. Бьём свободной рукой, отметку
        // попадания и длительность по-прежнему задаёт исходное движение.
        if self.body.free_punch(occupied) == Some("punch_left") {
            return &FIRST["punch_right"];
        }
        if rest == "rest_dagger"
            && let Some(name) = self.body.first.as_deref()
        {
            if name.starts_with("knife_") {
                return self.clip;
            }
            let cut = if name.ends_with("thrust") {
                "knife_thrust"
            } else if name.ends_with("chop") {
                "knife_down"
            } else if name.ends_with("_right") {
                "knife_back"
            } else if name == "wide_left" || name.ends_with("big_left") {
                "knife_flick"
            } else if name.ends_with("_left") {
                "knife_cut"
            } else {
                return self.clip;
            };
            return &FIRST[cut];
        }
        self.clip
    }

    /// Время движения задаёт тело, контакт должен совпасть для обоих видов.
    fn moment(&self, shown: &Clip) -> f32 {
        match (self.body.mark("hit"), shown.mark("hit")) {
            (Some(hit), Some(first)) => same_time(self.t, hit, self.body.length, first, shown.length),
            _ if self.body.looped => self.t.rem_euclid(self.body.length) / self.body.length * shown.length,
            _ => self.t / self.body.length * shown.length,
        }
    }
}

#[cfg(test)]
pub fn action_view(body: &'static Clip, rest: &str) -> &'static Clip {
    let clip = &FIRST[body.first.as_deref().unwrap()];
    Act { clip, body, t: 0., speed: 1., bite: 0., last: 0., charge: None }.view(rest, false)
}

impl First {
    fn hide(&mut self) {
        self.shown = None;
        self.stack = None;
        self.lowered = 0.;
        self.melt = Melt::default();
    }

    /// Опускаем весь хват, вместе с клинком и свободной второй рукой.
    /// Пока кисть видна — равномерно, потом быстрее, чтобы за край ушло и остриё.
    fn drop_by(&self) -> f32 {
        18. * self.lowered + 34. * (2. * self.lowered - 1.).max(0.).powi(2)
    }

    /// Те же чары, что у тела со стороны, тем же временем.
    fn cast(&mut self, now: f32, m: Option<crate::cast::Moment>) {
        let Some(m) = m else {
            self.casting = None;
            if self.act.as_ref().is_some_and(|a| a.charge.is_some()) {
                self.act = None;
            }
            return;
        };
        if self.casting != Some((m.start, m.clip)) {
            let same = self.casting.is_some_and(|(start, _)| start == m.start);
            self.casting = Some((m.start, m.clip));
            if same && self.act.as_ref().is_some_and(|a| a.charge.is_none()) {
                return;
            }
            let (Some(body), Some(shown)) = (clip(m.clip), first(m.clip)) else { return };
            self.act = Some(Act { clip: shown, body, t: m.t, speed: 1., bite: 0., last: now, charge: Some(m.charge) });
            self.count += 1;
            self.alert = now + 5.;
        }
        if let Some(a) = self.act.as_mut().filter(|a| a.charge.is_some()) {
            (a.t, a.charge) = (m.t, Some(m.charge));
        }
    }

    fn frame(&mut self, now: f32, rest: &'static str, item: String, two: Option<f32>) -> Pose {
        let dt = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        self.pace.advance(dt);
        // Сменой вещи можно отменить старый замах, но не новый приказ того же такта.
        if item != self.item
            && self.shown.is_some()
            && self.key.1 != 0
            && self.key.1 == self.count
            && self.act.as_ref().is_some_and(|a| a.body.mark("hit").is_some())
        {
            self.act = None;
        }
        if let Some(a) = self.act.as_mut().filter(|a| a.charge.is_none()) {
            a.body.advance(&mut a.t, &mut a.bite, a.speed, (now - a.last).max(0.));
            a.last = now.max(a.last);
            if a.t >= a.body.length {
                self.act = None;
            }
        }
        // Как у игры, выбор один: пока рука опускается, достаточно знать последнюю вещь.
        // Время действия и удержания уже идёт. К попаданию новая вещь должна быть в кадре.
        let urgent = self.act.is_some() || self.hold.is_some() || self.using.is_some();
        let (down, up) = if urgent { (0.06, 0.07) } else { (0.10, 0.15) };
        if let Some(previous) = self.shown {
            if item != self.item {
                self.lowered = (self.lowered + dt / down).min(1.);
                if self.lowered < 0.9999 {
                    return previous;
                }
                self.lowered = 1.;
                self.shown = None;
                self.melt = Melt::default();
                if item.is_empty() && self.act.is_none() && self.hold.is_none() {
                    self.alert = 0.0;
                }
            } else {
                self.lowered = (self.lowered - dt / up).max(0.);
            }
        }
        let mut p = [0.0; N];
        let lay = |p: &mut Pose, c: &Clip, t: f32| c.over(p, t, 1.0);
        lay(&mut p, &FIRST["rest_none"], 0.0);
        let lift = self.pace.jump_lift();
        if let Some(c) = first(rest) {
            lay(&mut p, c, now);
            self.pace.carry(&mut p, rest);
        }
        if let Some(other) = self.other.and_then(first) {
            let mut side = [0.; N];
            other.over(&mut side, now, 1.);
            if let Some(name) = self.other {
                let mut opp = self.pace.clone();
                opp.phase = (opp.phase + 0.5).fract();
                opp.carry(&mut side, name);
            }
            for i in 0..9 {
                p[i + 9] = if matches!(i, 0 | 3 | 7 | 8) { -side[i] } else { side[i] };
            }
        }
        if self.shield {
            lay(&mut p, &FIRST["rest_shield"], now);
        }
        if p[1] >= -17.0 {
            p[1] += lift;
        }
        if p[10] >= -17.0 {
            p[10] += lift;
        }
        if let Some((c, from)) =
            self.hold.filter(|_| self.act.as_ref().is_none_or(|a| a.body.add)).and_then(|(n, from)| Some((first(n)?, from)))
        {
            lay(&mut p, c, c.mark("hold").map_or(now, |h| (now - from).min(h)));
        }
        // Положение в приседе задаёт стойку. Удар и натяжение лука должны по-прежнему
        // попадать в заданную точку, а переход начинается с того, что видел игрок.
        self.low += (if self.crouch { 1.0 } else { 0.0 } - self.low) * (1.0 - (-11.0 * dt).exp());
        let aimed = self.act.as_ref().is_some_and(|a| a.body.mark("hit").is_some()) || matches!(self.using, Some(("bow", _)));
        if aimed {
            p = self.settle(p);
        }
        if let Some((c, from)) = self.using.and_then(|(n, from)| Some((first(n)?, from))) {
            lay(&mut p, c, now - from);
        }
        if let Some(a) = &self.act {
            let shown = a.view(rest, self.occupied);
            if shown.add {
                shown.add_to(&mut p, a.moment(shown), 1.);
            } else {
                let was = p;
                lay(&mut p, shown, a.moment(shown));
                if a.body.free_punch(self.occupied).is_some() {
                    p[9..18].copy_from_slice(&was[9..18]);
                }
                // Щит и посох в левой руке остаются в ней, пока правая колдует.
                if let Some(k) = a.charge.filter(|_| self.shield || self.other.is_some()) {
                    p[9..18].copy_from_slice(&was[9..18]);
                    p[10] += k * 1.6;
                }
            }
            if let Some(k) = a.charge {
                // Собранная сила дрожит в кисти.
                let k = k * k * 0.16;
                (p[0], p[1]) = (p[0] + (now * 61.).sin() * k, p[1] + (now * 47.).sin() * k);
                (p[9], p[10]) = (p[9] - (now * 53.).sin() * k, p[10] + (now * 43.).sin() * k);
            }
        }
        // Подобрать щит к левому боку перед взмахом. Если первый удар
        // оставил кисть слева, место для неё нужно и в начале обратного.
        if self.shield {
            let k = p[21];
            p[9] -= 6. * k;
            p[10] -= 2.5 * k;
            p[11] -= 5. * k;
            p[16] += 9. * k;
        }
        if !aimed {
            p = self.settle(p);
        }
        if let Some(at) = two {
            (p[18], p[19]) = (1.0, at);
        }
        let name = |n: Option<&'static str>| n.map_or(0, |n| n.as_ptr() as usize);
        let key = (
            rest.as_ptr() as usize,
            self.act.as_ref().map_or(0, |_| self.count),
            name(self.hold.map(|h| h.0)),
            name(self.using.map(|h| h.0)),
            name(self.other),
            self.shield,
        );
        if key != self.key
            && let Some(from) = self.shown
        {
            let blend = if key.1 != 0 && key.1 != self.key.1 {
                self.act.as_ref().map_or(0.1, |a| {
                    let blend = a.view(rest, self.occupied).blend;
                    a.body.mark("hit").map_or(blend, |hit| blend.min((hit - a.t).max(0.) / a.speed))
                })
            } else if let Some((name, _)) = self.hold
                && name.starts_with("guard_")
            {
                // Защита уже действует. Не тратим на её подъём время возврата в стойку.
                FIRST[name].blend
            } else {
                first(rest).map_or(0.24, |c| c.blend)
            };
            self.melt.eyes(&from, &p, blend);
        }
        (self.key, self.item) = (key, item);
        let p = self.melt.step(&p, dt);
        self.shown = Some(p);
        p
    }

    /// В приседе руки ближе к груди, кисти подобраны внутрь, вещь опущена набок.
    fn settle(&self, mut p: Pose) -> Pose {
        for (hand, side) in [(0, 1.0), (9, -1.0)] {
            p[hand] -= 1.1 * side * self.low;
            p[hand + 1] -= 0.9 * self.low;
            p[hand + 2] -= 1.2 * self.low;
            p[hand + 6] -= 7.0 * self.low;
            p[hand + 8] += 9.0 * side * self.low;
        }
        p
    }
}

fn off_hand(p: &mut Pose, clip: &Clip, now: f32) {
    let mut side = [0.; N];
    clip.over(&mut side, now, 1.);
    for i in 0..9 {
        p[i + 9] = if matches!(i, 0 | 3 | 7 | 8) { -side[i] } else { side[i] };
    }
}

fn light_pose(id: &str) -> Option<&'static str> {
    match id {
        _ if crate::gear::lantern(id) => Some("rest_lantern"),
        "minecraft:torch" => Some("rest_torch"),
        _ => None,
    }
}

fn is_map(id: &str) -> bool {
    id == "common:map" || id.starts_with("common:map_")
}

fn map_face() -> Place {
    Place::turn([0.0, -58.0, 0.0]).then(&Place::turn([0.0, 0.0, 34.0])).then(&Place::turn([-5.0, 0.0, 0.0]))
}

/// Ось ручки всегда над фонарём, даже когда предплечье ушло в сторону.
/// Середина верхней дужки у объёмной и плоской моделей на разной высоте.
fn light_at(id: &str, fist: Place, left: bool) -> (Place, f32) {
    let side = if left { -1. } else { 1. };
    let (size, up, roll) = match id {
        "common:lantern" => (0.66, 6., 0.),
        "minecraft:lantern" => (0.78, 5., 0.),
        _ => (0.88, -5., -9. * side),
    };
    let [x, y, z] = fist.t;
    let (y, z) = if crate::gear::lantern(id) { (y - 0.9, z - 0.9) } else { (y, z) };
    let at = Place::at(x, y, z).then(&Place::turn([0., -22. * side, roll]));
    (at.then(&Place::at(0., -up * size, 0.)), size)
}

fn draw_light(draw: &mut dyn BlockEntityDrawContext, stack: &ItemStack, id: &str, fist: Place, left: bool) {
    let (at, size) = light_at(id, fist, left);
    draw.push();
    put(draw, &at);
    draw.scale([size; 3]);
    let light = draw.light();
    draw.set_light(light | 0xf0);
    draw.item(stack, ItemDisplayContext::None, None, 0);
    draw.set_light(light);
    draw.pop();
}

pub fn hand(host: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
    let fighting = crate::client::CLIENT.lock().unwrap().fighting();
    let mut me = ME.lock().unwrap();
    if event.render.hand == Hand::Off {
        let id = item_id(host, event.render.stack.cloned());
        if let Some(name) = light_pose(&id)
            && let Some(stack) = event.render.stack
        {
            let now = (me.ticks as f32 + event.render.partial) / 20.;
            let mut mirrored = [0.; N];
            FIRST["rest_none"].over(&mut mirrored, 0., 1.);
            off_hand(&mut mirrored, &FIRST[name], now);
            // Освобождаем место под обратный взмах меча, как со щитом.
            let clear = me.shown.map_or(0., |p| p[21]);
            mirrored[9] -= 6. * clear;
            mirrored[10] += me.pace.jump_lift() - 2.5 * clear;
            mirrored[11] -= 5. * clear;
            let h = hands(&me.settle(mirrored), RULES.eyes_away, false);
            drop(me);
            arms(host, event.draw, &[(true, h.fists[1], h.uppers[1])]);
            draw_light(event.draw, stack, &id, h.fists[1], true);
            return Flow::Cancel;
        }
        let shield = id.contains("shield");
        let class = RULES.class(&id).map(|i| &RULES.classes[i]);
        if !shield && !class.is_some_and(|c| matches!(c.name.as_str(), "dagger" | "sword" | "staff") && c.two.is_none()) {
            // Если в основной руке лук (который мы визуально держим в левой), не рисуем ванильную стрелу поверх левой кисти.
            let main_id = item_id(host, host.local_held_stack(Hand::Main));
            if me.meal.is_none() && Grip::of(&main_id, RULES.class(&main_id).map(|i| &RULES.classes[i])).bow {
                return Flow::Cancel;
            }
            return Flow::Continue;
        }
        let (Some(pose), Some(stack)) = (me.shown, event.render.stack) else { return Flow::Continue };
        drop(me);
        let h = hands(&pose, RULES.eyes_away, false);
        let (held, scale) = if shield {
            (Place::at(0.0, 0.0, -2.6).then(&h.off_item), RULES.eyes_shield)
        } else {
            (h.off_item.then(&Place::at(0.0, 0.0, -RULES.eyes_out)), RULES.eyes_size)
        };
        arms(host, event.draw, &[(true, h.fists[1], h.uppers[1])]);
        event.draw.push();
        put(event.draw, &held);
        item(event.draw, stack, &Grip::of(&id, class).times(scale));
        event.draw.pop();
        return Flow::Cancel;
    }
    let now = (me.ticks as f32 + event.render.partial) / 20.0;
    let pitch = event.render.interpolated_pitch;
    if pitch > crate::eyes::LOOK_DOWN
        && let Some(player) = host.local_player()
    {
        let hero = player.entity();
        if hero.id() == event.render.player_entity_id as u32
            && player.is_spectator(host) != Some(true)
            && hero.is_invisible(host) != Some(true)
            && hero.vehicle(host).is_none()
            && hero.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("standing") || p.eq_ignore_ascii_case("crouching"))
        {
            let pace = &me.pace;
            let gait = crate::legs::Gait {
                phase: pace.phase,
                flight: pace.flight,
                speed: pace.speed,
                to: pace.heading - host.local_rotation().unwrap_or_default()[0].to_radians(),
                walk: pace.walk,
                run: pace.run,
                crouch: me.low,
                ..Default::default()
            };
            if let Some(legs) = crate::eyes::lower_body(pitch, &gait) {
                draw_legs(host, event.draw, legs);
            }
        }
    }
    // В render.stack игра отдаёт свою прежнюю вещь вплоть до конца её опускания.
    // Движение начинаем в момент выбора, без второй задержки поверх игровой.
    let active_meal = me.meal.as_ref().filter(|m| m.until > me.ticks).and_then(|m| {
        let key = Identifier::parse(&m.item).ok().and_then(|i| host.item_key(&i))?;
        Some((m.kind, m.item.clone(), ItemStack::of(key)))
    });
    let meal_override = active_meal.is_some();
    let (chosen, id, using) = if let Some((kind, meal_id, meal_stack)) = active_meal {
        (Some(meal_stack), meal_id, Some(kind))
    } else {
        let chosen = host.local_held_stack(Hand::Main);
        let id = item_id(host, chosen.clone());
        let using = host.local_item_use().and_then(|u| match host.local_held_stack(u.hand)?.use_animation(host) {
            UseAnimation::Eat => Some("eat"),
            UseAnimation::Drink => Some("drink"),
            UseAnimation::Bow => Some("bow"),
            _ => None,
        });
        (chosen, id, using)
    };
    let stack = chosen.as_ref().filter(|_| !id.is_empty());
    let class = if meal_override { None } else { RULES.class(&id).map(|c| &RULES.classes[c]) };
    let palm = !meal_override && any(&RULES.palm, &id);
    // Блок и карту игра показывает хорошо и сама.
    if !meal_override
        && class.is_none()
        && light_pose(&id).is_none()
        && !any(&RULES.flat, &id)
        && (id == "minecraft:filled_map" || stack.is_some_and(|s| host.item_block(s.item()).is_some()))
    {
        me.hide();
        let dt = (now - me.last).clamp(0., 0.1);
        me.pace.advance(dt);
        me.last = now;
        return Flow::Continue;
    }
    if using != me.using.map(|u| u.0) {
        me.using = using.map(|u| (u, now));
    }
    let rest = match class {
        Some(c) if !id.is_empty() || now < me.alert || me.hold.is_some() || fighting => {
            let tier =
                host.local_player().and_then(|p| host.living(p.entity())).zip(RULES.class(&id)).map_or(MIDDLE, |(l, i)| tier(host, l, i));
            c.styles[tier].first.as_str()
        }
        _ if palm => "rest_spell",
        _ if id.is_empty() => "rest_none",
        _ if !meal_override && is_map(&id) => "rest_map",
        _ if !meal_override && stack.is_some_and(|s| s.use_animation(host) == UseAnimation::Bow) => "rest_bow",
        _ => light_pose(&id).unwrap_or("rest_item"),
    };
    let off = item_id(host, host.local_held_stack(Hand::Off));
    me.shield = off.contains("shield");
    me.occupied = !off.is_empty();
    me.other = RULES
        .class(&off)
        .map(|i| &RULES.classes[i])
        .filter(|c| matches!(c.name.as_str(), "sword" | "dagger" | "staff") && c.two.is_none())
        .map(|c| c.styles[MIDDLE].first.as_str());

    let two = class.and_then(|c| c.two).filter(|_| off.is_empty() && stack.is_some());
    let moment = me.who.and_then(|who| crate::cast::moment(who, event.render.partial, class.is_some_and(|c| c.name == "staff")));
    me.cast(now, moment);
    let pose = me.frame(now, FIRST.get_key_value(rest).map_or("rest_none", |x| *x.0), id.clone(), two);
    if me.item == id {
        me.stack = chosen.filter(|_| !id.is_empty());
    }
    if me.lowered == 1. {
        return Flow::Cancel;
    }
    let (id, mut stack, lower) = (me.item.clone(), me.stack.clone(), me.drop_by());
    let drawing = me.using.filter(|(name, _)| *name == "bow");
    let eating = meal_override || me.using.is_some_and(|(name, _)| matches!(name, "eat" | "drink"));
    drop(me);

    let stack = stack.as_mut();
    let class = if eating { None } else { RULES.class(&id).map(|c| &RULES.classes[c]) };
    let palm = !eating && any(&RULES.palm, &id);
    if lower > 0. {
        event.draw.push();
        event.draw.translate([0., -lower / 16., 0.]);
    }
    let is_bow = Grip::of(&id, class).bow;
    let draw_both = off.is_empty()
        || (is_bow
            && !off.contains("shield")
            && light_pose(&off).is_none()
            && !RULES
                .class(&off)
                .is_some_and(|i| matches!(RULES.classes[i].name.as_str(), "dagger" | "sword" | "staff") && RULES.classes[i].two.is_none()));
    let h = hands(&pose, RULES.eyes_away, draw_both && stack.is_some());
    // Занятую левую руку рисует её собственный вызов.
    let two = [(false, h.fists[0], h.uppers[0]), (true, h.fists[1], h.uppers[1])];
    arms(host, event.draw, if draw_both { &two } else { &two[..1] });
    if let Some(stack) = stack {
        event.draw.push();
        if light_pose(&id).is_some() {
            draw_light(event.draw, stack, &id, h.fists[0], false);
        } else if palm {
            let [x, y, z] = h.fists[0].t;
            event.draw.translate([x / 16.0, (y + 5.5) / 16.0, z / 16.0]);
            event.draw.scale([0.42 * moment.map_or(1., |m| m.glow()).max(0.01); 3]);
            event.draw.item(stack, ItemDisplayContext::None, None, 0);
        } else {
            // Картинка тонкая: лицом к глазу её поворачивают вокруг того, за что держат.
            let is_meal =
                eating || crate::gear::is_meal(&id) || matches!(stack.use_animation(host), UseAnimation::Eat | UseAnimation::Drink);
            let map = !eating && is_map(&id);
            let mut grip = Grip::of(&id, class).times(if class.is_some() {
                RULES.eyes_size
            } else if id.contains("shield") {
                RULES.eyes_shield
            } else if map {
                1.32
            } else {
                1.0
            });
            if is_meal {
                grip = grip.with_thickness(1.2);
            } else if map {
                grip = grip.with_thickness(0.95);
            }
            let face = if map {
                map_face()
            } else if grip.upright() && !id.contains("shield") {
                Place::turn([0.0, -65.0, 0.0])
            } else {
                Place::ONE
            };
            // Мелочь выступает из кулака, а не прячется в нём.
            let lift = if map {
                1.9
            } else if grip.upright() {
                1.6
            } else {
                0.0
            };
            // Гарда над кулаком, а не в нём.
            let out = if class.is_some() { RULES.eyes_out } else { 0.0 };
            if grip.bow {
                if let Some((_, from)) = drawing {
                    crate::gear::string(stack, &id, now - from);
                }
                // Правша держит лук в вытянутой левой руке, а правой тянет тетиву.
                let axis = crate::eyes::aim([pose[15], pose[16], pose[17]]).then(&Place::turn([0., 0., 180.]));
                put(event.draw, &Place { t: h.off_item.t, ..axis });
            } else {
                put(event.draw, &h.item.then(&Place::at(0.0, lift, -out)).then(&face));
            }
            item(event.draw, stack, &grip);
        }
        event.draw.pop();
    }
    if lower > 0. {
        event.draw.pop();
    }
    Flow::Cancel
}

const STEVE: &str = "entity/player/wide/steve";
/// Облик героя из истории, как его зовёт игра: `мод:entity/…`.
static WORN: Mutex<String> = Mutex::new(String::new());

pub fn wear(picture: &str) {
    let name = picture.replacen("textures/", "", 1);
    *WORN.lock().unwrap() = name.trim_end_matches(".png").trim_start_matches("minecraft:").to_string();
}

/// Половина толщины руки и точка скина на ней.
const THICK: f32 = 1.6;
const DOT: f32 = THICK / 2.0;
/// Где кончается кулак: рукоять проходит сквозь руку в двух точках от её края.
const TIP: f32 = -2.0 * DOT;
/// Строки скина от кулака до локтя: рука целиком.
const FOREARM: [[f32; 2]; 1] = [[4.0, 16.0]];
/// От локтя к плечу — повтор верха, пока рука не уйдёт за край экрана.
const UPPER: [[f32; 2]; 8] = [[4.0, 8.0]; 8];

fn armor(host: &dyn ClientHost, stack: ItemStack, layer: &str) -> Option<String> {
    let Tag::Compound(c) = host.item_default_component(stack.item(), "minecraft:equippable")? else { return None };
    let Tag::String(asset) = c.get(&"asset_id".into())? else { return None };
    let id = asset.to_string().ok()?;
    let (space, name) = id.split_once(':')?;
    let space = if space == "minecraft" { String::new() } else { format!("{space}:") };
    Some(format!("{space}entity/equipment/{layer}/{name}"))
}

fn draw_legs(host: &dyn ClientHost, draw: &mut dyn BlockEntityDrawContext, legs: [[Place; 2]; 2]) {
    let worn = WORN.lock().unwrap().clone();
    let skin = host.local_player_arm_skin().map_or("", |(s, _)| s);
    let pants = host.local_equipment(EquipmentSlot::Legs).and_then(|s| armor(host, s, "humanoid_leggings"));
    let boots = host.local_equipment(EquipmentSlot::Feet).and_then(|s| armor(host, s, "humanoid"));
    for (i, [thigh, calf]) in legs.into_iter().enumerate() {
        let (base, over) = if i == 0 { ([0., 16.], [0., 32.]) } else { ([16., 48.], [0., 48.]) };
        let mut layer = |sprite: &str, [u, v]: [f32; 2], height: f32, grow: f32, boot: bool| {
            let r = 2. + grow;
            let mut shown = true;
            for (j, part) in [thigh, calf].iter().enumerate().skip(usize::from(boot)) {
                let top = v + 4. + 6. * j as f32;
                let face = |x: f32, y: f32, h: f32| {
                    let x = u + x;
                    let (a, b) = if height == 32. && i == 1 { (x + 4., x) } else { (x, x + 4.) };
                    Some(CubeFace::new(sprite).with_uv([a / 4., y * 16. / height, b / 4., (y + h) * 16. / height]))
                };
                draw.push();
                put(draw, part);
                shown &= draw.cube(
                    [-r, -grow, -r],
                    [r, 6. + grow, r],
                    [face(4., v, 4.), face(8., v, 4.), face(4., top, 6.), face(12., top, 6.), face(0., top, 6.), face(8., top, 6.)],
                    0xffffff,
                );
                draw.pop();
            }
            shown
        };
        let skin = [worn.as_str(), skin, STEVE].into_iter().find(|s| !s.is_empty() && layer(s, base, 64., 0., false)).unwrap_or(STEVE);
        layer(skin, over, 64., 0.25, false);
        if let Some(s) = &pants {
            layer(s, [0., 16.], 32., 0.5, false);
        }
        if let Some(s) = &boots {
            layer(s, [0., 16.], 32., 0.75, true);
        }
    }
}

/// Руки героя и рукава его доспеха.
fn arms(host: &dyn ClientHost, draw: &mut dyn BlockEntityDrawContext, fists: &[(bool, Place, Place)]) {
    let worn = WORN.lock().unwrap().clone();
    let (skin, slim) = host.local_player_arm_skin().map_or((String::new(), false), |(s, slim)| (s.to_string(), slim));
    let sleeve = host.local_chest_armor().and_then(|s| armor(host, s, "humanoid"));
    for (left, fist, upper) in fists {
        // За краем экрана рисовать нечего.
        if fist.t[1] < -17.0 {
            continue;
        }
        let k = RULES.eyes_arm;
        let w = if slim { 3.0 } else { 4.0 };
        let uv = if *left { [32.0, 48.0] } else { [40.0, 16.0] };
        let over = [uv[0] + if *left { 16.0 } else { 0.0 }, uv[1] + if *left { 0.0 } else { 16.0 }];
        // Сустав закрывает щель на внешней стороне сгиба: стоит под половинным углом.
        let (a, b) = (fist.dir([0., 0., 1.]), upper.dir([0., 0., 1.]));
        let half = crate::rig::swing(a, std::array::from_fn(|i| a[i] + b[i]));
        let knee = Place { t: upper.t, ..half.then(&Place { t: [0.; 3], ..*fist }) };
        let wide = ((1. - (0..3).map(|i| a[i] * b[i]).sum::<f32>()).max(0.) / 2.).sqrt();
        let bones: [(&Place, f32, &[[f32; 2]]); 2] = [(fist, TIP, &FOREARM), (upper, 0., &UPPER)];
        let mut limb = |sprite: &str, uv: [f32; 2], size: [f32; 2], w: f32, grow: f32, mirror: bool| {
            let mut drawn = true;
            for (place, from, rows) in bones {
                draw.push();
                put(draw, &place.then(&ALONG));
                draw.scale([k; 3]);
                drawn &= sleeve_part(draw, sprite, uv, size, w, grow, mirror, from, rows);
                draw.pop();
            }
            let (reach, uv_v) = knee_span(wide, grow);
            if reach > 0.02 {
                draw.push();
                put(draw, &knee.then(&ALONG));
                draw.scale([k; 3]);
                drawn &= sleeve_box(draw, sprite, uv, size, w, grow - 0.015, mirror, -reach, reach, uv_v, false);
                draw.pop();
            }
            drawn
        };
        // Картинку, созданную модом на ходу, игра в руке не рисует: тогда берём следующую.
        let skin = [worn.as_str(), skin.as_str(), STEVE]
            .into_iter()
            .find(|s| !s.is_empty() && limb(s, uv, [64.0; 2], w, 0.0, false))
            .unwrap_or(STEVE);
        // Второй слой скина: закатанный рукав, браслет.
        limb(skin, over, [64.0; 2], w, 0.25 * DOT, false);
        if let Some(sleeve) = &sleeve {
            limb(sleeve, [40.0, 16.0], [64.0, 32.0], 4.0, 0.5 * DOT, *left);
        }
    }
}

/// Рука куба лежит вдоль +y, предплечье уходит в +z.
const ALONG: Place = Place { m: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], t: [0.0; 3] };

/// Длина накладки в локте и её полоса развёртки: перекрывает даже диагональный сгиб квадратной руки,
/// не выходя за край рукава [4, 8].
fn knee_span(wide: f32, grow: f32) -> (f32, [f32; 2]) {
    let reach = 1.48 * wide * (THICK + grow);
    let half_v = (reach / DOT).min(2.0);
    (reach, [6.0 - half_v, 6.0 + half_v])
}

/// Один отрезок руки с заданными границами по длине и развёртке.
#[allow(clippy::too_many_arguments)]
fn sleeve_box(
    draw: &mut dyn BlockEntityDrawContext,
    sprite: &str,
    [u, v]: [f32; 2],
    size: [f32; 2],
    w: f32,
    grow: f32,
    mirror: bool,
    y0: f32,
    y1: f32,
    [v0, v1]: [f32; 2],
    tip: bool,
) -> bool {
    let face = |u0: f32, wide: f32, top: f32| {
        let (a, b) = if mirror { (u + u0 + wide, u + u0) } else { (u + u0, u + u0 + wide) };
        Some(CubeFace::new(sprite).with_uv([a / size[0] * 16.0, (v + top) / size[1] * 16.0, b / size[0] * 16.0, (v + v1) / size[1] * 16.0]))
    };
    let r = THICK + grow;
    // Торец кулака — те же нижние точки кисти, без выхода выше v0.
    let end = face(4.0, w, v0.max(v1 - 4.0));
    let faces = [end, end, face(4.0, w, v0), face(8.0, w, v0), face(0.0, 4.0, v0), face(4.0 + w, 4.0, v0)];
    let low = if tip { y0 - grow } else { y0 };
    draw.cube([-r, low, -r], [r, y1, r], faces, 0xFF_FF_FF)
}

/// Кость руки по развёртке скина от `from` к плечу; `size` — размер картинки.
#[allow(clippy::too_many_arguments)]
fn sleeve_part(
    draw: &mut dyn BlockEntityDrawContext,
    sprite: &str,
    uv: [f32; 2],
    size: [f32; 2],
    w: f32,
    grow: f32,
    mirror: bool,
    from: f32,
    rows: &[[f32; 2]],
) -> bool {
    let mut drawn = true;
    let mut y0 = from;
    for &[v0, v1] in rows {
        let y1 = y0 + (v1 - v0) * DOT;
        drawn &= sleeve_box(draw, sprite, uv, size, w, grow, mirror, y0, y1, [v0, v1], y0 == TIP);
        y0 = y1;
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lights_clear_the_forearm_on_either_side() {
        for id in ["minecraft:lantern", "common:lantern", "minecraft:torch"] {
            let clip = &FIRST[light_pose(id).unwrap()];
            for left in [false, true] {
                for low in [0., 0.5, 1.] {
                    let mut p = [0.; N];
                    FIRST["rest_none"].over(&mut p, 0., 1.);
                    if left {
                        off_hand(&mut p, clip, 1.);
                    } else {
                        clip.over(&mut p, 1., 1.);
                    }
                    let h = hands(&First { low, ..First::default() }.settle(p), RULES.eyes_away, false);
                    let fist = h.fists[usize::from(left)];
                    let (light, scale) = light_at(id, fist, left);
                    let lantern = crate::gear::lantern(id);
                    let center = light.apply([0., if lantern { -2. } else { 1. } * scale, 0.]);
                    assert!(center[0].abs() > 8. && (center[1] < fist.t[1]) == lantern);
                    for i in 3..=8 {
                        let arm = fist.apply([0., 0., i as f32]);
                        let d = (arm[0] - center[0]).hypot(arm[1] - center[1]).hypot(arm[2] - center[2]);
                        assert!(d > THICK + if lantern { 4. * scale } else { scale }, "{id} {left} {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_stride_lowers_the_sword_but_a_teleport_is_not_a_stride() {
        let mut pace = Pace::default();
        let mut p = [0.; N];
        for x in [0., 100., 100.] {
            pace.track(Some([x, 0., 0.]), true);
            pace.advance(0.05);
        }
        pace.carry(&mut p, "rest_learn");
        assert_eq!(p, [0.; N]);
        for i in 1..=16 {
            pace.track(Some([100. + i as f64 * 0.28, 0., 0.]), true);
            pace.advance(0.05);
        }
        pace.carry(&mut p, "rest_learn");
        assert!(p[1] < -0.25 && p[6] < -9.);
        let mut bow = [0.; N];
        pace.carry(&mut bow, "rest_bow");
        assert_eq!(bow, [0.; N]);
        for _ in 0..20 {
            pace.track(None, false);
            pace.advance(0.05);
        }
        assert!(pace.walk < 0.001 && pace.run < 0.001);
    }

    #[test]
    fn crouching_and_running_leave_the_contact_and_the_nock_in_place() {
        for crouch in [false, true] {
            let mut f = First { crouch, ..First::default() };
            for i in 0..=20 {
                f.pace.track(Some([i as f64 * 0.23, 0., 0.]), !crouch);
                f.frame(i as f32 / 20., "rest_learn", "sword".into(), None);
            }
            let body = clip("learn_1").unwrap();
            let view = first("learn_slash_left").unwrap();
            f.count = 1;
            f.act = Some(Act { body, clip: view, t: 0., last: 1., speed: 1., bite: 0., charge: None });
            let mut p = [0.; N];
            for i in 1..=30 {
                p = f.frame(1. + body.mark("hit").unwrap() * i as f32 / 30., "rest_learn", "sword".into(), None);
            }
            let mut want = [0.; N];
            view.over(&mut want, view.mark("hit").unwrap(), 1.);
            for i in 0..9 {
                assert!((want[i] - p[i]).abs() < 0.01, "удар, канал {i}, присед {crouch}");
            }
            let mut f = First { crouch, using: Some(("bow", 0.)), ..First::default() };
            for i in 0..=20 {
                p = f.frame(i as f32 / 20., "rest_bow", "bow".into(), None);
            }
            FIRST["bow"].over(&mut want, 1., 1.);
            for i in [0, 1, 2, 9, 10, 11, 15, 16, 17] {
                assert!((want[i] - p[i]).abs() < 0.01, "тетива, канал {i}, присед {crouch}");
            }
        }
    }

    #[test]
    fn off_hand_shares_jump_and_landing_inertia() {
        for (shield, other) in [(true, None), (false, Some("rest_sword"))] {
            let mut ground = First { shield, other, ..First::default() };
            let rest_p = ground.frame(0.0, "rest_sword", "sword".into(), None);

            let mut air = First { shield, other, ..First::default() };
            air.pace.airborne = true;
            air.pace.rising = true;
            let mut jump_p = [0.; N];
            for i in 1..=6 {
                jump_p = air.frame(i as f32 * 0.05, "rest_sword", "sword".into(), None);
            }
            let dy_right = jump_p[1] - rest_p[1];
            let dy_left = jump_p[10] - rest_p[10];
            assert!(dy_right < -0.2 && (dy_left - dy_right).abs() < 0.08, "прыжок: right={dy_right} left={dy_left}");

            // Приземление: обе руки одинаково пружинят вниз.
            air.pace.airborne = false;
            air.pace.rising = false;
            let land_p = air.frame(0.4, "rest_sword", "sword".into(), None);
            let ly_right = land_p[1] - rest_p[1];
            let ly_left = land_p[10] - rest_p[10];
            assert!(ly_right < -0.1 && (ly_left - ly_right).abs() < 0.12, "посадка: right={ly_right} left={ly_left}");
        }
    }

    #[test]
    fn changing_an_item_starts_at_the_visible_hand() {
        let mut f = First::default();
        for i in 1..=25 {
            f.frame(i as f32 / 20., "rest_sword", "sword".into(), None);
        }
        let was = f.shown.unwrap();
        let now = f.frame(f.last, "rest_axe", "axe".into(), Some(4.3));
        assert_eq!(&now[..3], &was[..3]);
    }

    #[test]
    fn contact_consumes_only_its_own_time() {
        for fps in [20, 30, 60, 144, 240] {
            let body = clip("sword_1").unwrap();
            let mut f = First {
                act: Some(Act { clip: action_view(body, "rest_sword"), body, t: 0., speed: 1., last: 0., bite: 0.055, charge: None }),
                ..First::default()
            };
            for i in 1..=fps / 2 {
                f.frame(i as f32 / fps as f32, "rest_sword", "sword".into(), None);
            }
            let t = f.act.unwrap().t;
            assert!((t - 0.445).abs() < 0.0001, "{fps}: {t}");
        }
    }
}

#[test]
fn returning_to_first_person_does_not_replay_a_finished_attack() {
    let body = clip("sword_1").unwrap();
    let mut f = First {
        act: Some(Act { clip: action_view(body, "rest_sword"), body, t: 0., speed: 1., last: 0., bite: 0., charge: None }),
        ..First::default()
    };
    f.frame(2.0, "rest_sword", "sword".into(), None);
    assert!(f.act.is_none());
}

#[test]
fn raising_the_guard_finishes_during_the_parry_window() {
    for (rest, guard) in [("rest_learn", "guard_one"), ("rest_raw", "guard_raw"), ("rest_axe", "guard_axe"), ("rest_sword", "guard_shield")]
    {
        let mut f = First::default();
        f.frame(0., rest, rest.into(), None);
        f.hold = Some((guard, 0.));
        let mut pose = [0.; N];
        for i in 1..=8 {
            pose = f.frame(i as f32 / 60., rest, rest.into(), None);
        }
        let mut raised = pose;
        FIRST[guard].over(&mut raised, 8. / 60., 1.);
        assert!(pose.iter().zip(raised).all(|(a, b)| (a - b).abs() < 1e-4), "{guard}");
    }
}

#[test]
fn recoil_does_not_bring_the_free_hand_out_of_hiding() {
    let mut f = First { hold: Some(("guard_one", 0.)), ..First::default() };
    let before = f.frame(0., "rest_learn", "sword".into(), None);
    f.act = Some(Act {
        clip: first("guard_hit").unwrap(),
        body: clip("guard_hit").unwrap(),
        t: 0.,
        last: 0.,
        speed: 1.,
        bite: 0.,
        charge: None,
    });
    f.count += 1;
    let hit = f.frame(0.09, "rest_learn", "sword".into(), None);
    assert!(hit[2] < before[2]);
    assert!(hit[10] < -17.);
}

#[test]
fn a_blocked_blow_keeps_the_shield_up() {
    let mut f = First {
        shield: true,
        hold: Some(("guard_shield", 0.)),
        act: Some(Act {
            clip: first("guard_hit").unwrap(),
            body: clip("guard_hit").unwrap(),
            t: 0.,
            last: 0.,
            speed: 1.,
            bite: 0.,
            charge: None,
        }),
        ..First::default()
    };
    let p = f.frame(0.09, "rest_sword", "sword".into(), None);
    assert!((p[16] - 84.).abs() < 1e-3, "{}", p[16]);
}

#[test]
fn the_old_item_leaves_with_the_fist() {
    let mut f = First::default();
    for i in 1..=20 {
        f.frame(i as f32 / 20., "rest_sword", "sword".into(), None);
    }
    f.frame(1.05, "rest_axe", "axe".into(), Some(4.3));
    assert_eq!(f.item, "sword");
}

#[test]
fn changing_an_item_does_not_eat_the_new_attack() {
    let mut f = First::default();
    f.frame(1., "rest_sword", "sword".into(), None);
    f.count = 1;
    f.act = Some(Act { clip: first("chop").unwrap(), body: clip("axe_1").unwrap(), last: 1., t: 0., speed: 1., bite: 0., charge: None });
    f.frame(1.025, "rest_axe", "axe".into(), Some(4.3));
    assert!(f.act.is_some_and(|a| (a.t - 0.025).abs() < 0.0001));
}

#[test]
fn items_change_only_out_of_view_and_the_hand_moves_continuously() {
    for fps in [20, 30, 60, 144, 240] {
        let mut f = First::default();
        let mut now = 0.;
        let mut previous: Option<f32> = None;
        for (rest, item, two) in [
            ("rest_sword", "sword", None),
            ("rest_axe", "axe", Some(4.3)),
            ("rest_none", "", None),
            ("rest_staff", "staff", None),
            ("rest_sword", "sword", None),
        ] {
            for _ in 0..=fps / 3 {
                let old = f.item.clone();
                let p = f.frame(now, rest, item.into(), two);
                let fist = hands(&p, RULES.eyes_away, !f.item.is_empty()).fists[0];
                // Расстояние от центра кисти до нижней границы, в точках модели.
                let visible = (fist.t[1] - f.drop_by() - fist.t[2] * 35f32.to_radians().tan()).max(0.);
                if let Some(last) = previous {
                    if old != f.item {
                        assert_eq!((f.lowered, visible), (1., 0.), "{old} -> {item} при {fps}");
                    }
                    assert!((visible - last).abs() <= 240. / fps as f32, "{item} при {fps}: {last} -> {visible}");
                } else {
                    assert_eq!(f.lowered, 0.);
                }
                previous = Some(visible);
                now += 1. / fps as f32;
            }
            assert_eq!(f.item, item);
            assert_eq!(f.lowered, 0.);
        }
    }
}

#[test]
fn scrolling_takes_only_the_latest_choice_and_a_new_view_starts_ready() {
    let mut f = First::default();
    for i in 0..20 {
        f.frame(i as f32 / 20., "rest_sword", "sword".into(), None);
        assert_eq!(f.lowered, 0.);
    }
    f.frame(1., "rest_axe", "axe".into(), Some(4.3));
    f.frame(1.025, "rest_bow", "bow".into(), None);
    assert_eq!(f.item, "sword");
    f.frame(1.05, "rest_staff", "staff".into(), None);
    assert_eq!(f.item, "staff");
    for i in 1..=4 {
        f.frame(1.05 + i as f32 * 0.05, "rest_staff", "staff".into(), None);
    }
    assert_eq!(f.lowered, 0.);
    f.hide();
    f.frame(4., "rest_axe", "axe".into(), Some(4.3));
    assert_eq!(f.item, "axe");
    assert_eq!(f.lowered, 0.);
}

#[test]
fn use_and_guard_start_during_the_swap() {
    for (rest, name, guard) in [("rest_bow", "bow", false), ("rest_sword", "guard_weapon", true)] {
        let mut f = First::default();
        f.frame(0., "rest_none", "".into(), None);
        if guard {
            f.hold = Some((name, 0.));
        } else {
            f.using = Some((name, 0.));
        }
        let mut p = [0.; N];
        for i in 1..=9 {
            p = f.frame(i as f32 / 60., rest, rest.into(), None);
        }
        assert_eq!(f.lowered, 0.);
        let mut expected = [0.; N];
        FIRST[name].over(&mut expected, 0.15, 1.);
        assert!((p[0] - expected[0]).abs() < 0.001, "{name}");
    }
}

#[test]
fn the_sword_clears_the_wooden_shield_on_follow_through() {
    // Щит занимает 20 из 24 точек спрайта. Его центр смещён от кулака, как при отрисовке.
    let radius = 10. * 16. / 24. * 1.13 * RULES.eyes_shield;
    let sword = RULES.classes.iter().find(|c| c.name == "sword").unwrap();
    let mut bad = Vec::new();
    for style in &sword.styles {
        for name in style.moves[0].iter().flatten() {
            let body = clip(name).unwrap();
            let view = action_view(body, &style.first);
            let mut clearance = f32::MAX;
            for step in 0..120 {
                let t = step as f32 * body.length / 120.;
                let mut f = First {
                    shield: true,
                    act: Some(Act { body, clip: view, t, last: 0., speed: 1., bite: 0., charge: None }),
                    ..First::default()
                };
                let rest = FIRST.get_key_value(style.first.as_str()).unwrap().0;
                let p = f.frame(0., rest, "sword".into(), None);
                let h = hands(&p, RULES.eyes_away, false);
                let shield = Place::at(0., 0., -2.6).then(&h.off_item);
                for i in 4..=38 {
                    let at = h.item.apply([0., 0., -0.5 * i as f32]);
                    let [x, y, z] = [0, 1, 2].map(|j| (0..3).map(|k| (at[k] - shield.t[k]) * shield.m[k][j]).sum::<f32>());
                    clearance = clearance.min(x.hypot((y.hypot(z) - radius).max(0.)));
                }
            }
            if clearance < 1.5 {
                bad.push(format!("{name}: от клинка до дерева {clearance:.2}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn dagger_pair_clips_keep_their_own_first_person_thrusts() {
    for (body_name, expected) in [
        ("dagger_1", "knife_thrust"),
        ("dagger_2", "knife_flick"),
        ("dagger_right", "knife_back"),
        ("dagger_heavy", "knife_heavy_thrust"),
        ("dagger_pair_right", "knife_pair_right"),
        ("dagger_pair_left", "knife_pair_left"),
        ("dagger_pair_heavy", "knife_pair_heavy"),
    ] {
        let body = clip(body_name).unwrap();
        let shown = action_view(body, "rest_dagger");
        assert!(std::ptr::eq(shown, &FIRST[expected]), "{body_name} should map to {expected}");
    }
}

#[test]
fn elbow_joint_patch_seals_diagonal_bends_within_sleeve_uv() {
    for deg in [10.0_f32, 35.0, 60.0, 90.0, 120.0] {
        let wide = (deg.to_radians() / 2.0).sin();
        for grow in [0.0, 0.25 * DOT, 0.5 * DOT] {
            let (reach, [v0, v1]) = knee_span(wide, grow);
            let diagonal_need = std::f32::consts::SQRT_2 * wide * (THICK + grow);
            assert!(reach > diagonal_need, "deg={deg}, grow={grow}: reach={reach} <= {diagonal_need}");
            assert!(v0 >= 4.0 && v1 <= 8.0 && v0 < v1, "deg={deg}: uv out of sleeve [{v0}, {v1}]");
        }
    }
}

#[test]
fn sheathing_a_weapon_or_non_combat_hold_keeps_empty_hands_lowered() {
    let mut f = First { alert: 10.0, ..First::default() };
    for i in 1..=20 {
        f.frame(i as f32 / 20., "rest_sword", "sword".into(), None);
    }
    for i in 1..=10 {
        f.frame(1.0 + i as f32 / 20., "rest_none", String::new(), None);
    }
    assert_eq!(f.item, "");
    assert_eq!(f.alert, 0.0);

    // Пустой Hold (или sit) не поднимает пустые кулаки в боевую стойку.
    let mut me = ME.lock().unwrap();
    *me = First { who: Some(77), ticks: 40, ..First::default() };
    drop(me);
    order(77, &Order::Hold(None));
    order(77, &Order::Hold(Some("sit")));
    assert_eq!(ME.lock().unwrap().alert, 0.0);
    order(77, &Order::Hold(Some("guard_fist")));
    assert!(ME.lock().unwrap().alert > 2.0);
    forget();
}

#[test]
fn map_is_held_as_a_tilted_sheet_without_blocking_the_crosshair() {
    for id in ["common:map", "common:map_village", "common:map_wilds"] {
        assert!(is_map(id), "{id}");
    }
    for id in ["common:maple_leaf", "common:bread", "common:sword_iron", "minecraft:lantern", "minecraft:filled_map"] {
        assert!(!is_map(id), "{id}");
    }
    let mut p = [0.; N];
    FIRST["rest_none"].over(&mut p, 0., 1.);
    FIRST["rest_map"].over(&mut p, 0., 1.);
    let h = hands(&p, RULES.eyes_away, false);
    let place = h.item.then(&Place::at(0.0, 1.9, 0.0)).then(&map_face());
    // В draw::item() для upright way=[1,0] нормаль листа — локальная +x, а верх листа — +y.
    let normal = place.dir([1.0, 0.0, 0.0]);
    assert!(normal[2] > 0.6, "карта отвёрнута от игрока: {normal:?}");
    assert!(normal[1] > 0.4, "карта стоит вертикально вместо наклона к зрителю: {normal:?}");
    // Левый край карты (вдоль +z в осях place) не перекрывает центр экрана (x > 0).
    let left_edge = place.apply([0.0, 2.0, 5.5]);
    assert!(left_edge[0] > 1.0 && left_edge[2] < -5.0, "карта зашла на прицел: {left_edge:?}");
}

#[test]
fn punches_land_on_time_from_a_run_and_return_to_the_stride() {
    for (name, side) in [("fist_1", 1), ("fist_2", 0), ("fist_heavy", 0)] {
        let body = clip(name).unwrap();
        let hit = body.mark("hit").unwrap();
        let mut f = First { pace: Pace { speed: 5.7, sprint: true, ..Pace::default() }, ..First::default() };
        for i in 0..=60 {
            f.frame(i as f32 / 60., "rest_fist", String::new(), None);
        }
        let mut walking = First { pace: f.pace.clone(), last: 1., ..First::default() };
        f.count = 1;
        f.act = Some(Act { clip: action_view(body, "rest_fist"), body, t: 0., speed: 1., last: 1., bite: 0., charge: None });
        let mut last = None::<Pose>;
        for frame in 1..=125 {
            let now = 1. + frame as f32 / 100.;
            let p = f.frame(now, "rest_fist", String::new(), None);
            let rest = walking.frame(now, "rest_fist", String::new(), None);
            if let Some(old) = last
                && now > 1. + body.length - 0.03
            {
                for i in [0, 1, 2, 9, 10, 11] {
                    assert!((p[i] - old[i]).abs() < 0.22, "{name}: рывок на шаге {i} {} {}", old[i], p[i]);
                }
            }
            if (now - 1. - hit).abs() < 0.001 {
                let [x, y, z] = hands(&p, RULES.eyes_away, false).fists[side].t;
                assert!(x.hypot(y) < 2. && z < -19.0, "{name}: {x} {y} {z}");
            }
            if now > 1. + body.length + 0.25 {
                assert_eq!(p, rest, "{name}: возврат к шагу");
            }
            last = Some(p);
        }
    }
}

#[test]
fn the_free_hand_lands_a_jab_while_the_other_carries_a_light_or_shield() {
    for name in ["fist_1", "fist_2", "fist_heavy"] {
        let body = clip(name).unwrap();
        let hit = body.mark("hit").unwrap();
        let mut f = First { occupied: true, shield: true, ..First::default() };
        f.frame(0., "rest_fist", String::new(), None);
        f.count = 1;
        f.act = Some(Act { clip: action_view(body, "rest_fist"), body, t: 0., speed: 1., last: 0., bite: 0., charge: None });
        let p = f.frame(hit, "rest_fist", String::new(), None);
        let [x, y, z] = hands(&p, RULES.eyes_away, false).fists[0].t;
        assert!(x.hypot(y) < 2. && z < -19., "{name}: удар спрятан");
        let mut shield = [0.; N];
        FIRST["rest_shield"].over(&mut shield, hit, 1.);
        assert_eq!(&p[9..12], &shield[9..12], "{name}: щит вместо кулака");
    }
}
