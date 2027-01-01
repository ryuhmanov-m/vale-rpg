//! Вещи на земле как настоящие: летят кувырком, отскакивают, ложатся плашмя и лежат. Где вещь находится и
//! когда её подбирают, решает игра; здесь только то, как она выглядит. Числа — в `drops.json`.
mod lay;
mod tune;
mod turn;

use lay::{DEEP, Ground, STEP, Shape, lay};
use mod_api::serde_json::{self, Value};
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use tune::TUNE;
use turn::*;

/// Одинаково при каждом запуске: у одной вещи всегда один угол.
fn luck(id: u32, n: u32) -> f32 {
    let mut h = id.wrapping_mul(0x9E37_79B1) ^ n.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Как вещь выглядит на земле.
#[derive(Clone)]
struct Look {
    id: String,
    count: u32,
    scale: V3,
    /// Середина самой вещи в осях картинки: модель бывает вынесена вперёд.
    middle: V3,
    shape: Shape,
    solid: bool,
    pieces: usize,
}

/// Из файлов: какие вещи объёмные и как их держат в руке.
#[derive(Default)]
struct Shelf {
    solid: HashSet<String>,
    held: HashMap<String, (f32, f32)>,
    depth: HashMap<String, f32>,
}

static SHELF: LazyLock<Mutex<Shelf>> = LazyLock::new(Mutex::default);

impl Look {
    fn of(id: String, count: u32) -> Look {
        let t = &*TUNE;
        let shelf = SHELF.lock().unwrap();
        let pieces = t.seen(&id, count);
        if shelf.solid.contains(&id) {
            let s = t.block;
            let shape = Shape { axes: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], half: [s / 2.0; 3] };
            return Look { id, count, scale: [s; 3], middle: [0.0; 3], shape, solid: true, pieces };
        }
        let held = shelf.held.get(&id).copied();
        let size = t.size(&id).or(held.map(|h| h.0)).unwrap_or(t.item);
        let side = held.map_or(16.0, |h| h.1);
        let long = t.long(&id);
        let deep = size * 16.0 / side * t.thin;
        let (along, axes) = if long {
            const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
            ([size * 0.58, size * 0.14], [[H, H, 0.0], [-H, H, 0.0], [0.0, 0.0, 1.0]])
        } else {
            ([size * 0.4; 2], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
        };
        let thickness = shelf.depth.get(&id).copied().unwrap_or(1.);
        let shape = Shape { axes, half: [along[0], along[1], deep * thickness / 32.0] };
        Look { middle: [0.0, 0.0, t.shift(&id)], id, count, scale: [size, size, deep], shape, solid: false, pieces }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Air,
    Lying,
    Water,
}

/// Всплытие, покачивание и первое появление уже плавающей вещи беззвучны.
fn splashes(previous: Way, fall: f32, first: bool, far: bool) -> bool {
    previous == Way::Air && !first && !far && fall > 0.03
}

type Spot = (V3, Quat);

/// Одна брошенная вещь (стопка).
struct Drop {
    key: ItemKey,
    look: Look,
    way: Way,
    age: f32,
    tick: i64,
    last: [f64; 3],
    /// Полёт: поворот, ось и скорость вращения.
    turn: Quat,
    axis: V3,
    speed: f32,
    fall: f32,
    ground: Option<f32>,
    /// Насколько место этого такта ниже нарисованного между тактами.
    slip: f32,
    sink: f32,
    /// Укладывание: откуда, куда, когда началось и сколько длится; отскок отдельно.
    from: Vec<Spot>,
    to: Vec<Spot>,
    since: f32,
    long: f32,
    hit: f32,
    hop: f32,
    /// Легла и не двигается: `to` и есть её вид.
    still: bool,
    /// Своё для каждой штуки в стопке: место и поворот в полёте.
    own: Vec<Spot>,
    seen: u64,
}

struct Place<'a> {
    host: &'a dyn ClientHost,
    level: LevelRef,
    at: [f64; 3],
}

impl Place<'_> {
    fn clip(&self, from: V3, to: V3) -> Option<ClipHit> {
        let w = |p: V3| std::array::from_fn(|i| self.at[i] + f64::from(p[i]));
        self.level.clip(self.host, w(from), w(to), ClipBlock::Collider, ClipFluid::None).filter(|h| !h.miss)
    }

    /// Верх воды или лавы здесь, от места вещи.
    fn water(&self) -> Option<(f32, FluidKey)> {
        let mut pos = self.at.map(|x| x.floor() as i32);
        let fluid = self.level.fluid_state(self.host, pos).filter(|f| !f.is_empty())?.fluid;
        for _ in 0..2 {
            let above = [pos[0], pos[1] + 1, pos[2]];
            if self.level.fluid_state(self.host, above).is_none_or(|f| f.is_empty()) {
                break;
            }
            pos = above;
        }
        let top = f64::from(pos[1]) + f64::from(self.level.fluid_height(self.host, pos).unwrap_or(0.89)) - self.at[1];
        (top > 0.).then_some((top as f32, fluid))
    }
}

impl Ground for Place<'_> {
    fn top(&self, x: f32, z: f32) -> Option<f32> {
        match self.clip([x, STEP, z], [x, -DEEP, z]) {
            Some(h) if h.inside => None,
            Some(h) => Some((h.location[1] - self.at[1]) as f32),
            None => Some(-DEEP),
        }
    }

    fn free(&self, from: [f32; 2], by: [f32; 2]) -> f32 {
        let high = STEP + 0.02;
        let len = by[0].hypot(by[1]).max(1e-4);
        let hit = self.clip([from[0], high, from[1]], [from[0] + by[0], high, from[1] + by[1]]);
        hit.map_or(1.0, |h| {
            let d = [h.location[0] - self.at[0] - f64::from(from[0]), h.location[2] - self.at[2] - f64::from(from[1])];
            ((d[0].hypot(d[1]) as f32 - 0.02) / len).clamp(0.0, 1.0)
        })
    }
}

fn smooth(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// Два подскока: второй вчетверо ниже. Высота в блоках через `t` тактов после удара.
fn hop(high: f32, t: f32) -> f32 {
    if high < 0.01 {
        return 0.0;
    }
    // Вещи падают с ускорением 0,04 блока за такт в квадрате.
    let half = (2.0 * high / 0.04).sqrt();
    let arc = |t: f32, half: f32, high: f32| (1.0 - ((t - half) / half).powi(2)).max(0.0) * high;
    if t < 2.0 * half { arc(t, half, high) } else { arc(t - 2.0 * half, half / 2.0, high / 4.0) }
}

/// Как лежит вся стопка: первая штука по-настоящему, остальные вокруг, каждая на своей земле.
fn settle(g: &impl Ground, look: &Look, id: u32, pieces: usize) -> Vec<Spot> {
    let turn = std::f32::consts::TAU;
    let first = lay(g, &look.shape, luck(id, 0) * turn, true);
    let thick = look.shape.half[2] * 2.0;
    let wide = look.shape.half[0].min(0.3);
    let mut all = vec![first];
    for i in 1..pieces as u32 {
        let n = i as f32;
        let far = if look.solid { look.scale[0] * 1.12 } else { wide * 0.9 * n.sqrt() };
        let angle = luck(id, 1) * turn + if look.solid { n * turn / 4.0 } else { n * 2.4 };
        let by = [angle.cos() * far, angle.sin() * far];
        let k = g.free([first.0[0], first.0[2]], [by[0] * 1.3, by[1] * 1.3]).min(1.0);
        let (x, z) = (first.0[0] + by[0] * k, first.0[2] + by[1] * k);
        let yaw = (luck(id, 10 + i) * turn).sin_cos();
        // Лежат друг на друге: каждая следующая чуть выше и чуть набок.
        let high = if look.solid { 0.0 } else { (i % 4) as f32 * (thick + 0.004) };
        let y = g.top(x, z).filter(|h| (h - (first.0[1] - thick / 2.0)).abs() < STEP).unwrap_or(first.0[1] - thick / 2.0);
        let long = [yaw.1, 0.0, yaw.0];
        let mut q = Quat::between(look.shape.axes, [long, cross([0.0, 1.0, 0.0], long), [0.0, 1.0, 0.0]]);
        if !look.solid {
            q = Quat::about(long, (luck(id, 40 + i) - 0.5) * 10.0).after(q);
        }
        all.push(([x, y + high + thick / 2.0 + 0.002, z], q));
    }
    all
}

impl Drop {
    fn new(key: ItemKey, look: Look, id: u32, age: f32, at: [f64; 3]) -> Drop {
        let pick = |n| [luck(id, n) - 0.5, luck(id, n + 1) - 0.5, luck(id, n + 2) - 0.5];
        let own = (0..look.pieces as u32)
            .map(|i| {
                if i == 0 {
                    ([0.0; 3], Quat::ONE)
                } else {
                    (mul(pick(60 + i * 3), look.scale[0].min(0.5) * 0.7), Quat::about(pick(160 + i * 3), luck(id, 260 + i) * 180.0))
                }
            })
            .collect();
        Drop {
            key,
            look,
            way: Way::Air,
            age,
            tick: i64::MIN,
            last: at,
            turn: Quat::about(pick(3), luck(id, 6) * 360.0),
            axis: [1.0, 0.0, 0.0],
            speed: 0.0,
            fall: 0.0,
            ground: None,
            slip: 0.0,
            sink: 0.0,
            from: Vec::new(),
            to: Vec::new(),
            since: 0.0,
            long: 1.0,
            hit: -99.0,
            hop: 0.0,
            still: false,
            own,
            seen: 0,
        }
    }

    /// Раз в такт: куда движется, где земля. Возвращает истину для звука удара или всплеска.
    fn step(&mut self, place: &Place, id: u32, v: V3, first: bool, far: bool) -> bool {
        let now = v[0].hypot(v[1]).hypot(v[2]);
        let moved = place.at != self.last;
        self.last = place.at;
        // Лежащую проверяем изредка: вдруг рядом что-то построили или сломали.
        if self.still && !moved && (far || (self.tick + i64::from(id)) % 40 != 0) {
            return false;
        }
        if let Some((top, fluid)) = place.water() {
            let splash = splashes(self.way, self.fall.max(-v[1]), first, far)
                && matches!(fluid.id(place.host).as_str(), "minecraft:water" | "minecraft:flowing_water");
            if self.way != Way::Water {
                self.begin(Way::Water, 10.0);
            }
            let spots = settle(&Pool, &self.look, id, self.look.pieces);
            let sink = self.look.shape.half[2] * if self.look.solid { 0.5 } else { 0.0 };
            self.to = spots.into_iter().map(|(p, q)| ([p[0], p[1] + top.min(0.5) - sink, p[2]], q)).collect();
            return splash;
        }
        let ground = place.clip([0.0, 0.3, 0.0], [0.0, -1.5, 0.0]).filter(|h| !h.inside).map(|h| (h.location[1] - place.at[1]) as f32);
        self.ground = ground;
        let held = v[1].abs() < 0.005
            && ([0.0, 0.12, -0.12]
                .into_iter()
                .any(|x| [0.0, 0.12, -0.12].into_iter().any(|z| place.clip([x, 0.1, z], [x, -0.07, z]).is_some())));
        if held {
            let new = self.way != Way::Lying;
            let to = settle(place, &self.look, id, self.look.pieces);
            if new || to != self.to {
                let fall = self.fall;
                self.begin(Way::Lying, if new { TUNE.settle } else { 4.0 });
                self.to = to;
                if new {
                    (self.hit, self.hop) = (self.age, (fall * TUNE.hop).min(TUNE.hop_max));
                }
                if first || far {
                    // Лежала и до нас: движений не видно.
                    (self.still, self.hop) = (true, 0.0);
                    return false;
                }
                return new && fall > 0.08;
            }
            return false;
        }
        if self.way != Way::Air {
            // Сошла с места: дальше летит из того вида, в каком лежала.
            self.turn = self.shown(0).map_or(self.turn, |s| s.1);
            self.way = Way::Air;
            self.still = false;
        }
        self.fall = (-v[1]).max(0.0);
        self.speed = (now * TUNE.turn).min(TUNE.turn_max);
        if v[0].hypot(v[2]) > 0.02 {
            // Кувыркается вперёд по ходу, немного набок.
            let wild = [luck(id, 7) - 0.5, luck(id, 8) - 0.5, luck(id, 9) - 0.5];
            self.axis = unit(add(unit([v[2], 0.0, -v[0]]), mul(wild, 0.9)));
        }
        false
    }

    fn begin(&mut self, way: Way, long: f32) {
        self.from = (0..self.look.pieces).filter_map(|i| self.shown(i)).map(|(p, q)| ([p[0], p[1] - self.sink, p[2]], q)).collect();
        (self.way, self.since, self.long, self.still) = (way, self.age, long, false);
    }

    /// Вид штуки `i` сейчас: место середины от места вещи и поворот.
    fn shown(&self, i: usize) -> Option<Spot> {
        let own = self.own.get(i)?;
        let shape = &self.look.shape;
        if self.way == Way::Air {
            let q = self.turn.after(own.1);
            // У самой земли поднимается настолько, насколько торчит вниз.
            let low = self.ground.map_or(f32::MIN, |g| g + self.slip + q.tall(shape.axes, shape.half));
            return Some(([own.0[0], (own.0[1] + 0.12).max(low), own.0[2]], q));
        }
        let to = self.to.get(i)?;
        if self.still {
            return Some(([to.0[0], to.0[1] + self.slip, to.0[2]], to.1));
        }
        let k = smooth((self.age - self.since) / self.long);
        let from = self.from.get(i).unwrap_or(to);
        let (mut at, q) = (mix(from.0, to.0, k), from.1.toward(to.1, k));
        if self.way == Way::Water {
            let t = self.age * 0.07 + i as f32 * 1.7;
            at[1] += (t * 1.3).sin() * 0.025 + self.slip;
            return Some((
                at,
                Quat::about([1.0, 0.0, 0.3], t.sin() * 7.0 + 5.0).after(Quat::about([0.0, 0.0, 1.0], (t * 0.8).cos() * 6.0)).after(q),
            ));
        }
        let low = self.ground.unwrap_or(0.0) + q.tall(shape.axes, shape.half);
        at[1] += (low - at[1]).max(0.0) * (1.0 - k) + hop(self.hop, self.age - self.hit) + self.slip;
        Some((at, q))
    }

    /// Каждый кадр: вращение в полёте и конец укладывания.
    fn flow(&mut self, dt: f32) {
        match self.way {
            Way::Air => self.turn = Quat::about(self.axis, self.speed * dt).after(self.turn),
            Way::Lying if !self.still => {
                let hops = 3.0 * (2.0 * self.hop / 0.04).sqrt();
                self.still = self.age - self.since >= self.long && self.age - self.hit >= hops;
            }
            _ => {}
        }
    }
}

/// Гладь воды.
struct Pool;

impl Ground for Pool {
    fn top(&self, _: f32, _: f32) -> Option<f32> {
        Some(0.0)
    }
    fn free(&self, _: [f32; 2], _: [f32; 2]) -> f32 {
        1.0
    }
}

#[derive(Default)]
struct State {
    drops: HashMap<u32, Drop>,
    eye: Option<[f64; 3]>,
    tick: u64,
    noise: u64,
}

#[derive(Default)]
struct Mod(Mutex<State>);

fn pitch_for(base: f32, id: u32, tick: u64) -> f32 {
    base + (luck(id, tick as u32) - 0.5) * 0.2
}

impl State {
    fn sound(&mut self, host: &dyn ClientHost, id: u32, at: [f64; 3]) {
        let Some(eye) = self.eye else { return };
        let far = (0..3).map(|i| (eye[i] - at[i]).powi(2)).sum::<f64>().sqrt();
        if TUNE.volume <= 0.0 || far > TUNE.hear || self.tick < self.noise + TUNE.pause {
            return;
        }
        let d = &self.drops[&id];
        let look = &d.look;
        let splash = d.way == Way::Water;
        let block = (look.solid && !splash)
            .then(|| host.block_key(&look.id))
            .flatten()
            .and_then(|b| host.block_state_default(b))
            .and_then(|s| host.block_states().sound(s));
        let (name, base) = if splash {
            ("minecraft:entity.generic.splash", 1.35)
        } else if let Some(b) = &block {
            (b.hit.as_ref(), b.pitch)
        } else if let Some(own) = TUNE.sound(&look.id) {
            own
        } else {
            return;
        };
        self.noise = self.tick;
        let pitch = pitch_for(base, id, self.tick);
        let volume = TUNE.volume * (0.5 + d.fall * 1.5).min(1.2) * if splash { 0.45 } else { 1. };
        let _ = host.play_local_sound(&SoundPlay::at(name, SoundSource::Neutral, at).with_volume(volume).with_pitch(pitch), 0);
    }
}

/// Первая модель в описании вещи: объёмная она или картинка.
fn is_solid(v: &Value) -> Option<bool> {
    match v {
        Value::Object(o) => {
            if o.get("type").and_then(Value::as_str).is_some_and(|t| t.ends_with("special")) {
                let base = o.get("base").and_then(Value::as_str).unwrap_or_default();
                return Some(!base.contains("shield") && !base.contains("trident"));
            }
            if let Some(m) = o.get("model").and_then(Value::as_str) {
                return Some(m.split_once(':').map_or(m, |m| m.1).starts_with("block/"));
            }
            o.values().find_map(is_solid)
        }
        Value::Array(a) => a.iter().find_map(is_solid),
        _ => None,
    }
}

struct Items;

impl ClientReloadListener for Items {
    fn prepare(&self, context: &ClientReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let solid = context
            .list()
            .filter(|id| context.read(id).and_then(|t| is_solid(&serde_json::from_slice(t).ok()?)) == Some(true))
            .map(|id| id.to_string())
            .collect();
        Ok(<dyn ReloadApply>::new(move || SHELF.lock().unwrap().solid = solid))
    }
}

/// У объёмных вещей рукоять и навершие толще клинка. Берём крайние грани модели в точках.
fn thickness(model: &Value) -> Option<f32> {
    let mut depth = 0f32;
    for element in model["elements"].as_array()? {
        for end in ["from", "to"] {
            depth = depth.max((element[end][2].as_f64()? as f32 - 8.).abs() * 2.);
        }
    }
    (depth > 0.).then_some(depth)
}

struct Models;

impl ClientReloadListener for Models {
    fn prepare(&self, context: &ClientReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let depth = context
            .list()
            .filter_map(|id| {
                let key = id.to_string().strip_suffix("_solid")?.to_owned();
                let model: Value = serde_json::from_slice(context.read(id)?).ok()?;
                Some((key, thickness(&model)?))
            })
            .collect();
        Ok(<dyn ReloadApply>::new(move || SHELF.lock().unwrap().depth = depth))
    }
}

/// Хваты мода движений `assets/<мод>/moves/held/<вещь>.json`: оттуда размер и сколько точек в картинке.
struct Held;

impl ClientReloadListener for Held {
    fn prepare(&self, context: &ClientReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let read = |id| {
            let v: Value = serde_json::from_slice(context.read(id)?).ok()?;
            // Объёмную модель не сплющиваем.
            let side = if v["solid"] == true { 16.0 * TUNE.thin } else { v["size"].as_f64()? as f32 };
            Some((v["scale"].as_f64()? as f32, side))
        };
        let held = context.list().filter_map(|id| Some((id.to_string(), read(id)?))).collect();
        Ok(<dyn ReloadApply>::new(move || SHELF.lock().unwrap().held = held))
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn add_client_reload_listeners(&self, _: &dyn ClientHost, event: &mut AddClientReloadListenersEvent<'_>) {
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_drops:items"), FileToIdConverter::json("items")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Items));
        }
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_drops:models"), FileToIdConverter::json("models/item")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Models));
        }
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_drops:held"), FileToIdConverter::json("moves/held")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Held));
        }
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, _: &mut ClientLevelUnloadEvent<'_>) {
        *self.0.lock().unwrap() = State::default();
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let s = &mut *self.0.lock().unwrap();
        s.tick += 1;
        s.eye = host.camera().map(|c| c.position);
        if s.tick % 100 == 0 {
            let old = s.tick.saturating_sub(600);
            s.drops.retain(|_, d| d.seen > old);
        }
        if host.local_player().is_none() {
            s.drops.clear();
        }
    }

    fn render_non_living_pre(&self, host: &dyn ClientHost, event: &mut RenderNonLivingPreEvent<'_>) -> Flow {
        if event.kind != "minecraft:item" || !TUNE.enabled {
            return Flow::Continue;
        }
        let e = event.entity;
        let Some(stack) = e.item.as_ref().and_then(|i| i.stack.as_ref()) else { return Flow::Continue };
        let Some(to) = event.draw.entity_transform() else { return Flow::Continue };
        let s = &mut *self.0.lock().unwrap();
        let at = to.position;
        let far = s.eye.is_some_and(|eye| (0..3).map(|i| (eye[i] - at[i]).powi(2)).sum::<f64>() > TUNE.far * TUNE.far);
        let item = stack.item();
        let known = s.drops.get(&e.id).is_some_and(|d| d.key == item && e.age + 1.0 >= d.age);
        if !known {
            s.drops.insert(e.id, Drop::new(item, Look::of(item.id(host), stack.count()), e.id, e.age, at));
        }
        let now = s.tick;
        let Some(d) = s.drops.get_mut(&e.id) else { return Flow::Continue };
        if d.look.count != stack.count() {
            // Стопка выросла или убавилась: лежащие остаются где были.
            let fresh = Drop::new(item, Look::of(d.look.id.clone(), stack.count()), e.id, e.age, at);
            (d.look, d.own, d.tick) = (fresh.look, fresh.own, i64::MIN);
            if d.still {
                d.last = [f64::NAN; 3];
            }
        }
        // Пока вещь была за спиной, время шло: упавшую без нас показываем уже лежащей.
        let lost = !known || now.saturating_sub(d.seen) > 5;
        let dt = (e.age - d.age).clamp(0.0, 3.0);
        (d.age, d.seen) = (e.age, now);
        let tick = (e.age - e.partial).round() as i64;
        let mut hit = false;
        if d.tick != tick {
            let Some(level) = host.level(host.dimension()) else { return Flow::Continue };
            d.tick = tick;
            let v: V3 = std::array::from_fn(|i| (at[i] - to.previous_position[i]) as f32);
            (d.slip, d.sink) = (0.0, v[1]);
            hit = d.step(&Place { host, level, at }, e.id, v, lost, far);
        }
        d.flow(dt);
        let pieces = if far { 1 } else { d.look.pieces };
        d.slip = ((at[1] - to.previous_position[1]) * f64::from(1.0 - e.partial)) as f32;
        for (p, q) in (0..pieces).filter_map(|i| d.shown(i)) {
            event.draw.push();
            event.draw.translate(p);
            let (axis, turn) = q.axis();
            if turn != 0.0 {
                event.draw.rotate_about(axis, turn, [0.0; 3]);
            }
            event.draw.scale(d.look.scale);
            event.draw.translate(mul(d.look.middle, -1.0));
            event.draw.item(stack, ItemDisplayContext::None, None, e.id as i32);
            event.draw.pop();
        }
        if hit {
            s.sound(host, e.id, at);
        }
        Flow::Cancel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_falling_item_splashes_on_entry() {
        assert!(splashes(Way::Air, 0.2, false, false));
        assert!(!splashes(Way::Water, 0.2, false, false));
        assert!(!splashes(Way::Lying, 0.2, false, false));
        assert!(!splashes(Way::Air, 0.2, true, false));
        assert!(!splashes(Way::Air, 0.2, false, true));
        assert!(!splashes(Way::Air, 0.01, false, false));
    }

    #[test]
    fn a_scatter_of_coins_has_varied_but_bounded_pitch() {
        let base = TUNE.sound("common:coin").unwrap().1;
        let pitches: Vec<_> = (1..=64).map(|id| pitch_for(base, id, 42)).collect();
        assert!(pitches.iter().all(|p| (base - 0.1..=base + 0.1).contains(p)));
        assert!(pitches.iter().any(|p| *p > base + 0.05) && pitches.iter().any(|p| *p < base - 0.05));
        assert_ne!(pitch_for(base, 1, 42), pitch_for(base, 1, 44));
    }

    #[test]
    fn solid_weapons_rest_on_the_thickest_pixel() {
        let root = std::path::Path::new("../common/assets/common");
        let mut tested = 0;
        for file in std::fs::read_dir(root.join("moves/held")).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let held: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            if held["solid"] != true {
                continue;
            }
            let name = path.file_stem().unwrap().to_str().unwrap();
            let id = format!("common:{name}");
            let model: Value =
                serde_json::from_slice(&std::fs::read(root.join(format!("models/item/{name}_solid.json"))).unwrap()).unwrap();
            let scale = held["scale"].as_f64().unwrap() as f32;
            SHELF.lock().unwrap().held.insert(id.clone(), (scale, 16. * TUNE.thin));
            SHELF.lock().unwrap().depth.insert(id.clone(), thickness(&model).unwrap());
            let look = Look::of(id, 1);
            for yaw in [0., 1.4, 3.8, 5.1] {
                let (p, q) = lay(&Pool, &look.shape, yaw, true);
                let mut low = f32::MAX;
                for e in model["elements"].as_array().unwrap() {
                    let z = (e["from"][2].as_f64().unwrap() as f32 - 8.) / 16.;
                    low = low.min(p[1] + q.turn([0., 0., z * look.scale[2]])[1]);
                }
                assert!((low - 0.002).abs() < 0.0001, "{name}: {low}");
            }
            tested += 1;
        }
        assert!(tested > 0);
    }

    #[test]
    fn pictures_and_blocks_are_told_apart() {
        let solid = |t: &str| is_solid(&serde_json::from_str(t).unwrap());
        assert_eq!(solid(r#"{"model":{"type":"minecraft:model","model":"minecraft:block/stone"}}"#), Some(true));
        assert_eq!(solid(r#"{"model":{"type":"minecraft:model","model":"common:item/coin"}}"#), Some(false));
        assert_eq!(
            solid(r#"{"model":{"type":"minecraft:special","base":"minecraft:item/chest","model":{"type":"minecraft:chest"}}}"#),
            Some(true)
        );
        assert_eq!(
            solid(r#"{"model":{"type":"minecraft:condition","on_false":{"type":"minecraft:special","base":"minecraft:item/shield"}}}"#),
            Some(false)
        );
    }

    #[test]
    fn a_hop_ends_on_the_ground() {
        assert!(hop(0.2, 0.0).abs() < 1e-5 && (hop(0.2, 10f32.sqrt()) - 0.2).abs() < 0.01);
        assert_eq!(hop(0.2, 40.0), 0.0);
    }

    #[test]
    fn a_heap_lies_on_the_ground_and_stays_the_same() {
        let look = Look::of("common:coin".into(), 12);
        let (a, b) = (settle(&Pool, &look, 7, look.pieces), settle(&Pool, &look, 7, look.pieces));
        assert_eq!((a.len(), &a), (12, &b));
        assert!(a.iter().all(|(p, _)| p[1] > 0.0 && p[1] < 0.1 && p[0].hypot(p[2]) < 0.6), "{a:?}");
    }
}
