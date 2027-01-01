//! Тела игроков: складывает позу из ходьбы, стойки, удара и вздрагивания и отдаёт её игре.
use crate::clip::{Clip, clip, held};
use crate::fight::{Class, RULES, Style, any};
use crate::legs::{Gait, hip_turn, legs, stride};
use crate::rig::{self, *};
type Pose = rig::Pose;
use crate::server::{item_id, tier};
use mod_api::*;
use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};

pub enum Order {
    Play {
        clip: &'static str,
        speed: f32,
    },
    Hold(Option<&'static str>),
    /// Клинок встретил цель: короткая задержка.
    Bite(f32),
    /// Толкнуло с этой стороны (мировой угол от героя к обидчику).
    Flinch {
        yaw: f32,
        power: f32,
    },
}

struct ActiveMeal {
    kind: &'static str,
    item: String,
    ticks: u16,
}

static ORDERS: Mutex<Vec<(u32, Order, u8)>> = Mutex::new(Vec::new());
static ACTORS: LazyLock<Mutex<HashMap<u32, Actor>>> = LazyLock::new(Mutex::default);
static MEALS: LazyLock<Mutex<HashMap<u32, ActiveMeal>>> = LazyLock::new(Mutex::default);

pub fn meal(who: u32, kind: Option<&'static str>, item: String, ticks: u16) {
    let mut all = MEALS.lock().unwrap();
    match kind {
        Some(k) if ticks > 0 && !item.is_empty() => {
            all.insert(who, ActiveMeal { kind: k, item, ticks });
        }
        _ => {
            all.remove(&who);
        }
    }
}

pub fn order(who: u32, what: Order) {
    crate::crowd::order(who, &what);
    // Из глаз у этой позы может быть своё имя: его говорит файл движения.
    match &what {
        Order::Hold(Some(name)) => crate::first::order(who, &Order::Hold(clip(name).and_then(|c| c.first.as_deref()).or(Some(*name)))),
        _ => crate::first::order(who, &what),
    }
    let mut orders = ORDERS.lock().unwrap();
    // В первом лице позу тела могут вовсе не запросить.
    if orders.len() >= 64 {
        orders.remove(0);
    }
    orders.push((who, what, 0));
}

/// Имя движения, живущее вечно: из списка файлов.
pub fn known(name: &str) -> Option<&'static str> {
    use crate::clip::{BEAST_FILES, CLIPS, LIFE};
    let kept = || LIFE.get_key_value(name).map(|(k, _)| *k);
    // Чего нет у людей (`sniff`), то может быть у зверя: приказ доходит до него как есть.
    let beasts = || BEAST_FILES.iter().find_map(|(k, _)| k.strip_suffix(name)?.ends_with('_').then(|| &k[k.len() - name.len()..]));
    CLIPS.get_key_value(name).map(|(k, _)| *k).or_else(kept).or_else(beasts)
}

/// Что известно о герое в этом такте.
#[derive(Default, Clone)]
struct Info {
    class: Option<&'static Class>,
    /// Стойка и походка по ступени мастерства.
    style: Option<&'static Style>,
    stack: Option<ItemStack>,
    other: Option<(ItemStack, Grip)>,
    left_lantern: Option<(ItemStack, Grip)>,
    meal_main: bool,
    occupied: bool,
    item: String,
    grip: Option<Grip>,
    /// Левая рука на том же оружии: где, точки к концу рукояти.
    two: Option<f32>,
    /// Чары лежат на ладони.
    spell: bool,
    /// Ест, пьёт, целится.
    using: Option<&'static str>,
    /// Плавает, летит, едет: позу ведёт игра.
    foreign: bool,
    stands: bool,
    crouch: bool,
    sprint: bool,
    rising: bool,
    dead: bool,
    seat_lift: Option<f32>,
}

impl Info {
    fn blades(&self) -> [f32; 2] {
        let main = self.grip.filter(|_| !crate::gear::lantern(&self.item));
        if main.is_some_and(|g| g.bow) {
            return [0., main.and_then(|g| g.blade).map_or(0., |b| b[1])];
        }
        [main, self.other.as_ref().map(|(_, g)| *g)].map(|g| g.and_then(|g| g.blade).map_or(0., |b| b[1]))
    }
}

struct Act {
    name: &'static str,
    clip: &'static Clip,
    t: f32,
    speed: f32,
    /// Сколько ещё стоять на месте после попадания; ждёт отметки `hit`.
    bite: f32,
    /// Чары по записи: их временем ведает cast.rs, здесь накопленная сила.
    charge: Option<f32>,
}

#[derive(Default)]
struct Actor {
    /// Положение между подушкой (0) и сидячей позой (1), и встаём ли уже.
    sleeping: Option<(f32, bool)>,
    last: f32,
    tick: i32,
    info: Info,
    act: Option<Act>,
    hold: Option<&'static str>,
    /// До какого времени герой настороже: оружие поднято.
    alert: f32,
    shown: Option<Pose>,
    melt: Melt,
    key: [usize; 6],
    /// Номер действия: одинаковые удары подряд тоже переходят плавно.
    count: usize,
    hold_from: f32,
    /// Что держал до этого и до какого времени.
    held: (Option<&'static str>, f32),
    use_from: f32,
    move_k: f32,
    run_k: f32,
    crouch_k: f32,
    sway: f32,
    own_k: f32,
    /// Где был в прошлом такте и как быстро движется по земле, блоки в секунду, стороны света.
    place: [f64; 3],
    pace: [f32; 2],
    gait_pace: [f32; 2],
    gait: Gait,
    /// Куда на самом деле повёрнут таз, стороны света; пятится ли.
    root: Option<f32>,
    back: bool,
    twist: f32,
    /// Доля своих ног: 0 — их ведёт само движение (сел, лёг).
    legs_k: f32,
    flinch: [f32; 2],
    speed: [f32; 2],
    /// Какие чары уже показаны и колдует ли левая рука.
    casting: Option<(i64, &'static str)>,
    mirror: bool,
    out: Option<Out>,
    left: Option<Out>,
    /// Сгусток на ладони: вещь, место и сила.
    clot: Option<(ItemStack, Place, f32)>,
    leggings: Option<(String, String)>,
    chestplate: Option<(String, String)>,
    knees: Option<Body>,
    elbows: Option<Body>,
    body: Option<Body>,
    trail: VecDeque<Slice>,
    unseen: u8,
}

/// Что нужно, чтобы нарисовать вещь в руке.
#[derive(Clone)]
struct Out {
    stack: ItemStack,
    hand: Place,
    grip: Grip,
}

/// Срез следа клинка в мире.
#[derive(Clone, Copy)]
struct Slice {
    at: f32,
    base: [f64; 3],
    tip: [f64; 3],
    k: f32,
}

const TRAIL: f32 = 0.13;

fn approach(x: &mut f32, to: f32, rate: f32, dt: f32) {
    *x += (to - *x) * (1.0 - (-rate * dt).exp());
}

fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

fn id(name: Option<&'static str>) -> usize {
    name.map_or(0, |n| n.as_ptr() as usize)
}

/// Модель героя → мир: как рисует игра (масштаб 15/16, ступни в 1.501 блока под началом осей).
fn world(at: [f64; 3], body_yaw: f32, p: [f32; 3]) -> [f64; 3] {
    let [x, y, z] = [-p[0] / 16.0, 1.501 - p[1] / 16.0, p[2] / 16.0].map(|v| v * 0.9375);
    let (s, c) = (180.0 - body_yaw).to_radians().sin_cos();
    [at[0] + f64::from(x * c + z * s), at[1] + f64::from(y), at[2] + f64::from(z * c - x * s)]
}

fn armor_sprite(host: &dyn ClientHost, stack: ItemStack, layer: &str) -> Option<String> {
    let Tag::Compound(c) = host.item_default_component(stack.item(), "minecraft:equippable")? else { return None };
    let Tag::String(asset) = c.get(&"asset_id".into())? else { return None };
    let id = asset.to_string().ok()?;
    let (space, name) = id.split_once(':')?;
    let space = if space == "minecraft" { String::new() } else { format!("{space}:") };
    Some(format!("{space}entity/equipment/{layer}/{name}"))
}

impl Actor {
    fn learn(&mut self, host: &dyn ClientHost, me: EntityRef) {
        let Some(living) = host.living(me) else { return };
        let legs = living.equipment(host, EquipmentSlot::Legs);
        let legs_id = item_id(host, legs.clone());
        if self.leggings.as_ref().is_none_or(|(old, _)| old != &legs_id) {
            self.leggings = legs.and_then(|stack| Some((legs_id, armor_sprite(host, stack, "humanoid_leggings")?)));
        }
        let chest = living.equipment(host, EquipmentSlot::Chest);
        let chest_id = item_id(host, chest.clone());
        if self.chestplate.as_ref().is_none_or(|(old, _)| old != &chest_id) {
            self.chestplate = chest.and_then(|stack| Some((chest_id, armor_sprite(host, stack, "humanoid")?)));
        }
        let mine = host.local_player().is_some_and(|p| p.entity().id() == me.id());
        let bag_meal = MEALS.lock().unwrap().get(&me.id()).map(|m| (m.kind, m.item.clone()));
        let (stack, item, using, meal_main, used) = if let Some((kind, meal_item)) = bag_meal
            && let Some(key) = Identifier::parse(&meal_item).ok().and_then(|i| host.item_key(&i))
        {
            (Some(ItemStack::of(key)), meal_item, known(kind), true, None)
        } else {
            let stack = living.hand_item(host, Hand::Main);
            let item = item_id(host, stack.clone());
            let hand = if mine {
                host.local_item_use().map(|u| u.hand)
            } else {
                living.used_item_hand(host).filter(|_| living.item_use_remaining(host).unwrap_or(0) > 0)
            };
            let used = hand.and_then(|h| living.hand_item(host, h)).map(|s| s.use_animation(host));
            let using = match used {
                Some(UseAnimation::Eat) => known("eat"),
                Some(UseAnimation::Drink) => known("drink"),
                Some(UseAnimation::Bow) => known("bow"),
                _ => None,
            };
            let meal_main = hand == Some(Hand::Main) && matches!(using, Some("eat" | "drink"));
            (stack, item, using, meal_main, used)
        };
        let at = me.position(host).unwrap_or_default();
        let was = std::mem::replace(&mut self.place, at);
        let level = (at[1] - was[1]).abs() < 1e-3;
        let pace = [at[0] - was[0], at[2] - was[2]].map(|v| v as f32 * 20.0);
        // Перенос на новое место — не бег.
        self.pace = if pace[0].hypot(pace[1]) < 14.0 { pace } else { [0.0; 2] };
        let pose = me.pose(host).unwrap_or("standing");
        let odd = used.is_some_and(|u| !matches!(u, UseAnimation::Eat | UseAnimation::Drink | UseAnimation::Bow | UseAnimation::None));
        // Правила по имени вещи перебираем, только когда вещь сменилась.
        let (class, spell, grip) = if meal_main {
            (None, false, crate::gear::meal_grip(&item))
        } else {
            match self.info.grip.filter(|_| self.info.item == item) {
                Some(g) => (self.info.class, self.info.spell, g),
                None => {
                    let class = RULES.class(&item).map(|c| &RULES.classes[c]);
                    let grip = if crate::gear::lantern(&item) { crate::gear::lantern_grip(&item) } else { Grip::of(&item, class) };
                    (class, any(&RULES.palm, &item), grip)
                }
            }
        };
        let style = class.and_then(|c| Some(&c.styles[tier(host, living, RULES.classes.iter().position(|x| std::ptr::eq(x, c))?)]));
        let off = living.hand_item(host, Hand::Off);
        let empty = off.is_none();
        let mut left_lantern = None;
        let other = off.and_then(|stack| {
            let id = stack.item().id(host);
            if crate::gear::lantern(&id) {
                left_lantern = Some((stack, crate::gear::lantern_grip(&id)));
                return None;
            }
            let index = match class {
                Some(c) => crate::fight::pair(c, &id)?,
                // Посох в левой руке помогает правой колдовать.
                None => RULES.class(&id).filter(|&i| spell && RULES.classes[i].name == "staff")?,
            };
            Some((stack, Grip::of(&id, Some(&RULES.classes[index]))))
        });
        if self.info.grip.is_some() && self.info.item != item && self.act.as_ref().is_some_and(|a| a.clip.mark("hit").is_some()) {
            self.act = None;
            self.trail.clear();
        }
        self.info = Info {
            occupied: !empty,
            left_lantern,
            meal_main,
            other,
            class,
            style,
            spell,
            grip: Some(grip),
            two: class.and_then(|c| c.two).filter(|_| empty),
            stack: stack.filter(|_| !item.is_empty()),
            item,
            using,
            foreign: odd || me.vehicle(host).is_some() || !["standing", "crouching", "dying"].iter().any(|p| pose.eq_ignore_ascii_case(p)),
            // Про землю игра в позе сообщает неверно: себя спрашиваем прямо, о других судим по высоте.
            stands: (if mine { host.local_is_on_ground() } else { level }) || me.is_in_water(host) == Some(true),
            crouch: pose.eq_ignore_ascii_case("crouching"),
            sprint: me.is_sprinting(host) == Some(true),
            rising: me.velocity(host).is_some_and(|v| v[1] > 0.02),
            dead: living.alive(host) == Some(false),
            seat_lift: (self.hold == Some("sit")).then(|| crate::gear::seat_lift(host, me)).flatten(),
        };
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Play { clip: name, speed } => {
                let Some(c) = clip(name) else { return };
                // Дочитанные чары продолжаются с той же позы, на которой замерли.
                let read = c
                    .mark("hold")
                    .filter(|h| self.last < self.held.1 + 0.4 && self.held.0 == Some(name) && self.held.1 - self.hold_from > *h * 0.6);
                self.act = Some(Act { name, clip: c, t: read.unwrap_or(crate::cast::late(name)), speed, bite: 0.0, charge: None });
                self.count += 1;
                if c.mark("hit").is_some() {
                    self.alert = self.last + 6.0;
                }
            }
            Order::Hold(name) => {
                self.held = (self.hold, self.last);
                self.hold = name;
                self.hold_from = self.last;
                if name.is_some_and(|n| n.starts_with("guard")) {
                    self.alert = self.last + 4.0;
                }
            }
            Order::Bite(time) => {
                if let Some(a) = &mut self.act {
                    a.bite = a.clip.bite(a.t, a.speed, time);
                }
            }
            Order::Flinch { yaw, power } => {
                self.alert = self.last + 6.0;
                self.speed = [power, yaw];
            }
        }
    }

    fn aiming(&self) -> bool {
        self.info.grip.is_some_and(|g| g.bow)
            && (self.info.using == Some("bow") || self.act.as_ref().is_some_and(|a| a.name == "bow_loose"))
    }

    /// Поза, к которой тело стремится сейчас, без сглаживания переходов.
    fn target(&self, now: f32, act_t: Option<f32>, pitch: f32) -> Pose {
        let mut p = [0.0; N];
        let lay = |p: &mut Pose, name: &str, t: f32, k: f32| {
            if k > 0.001
                && let Some(c) = clip(name)
            {
                c.over(p, t, k);
            }
        };
        let (m, walk) = (self.move_k, self.gait.phase);
        lay(&mut p, "idle", now, 1.0);
        // От файла ходьбы берутся корпус и руки; ноги шагают сами.
        let swing = m * (self.gait.speed / 3.6).clamp(0.45, 1.0) * (1.0 - 0.45 * self.gait.to.sin().abs());
        lay(&mut p, "walk", walk, swing * (1.0 - self.run_k));
        lay(&mut p, "run", walk, m * self.run_k);
        lay(&mut p, "crouch", now, self.crouch_k * (1.0 - 0.3 * m));
        let flight = self.gait.flight;
        if flight.weight > 0. {
            let air = flight.pose();
            for i in (0..6).chain(10..18) {
                p[i] += (air[i] - p[i]) * flight.weight;
            }
        }

        // Поверх ходьбы: стойка, удержание, действие. Ноги они ведут, только если сами о том просят.
        let upper = |p: &mut Pose, name: &str, t: f32, k: f32, legs: f32| {
            let c = if self.hold == Some(name) { held(name) } else { clip(name) };
            let Some(c) = c else { return };
            let mut q = *p;
            // Чары левой рукой и лук (держим в левой, тянем правой) — то же движение в зеркале.
            let bow_clip = self.info.grip.is_some_and(|g| g.bow)
                && matches!(name, "carry_bow" | "ready_bow" | "bow" | "bow_loose" | "bow_shoot" | "bow_punch");
            // Как и из глаз, занятая рука не бьёт, даже если пришла очередь левого удара.
            let free_punch = c.free_punch(self.info.occupied);
            let mirror = bow_clip
                || free_punch == Some("punch_left")
                || (self.mirror && (name == "ready_spell" || self.casting.is_some_and(|(_, n)| n == name)));
            if mirror {
                q = crate::rig::mirror(&q);
            }
            c.over(&mut q, t, 1.0);
            if mirror {
                q = crate::rig::mirror(&q);
            }
            if free_punch.is_some() {
                q[14..18].copy_from_slice(&p[14..18]);
                q[29..32].copy_from_slice(&p[29..32]);
            }
            for i in 0..N {
                // Руки берём целиком: половина пути между двумя верными позами — вывернутая рука и меч в животе.
                let arms = (LEGS.start - 8..LEGS.start).contains(&i) || i > LEGS.end - 1 && i != AIM;
                p[i] += (q[i] - p[i])
                    * if LEGS.contains(&i) || HIPS.contains(&i) {
                        k * legs
                    } else if arms {
                        1.0
                    } else {
                        k
                    };
            }
        };
        let still = (1.0 - m) * (1.0 - self.gait.flight.weight) * (1.0 - self.crouch_k);
        let own = |c: Option<&Clip>| if c.is_some_and(|c| c.legs) { 1.0 } else { 0.0 };
        let ready = now < self.alert;
        let stance = self.stance(ready);
        // Во время спринта походная стойка оружия не должна выпрямлять
        // спину. Атака и защита ниже по-прежнему задают свой наклон.
        let sprint = m * self.run_k * (1. - self.crouch_k);
        let stance_weight = (if ready { 0.9 } else { 1.0 } - 0.35 * m) * (1. - sprint);
        let running = p;
        upper(&mut p, stance, now, stance_weight, 0.0);
        // В стойке с одноручным оружием свободная рука продолжает бежать.
        if !self.info.occupied && p[GRIP] < 0.001 && self.info.class.is_some_and(|c| matches!(c.name.as_str(), "sword" | "dagger")) {
            for i in 14..18 {
                p[i] += (running[i] - p[i]) * sprint;
            }
        }
        if self.info.other.is_some() && self.info.spell {
            lay(&mut p, "staff_aside", 0., 1.);
            p[GRIP] = 0.;
        } else if self.info.other.is_some() {
            crate::clip::dual_stance(&mut p, ready, self.info.class.is_some_and(|c| c.name == "dagger"), now);
        }
        if let Some(name) = self.hold.filter(|_| self.act.as_ref().is_none_or(|a| a.clip.add)) {
            let c = held(name);
            // Чтение чар замирает на отметке hold и слегка дышит.
            let t = c.and_then(|c| c.mark("hold")).map_or(now, |h| (now - self.hold_from).min(h));
            upper(&mut p, name, t, 1.0, still * own(c));
        }
        if let Some(name) = self.info.using {
            upper(&mut p, name, now - self.use_from, 1.0, 0.0);
        }
        if let (Some(a), Some(t)) = (&self.act, act_t) {
            if a.clip.add {
                a.clip.add_to(&mut p, t, 1.0);
            } else {
                upper(&mut p, a.name, t, 1.0, (1.0 - m) * own(Some(a.clip)));
                if let Some(charge) = a.charge {
                    if self.info.other.is_some()
                        && let Some(aside) = clip("staff_aside")
                    {
                        aside.over(&mut p, crate::cast::same(a.clip, aside, t), 1.);
                        p[GRIP] = 0.;
                    }
                    crate::rig::strain(&mut p, now, charge);
                }
                // До низкой цели тянемся плечом, не выворачивая кисть.
                if pitch > 10.
                    && a.clip.mark("from").is_some()
                    && let Some(hit) = a.clip.mark("hit")
                    && self.info.grip.is_some()
                {
                    let k = if t < hit { t / hit } else { (a.clip.length - t) / (a.clip.length - hit).max(0.01) };
                    let lean = ((pitch - 10.) * 0.55).min(18.) * ease(k) * (1. - self.crouch_k);
                    // На выходе из рубящего удара до пола могут оставаться считанные точки.
                    // Ограничиваем дугу острия по длине от пояса через плечо и руку до конца оружия.
                    let b = solve(&p, [0., pitch], 0.);
                    let mut bend = lean;
                    for (hand, length) in b.hands.iter().zip(self.info.blades()) {
                        if length > 0. {
                            let y = hand.apply([0., 0., -length])[1] + b.shift[1];
                            bend = bend.min(((23.5 - y).max(0.) / (20. + length)).to_degrees());
                        }
                    }
                    p[0] += bend;
                }
            }
        }
        // Шаг отдаётся в корпусе и в руках: походка живая и в стойке, и под защитой.
        let loose = if self.aiming() { 1. - crate::gear::draw_weight(&p) } else { 1. };
        let sway = self.sway * m * loose * (1. - flight.weight) * (1. - 0.6 * self.crouch_k);
        let (roll, dip) = ((walk * std::f32::consts::TAU).sin() * sway, (walk * 2.0 * std::f32::consts::TAU).cos() * sway);
        p[2] += roll * 2.2;
        p[1] += roll * 3.0;
        p[0] += dip * 1.0;
        p[10] += dip * 2.4 + roll * 1.6;
        p[14] += dip * 2.4 - roll * 1.6;

        // На ходу плечо с клинком идёт навстречу противоположной ноге.
        // Свой цикл для оружия сохраняет хват, пока свободная рука бежит как обычно.
        if self.info.class.is_some_and(|c| matches!(c.name.as_str(), "sword" | "dagger"))
            && self.act.is_none()
            && self.hold.is_none()
            && self.info.using.is_none()
            && p[GRIP] < 0.001
        {
            let k = swing * (1. - self.gait.flight.weight) * (1. - self.crouch_k);
            let k = if ready { k * (0.32 + self.run_k * 0.68) } else { k };
            crate::clip::blade_stride(&mut p, walk, self.run_k, k, self.info.other.is_some() && !self.info.spell);
        }

        // Присед: тот же верх, но корпус наклонён, а руки остаются там, куда вели.
        let land = flight.land();
        let lean = (18. * self.crouch_k * (1. - flight.weight) + land[0] * (1. - 0.65 * sprint) * (1. - 0.5 * self.crouch_k)) * loose;
        p[3] += land[3] * loose;
        p[0] += lean;
        (p[10], p[14]) = (p[10] - lean * 0.6, p[14] - lean * 0.6);

        let k = self.legs_k;
        if k > 0.001 {
            let blow = self
                .act
                .as_ref()
                .filter(|a| !a.clip.add)
                .zip(act_t)
                .and_then(|(a, t)| Some([t, a.clip.mark("hit")?, a.clip.length, ((a.clip.length - 0.65) / 0.25).clamp(0.0, 1.0)]));
            // Чары приседают и выпрямляются вместе с замахом: глубину задаёт сдвиг таза в движении.
            let dip = self.act.as_ref().filter(|a| a.charge.is_some()).zip(act_t).map_or(0., |(a, t)| {
                let mut q = [0.; N];
                a.clip.over(&mut q, t, 1.);
                q[HIPS.start + 1]
            });
            let l = legs(&Gait { blow, lean: p[0], dip, ..self.gait });
            for (i, v) in l.joints.into_iter().enumerate() {
                p[LEGS.start + i] += (v - p[LEGS.start + i]) * k;
            }
            for (i, v) in l.hips.into_iter().enumerate() {
                p[HIPS.start + i] += v * k;
            }
        }
        if crate::gear::lantern(&self.info.item) && self.act.is_none() {
            crate::gear::carry_lantern(&mut p);
        }
        if self.info.left_lantern.is_some() && self.info.using != Some("bow") {
            let mut other = [0.; N];
            crate::gear::carry_lantern(&mut other);
            p[14..18].copy_from_slice(&rig::mirror(&other)[14..18]);
        }
        p
    }
}

impl Actor {
    /// Колдует голая ладонь, и вторая рука свободна: стороны можно поменять.
    fn palm(&self) -> bool {
        self.info.class.is_none() && !self.info.occupied
    }

    fn staff(&self) -> bool {
        self.info.class.is_some_and(|c| c.name == "staff")
    }

    /// Замах, срыв и удержание чар идут по часам сервера. Начатый после них удар чары не перебивают.
    fn cast(&mut self, now: Option<crate::cast::Moment>, left: bool) {
        let Some(m) = now else {
            self.casting = None;
            self.mirror = left && self.info.spell && self.palm();
            if self.act.as_ref().is_some_and(|a| a.charge.is_some()) {
                self.act = None;
            }
            return;
        };
        let Some(c) = clip(m.clip) else { return };
        if self.casting != Some((m.start, m.clip)) {
            if self.casting.is_none_or(|(start, _)| start != m.start) {
                // Руку выбирают в начале замаха: камера может сменить плечо посреди чар.
                self.mirror = left && self.palm();
            } else if self.act.as_ref().is_some_and(|a| a.charge.is_none()) {
                self.casting = Some((m.start, m.clip));
                return;
            }
            self.casting = Some((m.start, m.clip));
            self.act = Some(Act { name: m.clip, clip: c, t: m.t, speed: 1., bite: 0., charge: Some(m.charge) });
            self.count += 1;
            self.alert = self.last + 6.;
        }
        if let Some(a) = self.act.as_mut().filter(|a| a.charge.is_some()) {
            (a.t, a.charge) = (m.t, Some(m.charge));
        }
    }

    /// Стойка настороже или походка с тем, что в руке.
    fn stance(&self, ready: bool) -> &'static str {
        match self.info.style {
            Some(s) if ready => s.ready.as_str(),
            Some(s) => s.carry.as_str(),
            None if self.info.grip.is_some_and(|g| g.bow) => "carry_bow",
            None if self.info.spell => "ready_spell",
            None => "",
        }
    }

    /// Один кадр: время, сглаживание, тело.
    fn frame(&mut self, host: &dyn ClientHost, event: &mut SetPlayerPoseEvent<'_>, orders: Vec<(Order, u8)>) {
        let me = event.player_ref.entity();
        let r = event.player;
        let now = r.age / 20.0;
        let dt = now - self.last;
        // Игра уже уложила тело вдоль кровати. Шаг от места щелчка до
        // подушки не должен казаться бегом, оружие и щит здесь не рисуем.
        if host.living(me).and_then(|l| l.is_sleeping(host)) == Some(true) {
            if self.sleeping.is_none() {
                *self = Self { sleeping: Some((1., false)), last: now, own_k: 1., ..Self::default() };
            }
            let (mut k, mut up) = self.sleeping.unwrap();
            up |= orders.iter().any(|(order, _)| matches!(order, Order::Play { clip: "bed_rise", .. }));
            let c = clip("bed_rise").unwrap();
            k = (k + (now - self.last).max(0.) * if up { 1. / c.length } else { -1. / 0.62 }).clamp(0., 1.);
            (self.sleeping, self.last) = (Some((k, up)), now);
            let mut pose = [0.; N];
            c.over(&mut pose, k * c.length, 1.);
            self.apply(event.pose, &solve(&pose, [0.; 2], 0.));
            self.unseen = 0;
            return;
        }
        if self.sleeping.is_some() || !(0.0..1.0).contains(&dt) {
            // Возродился или вышел из виду: начинаем с чистого листа.
            *self = Actor {
                last: now,
                tick: -1,
                alert: -1.0,
                own_k: 1.0,
                legs_k: 1.0,
                place: me.position(host).unwrap_or_default(),
                ..Actor::default()
            };
        }
        // Свежий приказ мог прийти ещё до первого появления героя в кадре.
        let mut elapsed = dt.max(0.);
        for (order, age) in orders {
            if matches!(order, Order::Play { .. }) {
                elapsed = (f32::from(age) + r.partial) / 20.;
            }
            self.obey(order);
        }
        let dt = if (0.0..1.0).contains(&dt) { dt.min(0.1) } else { 0.0 };
        self.last = now;
        self.unseen = 0;
        if self.tick != r.age as i32 {
            self.tick = r.age as i32;
            let using = self.info.using;
            self.learn(host, me);
            if using != self.info.using {
                self.use_from = now;
                if using == Some("bow") && self.info.using.is_none() && self.info.stack.is_some() {
                    elapsed = dt;
                    self.obey(Order::Play { clip: "bow_loose", speed: 1.0 });
                }
            }
        }
        let first = r.id == me.id() && event.who.local && host.camera_type().is_first_person();
        if first {
            self.trail.clear();
            if !self.info.item.is_empty() {
                self.alert = self.alert.max(now + 0.5);
            }
        }

        // Настоящая скорость по земле: от неё и шаг, и доля ходьбы.
        for (v, to) in self.gait_pace.iter_mut().zip(self.pace) {
            approach(v, to, 16.0, dt);
        }
        let [vx, vz] = self.gait_pace;
        let speed = vx.hypot(vz);
        approach(&mut self.move_k, ease(speed / 0.9), 18.0, dt);
        approach(&mut self.run_k, if self.info.sprint || speed > 5. { 1.0 } else { 0.0 }, 8.0, dt);
        approach(&mut self.crouch_k, if self.info.crouch { 1.0 } else { 0.0 }, 14.0, dt);
        if self.info.foreign {
            // В воде и в седле движение ведёт игра. На выходе нет удара о землю.
            self.gait.flight = Default::default();
        } else {
            self.gait.flight.advance(dt, self.info.stands, self.info.rising, self.gait.phase, speed);
        }
        approach(&mut self.own_k, if self.info.foreign { 0.0 } else { 1.0 }, 12.0, dt);

        // Действие идёт своим временем; у цели клинок на миг вязнет.
        let before = self.act.as_ref().map(|a| a.t);
        let moment = crate::cast::moment(me.id(), r.partial, self.staff());
        self.cast(moment, event.who.local && crate::cast::left());
        if let Some(a) = self.act.as_mut().filter(|a| a.charge.is_none()) {
            a.clip.advance(&mut a.t, &mut a.bite, a.speed, elapsed);
            if a.t >= a.clip.length {
                self.act = None;
            }
        }

        self.stand(now, dt, r, speed);
        let mut target = self.target(now, self.act.as_ref().map(|a| a.t), r.pitch);
        if self.info.occupied {
            target[GRIP] = 0.;
        } else if let Some(at) = self.info.two.filter(|_| self.info.using.is_none()) {
            (target[GRIP], target[GRIP + 1]) = (1.0, at);
        }
        let class = self.info.style.map_or(0, |c| std::ptr::from_ref(c) as usize);
        let key = [
            class,
            self.act.as_ref().map_or(0, |_| self.count + 1),
            id(self.hold),
            id(self.info.using),
            (now < self.alert) as usize,
            self.info.occupied as usize
                + self.info.other.is_some() as usize
                + 4 * self.mirror as usize
                + 8 * self.info.left_lantern.is_some() as usize
                + 16 * crate::gear::lantern(&self.info.item) as usize,
        ];
        if key != self.key {
            let started = key[1] != self.key[1] && key[1] != 0;
            let named = self.hold.and_then(held);
            let blend = if started {
                let a = self.act.as_ref().unwrap();
                // При быстром оружии и запоздалом приказе переход завершается до контакта.
                a.clip.mark("hit").map_or(a.clip.blend, |hit| a.clip.blend.min((hit - a.t).max(0.) / a.speed))
            } else {
                named.map_or(if self.key[1] != 0 { 0.2 } else { 0.24 }, |c| c.blend)
            };
            self.key = key;
            let shown = self.shown.unwrap_or(target);
            self.melt.start(&shown, &target, blend);
        }
        let mut pose = self.melt.step(&target, dt);
        self.shown = Some(pose);

        // Вздрагивание: толчок угасает сам и складывается с любым движением.
        let [power, yaw] = std::mem::take(&mut self.speed);
        if power > 0.0 {
            let (s, c) = wrap(yaw - r.body_yaw).to_radians().sin_cos();
            // Корпус отшатывается от обидчика: спереди — назад, справа — влево.
            self.flinch = [-c * power, s * power];
        }
        for f in &mut self.flinch {
            approach(f, 0.0, 9.0, dt);
        }
        let aiming = self.aiming();
        let recoil = if aiming { 1. - crate::gear::draw_weight(&pose) } else { 1. };
        pose[0] += self.flinch[0] * 16.0 * recoil;
        pose[2] += self.flinch[1] * 14.0 * recoil;
        pose[3] += self.flinch[0].abs() * 10.0;
        pose[5] += self.flinch[1] * 12.0;
        if self.info.dead || r.death_time > 0 {
            let k = ease((r.death_time as f32 + r.partial) / 12.0);
            if let Some(c) = clip("dead") {
                c.over(&mut pose, k * c.length, k);
            }
        }

        // `head_yaw` игра даёт уже от тела, не от сторон света.
        let root = self.root.unwrap_or(r.body_yaw);
        let off = wrap(r.body_yaw + r.head_yaw - root).clamp(-85.0, 85.0);
        pose[9] += wrap(root - r.body_yaw);
        // Таз — к движению, грудь — к цели: в бою полностью, в дороге отчасти.
        let bow = self.info.grip.is_some_and(|g| g.bow);
        let draw_bow = bow && self.info.using == Some("bow");
        let bow_rest = 1. - ease((pose[AIM] - 0.3) / 0.27);
        if aiming {
            crate::gear::aim_bow(&mut pose, [off, r.pitch]);
        } else {
            pose[1] += off * self.twist;
        }
        let look = [off, r.pitch];

        let mut ground = (1.0 - self.gait.flight.weight) * (1.0 - self.legs_k);
        if self.hold == Some("sit")
            && let Some(lift) = self.info.seat_lift
        {
            ground *= crate::gear::seat_ground(lift, 0.9375);
        }
        let blades = self.info.blades();
        let mut body = armed(&pose, look, ground, blades);
        // Присевшего игра сама опускает на две точки.
        body.shift[1] -= 2.0 * self.crouch_k;
        self.apply(event.pose, &body);
        self.body = (self.own_k > 0.99 && !self.info.dead && r.death_time == 0 && body.lie == Place::ONE).then_some(body);
        self.knees = (self.leggings.is_some() && self.own_k > 0.99 && body.bends[2..].iter().any(|b| b.abs() > 0.04)).then_some(body);
        self.elbows = (self.chestplate.is_some() && self.own_k > 0.99 && body.bends[..2].iter().any(|b| b.abs() > 0.04)).then_some(body);

        self.clot = self.info.stack.clone().filter(|_| self.info.spell && !self.info.dead && self.own_k > 0.5).map(|stack| {
            let hand = body.root().then(&body.hands[usize::from(self.mirror)]);
            // Над раскрытой ладонью и чуть дальше неё, чтобы пальцы не резали огонь.
            let along = body.root().then(&body.parts[if self.mirror { LEFT_ARM } else { RIGHT_ARM }]).dir([0., 1., 0.]);
            let at = std::array::from_fn(|i| hand.t[i] + along[i] * 1.5 - if i == 1 { 2. } else { 0. });
            (stack, Place { t: at, ..Place::ONE }, moment.map_or(1., |m| m.glow()))
        });
        let lantern = crate::gear::lantern(&self.info.item);
        let grip = if self.info.meal_main {
            crate::gear::meal_grip(&self.info.item)
        } else {
            self.info.grip.unwrap_or_else(|| Grip::of(&self.info.item, self.info.class))
        };
        let blade = if lantern || self.info.meal_main { [0.; 2] } else { grip.blade.unwrap_or_default() };
        let show = lantern || self.info.meal_main || (bow || self.info.class.is_some()) && blade[1] > 0.;
        self.out = self.info.stack.clone().filter(|_| show && self.own_k > 0.5).map(|mut stack| {
            let hand = body.root().then(&body.hands[usize::from(bow)]);
            if draw_bow {
                crate::gear::string(&mut stack, &self.info.item, now - self.use_from);
            }
            let hand = if lantern {
                crate::gear::hanging(hand)
            } else if bow {
                crate::gear::bow_at(crate::gear::lower_bow(hand, bow_rest))
            } else {
                hand
            };
            Out { stack, hand, grip }
        });

        let off = self.info.left_lantern.as_ref().or(self.info.other.as_ref());
        self.left = off.filter(|_| self.own_k > 0.5).map(|(stack, grip)| {
            let hand = body.root().then(&body.hands[1]);
            let hand = if self.info.left_lantern.is_some() { crate::gear::hanging(hand) } else { hand };
            Out { stack: stack.clone(), hand, grip: *grip }
        });
        let left = self.act.as_ref().is_some_and(|a| matches!(a.name, "pair_left" | "dagger_pair_left"));
        let blade = if left { self.left.as_ref().and_then(|o| o.grip.blade).unwrap_or_default() } else { blade };

        // След клинка: несколько срезов на кадр, чтобы дуга была гладкой и при низкой частоте кадров.
        while self.trail.front().is_some_and(|s| now - s.at > TRAIL) {
            self.trail.pop_front();
        }
        if let (Some(a), Some(before)) = (&self.act, before)
            && let (Some(from), Some(to)) = (a.clip.mark("from"), a.clip.mark("to"))
            && blade[1] > 0.0
            && a.t > from
            && a.t > before
            && before < to
            && !first
            && let Some(at) = me.position_at(host, r.partial)
        {
            const CUTS: usize = 5;
            for i in 1..=CUTS {
                let k = i as f32 / CUTS as f32;
                let t = before + (a.t - before) * k;
                if t < from || t > to {
                    continue;
                }
                let mut p = pose;
                let (then, later) = (self.target(now, Some(t), r.pitch), &target);
                for i in 0..N {
                    p[i] += then[i] - later[i];
                }
                let b = armed(&p, look, ground, blades);
                let hand = b.root().then(&b.hands[usize::from(left)]);
                let mid = ((t - from) / (to - from) * std::f32::consts::PI).sin().max(0.0);
                let len = blade[1] - blade[0];
                self.trail.push_back(Slice {
                    at: now - dt * (1.0 - k),
                    base: world(at, r.body_yaw, hand.apply([0.0, 0.0, -blade[0] - len * 0.35])),
                    tip: world(at, r.body_yaw, hand.apply([0.0, 0.0, -blade[1]])),
                    k: mid,
                });
            }
        }
    }

    /// Таз и шаг: куда повёрнуты ноги, в какой доле круга шагов, насколько герой настороже.
    fn stand(&mut self, now: f32, dt: f32, r: &MobRender<'_>, speed: f32) {
        let look = r.body_yaw + r.head_yaw;
        let fights = self.act.is_some() || self.hold.is_some() || self.info.using.is_some();
        let ready = now < self.alert;
        let [vx, vz] = self.gait_pace;
        let heading = (-vx).atan2(vz).to_degrees();
        let moves = self.move_k > 0.3;
        let ahead = wrap(heading - r.body_yaw).abs() < 25.0;
        let want = if moves && (fights || !ahead) {
            let (turn, back) = hip_turn(wrap(heading - look), if fights { 38.0 } else { 50.0 }, self.back);
            self.back = back;
            look + turn
        } else if fights || (ready && !moves) {
            look
        } else {
            r.body_yaw
        };
        let root = self.root.get_or_insert(want);
        let before = *root;
        let left = wrap(want - *root);
        *root = wrap(*root + left * (1.0 - (-14.0 * dt).exp()));
        // Стоя на месте и поворачиваясь, переступает.
        let spin = if dt > 0.0 { wrap(*root - before).abs() / dt } else { 0.0 };
        let root = *root;

        approach(
            &mut self.twist,
            if fights {
                1.0
            } else if moves && !ahead {
                0.6
            } else if ready {
                0.8
            } else {
                0.15
            },
            14.0,
            dt,
        );
        let own = match (&self.act, self.hold) {
            (Some(a), _) => !a.clip.legs,
            (None, Some(h)) => !held(h).is_some_and(|c| c.legs),
            _ => true,
        };
        approach(&mut self.legs_k, if own || moves { 1.0 } else { 0.0 }, 14.0, dt);
        let stance = self.stance(ready);
        let g = &mut self.gait;
        approach(&mut g.warm, if fights || ready { 1.0 } else { 0.0 }, 9.0, dt);
        approach(&mut g.pivot, if spin > 70.0 { 1.0 } else { 0.0 }, 12.0, dt);
        if speed > 0.25 {
            g.to = wrap(heading - root).to_radians();
        }
        let clips = [self.act.as_ref().map(|a| a.clip).filter(|c| !c.add), self.hold.and_then(held), clip(stance)];
        let feet = clips.iter().flatten().find_map(|c| c.feet).unwrap_or_default();
        let sway = clips.iter().flatten().next().map_or(0.0, |c| c.sway);
        approach(&mut self.sway, sway, 8.0, dt);
        g.feet.go(&feet, 1.0 - (-12.0 * dt).exp());
        g.speed = speed;
        (g.walk, g.run, g.crouch) = (self.move_k, self.run_k, self.crouch_k);
        let pace = speed / stride(speed, g.to);
        g.phase = (g.phase + dt * pace.max(1.6 * g.pivot) * (1. - g.flight.weight)).rem_euclid(1.0);
    }

    fn apply(&self, pose: &mut PlayerBodyPose, body: &Body) {
        let k = ease(self.own_k);
        if k < 0.01 {
            return;
        }
        let parts = [
            (HumanoidPart::Head, HEAD),
            (HumanoidPart::Body, TORSO),
            (HumanoidPart::RightArm, RIGHT_ARM),
            (HumanoidPart::LeftArm, LEFT_ARM),
            (HumanoidPart::RightLeg, RIGHT_LEG),
            (HumanoidPart::LeftLeg, LEFT_LEG),
        ];
        for (part, index) in parts {
            let place = &body.parts[index];
            let Some(was) = pose.vanilla(part) else { continue };
            let (a, t) = (place.blend_angles([was.x_rot, was.y_rot, was.z_rot], k), place.t);
            let near = |x: f32, y: f32| x + (y - x) * k;
            let _ =
                pose.set(part, PartPose::offset_and_rotation(near(was.x, t[0]), near(was.y, t[1]), near(was.z, t[2]), a[0], a[1], a[2]));
        }
        for (part, bend) in
            [HumanoidPart::RightArm, HumanoidPart::LeftArm, HumanoidPart::RightLeg, HumanoidPart::LeftLeg].into_iter().zip(body.bends)
        {
            let _ = pose.set_bend(part, 0.0, bend * k);
        }
        let [x, y, z] = body.shift.map(|v| v * k);
        let _ = pose.set_root(PartPose::offset_and_rotation(x, y, z, 0.0, (body.turn * k).to_radians(), 0.0));
    }
}

/// Откуда в прошлом кадре смотрела камера.
static CAMERA: Mutex<Option<[f64; 3]>> = Mutex::new(None);

pub fn pose(host: &dyn ClientHost, event: &mut SetPlayerPoseEvent<'_>) {
    let id = event.player_ref.entity().id();
    if event.who.local
        && !host.camera_type().is_first_person()
        && let (Some(eye), Some([yaw, _]), Some(from)) =
            (event.player_ref.entity().eye_position(host), host.local_rotation(), *CAMERA.lock().unwrap())
    {
        crate::cast::camera(eye, yaw, from);
    }
    if !ACTORS.lock().unwrap().contains_key(&id) {
        crate::lifetime::watch(host, id);
    }
    let mine: Vec<(Order, u8)> = {
        let mut all = ORDERS.lock().unwrap();
        // Обычный кадр: приказов нет, списков не заводим.
        let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|(who, ..)| *who == id);
        *all = rest;
        mine.into_iter().map(|x| (x.1, x.2)).collect()
    };
    let mut actors = ACTORS.lock().unwrap();
    if actors.len() > 64 {
        actors.clear();
    }
    let actor = actors.entry(id).or_default();
    actor.frame(host, event, mine);
}

/// За пределами кадра возраст модели стоит. Не оставляем в воздухе застывший
/// след и не повторяем при возвращении удары, давно показанные от первого лица.
pub fn tick() {
    ORDERS.lock().unwrap().retain_mut(|(_, order, age)| {
        *age = age.saturating_add(1);
        match order {
            Order::Hold(_) => true,
            Order::Play { clip: name, speed } => clip(name).is_some_and(|c| f32::from(*age) * 0.05 * *speed < c.length),
            _ => *age <= 3,
        }
    });
    MEALS.lock().unwrap().retain(|_, m| {
        m.ticks = m.ticks.saturating_sub(1);
        m.ticks > 0
    });
    for a in ACTORS.lock().unwrap().values_mut() {
        a.unseen = a.unseen.saturating_add(1);
        if a.unseen > 3 {
            a.trail.clear();
        }
    }
}

pub fn player_body(id: u32) -> Option<Body> {
    ACTORS.lock().unwrap().get(&id).filter(|a| a.unseen <= 1)?.body
}

pub fn forget() {
    ORDERS.lock().unwrap().clear();
    ACTORS.lock().unwrap().clear();
    MEALS.lock().unwrap().clear();
    SPARKS.lock().unwrap().clear();
}

/// Повернуть и поставить кисть в точку рисования: дальше вещь лежит рукоятью в начале осей, клинком в −z.
pub fn put(draw: &mut dyn BlockEntityDrawContext, p: &Place) {
    draw.translate(p.t.map(|v| v / 16.0));
    let (axis, deg) = p.axis();
    if deg != 0.0 {
        draw.rotate_about(axis, deg, [0.0; 3]);
    }
}

/// Как держат вещь: где на картинке хват, куда смотрит клинок, сколько блоков в стороне картинки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// Хват и направление клинка от середины картинки: вправо и вверх, доли стороны.
    at: [f32; 2],
    way: [f32; 2],
    size: f32,
    /// Поправка к толщине выдавленной картинки. Игра даёт ей 1/16 стороны.
    thin: f32,
    /// У лука ось картинки совпадает со стрелой при спуске.
    pub bow: bool,
    /// Клинок от хвата: начало и конец, точки.
    pub blade: Option<[f32; 2]>,
}

/// Хваты из файлов `assets/<мод>/moves/held/<вещь>.json`; у кого файла нет — по классу.
static GRIPS: LazyLock<Mutex<HashMap<String, HeldArt>>> = LazyLock::new(Mutex::default);

pub struct HeldArt {
    grip: Grip,
    /// Свой рисунок у разных владельцев той же вещи. Хват и полка стрелы общие.
    models: HashMap<String, String>,
}

impl HeldArt {
    pub fn read(v: &serde_json::Value) -> Option<Self> {
        let grip = Grip::read(v)?;
        let models =
            v["models"].as_object().into_iter().flatten().filter_map(|(id, name)| Some((id.clone(), name.as_str()?.to_owned()))).collect();
        Some(Self { grip, models })
    }

    fn bow_model(&self, id: &str, who: &str, pull: Option<u8>) -> Option<String> {
        if !self.grip.bow {
            return None;
        }
        let model = self.models.get(who);
        match pull {
            Some(n) => Some(format!("{}_pulling_{n}", model.map_or(id, String::as_str))),
            None => model.cloned(),
        }
    }
}

pub fn bow_model(id: &str, who: &str, pull: Option<u8>) -> Option<String> {
    if id == "minecraft:bow" {
        return pull.map(|n| format!("saga_moves:bow_pulling_{n}"));
    }
    GRIPS.lock().unwrap().get(id)?.bow_model(id, who, pull)
}

#[test]
fn each_bow_keeps_its_shape_from_carry_to_release() {
    let mut v = serde_json::json!({"size":64,"grip":[24.5,24.5],"blade":[[22.5,22.5],[12.5,12.5]],"scale":1.5,
                                  "bow":true,"thickness":0.58,"models":{"a:archer":"a:long"}});
    let art = HeldArt::read(&v).unwrap();
    assert!((art.grip.thin * art.grip.size * RULES.thin - 0.58).abs() < 1e-5);
    for (who, model) in [("a:archer", "a:long"), ("a:hunter", "a:bow")] {
        for n in 0..3 {
            assert_eq!(art.bow_model("a:bow", who, Some(n)), Some(format!("{model}_pulling_{n}")));
        }
        assert_eq!(art.bow_model("a:bow", who, None).as_deref().unwrap_or("a:bow"), model);
    }
    v["solid"] = true.into();
    assert_eq!(Grip::read(&v).unwrap().thin, 1. / RULES.thin);
    let old = HeldArt::read(&serde_json::json!({"size":32,"grip":[1,2]})).unwrap();
    assert_eq!(old.grip.thin, 0.5);
    assert!(old.bow_model("a:bow", "a:archer", Some(2)).is_none());
}

impl Grip {
    pub fn of(id: &str, class: Option<&Class>) -> Grip {
        if let Some(g) = GRIPS.lock().unwrap().get(id) {
            return g.grip;
        }
        if id == "minecraft:bow" {
            // На сетке 16×16 середина обмотки в (5,5), тетива ниже и правее.
            return Grip { at: [-2.5 / 16., 2.5 / 16.], way: [-H, H], size: 1.15, thin: 1. / RULES.thin, bow: true, blade: Some([0., 9.]) };
        }
        if id == "minecraft:stick" {
            return Grip { at: [-0.22, -0.22], way: [H, H], size: 0.92, thin: 1.0 / RULES.thin, bow: false, blade: Some([0.0, 12.0]) };
        }
        if any(&RULES.flat, id) {
            return Grip { at: [0.0, -0.36], way: [1.0, 0.0], size: 0.8, thin: 1.0, bow: false, blade: None };
        }
        const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let Some(c) = class else {
            // Мелочь держат за низ, верх картинки смотрит вверх.
            return Grip { at: [0.0, -0.25], way: [1.0, 0.0], size: 0.55, thin: 1.0, bow: false, blade: None };
        };
        Grip { at: [-c.grip * 0.5; 2], way: [H, H], size: c.size, thin: 1.0, bow: false, blade: Some(c.blade) }
    }

    pub fn times(self, k: f32) -> Grip {
        Grip { size: self.size * k, blade: self.blade.map(|b| b.map(|x| x * k)), ..self }
    }

    pub fn with_thickness(self, k: f32) -> Grip {
        Grip { thin: k / RULES.thin, ..self }
    }

    /// Держат стоймя, как зелье или хлеб, а не клинком вперёд.
    pub fn upright(&self) -> bool {
        self.way[0] > 0.95
    }

    pub fn read(v: &serde_json::Value) -> Option<Grip> {
        let side = v["size"].as_f64().unwrap_or(16.0) as f32;
        let dot = |v: &serde_json::Value| Some([(v[0].as_f64()? as f32 + 0.5) / side - 0.5, 0.5 - (v[1].as_f64()? as f32 + 0.5) / side]);
        let at = dot(&v["grip"])?;
        let size = v["scale"].as_f64().unwrap_or(1.0) as f32;
        let away = |p: [f32; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
        let tip = dot(&v["blade"][1]).filter(|p| away(*p) > 0.05);
        let to = tip.unwrap_or([at[0] + 1.0, at[1] + 1.0]);
        let len = away(to);
        let blade = tip.zip(dot(&v["blade"][0])).map(|(t, b)| [away(b) * size * 16.0, away(t) * size * 16.0]);
        Some(Grip {
            at,
            way: [(to[0] - at[0]) / len, (to[1] - at[1]) / len],
            size,
            thin: if v["solid"] == true {
                1.0 / RULES.thin
            } else if let Some(t) = v["thickness"].as_f64().filter(|t| *t > 0.0 && size > 0.0) {
                t as f32 / (size * RULES.thin)
            } else {
                16.0 / side
            },
            bow: v["bow"] == true && blade.is_some(),
            blade,
        })
    }
}

pub fn set_grips(all: HashMap<String, HeldArt>) {
    *GRIPS.lock().unwrap() = all;
}

/// Рисует вещь хватом в начале осей, клинком в −z, лезвием в +y.
pub fn item(draw: &mut dyn BlockEntityDrawContext, stack: &ItemStack, g: &Grip) -> bool {
    let [u, v] = g.way;
    put(draw, &Place { m: [[0.0, 0.0, 1.0], [-v, u, 0.0], [-u, -v, 0.0]], t: [0.0; 3] });
    draw.scale([g.size, g.size, g.size * g.thin * RULES.thin]);
    draw.translate([-g.at[0], -g.at[1], 0.0]);
    draw.item(stack, ItemDisplayContext::None, None, 0)
}

/// Оружие в руке: ванильное держится жёстко, а нашему нужна кисть. Рисуем в событиях, а не слоем: слой после
/// одного отказа (сервер в этот миг считает бой) игра отключает насовсем, и оружие пропадало из рук.
/// Портрет в окне героя события не затрагивают: там вещь рисует игра.
pub fn worn(event: &mut RenderWornEquipmentEvent<'_>) {
    let actors = ACTORS.lock().unwrap();
    let Some(actor) = actors.get(&event.entity.id) else { return };
    if actor.sleeping.is_some() || actor.out.is_some() || actor.clot.is_some() {
        event.equipment.hide(EquipmentRenderSlot::MainHand, EquipmentRenderPart::Base);
    }
    if actor.sleeping.is_some() || actor.left.is_some() {
        event.equipment.hide(EquipmentRenderSlot::OffHand, EquipmentRenderPart::Base);
    }
}

pub fn weapon(event: &mut RenderLivingPostEvent<'_>) {
    let e = event.entity;
    let actors = ACTORS.lock().unwrap();
    let Some(actor) = actors.get(&e.id) else { return };
    if actor.out.is_none() && actor.left.is_none() && actor.knees.is_none() && actor.elbows.is_none() && actor.clot.is_none() {
        return;
    }
    let draw = &mut *event.draw;
    draw.push();
    if e.death_time > 0 {
        // Падающего замертво игра заваливает набок.
        let k = ((e.death_time as f32 + e.partial - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0);
        draw.rotate_about([0.0, 0.0, 1.0], -90.0 * k, [0.0; 3]);
    }
    // Из осей у ног (y вверх, z вперёд) в оси модели: y вниз от шеи, z назад.
    draw.rotate_about([1.0, 0.0, 0.0], 180.0, [0.0; 3]);
    draw.scale([0.9375; 3]);
    draw.translate([0.0, -1.501, 0.0]);
    if let (Some(body), Some((_, sprite))) = (&actor.knees, &actor.leggings) {
        for (i, leg) in [RIGHT_LEG, LEFT_LEG].into_iter().enumerate() {
            let half = body.bends[i + 2] * 0.5;
            if half.abs() < 0.02 {
                continue;
            }
            // Horizon разрезает поножи без перемычки. Полоса из середины той же
            // развёртки следует за биссектрисой сгиба, как у самой ноги.
            let joint =
                body.root().then(&body.parts[leg]).then(&Place::at(0.0, 6.0, 0.0)).then(&Place::turn([half.to_degrees(), 0.0, 0.0]));
            let h = 2.5 * half.sin().abs() + 0.03;
            let z = (2.44 * half.cos()).min(2.38);
            let face = |u: f32| {
                let (a, b) = if i == 0 { (u, u + 1.0) } else { (u + 1.0, u) };
                Some(CubeFace::new(sprite).with_uv([a, 12.5, b, 13.5]))
            };
            draw.push();
            put(draw, &joint);
            let (west, east) = if i == 0 { (0.0, 2.0) } else { (2.0, 0.0) };
            draw.cube([-2.38, -h, -z], [2.38, h, z], [None, None, face(1.0), face(3.0), face(west), face(east)], 0xFF_FF_FF);
            draw.pop();
        }
    }
    if let (Some(body), Some((_, sprite))) = (&actor.elbows, &actor.chestplate) {
        for (i, arm) in [RIGHT_ARM, LEFT_ARM].into_iter().enumerate() {
            let half = body.bends[i] * 0.5;
            if half.abs() < 0.02 {
                continue;
            }
            // Horizon разрезает рукава нагрудника без перемычки: закрываем стык локтя полосой из развёртки рукава.
            let joint =
                body.root().then(&body.parts[arm]).then(&Place::at(0.0, 4.0, 0.0)).then(&Place::turn([half.to_degrees(), 0.0, 0.0]));
            let h = 2.94 * half.sin().abs() + 0.03;
            let z = (2.92 * half.cos()).min(2.88);
            let cx = if i == 0 { -1.0 } else { 1.0 };
            let face = |u: f32| {
                let (a, b) = if i == 0 { (u, u + 1.0) } else { (u + 1.0, u) };
                Some(CubeFace::new(sprite).with_uv([a, 12.5, b, 13.5]))
            };
            draw.push();
            put(draw, &joint);
            let (west, east) = if i == 0 { (10.0, 12.0) } else { (12.0, 10.0) };
            draw.cube([cx - 2.88, -h, -z], [cx + 2.88, h, z], [None, None, face(11.0), face(13.0), face(west), face(east)], 0xFF_FF_FF);
            draw.pop();
        }
    }
    if let Some((stack, at, glow)) = actor.clot.as_ref().filter(|c| c.2 > 0.02) {
        draw.push();
        put(draw, at);
        draw.rotate_about([1., 0., 0.], 180., [0.; 3]);
        draw.scale([0.5 * glow; 3]);
        draw.item(stack, ItemDisplayContext::None, None, 0);
        draw.pop();
    }
    for o in actor.out.iter().chain(&actor.left) {
        draw.push();
        put(draw, &o.hand);
        item(draw, &o.stack, &o.grip);
        draw.pop();
    }
    draw.pop();
}

// Семь коротких искр, слабеющих за четыре такта. Как и след клинка, они
// закрываются стенами, цвет металла не зависит от освещения под ногами.
static SPARKS: Mutex<Vec<(crate::Sparks, Option<f64>)>> = Mutex::new(Vec::new());

pub fn sparks(at: crate::Sparks) {
    let mut all = SPARKS.lock().unwrap();
    all.retain(|(old, _)| old.entity != at.entity);
    all.push((at, None));
}

fn scatter(at: &crate::Sparks, t: f64, eye: [f64; 3], out: &mut Vec<WorldQuad>) {
    if !(0. ..1.).contains(&t) {
        return;
    }
    let origin = [at.x, at.y, at.z];
    let [x, y, z]: [f64; 3] = std::array::from_fn(|i| eye[i] - origin[i]);
    let rays = [
        [0.65, 0.93, 0.2],
        [-0.4, 0.52, 0.9],
        [0.92, -0.23, -0.6],
        [-0.6, -0.86, 0.3],
        [0.28, 0.2, -1.1],
        [-1., 0.22, -0.34],
        [0.31, -0.44, 0.65],
    ];
    for (i, [u, v, w]) in rays.into_iter().enumerate() {
        let n = [v * z - w * y, w * x - u * z, u * y - v * x];
        let width = (0.012 - 0.007 * t) / n[0].hypot(n[1]).hypot(n[2]).max(1e-5);
        let point = |s: f64, side: f64| {
            let mut p: [f64; 3] = std::array::from_fn(|k| origin[k] + [u, v, w][k] * s + n[k] * side * width);
            p[1] -= 0.14 * t * t;
            p
        };
        let d = 0.075 + 0.29 * t;
        let color = if i % 2 == 0 { 0xffda73 } else { 0xff9a27 };
        let alpha = (255. * (1. - t * t)) as u32;
        out.push(WorldQuad::new(
            [point(d, -1.), point(d, 1.), point(d - 0.067, 0.35), point(d - 0.067, -0.35)],
            alpha << 24 | color,
            WorldDepth::Tested,
        ));
    }
}

pub fn trails(event: &mut RenderLevelStageEvent<'_>) {
    if event.stage != RenderLevelStage::AfterTranslucentBlocks {
        return;
    }
    *CAMERA.lock().unwrap() = Some(event.view.camera);
    let actors = ACTORS.lock().unwrap();
    let mut quads = Vec::new();
    for a in actors.values() {
        // Если камера перешла в глаза или тело уже не видно, след отдельно не висит.
        if a.unseen > 0 {
            continue;
        }
        for (s, e) in a.trail.iter().zip(a.trail.iter().skip(1)) {
            // Между сериями разрыв: не соединять.
            if e.at - s.at > 0.05 {
                continue;
            }
            let fade = (1.0 - (a.last - s.at) / TRAIL).clamp(0.0, 1.0);
            let alpha = (fade * fade * s.k * 130.0) as u32;
            if alpha > 2 {
                quads.push(WorldQuad::new([s.base, s.tip, e.tip, e.base], alpha << 24 | 0xE8_EE_F4, WorldDepth::Tested));
            }
        }
    }
    drop(actors);
    let time = event.view.game_time as f64 + f64::from(event.view.partial_tick);
    SPARKS.lock().unwrap().retain_mut(|(at, start)| {
        let age = (time - *start.get_or_insert(time)) / 4.;
        scatter(at, age, event.view.camera, &mut quads);
        (0. ..1.).contains(&age)
    });
    if !quads.is_empty() {
        let _ = event.draw.quads(&quads);
    }
}

/// Для закона хвата: те же слои, что при рисовании игрока, без игрового мира.
#[cfg(test)]
pub fn moving(style: &'static Style, name: &str, t: f32, phase: f32, air: bool, crouch: bool) -> Pose {
    let mut a = Actor {
        info: Info { style: Some(style), rising: air && phase < 0.5, ..Info::default() },
        gait: Gait { phase, speed: 2.8, walk: 1., warm: 1., ..Gait::default() },
        legs_k: 1.,
        move_k: 1.,
        crouch_k: if crouch { 1. } else { 0. },
        alert: if name == style.carry { 0. } else { 10. },
        ..Actor::default()
    };
    if air {
        a.gait.flight.advance(phase * 0.25 + 0.12, false, true, phase, 5.6);
        if phase >= 0.5 {
            a.gait.flight.advance((phase - 0.5) * 0.4, false, false, phase, 5.6);
        }
    }
    a.gait.crouch = a.crouch_k;
    let c = clip(name).unwrap();
    a.sway = c.sway;
    if name.starts_with("guard") {
        a.hold = known(name);
        a.obey(Order::Play { clip: "guard_hit", speed: 1. });
    } else if !c.looped {
        a.obey(Order::Play { clip: known(name).unwrap(), speed: 1. });
    }
    a.target(t, Some(if a.hold.is_some() { phase * 0.42 } else { t }), 0.)
}

pub fn forget_one(id: u32) {
    SPARKS.lock().unwrap().retain(|(at, _)| at.entity as u32 != id);
    ORDERS.lock().unwrap().retain(|o| o.0 != id);
    MEALS.lock().unwrap().remove(&id);
    ACTORS.lock().unwrap().remove(&id);
}
#[cfg(test)]
pub fn has_order(id: u32) -> bool {
    ORDERS.lock().unwrap().iter().any(|o| o.0 == id)
}

#[test]
fn lowering_the_hips_keeps_the_arrow_on_the_line_of_sight() {
    let grip = Grip::read(&serde_json::json!({"grip":[7.,7.],"blade":[[5.,5.],[2.,2.]],"bow":true})).unwrap();
    for phase in [0., 0.25, 0.5, 0.75] {
        let a = Actor {
            info: Info { grip: Some(grip), using: Some("bow"), ..Info::default() },
            gait: Gait { phase, speed: 2., walk: 1., crouch: 1., ..Gait::default() },
            legs_k: 1.,
            move_k: 1.,
            crouch_k: 1.,
            sway: 1.,
            ..Actor::default()
        };
        let mut p = a.target(1., None, 0.);
        let look = [-30., 16.];
        crate::gear::aim_bow(&mut p, look);
        let h = armed(&p, look, 0., [0., 9.]).hands[1];
        let actual = crate::gear::bow_at(h).dir([0., 0., -1.]);
        let target = Place::turn([look[1], look[0], 0.]).dir([0., 0., -1.]);
        assert!(actual.into_iter().zip(target).all(|(a, b)| (a - b).abs() < 0.005), "{phase}: {actual:?}");
    }
}

#[test]
fn running_with_a_blade_swings_the_whole_arm() {
    for class in RULES.classes.iter().filter(|c| matches!(c.name.as_str(), "sword" | "dagger")) {
        for style in &class.styles {
            let step = |phase| {
                let a = Actor {
                    info: Info { class: Some(class), style: Some(style), ..Info::default() },
                    gait: Gait { phase, speed: 5.6, walk: 1., run: 1., warm: 1., ..Gait::default() },
                    legs_k: 1.,
                    move_k: 1.,
                    run_k: 1.,
                    ..Actor::default()
                };
                let p = a.target(1., None, 0.);
                assert!(p[0] > 18., "стойка с оружием выпрямила спину на бегу");
                assert!(p[13] > 35., "прямая рука на бегу");
                armed(&p, [0.; 2], 0., [class.blade[1], 0.]).hands[0].t
            };
            let (a, b) = (step(0.), step(0.5));
            assert!(b[2] - a[2] > 5., "{}: {a:?} → {b:?}", style.carry);
            assert!(a[0] < -5. && b[0] < -5., "кисть прижата к корпусу");
        }
    }
}

#[test]
fn seven_sparks_fade_without_waiting_for_a_fixed_number_of_frames() {
    let at = crate::Sparks { entity: 4, x: 0., y: 1., z: 2. };
    let mut q = Vec::new();
    for t in [0., 0.4, 0.99, 1., 1.4] {
        q.clear();
        scatter(&at, t, [2., 3., 5.], &mut q);
        assert_eq!(q.len(), if t < 1. { 7 } else { 0 });
        assert!(q.iter().all(|v| v.corners.iter().flatten().all(|x| x.is_finite()) && (v.color >> 16) & 255 > v.color & 255));
    }
}

#[test]
fn a_low_cut_reaches_rat_height_without_lowering_a_level_blow() {
    // Длины от хвата до кромки у рабочего топора и ржавого меча.
    for (name, length) in [("axe_learn_left", 13.32), ("learn_1", 16.51), ("learn_2", 16.51)] {
        let mut a = Actor::default();
        a.info.grip = Some(Grip { blade: Some([2., length]), ..Grip::of("", None) });
        a.obey(Order::Play { clip: name, speed: 1. });
        let hit = clip(name).unwrap().mark("hit").unwrap();
        let tip = |pitch| {
            let p = a.target(hit, Some(hit), pitch);
            let b = armed(&p, [0., pitch], 0., [length, 0.]);
            world([0.; 3], 0., b.root().then(&b.hands[0]).apply([0., 0., -length]))
        };
        let [x, y, z] = tip(43.);
        assert!((0. ..=0.4).contains(&y) && x.abs() < 0.25 && z > 1., "{name}: {x} {y} {z}");
        assert!(tip(0.)[1] > 1.);
        assert_eq!(a.target(hit, Some(hit), 0.), a.target(hit, Some(hit), 10.));
    }
}

#[test]
fn the_occupied_hand_does_not_strike_even_in_a_left_jab() {
    let c = clip("fist_1").unwrap();
    let mut actor = Actor::default();
    actor.obey(Order::Play { clip: "fist_1", speed: 1. });
    for occupied in [false, true] {
        actor.info.occupied = occupied;
        let p = actor.target(0., c.mark("hit"), 0.);
        let h = solve(&p, [0.; 2], 0.).hands;
        assert_eq!(h[0].t[2] < h[1].t[2], occupied);
    }
}
