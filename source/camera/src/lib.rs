//! Камера от третьего лица за плечом героя. Настройки — в `tune.rs`, расчёты — в `rig.rs`,
//! что считать стеной — в `scene.rs`; здесь связь с игрой.
//!
//! Взгляд героя (по нему сервер и движок считают удар, стрелу и чары) всегда направлен из его
//! глаз в точку под перекрестием. Идти в другую сторону это не мешает: на время своего шага
//! герой повёрнут туда, куда идёт, а до отправки на сервер взгляд возвращается к прицелу.
mod fx;
mod inside;
mod passage;
mod rig;
mod scene;
mod sleep;
mod talk;
mod trace;
mod tune;

use mod_api::serde_json::{self, Value};
use mod_api::*;
use rig::*;
use saga_protocol::attachments::{CAMERA_FX as CAMERA_FX_KEY, PARTNER as PARTNER_KEY};
use std::sync::Mutex;
use tune::*;

const ID: &str = "saga_camera";
const AIM: &str = "saga_camera:aim";
const UI: &str = "saga_ui";
/// Собеседник от движка `saga`; без движка записи нет.
static PARTNER: OwnerAttachmentType<i32> = OwnerAttachmentType::new(
    PARTNER_KEY.namespace,
    PARTNER_KEY.name,
    || 0,
    AttachmentCodec {
        encode: |n| Ok([("npc".into(), Tag::Int(*n))].into()),
        decode: |c| match c.get(&"npc".into()) {
            Some(Tag::Int(n)) => Ok(*n),
            _ => Err(AttachmentError::Decode),
        },
    },
);
/// Толчки камеры от движка `{seq, kind, strafe, power}`. Запись своя: на клиенте её получает только первый прочитавший.
static CAMERA_FX: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    CAMERA_FX_KEY.namespace,
    CAMERA_FX_KEY.name,
    || Value::Null,
    AttachmentCodec {
        encode: |v| Ok([("json".into(), Tag::String(v.to_string().as_str().into()))].into()),
        decode: |c| match c.get(&"json".into()) {
            Some(Tag::String(s)) => {
                let text = s.to_string().map_err(|_| AttachmentError::Decode)?;
                serde_json::from_str(&text).map_err(|_| AttachmentError::Decode)
            }
            _ => Err(AttachmentError::Decode),
        },
    },
);
/// Вещь, которой движок показывает выбранные чары.
const SPELL: &str = "saga:spell";
const KEYS: &[(&str, &str)] = &[
    ("shoulder", "key.keyboard.v"),
    ("zoom", "key.keyboard.left.alt"),
    ("closer", "key.keyboard.equal"),
    ("farther", "key.keyboard.minus"),
];

#[derive(PartialEq)]
struct Ray {
    tick: u32,
    eye: V3,
    from: V3,
    dir: V3,
    bow: bool,
    pinned: bool,
}

struct Aim {
    ray: Ray,
    /// Точка под перекрестием и преграда, до которой достаёт сам герой.
    at: V3,
    blocked: Option<V3>,
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Stick {
    ahead: f64,
    left: f64,
}

#[derive(Default)]
struct State {
    third: bool,
    left: bool,
    distance: f64,
    loaded: bool,
    /// Камера сейчас наша: игрок в мире, смотрит своими глазами, вид от третьего лица.
    on: bool,
    /// Вид от третьего лица включён, даже если сейчас камера въехала в глаза.
    ours: bool,
    /// Герой в помещении; сколько ответов подряд это оспаривают.
    indoors: bool,
    doubt: u32,
    /// Игрок сам вернул третье лицо внутри: до выхода не въезжаем.
    stay: bool,
    /// Доля въезда в глаза и подъём руки.
    inside: f64,
    hand: f64,
    leaving: bool,
    /// Игрок — наблюдатель или смотрит чужими глазами: вид не наш.
    watching: bool,
    dt: f64,
    yaw: f64,
    pitch: f64,
    /// Взгляд, который мы поставили герою последним.
    set: Option<[f32; 2]>,
    /// Взгляд задала игра или команда: держим его, пока игрок не двинет мышью.
    pinned: bool,
    aim: Option<Aim>,
    rig: Rig,
    scene: scene::Scene,
    boxes: Boxes,
    /// Камера вплотную к герою: он не рисуется.
    hidden: bool,
    impacts: Vec<(V3, f64)>,
    recoil: Option<(u64, f64)>,
    fight_until: u64,
    fight: bool,
    bow: bool,
    spell: bool,
    lying: bool,
    bed: Option<[i32; 3]>,
    night: sleep::View,
    riding: bool,
    stick: Stick,
    guided: Option<f64>,
    /// Взгляд, отложенный на время шага.
    step: Option<[f32; 2]>,
    body: f64,
    run: bool,
    tapped: Option<([bool; 4], u32)>,
    held: [bool; 4],
    ticks: u32,
    used: Option<(u32, u64)>,
    window: bool,
    talk: Option<u32>,
    dialog: talk::View,
    trace: trace::Trace,
    drawn: [f32; 3],
    /// Игрок был в первом лице: покачивание в настройках сейчас его собственное.
    first: bool,
    /// Последний номер толчка от движка и сам толчок, пока он идёт.
    fx_seq: Option<u64>,
    fx: Option<fx::Fx>,
    /// Доля прицельного приближения с натянутым луком.
    aim_zoom: f64,
}

/// Одиночный толчок с мягким возвратом за 110 мс.
fn recoil(age: u64, strength: f64) -> f32 {
    let k = (age as f64 / 110.).min(1.);
    (strength * 6.75 * k * (1. - k).powi(2)) as f32
}

#[derive(Default)]
struct Mod(Mutex<State>);

impl State {
    /// Толчок от движка принимаем по новому номеру. Первое чтение после входа в мир
    /// только запоминает сохранённый номер без проигрывания старого толчка.
    /// Лёжа и в разговоре камера стоит.
    fn take_fx(&mut self, v: &Value, now: u64) {
        let Some((seq, fx)) = fx::read(v, now) else {
            if self.fx_seq.is_none() {
                self.fx_seq = Some(0);
            }
            return;
        };
        if self.fx_seq.is_none() {
            self.fx_seq = Some(seq);
            return;
        }
        if self.fx_seq == Some(seq) {
            return;
        }
        self.fx_seq = Some(seq);
        if !self.lying && !self.watching && self.talk.is_none() && self.dialog.k == 0. {
            self.fx = fx.or(self.fx);
        }
    }

    /// Текущий толчок, если он ещё идёт и камере сейчас можно двигаться.
    fn live_fx(&self, now: u64) -> Option<fx::Fx> {
        self.fx.filter(|f| !f.over(now) && !self.lying && self.talk.is_none() && self.dialog.k == 0.)
    }

    fn impact(&mut self, at: V3, strength: f64) {
        if self.on && !self.lying && self.talk.is_none() && self.dialog.k == 0. && self.impacts.len() < 16 {
            self.impacts.push((at, strength));
        }
    }

    fn engage(&mut self, now: u64) {
        self.fight = true;
        self.fight_until = now + (FIGHT_HOLD * 1000.) as u64;
    }

    fn load(&mut self, host: &dyn ClientHost) {
        self.third = host.setting_bool("third").unwrap_or(true);
        self.left = host.setting_bool("left").unwrap_or(false);
        self.distance = host.setting_f64("distance").unwrap_or(DISTANCE);
        self.loaded = true;
    }

    /// Настройки движок держит рядом с модами, и пересборка игры их стирает: выбор игрока
    /// лежит ещё и в своём файле, при запуске главный — он.
    fn recall(&mut self, host: &dyn ClientHost) {
        if let Ok(text) = host.data_files().read(&choice()) {
            let text = String::from_utf8_lossy(&text).into_owned();
            for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
                host.set_setting(ID, key, value);
            }
        }
        self.load(host);
    }

    fn save(&self, host: &dyn ClientHost) {
        host.set_setting(ID, "third", &self.third.to_string());
        host.set_setting(ID, "left", &self.left.to_string());
        host.set_setting(ID, "distance", &format!("{:.1}", self.distance));
        self.keep(host);
    }

    fn keep(&self, host: &dyn ClientHost) {
        let sway = host.setting_bool("sway").unwrap_or(true);
        let text = format!(
            "third={}
left={}
distance={:.1}
sway={sway}
",
            self.third, self.left, self.distance
        );
        let _ = host.data_files().write(&choice(), text.as_bytes());
    }

    fn zoom(&mut self, by: f64) {
        self.distance = (self.distance + by * DISTANCE_STEP).clamp(DISTANCE_MIN, DISTANCE_MAX);
    }

    /// Ставит герою взгляд в точку под перекрестием. Если взгляд тем временем сменила игра
    /// (перенос, команда, лодка), принимает его.
    fn look(&mut self, host: &mut dyn ClientHost) {
        if !self.on || self.bed.is_some() || self.step.is_some() {
            return;
        }
        let Some(now) = host.local_rotation() else { return };
        match self.set {
            Some(set) if (now[0] - set[0]).abs() < 1e-3 && (now[1] - set[1]).abs() < 1e-3 => {}
            Some(set) if self.riding => {
                self.yaw += f64::from(now[0] - set[0]);
                self.pitch += f64::from(now[1] - set[1]);
            }
            _ => {
                self.yaw = f64::from(now[0]);
                self.pitch = f64::from(now[1]).clamp(PITCH_UP, PITCH_DOWN);
                self.pinned = true;
                self.body = self.yaw;
            }
        }
        self.set = Some(now);
        self.find_aim(host);
        if self.pinned || self.lying {
            return;
        }
        let Some(aim) = &self.aim else { return };
        let to = sub(aim.at, aim.ray.eye);
        if len(to) > 0.05 {
            let [yaw, pitch] = angles(to);
            // Без скачка на полный круг: сервер и ванильные плавности считают угол непрерывным.
            let yaw = now[0] + turn(f64::from(now[0]), yaw) as f32;
            if host.set_local_rotation(yaw, pitch as f32).is_ok() {
                self.set = host.local_rotation();
            }
        }
    }

    /// Камера уже в глазах: дальше первое лицо игры.
    fn eyes(&self) -> bool {
        self.inside >= 1.0 - INSIDE_HAND && !self.leaving && self.talk.is_none() && self.dialog.k <= 0.0
    }

    /// Въезд и отъезд. Рука опускается раньше, чем камера тронется назад; разговор всё замораживает.
    fn step_inside(&mut self, dt: f64) {
        if self.talk.is_some() || self.dialog.k > 0.0 {
            return;
        }
        let into = self.indoors && !self.stay && !self.lying && !self.riding;
        let edge = 1.0 - INSIDE_HAND;
        let time = if into && self.on { self.rig.entry_time() } else { INSIDE_TIME };
        let k = (self.inside + if into { dt } else { -dt } / time).clamp(0.0, 1.0);
        // Лицо переключается на такте: рука ждёт первого лица, а отъезд — третьего.
        self.inside = if self.on { k.min(edge) } else { k.max(edge) };
        self.leaving = !into && self.inside <= edge;
    }

    fn hide_hero(&self, at: V3, pitch: f64) -> bool {
        self.dialog.k > 0.65 || self.rig.hidden(self.rig.gap(at), pitch, self.hidden)
    }

    fn look_around(&mut self, host: &dyn ClientHost) {
        if !INSIDE || self.ticks % INSIDE_EVERY != 0 {
            return;
        }
        let (Some(level), Some(eye)) = (host.level(host.dimension()), eye(host)) else { return };
        let scene = &mut self.scene;
        let now = inside::indoors(eye.map(|v| v.floor() as i32), self.indoors, |at| scene.wall(host, level, at));
        self.doubt = if now == self.indoors { 0 } else { self.doubt + 1 };
        if self.doubt >= INSIDE_SURE {
            (self.indoors, self.doubt) = (now, 0);
            self.stay &= now;
        }
    }

    fn find_aim(&mut self, host: &dyn ClientHost) {
        let Some(eye) = eye(host) else {
            self.aim = None;
            return;
        };
        let (from, dir) = if self.pinned {
            (eye, forward(self.yaw, self.pitch))
        } else {
            let (cam, dir) = (self.rig.camera(self.yaw, self.pitch), forward(self.yaw, self.pitch));
            (add(cam, mul(dir, aim_start(cam, dir, eye))), dir)
        };
        // До следующего такта и движения камеры цель того же луча не меняется.
        let ray = Ray { tick: self.ticks, eye, from, dir, bow: self.bow, pinned: self.pinned };
        if self.aim.as_ref().is_some_and(|aim| aim.ray == ray) {
            return;
        }
        self.aim = None;
        let (Some(me), Some(level)) = (host.local_player(), host.level(host.dimension())) else { return };
        let clip =
            |from: V3, to: V3, shape: ClipBlock| level.clip(host, from, to, shape, ClipFluid::None).filter(|h| !h.miss).map(|h| h.location);
        let end = add(from, mul(dir, AIM_FAR));
        let mut far = clip(from, end, ClipBlock::Collider).map_or(AIM_FAR, |at| len(sub(at, from)));
        let wall = far;
        let reach = far.min(AIM_ALIVE);
        let tip = add(from, mul(dir, reach));
        let lo: V3 = std::array::from_fn(|i| from[i].min(tip[i]) - 0.5);
        let hi: V3 = std::array::from_fn(|i| from[i].max(tip[i]) + 0.5);
        let mount = me.entity().root_vehicle(host).map(EntityRef::id);
        for e in level.entities_in(host, lo, hi).unwrap_or_default() {
            if e.id() == me.entity().id() || Some(e.id()) == mount || e.is_alive(host) == Some(false) {
                continue;
            }
            let Some([a, b]) = e.bounding_box(host) else { continue };
            if let Some(hit) = aim_hit([a[0], a[1], a[2], b[0], b[1], b[2]], from, dir, far)
                && target(host, e)
            {
                far = hit;
            }
        }
        if far < wall {
            // Чуть внутрь ближайшего тела, не за стену.
            far = (far + 0.12).min(wall);
        } else if !self.bow
            && let Some(at) = clip(from, end, ClipBlock::Outline)
        {
            let grass = len(sub(at, from));
            if grass < far && len(sub(at, eye)) < AIM_GRASS {
                far = grass + 0.02;
            }
        }
        let at = add(from, mul(dir, far.max(if self.pinned { 0.0 } else { AIM_NEAR })));
        let blocked = clip(eye, at, ClipBlock::Collider).filter(|hit| len(sub(*hit, at)) > BLOCKED);
        self.aim = Some(Aim { ray, at, blocked });
    }

    /// В покое ни прицел, ни угол камеры не меняют позу. Шаг считается
    /// на такте игры (20 Гц), удар с первого такта направлен точно в цель.
    fn facing(&self, look: f64, partner: Option<f64>) -> f64 {
        if self.fight && partner.is_none() {
            return self.body + turn(self.body, look);
        }
        let to = partner.or(self.guided).or_else(|| heading(self.yaw, self.stick.ahead, self.stick.left));
        self.body + turn(self.body, to.unwrap_or(self.body)) * ease(0.05, TURN)
    }

    /// Поворачивает тело и голову героя: сам взгляд при этом не меняется.
    fn turn_body(&mut self, host: &mut dyn ClientHost) {
        let Some([now, _]) = host.local_body_yaw() else { return };
        if !self.on || self.riding || self.lying {
            self.body = f64::from(now);
            return;
        }
        let look = f64::from(host.local_rotation().map_or(now, |r| r[0]));
        self.body = self.facing(look, self.talk.and_then(|id| facing(host, id)));
        let _ = host.set_local_body_yaw(self.body as f32);
        let _ = host.set_local_head_yaw(self.body as f32);
    }
}

fn choice() -> ConfigPath {
    ConfigPath::new("choice").unwrap()
}

fn eye(host: &dyn ClientHost) -> Option<V3> {
    host.local_player()?.entity().eye_position(host)
}

/// Направление от героя к собеседнику.
fn facing(host: &dyn ClientHost, id: u32) -> Option<f64> {
    let to = host.entity(id)?.position(host)?;
    let me = host.local_player()?.entity().position(host)?;
    let d = [to[0] - me[0], 0.0, to[2] - me[2]];
    (len(d) > 0.1).then(|| angles(d)[0])
}

/// Можно ли это выбрать прицелом: вещи на земле, стрелы и надписи пропускаем.
fn target(host: &dyn ClientHost, e: EntityRef) -> bool {
    let Some(kind) = e.kind(host) else { return false };
    let id = kind.id(host);
    let name = id.as_str().split_once(':').map_or("", |n| n.1);
    !matches!(
        name,
        "item"
            | "experience_orb"
            | "arrow"
            | "spectral_arrow"
            | "trident"
            | "marker"
            | "area_effect_cloud"
            | "lightning_bolt"
            | "fishing_bobber"
            | "falling_block"
    ) && !name.ends_with("_display")
        && !name.contains("fireball")
}

fn down(host: &dyn ClientHost, key: &str) -> bool {
    host.mapping(key).ok().flatten().is_some_and(|m| m.down)
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        for (id, key) in KEYS {
            r.register_key_mapping(
                KeyRegistration::new(id, key).label(&format!("key.saga_camera.{id}")).category("key.category.saga_camera"),
            );
        }
        for spec in [
            SettingSpec::toggle("third", "setting.saga_camera.third", true),
            SettingSpec::toggle("left", "setting.saga_camera.left", false),
            SettingSpec::range("distance", "setting.saga_camera.distance", DISTANCE_MIN, DISTANCE_MAX, 0.1, DISTANCE),
            SettingSpec::toggle("sway", "setting.saga_camera.sway", true),
        ] {
            let _ = r.register_setting(spec);
        }
    }

    fn setting_changed(&self, host: &mut dyn ClientHost, _: &mut SettingChangedEvent<'_>) {
        let s = &mut *self.0.lock().unwrap();
        if s.loaded {
            s.load(host);
            s.keep(host);
        }
    }

    /// F5: первое лицо ↔ наша камера. Вида спереди нет.
    fn camera_type_cycle(&self, host: &mut dyn ClientHost, event: &mut CameraTypeCycleEvent<'_>) {
        let s = &mut *self.0.lock().unwrap();
        if s.watching {
            return;
        }
        if s.third && s.indoors {
            // Внутри выбор держится до выхода, а камера въезжает и отъезжает так же плавно.
            s.stay = !s.stay;
            *event.next = event.previous;
            return;
        }
        s.third = event.previous.is_first_person();
        s.stay = s.third && s.indoors;
        s.inside = 0.0;
        *event.next = if s.third { CameraType::ThirdPersonBack } else { CameraType::FirstPerson };
        s.save(host);
    }

    fn render_frame_pre(&self, host: &mut dyn ClientHost, event: &mut RenderFramePreEvent) {
        let s = &mut *self.0.lock().unwrap();
        s.dt += event.elapsed.as_secs_f64();
        // Прицельное приближение идёт по времени кадра: `compute_fov` зовут несколько раз за кадр.
        let target = if s.on && s.bow && !s.lying { 1.0 } else { 0.0 };
        s.aim_zoom = fx::approach(s.aim_zoom, target, event.elapsed.as_secs_f64().min(0.1));
        s.look(host);
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        let s = &mut *self.0.lock().unwrap();
        s.ticks = s.ticks.wrapping_add(1);
        s.scene.tick();
        let playing = host.playing();
        let hands = playing && (down(host, "key.attack") || down(host, "key.use") || host.is_down("saga_moves", "guard"));
        if hands || host.local_item_use().is_some() {
            s.engage(host.millis());
        }
        s.fight = host.millis() < s.fight_until;
        s.bow = host.local_item_in_use().is_some_and(|i| aiming(i.use_animation(host)));
        s.spell = host.local_player().and_then(|p| charmed(host, p.entity())).unwrap_or(false);
        s.look(host);
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, _: &mut ClientLevelUnloadEvent<'_>) {
        let s = &mut *self.0.lock().unwrap();
        *s = State { third: s.third, left: s.left, distance: s.distance, loaded: s.loaded, ..State::default() };
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let s = &mut *self.0.lock().unwrap();
        if !s.loaded {
            s.recall(host);
        }
        if let Some([yaw, pitch]) = s.step.take() {
            let _ = host.set_local_rotation(yaw, pitch); // такт прервался посреди шага
        }
        let Some(player) = host.local_player() else {
            let (third, left, distance) = (s.third, s.left, s.distance);
            *s = State { third, left, distance, loaded: s.loaded, ..State::default() };
            return;
        };
        s.trace.tick(host);
        if let Some(v) = CAMERA_FX.get_existing(host, player.uuid()).ok().flatten() {
            s.take_fx(&v, host.millis());
        } else if s.fx_seq.is_none() {
            s.fx_seq = Some(0);
        }
        let me = player.entity();
        let watching = player.is_spectator(host) == Some(true) || host.camera_entity().is_some_and(|c| c.id() != me.id());
        let ours = s.third && !watching;
        let dead = me.is_alive(host) == Some(false) || me.pose(host) == Some("dying");
        s.bed = if watching || dead { None } else { host.living(me).and_then(|l| l.sleeping_pos(host)) };
        s.lying = s.bed.is_some() || dead;
        if s.bed.is_none() {
            s.look_around(host);
        }
        if dead || watching {
            s.night = sleep::View::default();
        } else if s.bed.is_none() && s.night.lying() {
            // От удара вскакиваем сразу, чтобы видеть обидчика и свою защиту.
            if me.hurt_time(host).is_some_and(|t| t > 0) {
                s.night = sleep::View::default();
            } else {
                s.night.rise();
            }
            s.rig.reset();
            s.set = None;
        }
        // С кем разговор, говорит движок. Без него собеседник тот, к кому герой обратился перед самым окном.
        let window = host.mod_screen() == Some(UI);
        let told = PARTNER.get_existing(host, player.uuid()).ok().flatten();
        if !window {
            s.talk = None;
        } else if let Some(npc) = told {
            s.talk = (npc > 0).then_some(npc as u32);
        } else if !s.window {
            s.talk = s.used.filter(|u| host.millis().saturating_sub(u.1) < 2500).map(|u| u.0);
        }
        if watching || s.lying || (s.talk.is_some() || s.dialog.k > 0.) && me.hurt_time(host).is_some_and(|t| t > 0) {
            s.talk = None;
            s.dialog = talk::View::default();
        }
        s.window = window;

        let on = ours && !s.eyes();
        if watching && !s.watching && !host.camera_type().is_first_person() {
            // Наблюдателю вид со спины рисует перед глазами призрачную голову героя.
            host.set_camera_type(CameraType::FirstPerson);
        }
        s.watching = watching;
        if !watching {
            let want = if on { CameraType::ThirdPersonBack } else { CameraType::FirstPerson };
            if host.camera_type() != want {
                host.set_camera_type(want);
            }
        }
        if ours != s.ours {
            // Покачивание от шагов в третьем лице качало бы и прицел.
            let now = host.graphics_options().view_bobbing;
            if ours && (now || s.first) {
                host.set_setting(ID, "sway", if now { "true" } else { "false" });
                s.keep(host);
            }
            s.first = !ours && !watching;
            let _ = host
                .set_client_option(ClientOption::ViewBobbing, ClientOptionValue::Bool(!ours && host.setting_bool("sway").unwrap_or(true)));
            s.rig.reset();
            s.scene.forget();
            s.ours = ours;
        }
        if on != s.on {
            if ours
                && !on
                && let Some([yaw, _]) = host.local_rotation()
            {
                // Дальше взгляд ведёт игра: с того же места, куда смотрела камера.
                let _ = host.set_local_rotation(yaw + turn(f64::from(yaw), s.yaw) as f32, s.pitch as f32);
            }
            s.set = None;
            if on && let Some([yaw, pitch]) = host.local_rotation() {
                (s.yaw, s.pitch, s.set) = (f64::from(yaw), f64::from(pitch), Some([yaw, pitch]));
                s.pinned = false;
            }
            s.on = on;
        }
        s.riding = me.vehicle(host).is_some();

        while host.consume_click(ID, "shoulder") {
            s.left = !s.left;
            s.save(host);
        }
        for (key, by) in [("closer", -1.0), ("farther", 1.0)] {
            while host.consume_click(ID, key) {
                s.zoom(by);
                s.save(host);
            }
        }
    }

    // Короткое нажатие может целиком пройти между тактами. Видим очередь
    // до того, как движения заберут удар, ничего в ней не меняем.
    #[listener(priority = 20)]
    fn client_click_input(&self, host: &mut dyn ClientHost, event: &mut ClientClickInputEvent) -> Option<ClickInput> {
        if !event.held_repeat && (event.vanilla.attack_clicks > 0 || event.vanilla.use_clicks > 0) {
            self.0.lock().unwrap().engage(host.millis());
        }
        None
    }

    fn key_mapping_pre(&self, host: &mut dyn ClientHost, event: &mut KeyMappingPreEvent<'_>) -> Flow {
        if event.pressed && matches!(event.mapping, "key.attack" | "key.use") {
            let s = &mut *self.0.lock().unwrap();
            s.engage(host.millis());
            if event.mapping == "key.use"
                && let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target()
            {
                s.used = Some((entity.id(), host.millis()));
            }
        }
        Flow::Continue
    }

    fn right_click_block(&self, host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
        if let HostSide::Client(host) = host
            && let Some(level) = host.level(host.dimension())
            && level.block(host, event.click.pos).is_some_and(|b| b.id(host).ends_with("_bed"))
        {
            self.0.lock().unwrap().night.expect_bed();
        }
        Flow::Continue
    }

    /// Герой обратился к человеку: если следом откроется окно, это разговор с ним.
    fn entity_interact(&self, host: HostSide<'_>, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Client(host) = host {
            self.0.lock().unwrap().used = Some((event.entity as u32, host.millis()));
        }
        None
    }

    fn mouse_scrolling(&self, host: &mut dyn ClientHost, event: &mut MouseScrollingEvent) -> Flow {
        let s = &mut *self.0.lock().unwrap();
        if !s.on || !host.is_down(ID, "zoom") {
            return Flow::Continue;
        }
        if event.accumulated[1] != 0 {
            s.zoom(-f64::from(event.accumulated[1]));
            s.save(host);
        }
        Flow::Cancel
    }

    /// Мышь крутит камеру; взгляд героя за ней ставит `look`.
    fn player_turn(&self, _: &dyn ClientHost, event: &mut PlayerTurnEvent) -> Flow {
        let s = &mut *self.0.lock().unwrap();
        if !s.on {
            return Flow::Continue;
        }
        if s.pinned && (event.xo != 0.0 || event.yo != 0.0) {
            s.pinned = false;
        }
        s.yaw += event.xo * 0.15;
        // Из первого лица взгляд мог прийти круче пределов: возвращаем без скачка.
        s.pitch = (s.pitch + event.yo * 0.15).clamp(PITCH_UP.min(s.pitch), PITCH_DOWN.max(s.pitch));
        Flow::Cancel
    }

    /// Нажатия уже разобраны (по прицелу), дальше — шаг: поворачиваем героя по ходу.
    fn player_tick_pre(&self, host: HostSide<'_>, event: &mut PlayerTickPreEvent) {
        let HostSide::Client(host) = host else { return };
        if host.local_player() != Some(event.player) {
            return;
        }
        let s = &mut *self.0.lock().unwrap();
        s.stick = Stick::default();
        s.guided = None;
        if host.playing() {
            let key = |k| f64::from(u8::from(down(host, k)));
            s.stick = Stick { ahead: key("key.forward") - key("key.back"), left: key("key.left") - key("key.right") };
        }
        if s.riding || s.lying || s.watching || host.local_is_fall_flying() {
            return;
        }
        let Some(look) = host.local_rotation() else { return };
        let facing = if s.on { s.yaw } else { f64::from(look[0]) };
        let walk = if s.fight { None } else { heading(facing, s.stick.ahead, s.stick.left) };
        if s.stick.ahead > 0.0
            && (s.on || s.stick.left == 0.0)
            && host.local_is_on_ground()
            && let (Some(yaw), Some(feet)) = (walk, event.player.entity().position(host))
        {
            s.guided = passage::guide(feet, yaw, |at| host.block_collision(at));
        }
        if !s.on {
            return;
        }
        let walk = s.guided.or(walk);
        let yaw = walk.unwrap_or(facing);
        // Вплавь герой движется и по наклону взгляда: назад — вниз, если камера смотрит вверх.
        let pitch = if s.pinned { f64::from(look[1]) } else { s.pitch } * turn(facing, yaw).to_radians().cos();
        if host.set_local_rotation(look[0] + turn(f64::from(look[0]), yaw) as f32, pitch as f32).is_ok() {
            s.step = Some(look);
        }
    }

    fn movement_input(&self, host: &dyn ClientHost, event: &mut MovementInputEvent) {
        let s = &mut *self.0.lock().unwrap();
        let held = [event.forward_key, event.backward_key, event.left_key, event.right_key];
        // Слушатель этого события отвечает за бег сам: ванильное двойное нажатие здесь не живёт.
        let (any, was) = (held.contains(&true), s.held.contains(&true));
        if any && !was {
            if s.tapped.is_some_and(|(keys, at)| keys == held && s.ticks.wrapping_sub(at) <= DOUBLE_TAP) && (s.on || held[0]) {
                s.run = true;
            }
            s.tapped = Some((held, s.ticks));
        }
        s.held = held;
        s.run = (s.run || event.sprint) && any && !event.sneak;
        // Пока герой жуёт, даже зажатый бег не должен снова разгонять его в прыжке.
        event.sprint = (event.sprint || s.run) && !eating(host);
        if !s.on
            && let (Some(yaw), Some([look, _])) = (s.guided, host.local_rotation())
        {
            let (sin, cos) = turn(f64::from(look), yaw).to_radians().sin_cos();
            let speed = event.forward.hypot(event.strafe);
            event.forward = speed * cos as f32;
            event.strafe = -speed * sin as f32;
        }
        if s.step.is_some() && !s.fight && s.stick != Stick::default() {
            (event.forward_key, event.backward_key, event.left_key, event.right_key) = (true, false, false, false);
        }
    }

    fn local_player_moved(&self, host: &mut dyn ClientHost, _: &mut LocalPlayerMovedEvent) {
        let s = &mut *self.0.lock().unwrap();
        if let Some([yaw, pitch]) = s.step.take()
            && host.set_local_rotation(yaw, pitch).is_ok()
        {
            s.set = host.local_rotation();
        }
        s.turn_body(host);
    }

    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        let s = &mut *self.0.lock().unwrap();
        let dt = std::mem::take(&mut s.dt);
        if let Some(head) = s.bed
            && let Some(level) = host.level(host.dimension())
        {
            if !s.night.lying() {
                // После переноса поза иногда приходит раньше самой комнаты.
                // Не закрепляем на всю ночь ракурс через ещё невидимую стену.
                let Some(facing) = level.block_property(host, head, "facing") else { return };
                let center = head.map(f64::from);
                s.scene.boxes(host, level, sub(center, [4.; 3]), add(center, [4.; 3]), &mut s.boxes);
                s.night.lie(head, &facing, &s.boxes.solid);
                s.hidden = false;
            }
            s.night.place(event, dt, &s.boxes.solid);
            return;
        }
        if !s.ours {
            if s.talk.is_some() || s.dialog.k > 0. {
                let pose = (*event.position, f64::from(event.yaw), f64::from(event.pitch));
                let (at, yaw, pitch) = s.talk(host, event.partial, dt, pose);
                *event.position = at;
                event.yaw = yaw as f32;
                event.pitch = pitch as f32;
            }
            s.night.place(event, dt, &s.boxes.solid);
            return;
        }
        if !s.on
            && let Some([yaw, pitch]) = host.local_rotation()
        {
            (s.yaw, s.pitch) = (f64::from(yaw), f64::from(pitch));
        }
        s.step_inside(dt);
        let (inside, hand) = inside::way(s.inside);
        s.hand = hand;
        let Some(me) = host.local_player().map(PlayerRef::entity) else { return };
        let (Some(feet), Some(high)) = (me.position_at(host, event.partial), me.eye_height(host)) else { return };
        let Some(level) = host.level(host.dimension()) else { return };
        let pitch = if s.lying { s.pitch.max(LYING_PITCH) } else { s.pitch };
        let mut distance = s.distance;
        let mut shoulder = SHOULDER;
        if s.spell {
            shoulder = SPELL_SHOULDER;
        }
        if s.riding {
            distance *= RIDING_FACTOR;
        }
        if s.bow {
            (distance, shoulder) = (distance.min(BOW_DISTANCE), BOW_SHOULDER);
        }
        let span = distance.max(3.0) + 1.0;
        let head = add(feet, [0.0, high, 0.0]);
        let mut boxes = std::mem::take(&mut s.boxes);
        s.scene.boxes(host, level, sub(head, [span; 3]), add(head, [span; 3]), &mut boxes);
        if sweep(&boxes.solid, head, [0.0, 1.0, 0.0], INDOOR_CEILING, 0.05) < INDOOR_CEILING {
            distance = distance.min(INDOOR_DISTANCE);
        }
        let frame = Frame {
            dt,
            feet,
            eye: high.max(0.35),
            yaw: s.yaw,
            pitch,
            side: if s.left { -1.0 } else { 1.0 },
            distance,
            shoulder,
            on_foot: !s.bow && !s.riding && !s.lying,
            inside,
        };
        let mut at = s.rig.update(&frame, &boxes);
        if s.on
            && let Some(surface) = scene::water_surface(host, level, head, at)
        {
            at = s.rig.above_water(&frame, &boxes.solid, at, surface);
        }
        s.boxes = boxes;
        let pose = (at, s.yaw, pitch);
        let (at, yaw, pitch) = if s.on { s.talk(host, event.partial, dt, pose) } else { pose };
        s.hidden = s.hide_hero(at, frame.pitch);
        if s.on {
            *event.position = at;
            event.yaw = yaw as f32;
            event.pitch = pitch as f32;
        }
        s.night.place(event, dt, &s.boxes.solid);
        if s.trace.on {
            let look = host.local_rotation().unwrap_or_default();
            s.trace.row(&[
                host.millis() as f64,
                dt,
                feet[0],
                feet[1],
                feet[2],
                at[0],
                at[1],
                at[2],
                yaw,
                pitch,
                s.rig.reach,
                s.rig.gap(at),
                f64::from(look[0]),
                f64::from(look[1]),
                s.body,
                f64::from(u8::from(s.fight)),
                s.dialog.k,
                s.talk.map_or(-1.0, f64::from),
                s.used.map_or(-1.0, |u| f64::from(u.0)),
                f64::from(u8::from(s.window)),
                s.inside,
                f64::from(u8::from(s.on)),
                f64::from(u8::from(s.indoors)),
                event.position[0],
                event.position[1],
                event.position[2],
                // Поза прошлого кадра, помощь в проёме, видимость и угол мыши.
                s.drawn[0] as f64,
                s.drawn[1] as f64,
                s.drawn[2] as f64,
                s.guided.unwrap_or(-999.),
                f64::from(u8::from(s.hidden)),
                s.yaw,
            ]);
        }
    }

    fn compute_fov_modifier(&self, _: &dyn ClientHost, event: &mut ComputeFovModifierEvent<'_>) {
        if self.0.lock().unwrap().on {
            event.modifier = 1.0 + (event.modifier - 1.0) * RUN_FOV;
        }
    }

    /// Рывок на миг раскрывает вид, натянутый лук мягко приближает его.
    fn compute_fov(&self, host: &dyn ClientHost, event: &mut ComputeFovEvent) {
        let s = self.0.lock().unwrap();
        if let Some(f) = s.live_fx(host.millis()) {
            event.degrees += f.fov(host.millis());
        }
        if s.aim_zoom > 0. {
            event.degrees *= fx::aim(s.aim_zoom);
        }
        event.degrees = s.dialog.fov(event.degrees);
    }

    fn camera_roll(&self, host: &dyn ClientHost, event: &mut CameraRollEvent) {
        let s = self.0.lock().unwrap();
        if let Some(f) = s.live_fx(host.millis()) {
            event.roll += f.roll(host.millis());
        }
    }

    fn client_living_hurt(&self, host: &mut dyn ClientHost, event: &mut ClientLivingHurtEvent) {
        // У героя уже есть собственная встряска. Яд и огонь без нападающего пропускаем.
        if event.causing_entity.or(event.direct_entity).is_some()
            && host.local_player().is_some_and(|p| p.entity() != event.entity)
            && let Some([lo, hi]) = event.entity.bounding_box(host)
        {
            self.0.lock().unwrap().impact(mix(lo, hi, 0.6), 0.16);
        }
    }

    fn play_sound(&self, _: &dyn LoopContext, event: &mut PlaySoundEvent<'_>) {
        let sound = event.original;
        if !event.starting || sound.relative {
            return;
        }
        let mut at = sound.position;
        let strength = match sound.identifier.as_str() {
            "minecraft:entity.generic.explode" => 0.24,
            // Звон привязан к ногам бойца. Слабый блок звучит тише парирования.
            id if (id.starts_with("common:parry.") && sound.volume >= 0.9) || id == "minecraft:item.shield.block" => {
                at[1] += 1.1;
                0.19
            }
            _ => return,
        };
        self.0.lock().unwrap().impact(at, strength);
    }

    fn render_level_stage(&self, host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
        if event.stage != RenderLevelStage::AfterOpaqueBlocks {
            return;
        }
        let s = &mut *self.0.lock().unwrap();
        if s.impacts.is_empty() {
            return;
        }
        // Только в готовом кадре известны границы экрана. От нескольких
        // целей одного взмаха берём один толчок, без сложения и перезапуска.
        let now = host.millis();
        let from = event.view.camera;
        let mut strongest = 0f64;
        for (at, strength) in s.impacts.drain(..) {
            let distance = len(sub(at, from));
            if distance < 10.
                && host.project(at).is_some_and(|[x, y, _]| x.abs() <= 1. && y.abs() <= 1.)
                && let Some(level) = host.level(host.dimension())
                && level.clip(host, from, at, ClipBlock::Collider, ClipFluid::None).is_some_and(|hit| hit.miss)
            {
                strongest = strongest.max(strength * (1. - smooth(4., 10., distance)));
            }
        }
        if strongest > 0. && s.recoil.is_none_or(|(start, _)| now.saturating_sub(start) >= 160) {
            s.recoil = Some((now, strongest));
        }
    }

    fn camera_shake(&self, host: &dyn ClientHost, event: &mut CameraShakeEvent<'_>) {
        let mut s = self.0.lock().unwrap();
        let now = host.millis();
        // Отдача чар и в первом, и в третьем лице.
        if let Some(f) = s.live_fx(now) {
            let kick = f.kick(now);
            event.shake.pitch -= kick;
            event.shake.offset[2] += kick * 0.04;
        }
        let Some((start, strength)) = s.recoil else { return };
        let age = now.saturating_sub(start);
        if age >= 160 || !s.on || s.lying || s.talk.is_some() || s.dialog.k > 0. {
            s.recoil = None;
            return;
        }
        let kick = recoil(age, strength);
        event.shake.pitch -= kick;
        event.shake.offset[2] += kick * 0.05;
    }

    fn hurt_camera(&self, _: &dyn ClientHost, event: &mut HurtCameraEvent) -> Flow {
        let s = self.0.lock().unwrap();
        if !s.on {
            return Flow::Continue;
        }
        event.strength *= HURT_SHAKE;
        if s.lying { Flow::Cancel } else { Flow::Continue }
    }

    // Ведём камеру за уже поставленной позой, независимо от частоты кадров.
    #[listener(priority = -10)]
    fn set_player_pose(&self, host: &dyn ClientHost, event: &mut SetPlayerPoseEvent<'_>) {
        if event.who.local
            && let Some(chest) = event.pose.get(HumanoidPart::Body)
        {
            let mut s = self.0.lock().unwrap();
            s.night.follow(chest.x_rot);
            if s.trace.on {
                s.drawn = [event.player.body_yaw, event.player.head_yaw, event.player.pitch];
            }
            // Угол прицела также попадает в наклон головы. Вычитаем только
            // его, оставляя наклоны самой анимации.
            if s.on
                && !s.fight
                && !s.riding
                && !s.lying
                && !host.local_is_swimming()
                && !host.local_is_fall_flying()
                && let Some(mut head) = event.pose.get(HumanoidPart::Head)
            {
                head.x_rot -= event.player.pitch.to_radians();
                let _ = event.pose.set(HumanoidPart::Head, head);
                if s.trace.on {
                    s.drawn[2] = head.x_rot.to_degrees();
                }
            }
        }
    }

    fn render_player_pre(&self, host: &dyn ClientHost, event: &mut RenderPlayerPreEvent<'_>) -> Flow {
        let s = self.0.lock().unwrap();
        if (s.on && s.hidden || !s.on && s.night.arriving) && mine(host, event.player) { Flow::Cancel } else { Flow::Continue }
    }

    /// Рука первого лица поднимается снизу, когда камера уже в глазах. Стек позы общий с тем, кто
    /// рисует руку сам (движения), а `render` двигает ванильную.
    #[listener(priority = 10)]
    fn render_hand(&self, _: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
        let s = self.0.lock().unwrap();
        let hand = s.night.hand();
        if hand == 0. || s.dialog.k > 0. {
            return Flow::Cancel;
        }
        if hand < 1. || s.ours && s.hand < 1. {
            let down = -2.0 * (1. - hand) as f32 - if s.ours { 0.9 * (1.0 - s.hand) as f32 } else { 0. };
            event.draw.translate([0.0, down, 0.0]);
            event.render.translation[1] += down;
        }
        Flow::Continue
    }

    fn register_gui_layers(&self, _: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        event.layers.push(GuiLayer { id: AIM.into(), placement: GuiLayerPlacement::Above("minecraft:crosshair".into()) });
    }

    fn gui_layer_pre(&self, _: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        if event.layer == "minecraft:crosshair" && self.0.lock().unwrap().ours { Flow::Cancel } else { Flow::Continue }
    }

    /// Перекрестие. Кость — свободно, золото — цель в пределах руки героя, красное с крестиком
    /// на преграде — героя что-то закрывает, и удар придётся туда.
    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        let s = self.0.lock().unwrap();
        if event.layer != AIM || !s.ours || s.lying || s.dialog.k > 0.0 || host.current_screen().is_some() {
            return;
        }
        // В первом лице закрыть герою нечего: он смотрит сам.
        let aim = s.aim.as_ref().filter(|_| s.on);
        let blocked = aim.and_then(|a| a.blocked);
        let d = &mut *event.draw;
        let [w, h] = d.size();
        let spot = |at: V3| host.project(at).map(|[x, y, _]| [(x + 1.0) / 2.0 * w, (1.0 - y) / 2.0 * h]);
        let Some([x, y]) = (match aim {
            Some(a) if s.pinned => spot(a.at),
            _ => Some([w / 2.0, h / 2.0]),
        }) else {
            return;
        };
        let on_target = blocked.is_none() && matches!(host.crosshair_target(), Some(CrosshairTarget::Entity { .. }));
        let color = match (blocked, on_target) {
            (Some(_), _) => 0xE0D8_4A3A,
            (None, true) => 0xFFFF_C95C,
            (None, false) => 0xE6EF_E8D8,
        };
        let mut mark = |x: f32, y: f32, w: f32, h: f32, color: u32| {
            d.fill([x - 0.5, y - 0.5, w + 1.0, h + 1.0], (color >> 24) / 2 << 24);
            d.fill([x, y, w, h], color);
        };
        let dot = if s.fight || on_target { 2.0 } else { 3.0 };
        mark(x - dot / 2.0, y - dot / 2.0, dot, dot, color);
        // Чёрточки сходятся, когда рука отдохнула или тетива натянута.
        let ready = match host.local_item_use() {
            Some(u) if s.bow => (u.ticks_used as f32 / 20.0).min(1.0),
            _ => host.local_attack_strength_scale(0.0).unwrap_or(1.0),
        };
        if s.fight || on_target {
            let gap = 4.0 + (1.0 - ready) * 5.0;
            for [dx, dy] in [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0f32]] {
                let (long, thick) = (3.0, 1.0);
                let (w, h) = if dx != 0.0 { (long, thick) } else { (thick, long) };
                mark(x + dx * (gap + long / 2.0) - w / 2.0, y + dy * (gap + long / 2.0) - h / 2.0, w, h, color);
            }
        }
        if let Some([x, y]) = blocked.and_then(spot) {
            for i in -3..=3 {
                let i = i as f32;
                mark(x + i - 0.5, y + i - 0.5, 1.0, 1.0, 0xFFD8_4A3A);
                mark(x + i - 0.5, y - i - 0.5, 1.0, 1.0, 0xFFD8_4A3A);
            }
        }
    }
}

fn mine(host: &dyn ClientHost, entity: &MobRender<'_>) -> bool {
    entity.kind == "minecraft:player" && (entity.id == 0 || host.local_player().is_some_and(|p| p.entity().id() == entity.id))
}

fn eating(host: &dyn ClientHost) -> bool {
    let using = host.local_item_use().and_then(|u| host.local_held_stack(u.hand)).map(|item| item.use_animation(host));
    if matches!(using, Some(UseAnimation::Eat)) {
        return true;
    }
    host.local_player()
        .and_then(|p| host.living(p.entity()))
        .and_then(|body| body.attribute_modifiers(host, "minecraft:movement_speed"))
        .is_some_and(|mods| meal_from_bag(&mods))
}

fn meal_from_bag(mods: &[AttributeModifier]) -> bool {
    static MEAL: std::sync::LazyLock<Identifier> = std::sync::LazyLock::new(|| Identifier::parse(saga_protocol::MEAL_PACE).unwrap());
    mods.iter().any(|m| m.id == *MEAL)
}

#[test]
fn other_speed_changes_do_not_block_sprint_after_a_meal() {
    let effect = |key| AttributeModifier::new(Identifier::parse(key).unwrap(), -0.65, AttributeOperation::AddMultipliedTotal);
    let mut mods = vec![effect("saga:limp"), effect("minecraft:slowness")];
    assert!(!meal_from_bag(&mods));
    mods.push(effect(saga_protocol::MEAL_PACE));
    assert!(meal_from_bag(&mods));
    mods.pop();
    assert!(!meal_from_bag(&mods));
}

// Свой лук может называться как угодно, способ применения задаёт вещь.
fn aiming(animation: UseAnimation) -> bool {
    matches!(animation, UseAnimation::Bow | UseAnimation::Crossbow | UseAnimation::Trident | UseAnimation::Spear)
}

/// Чары движок кладёт в основную руку особой вещью.
fn charmed(host: &dyn ClientHost, me: EntityRef) -> Option<bool> {
    let stack = host.living(me)?.equipment(host, EquipmentSlot::MainHand)?;
    Some(stack.item().id(host) == SPELL)
}

#[test]
fn the_hero_stays_in_the_first_frames_of_a_conversation() {
    let mut s = State::default();
    s.dialog.k = 1. / 60. / TALK_TIME;
    assert!(!s.hide_hero([0., 0., -3.2], 0.));
    assert!(s.hide_hero([0., 0., -1.], 0.));
    s.dialog.k = 0.66;
    assert!(s.hide_hero([0., 0., -1.6], 0.));
    s.dialog.k = 0.4;
    s.hidden = true;
    assert!(s.hide_hero([0., 0., -1.45], 0.));
    assert!(!s.hide_hero([0., 0., -1.6], 0.));
}

#[test]
fn recoil_is_a_single_short_pulse_and_stays_out_of_dialogue() {
    let mut s = State { on: true, ..State::default() };
    s.impact([0.; 3], 0.2);
    s.talk = Some(1);
    s.impact([0.; 3], 0.2);
    assert_eq!(s.impacts.len(), 1);
    assert_eq!(recoil(0, 0.2), 0.);
    assert!((0.19..=0.2).contains(&recoil(37, 0.2)));
    assert!(recoil(85, 0.2) < recoil(60, 0.2));
    assert_eq!(recoil(110, 0.2), 0.);
    assert_eq!(recoil(1000, 0.2), 0.);
}

#[test]
fn engine_kicks_play_once_per_number_and_not_in_dialogue() {
    use mod_api::serde_json::json;
    let stale = json!({"seq": 2, "kind": "dash", "strafe": -1, "power": 1});
    let dash = json!({"seq": 3, "kind": "dash", "strafe": 1, "power": 1});
    let mut s = State::default();
    // Первое чтение после входа в мир (fx_seq == None) только запоминает сохранённый номер без проигрывания.
    s.take_fx(&stale, 500);
    assert_eq!(s.fx_seq, Some(2));
    assert!(s.live_fx(545).is_none());

    s.take_fx(&dash, 1000);
    assert!(s.live_fx(1045).is_some_and(|f| f.fov(1045) > 8.9 && f.roll(1045) > 2.4));
    // Тот же номер ещё раз — не перезапуск.
    s.take_fx(&dash, 1100);
    assert_eq!(s.live_fx(1100).map(|f| f.at), Some(1000));
    assert!(s.live_fx(1240).is_none());
    s.talk = Some(5);
    s.take_fx(&json!({"seq": 4, "kind": "ring", "power": 1}), 2000);
    assert!(s.live_fx(2040).is_none());
    s.talk = None;
    s.take_fx(&json!({"seq": 4, "kind": "ring", "power": 1}), 2100);
    assert!(s.live_fx(2140).is_none(), "номер уже прочитан");
    s.take_fx(&json!({"seq": 5, "kind": "cast", "power": 1}), 3000);
    assert!(s.live_fx(3045).is_some_and(|f| f.kick(3045) > 0.5));
}

#[test]
fn the_hunters_bow_aims_like_any_other() {
    assert!(aiming(UseAnimation::Bow));
    assert!(!aiming(UseAnimation::Eat));
}

#[test]
fn a_wall_hides_the_hero_without_changing_view() {
    fn walk(s: &mut State, wall: f64, n: usize) {
        let dt = 1. / 60.;
        let boxes = Boxes { solid: vec![[-9., 0., -wall - 1., 9., 4., -wall]], ..Boxes::default() };
        for _ in 0..n {
            s.on = !s.eyes();
            s.step_inside(dt);
            let f = Frame {
                dt,
                feet: [0.; 3],
                eye: 1.62,
                yaw: 0.,
                pitch: 8.,
                side: 1.,
                distance: s.distance,
                shoulder: SHOULDER,
                on_foot: true,
                inside: inside::way(s.inside).0,
            };
            let at = s.rig.update(&f, &boxes);
            let gap = s.rig.gap(at);
            s.hidden = s.rig.hidden(gap, f.pitch, s.hidden);
        }
    }

    let mut s = State { distance: DISTANCE_MIN, ..State::default() };
    walk(&mut s, 9., 8);
    assert!(s.inside == 0.);
    s.distance = DISTANCE;
    walk(&mut s, 9., 90);
    walk(&mut s, 0.77, 60);
    assert!(s.hidden && s.on, "плечо уже скрылось");
    walk(&mut s, 0.31, 40);
    assert!(s.on && s.hidden && s.inside == 0.);
    walk(&mut s, 9., 100);
    assert!(s.on && !s.hidden && s.inside == 0., "вышли на простор");
}

#[test]
fn orbit_walk_and_attack_have_separate_directions() {
    let mut s = State { body: 12., ..State::default() };
    for yaw in 0..=360 {
        s.yaw = f64::from(yaw);
        assert_eq!(s.facing(s.yaw + 20., None), 12.);
    }
    s.yaw = 90.;
    for (ahead, left, to) in [(1., 0., 90.), (0., 1., 0.), (-1., 0., -90.), (0., -1., 180.)] {
        s.stick = Stick { ahead, left };
        for _ in 0..20 {
            s.body = s.facing(34., None);
        }
        assert!(turn(s.body, to).abs() < 0.01);
        assert_eq!(s.yaw, 90.);
    }
    s.engage(400);
    assert!(s.fight_until > 400);
    assert!(turn(s.facing(34., None), 34.).abs() < 1e-6);
}
