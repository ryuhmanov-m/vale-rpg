//! Плавное 60–144 FPS кинетическое движение мира (Create-стиль):
//! водяное колесо и жернов мельницы Ханно, кованые флюгеры на крышах,
//! колодезный ворот с покачивающимся ведром в Подлужье, качающиеся на волнах лодки,
//! подвесные вывески и развевающиеся вымпелы на башнях ворот.
//!
//! Каждый объект обязан иметь подтверждённый локальный якорь в мире:
//! в плоском полигоне `probe` ничего не висит в воздухе.

use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_4, PI, TAU};
use std::sync::{LazyLock, Mutex};

/// Расстояние отсечения для крупных конструкций (колесо, лодки).
pub const CULL_LARGE_SQ: f64 = 96.0 * 96.0;
/// Расстояние отсечения для мелких конструкций (жернов, флюгеры, колодец, вывески, вымпелы).
pub const CULL_SMALL_SQ: f64 = 64.0 * 64.0;
/// Лимит инстансов на один кадр с запасом ниже 16 384 (ограничение WorldDrawContext).
const MAX_FRAME_INSTANCES: usize = 4096;

/// Северная лопатка идёт вниз под струёй (z = 80). Ось смещена на три пикселя
/// внутри торца бревна, чтобы черпак доставал до воды и не задевал гравий (y < 60).
pub(super) const WHEEL_CENTER: [f64; 3] = [44.0, 65.6875, 86.3125];
const WHEEL_ANCHOR_POS: [i32; 3] = [42, 65, 86];
const WHEEL_OMEGA: f64 = -0.62;
const MILLSTONE_OMEGA: f64 = 1.42;

/// Столбец колодца Подлужья.
const WELL_XZ: [i32; 2] = [-146, 53];

/// Кандидаты на стоянки лодок (координаты, базовый курс, фаза волны).
const BOAT_SITES: [([f64; 3], f32, f32); 3] =
    [([49.5, 62.88, 88.5], 0.22, 0.0), ([-15.5, 62.88, 265.5], -0.35, 2.1), ([107.5, 62.88, 241.5], 1.15, 4.3)];

/// Самостоятельные модели из moves/kinetic.py. Геометрия детали лежит в единичном кубе,
/// а раскрой граней уже учитывает длину волокна и размер детали в мире.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Part {
    Runner,
    Floor,
    Sign,
    Hub,
    Bucket,
    Windlass,
    Rope,
    Paddle,
    Spoke,
    Rim,
    Brace,
    Beam,
    Oak,
    Pitch,
    Iron,
    Pin,
    Red,
    Blue,
    Gold,
}

impl Part {
    const COUNT: usize = Self::Gold as usize + 1;
    const ALL: [(Self, &'static str); Self::COUNT] = [
        (Self::Runner, "runner"),
        (Self::Floor, "floor"),
        (Self::Sign, "sign"),
        (Self::Hub, "hub"),
        (Self::Bucket, "bucket"),
        (Self::Windlass, "windlass"),
        (Self::Rope, "rope"),
        (Self::Paddle, "paddle"),
        (Self::Spoke, "spoke"),
        (Self::Rim, "rim"),
        (Self::Brace, "brace"),
        (Self::Beam, "beam"),
        (Self::Oak, "oak"),
        (Self::Pitch, "pitch"),
        (Self::Iron, "iron"),
        (Self::Pin, "pin"),
        (Self::Red, "red"),
        (Self::Blue, "blue"),
        (Self::Gold, "gold"),
    ];

    fn id(name: &str) -> String {
        format!("saga_moves:block/kinetic/{name}")
    }
}

#[derive(Default)]
struct ModelPalette {
    refs: [Option<ModelRef>; Part::COUNT],
}

impl ModelPalette {
    fn resolve(host: &dyn ClientHost) -> Self {
        let assets = host.render_assets();
        let mut refs = [None; Part::COUNT];
        for (part, name) in Part::ALL {
            refs[part as usize] = Identifier::parse(&Part::id(name)).ok().and_then(|id| assets.model(&id).ok());
        }
        Self { refs }
    }

    fn any(&self) -> bool {
        self.refs.iter().any(Option::is_some)
    }
}

/// Кэш `BlockKey` для быстрой проверки якорных блоков без строковых аллокаций.
#[derive(Clone, Copy)]
struct AnchorKeys {
    air: Option<BlockKey>,
    cave_air: Option<BlockKey>,
    water: Option<BlockKey>,
    spruce_log: Option<BlockKey>,
    stripped_spruce_log: Option<BlockKey>,
    dark_oak_log: Option<BlockKey>,
    stripped_dark_oak_log: Option<BlockKey>,
    chiseled_stone_bricks: Option<BlockKey>,
    lightning_rod: Option<BlockKey>,
    iron_chain: Option<BlockKey>,
    legacy_chain: Option<BlockKey>,
    iron_bars: Option<BlockKey>,
    spruce_fence: Option<BlockKey>,
    oak_fence: Option<BlockKey>,
    dark_oak_fence: Option<BlockKey>,
}

impl AnchorKeys {
    fn resolve(host: &dyn ClientHost) -> Self {
        let k = |id: &str| host.block_key(id);
        Self {
            air: k("minecraft:air"),
            cave_air: k("minecraft:cave_air"),
            water: k("minecraft:water"),
            spruce_log: k("minecraft:spruce_log"),
            stripped_spruce_log: k("minecraft:stripped_spruce_log"),
            dark_oak_log: k("minecraft:dark_oak_log"),
            stripped_dark_oak_log: k("minecraft:stripped_dark_oak_log"),
            chiseled_stone_bricks: k("minecraft:chiseled_stone_bricks"),
            lightning_rod: k("minecraft:lightning_rod"),
            iron_chain: k("minecraft:iron_chain"),
            legacy_chain: k("minecraft:chain"),
            iron_bars: k("minecraft:iron_bars"),
            spruce_fence: k("minecraft:spruce_fence"),
            oak_fence: k("minecraft:oak_fence"),
            dark_oak_fence: k("minecraft:dark_oak_fence"),
        }
    }

    fn is_air(&self, key: BlockKey) -> bool {
        self.air == Some(key) || self.cave_air == Some(key)
    }

    fn is_water(&self, key: BlockKey) -> bool {
        self.water == Some(key)
    }

    fn is_mill_axle(&self, key: BlockKey) -> bool {
        self.spruce_log == Some(key)
            || self.stripped_spruce_log == Some(key)
            || self.dark_oak_log == Some(key)
            || self.stripped_dark_oak_log == Some(key)
    }

    fn is_chain(&self, key: BlockKey) -> bool {
        self.iron_chain == Some(key) || self.legacy_chain == Some(key)
    }

    fn is_bracket_fence(&self, key: BlockKey) -> bool {
        self.spruce_fence == Some(key) || self.oak_fence == Some(key) || self.dark_oak_fence == Some(key)
    }
}

// =============================================================================
// Математика 3×4 аффинных матриц (row-major) и природного ветра
// =============================================================================

/// Единичная 3×4 аффинная матрица.
pub const MAT_IDENTITY: [f32; 12] = IDENTITY_TRANSFORM;

/// Перемножение двух row-major 3×4 аффинных матриц `a * b`.
#[inline]
pub fn mat_mul(a: [f32; 12], b: [f32; 12]) -> [f32; 12] {
    let mut out = [0.0f32; 12];
    for r in 0..3 {
        let ar = r * 4;
        for c in 0..3 {
            out[ar + c] = a[ar] * b[c] + a[ar + 1] * b[4 + c] + a[ar + 2] * b[8 + c];
        }
        out[ar + 3] = a[ar] * b[3] + a[ar + 1] * b[7] + a[ar + 2] * b[11] + a[ar + 3];
    }
    out
}

/// Применение row-major 3×4 матрицы к точке `[x, y, z]`.
#[cfg(test)]
#[inline]
pub fn mat_apply(m: [f32; 12], p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
        m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
        m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
    ]
}

/// Перенос.
#[inline]
pub fn mat_translate(x: f32, y: f32, z: f32) -> [f32; 12] {
    [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, y, 0.0, 0.0, 1.0, z]
}

/// Масштабирование (положительные масштабы сохраняют ориентацию граней).
#[inline]
pub fn mat_scale(x: f32, y: f32, z: f32) -> [f32; 12] {
    [x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0]
}

/// Правый поворот вокруг оси X на угол `angle` (рад).
/// Точка `[0, +R, 0]` (верх) при положительном угле смещается к `+Z` (юг).
#[inline]
pub fn mat_rot_x(angle: f32) -> [f32; 12] {
    let (s, c) = angle.sin_cos();
    [1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0]
}

/// Правый поворот вокруг оси Y на угол `angle` (рад).
#[inline]
pub fn mat_rot_y(angle: f32) -> [f32; 12] {
    let (s, c) = angle.sin_cos();
    [c, 0.0, s, 0.0, 0.0, 1.0, 0.0, 0.0, -s, 0.0, c, 0.0]
}

/// Правый поворот вокруг оси Z на угол `angle` (рад).
#[inline]
pub fn mat_rot_z(angle: f32) -> [f32; 12] {
    let (s, c) = angle.sin_cos();
    [c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
}

/// Матрица для центрированного блока `[0, 1]^3`:
/// сначала переносит центр блока `[0.5, 0.5, 0.5]` в начало координат, затем масштабирует,
/// применяет локальный поворот `local_rot`, переносит в `offset` и применяет поворот родителя `parent_rot`.
#[inline]
pub fn box_in_frame(parent_rot: [f32; 12], offset: [f32; 3], local_rot: [f32; 12], scale: [f32; 3]) -> [f32; 12] {
    let centered = mat_mul(mat_scale(scale[0], scale[1], scale[2]), mat_translate(-0.5, -0.5, -0.5));
    let local = mat_mul(mat_translate(offset[0], offset[1], offset[2]), mat_mul(local_rot, centered));
    mat_mul(parent_rot, local)
}

/// Единое непрерывное время в секундах из тиков клиента и дробной доли кадра.
#[inline]
pub fn continuous_time_sec(client_ticks: u64, partial_tick: f32) -> f64 {
    (client_ticks as f64 + f64::from(partial_tick.clamp(0.0, 1.0))) / 20.0
}

/// Мягкий природный ветер (сумма некратных гармоник с плавными порывами).
/// Возвращает `(direction_rad, strength, gust_signed)`.
pub fn wind_sample(time_sec: f64, x: f64, z: f64) -> (f32, f32, f32) {
    let t = time_sec as f32;
    let phase = (x * 0.037 + z * 0.029) as f32;

    // Преобладающий осенний ветер с плавным блужданием направления.
    let dir = 0.65 + 0.30 * (t * 0.17 + phase * 0.35).sin() + 0.15 * (t * 0.43 + phase * 0.7).sin() + 0.07 * (t * 0.97 + phase).sin();

    // Сила ветра с мягкой огибающей порыва [0.30 .. 1.35].
    let envelope = 0.5 + 0.5 * (t * 0.21 + phase * 0.5).sin();
    let ripple = 0.55 * (t * 0.73 + phase).sin() + 0.30 * (t * 1.49 + phase * 1.3).sin() + 0.15 * (t * 2.63 + phase * 0.8).sin();
    let strength = (0.48 + 0.45 * envelope + 0.28 * ripple).clamp(0.22, 1.40);

    // Знаковый порыв для раскачки подвесных маятников.
    let gust = (0.62 * (t * 1.13 + phase).sin() + 0.38 * (t * 2.37 + phase * 1.4).sin()) * (0.65 + 0.55 * envelope);

    (dir, strength, gust)
}

/// Угол маятника (рад) под действием ветра и собственного колебания.
#[inline]
pub fn pendulum_angle(time_sec: f64, x: f64, z: f64, freq: f32, max_rad: f32) -> f32 {
    let (_, strength, gust) = wind_sample(time_sec, x, z);
    let phase = (x * 0.17 + z * 0.23) as f32;
    let natural = (time_sec as f32 * freq + phase).sin();
    let raw = (0.55 * natural + 0.45 * gust) * (0.55 + 0.40 * strength);
    (raw * max_rad).clamp(-max_rad, max_rad)
}

/// Расстояние в квадрате между камерой и точкой.
#[inline]
pub fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Проверка, попадает ли объект в дистанцию отрисовки.
#[inline]
pub fn within_cull(camera: [f64; 3], origin: [f64; 3], max_dist_sq: f64) -> bool {
    dist_sq(camera, origin) <= max_dist_sq
}

// =============================================================================
// Состояние подтверждённых якорей мира
// =============================================================================

#[derive(Clone, Copy, Debug)]
struct WheelState {
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct MillstoneState {
    origin: [f64; 3],
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct WellState {
    pivot: [f64; 3],
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct BoatState {
    origin: [f64; 3],
    base_yaw: f32,
    phase: f32,
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct VaneAnchor {
    block: [i32; 3],
    origin: [f64; 3],
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct SignAnchor {
    block: [i32; 3],
    origin: [f64; 3],
    /// true — кронштейн вытянут по оси X (вывеска качается вокруг X), false — по оси Z.
    axis_x: bool,
    light: LightCoords,
}

#[derive(Clone, Copy, Debug)]
struct PennantAnchor {
    block: [i32; 3],
    origin: [f64; 3],
    /// Основная ткань (синяя в Высоком Броде, багряная в Подлужье).
    primary: Part,
    light: LightCoords,
}

#[derive(Default)]
struct ChunkAnchors {
    scanned_tick: u64,
    vanes: Vec<VaneAnchor>,
    signs: Vec<SignAnchor>,
    pennants: Vec<PennantAnchor>,
}

/// Накопитель батчей инстансов, сгруппированных по материалу.
#[derive(Default)]
struct InstanceBatches {
    buckets: [Vec<ModelInstance>; Part::COUNT],
    total: usize,
}

impl InstanceBatches {
    fn clear(&mut self) {
        for b in &mut self.buckets {
            b.clear();
        }
        self.total = 0;
    }

    #[inline]
    fn push(&mut self, mat: Part, origin: [f64; 3], transform: [f32; 12], light: LightCoords) {
        if self.total >= MAX_FRAME_INSTANCES {
            return;
        }
        self.buckets[mat as usize].push(ModelInstance::new(origin, transform, 0xFFFF_FFFF, light, Overlay::NONE));
        self.total += 1;
    }
}

#[derive(Default)]
struct KineticState {
    client_ticks: u64,
    paused: bool,
    last_partial_tick: f32,
    models: Option<ModelPalette>,
    keys: Option<AnchorKeys>,
    // Подтверждённые фиксированные ориентиры Долины
    wheel: Option<WheelState>,
    millstone: Option<MillstoneState>,
    well: Option<WellState>,
    boats: Vec<BoatState>,
    last_fixed_check: u64,
    // Кэш авто-обнаруженных якорей по чанкам вокруг игрока
    chunks: HashMap<[i32; 2], ChunkAnchors>,
    last_scan_pos: Option<[f64; 3]>,
    last_verify_tick: u64,
    // Буфер кадра (переиспользуется без лишних аллокаций)
    batches: InstanceBatches,
}

static STATE: LazyLock<Mutex<KineticState>> = LazyLock::new(Mutex::default);

// =============================================================================
// Внешний интерфейс модуля для lib.rs и ambient.rs
// =============================================================================

pub fn register_models(event: &mut StandaloneModelsEvent<'_>) {
    event.models.extend(Part::ALL.map(|(_, name)| Part::id(name)));
}

/// Однократное кэширование `ModelRef` после запекания моделей / перезагрузки ресурсов.
pub fn on_models_baked(host: &mut dyn ClientHost) {
    let palette = ModelPalette::resolve(host);
    STATE.lock().unwrap().models = Some(palette);
}

/// Отметка тика клиента (вызывается в `client_tick_pre` для синхронизации паузы и счётчика).
pub fn advance_tick(paused: bool) {
    let mut s = STATE.lock().unwrap();
    s.paused = paused;
    if !paused {
        s.client_ticks = s.client_ticks.wrapping_add(1);
    }
}

/// Сброс кэшей при выгрузке уровня или выходе игрока.
pub fn forget() {
    let mut s = STATE.lock().unwrap();
    s.models = None;
    s.wheel = None;
    s.millstone = None;
    s.well = None;
    s.boats.clear();
    s.chunks.clear();
    s.last_scan_pos = None;
    s.last_fixed_check = 0;
    s.last_verify_tick = 0;
    s.batches.clear();
}

/// Подтверждено ли водяное колесо мельницы Ханно в текущем мире (для водяной пыли в `ambient.rs`).
pub fn mill_wheel_active() -> bool {
    STATE.lock().unwrap().wheel.is_some()
}

/// Обновление кэша якорей и освещения (вызывается в `client_tick_post` когда мир не на паузе).
pub fn tick(host: &mut dyn ClientHost) {
    let Some(level) = host.client_session().client_level() else { return };
    let Some(player_pos) = host.local_player().and_then(|p| p.entity().position(host)) else { return };

    let mut s = STATE.lock().unwrap();
    let now = s.client_ticks;
    let keys = *s.keys.get_or_insert_with(|| AnchorKeys::resolve(host));

    // 1. Обновление фиксированных ориентиров раз в 10 тиков.
    if s.last_fixed_check == 0 || now.wrapping_sub(s.last_fixed_check) >= 10 {
        s.last_fixed_check = now;
        let wheel = detect_wheel(host, level, &keys);
        let millstone = if wheel.is_some() { detect_millstone(host, level, &keys) } else { None };
        let well = detect_well(host, level, &keys);
        let boats = detect_boats(host, level, &keys);
        s.wheel = wheel;
        s.millstone = millstone;
        s.well = well;
        s.boats = boats;
    }

    // 2. Инкрементальное сканирование чанков в радиусе 64 блоков (4 чанка) вокруг игрока.
    let moved_far = s.last_scan_pos.is_none_or(|p| dist_sq(p, player_pos) > 64.0);
    let periodic = now.wrapping_sub(s.last_verify_tick) >= 20;
    if moved_far || periodic || has_unscanned_nearby(&s.chunks, player_pos) {
        if moved_far {
            s.last_scan_pos = Some(player_pos);
        }
        let pcx = (player_pos[0].floor() as i32).div_euclid(16);
        let pcz = (player_pos[2].floor() as i32).div_euclid(16);

        // Удаляем далёкие чанки (> 5 чанков от игрока).
        s.chunks.retain(|&[cx, cz], _| (cx - pcx).abs() <= 5 && (cz - pcz).abs() <= 5);

        // Собираем кандидатов: сначала новые, затем старые (старше 200 тиков).
        let mut to_scan: Vec<([i32; 2], bool)> = Vec::new();
        for dz in -4..=4 {
            for dx in -4..=4 {
                let cpos = [pcx + dx, pcz + dz];
                match s.chunks.get(&cpos) {
                    None => to_scan.push((cpos, true)),
                    Some(entry) if now.wrapping_sub(entry.scanned_tick) >= 200 => to_scan.push((cpos, false)),
                    _ => {}
                }
            }
        }
        // Сортируем: сначала несканированные и ближайшие к игроку.
        to_scan.sort_by_key(|&(cpos, is_new)| {
            let d = (cpos[0] - pcx).pow(2) + (cpos[1] - pcz).pow(2);
            (!is_new, d)
        });

        let mut scanned_budget = 6usize;
        for (cpos, is_new) in to_scan {
            if scanned_budget == 0 {
                break;
            }
            if !is_new && scanned_budget <= 4 {
                // На фоновое пересканирование тратим не больше 2 чанков за такт.
                break;
            }
            if let Some(anchors) = scan_chunk(host, level, &keys, cpos, now) {
                s.chunks.insert(cpos, anchors);
                scanned_budget -= 1;
            }
        }

        // Раз в 20 тиков быстро перепроверяем уже найденные якоря и их свет.
        if periodic {
            s.last_verify_tick = now;
            for chunk in s.chunks.values_mut() {
                refresh_chunk_anchors(host, level, &keys, chunk);
            }
        }
    }
}

/// Отрисовка всех кинетических объектов на стадии `RenderLevelStage::AfterOpaqueBlocks`.
pub fn render(host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
    if event.stage != RenderLevelStage::AfterOpaqueBlocks {
        return;
    }

    let mut s = STATE.lock().unwrap();
    if s.models.is_none() {
        s.models = Some(ModelPalette::resolve(host));
    }
    if !s.models.as_ref().is_some_and(ModelPalette::any) {
        return;
    }

    let pt = if s.paused {
        s.last_partial_tick
    } else {
        let clamped = event.view.partial_tick.clamp(0.0, 1.0);
        s.last_partial_tick = clamped;
        clamped
    };
    let time_sec = continuous_time_sec(s.client_ticks, pt);
    let camera = event.view.camera;

    // Разбираем borrow-конфликт: временно забираем буфер батчей.
    let mut batches = std::mem::take(&mut s.batches);
    batches.clear();

    if let Some(wheel) = s.wheel
        && within_cull(camera, WHEEL_CENTER, CULL_LARGE_SQ)
    {
        emit_waterwheel(&mut batches, time_sec, wheel.light);
    }

    if let Some(ms) = s.millstone
        && within_cull(camera, ms.origin, CULL_SMALL_SQ)
    {
        emit_millstone(&mut batches, ms.origin, time_sec, ms.light);
    }

    if let Some(well) = s.well
        && within_cull(camera, well.pivot, CULL_SMALL_SQ)
    {
        emit_well_windlass(&mut batches, well.pivot, time_sec, well.light);
    }

    for boat in &s.boats {
        if within_cull(camera, boat.origin, CULL_LARGE_SQ) {
            emit_boat(&mut batches, boat.origin, boat.base_yaw, boat.phase, time_sec, boat.light);
        }
    }

    for chunk in s.chunks.values() {
        for vane in &chunk.vanes {
            if within_cull(camera, vane.origin, CULL_SMALL_SQ) {
                emit_weathervane(&mut batches, vane.origin, time_sec, vane.light);
            }
        }
        for sign in &chunk.signs {
            if within_cull(camera, sign.origin, CULL_SMALL_SQ) {
                emit_hanging_sign(&mut batches, sign.origin, sign.axis_x, time_sec, sign.light);
            }
        }
        for pennant in &chunk.pennants {
            if within_cull(camera, pennant.origin, CULL_SMALL_SQ) {
                emit_pennant(&mut batches, pennant.origin, pennant.primary, time_sec, pennant.light);
            }
        }
    }

    // Батчевая отправка: один вызов draw_model_instances на каждый используемый материал.
    let mut stale = false;
    if let Some(palette) = s.models.as_ref() {
        for (mat, _) in Part::ALL {
            let list = &batches.buckets[mat as usize];
            if list.is_empty() {
                continue;
            }
            if let Some(mref) = palette.refs[mat as usize]
                && let Err(InstanceError::Model(ModelError::StaleModel)) = event.draw.draw_model_instances(mref, list)
            {
                stale = true;
            }
        }
    }

    s.batches = batches;
    if stale {
        s.models = None;
    }
}

// =============================================================================
// Поиск и проверка якорей в мире
// =============================================================================

fn has_unscanned_nearby(chunks: &HashMap<[i32; 2], ChunkAnchors>, pos: [f64; 3]) -> bool {
    let pcx = (pos[0].floor() as i32).div_euclid(16);
    let pcz = (pos[2].floor() as i32).div_euclid(16);
    for dz in -3..=3 {
        for dx in -3..=3 {
            if !chunks.contains_key(&[pcx + dx, pcz + dz]) {
                return true;
            }
        }
    }
    false
}

fn sample_light(host: &dyn ClientHost, level: LevelRef, pos: [i32; 3]) -> LightCoords {
    let b0 = level.brightness(host, LightLayer::Block, pos).unwrap_or(0);
    let s0 = level.brightness(host, LightLayer::Sky, pos).unwrap_or(15);
    let b1 = level.brightness(host, LightLayer::Block, [pos[0], pos[1] + 1, pos[2]]).unwrap_or(0);
    let s1 = level.brightness(host, LightLayer::Sky, [pos[0], pos[1] + 1, pos[2]]).unwrap_or(0);
    let block = b0.max(b1).clamp(0, 15) as u8;
    let sky = s0.max(s1).clamp(0, 15) as u8;
    LightCoords::new(block, sky).unwrap_or(LightCoords::FULL_BRIGHT)
}

fn detect_wheel(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys) -> Option<WheelState> {
    if !level.is_loaded(host, WHEEL_ANCHOR_POS) {
        return None;
    }
    let block = level.block(host, WHEEL_ANCHOR_POS)?;
    // В ранних мирах здесь могло стоять целое неподвижное колесо из блоков.
    if !keys.is_mill_axle(block) || !keys.is_air(level.block(host, [43, 65, 86])?) {
        return None;
    }
    // Берём освещение в открытом воздухе у восточного края ступицы.
    let l1 = sample_light(host, level, [44, 65, 86]);
    let l2 = sample_light(host, level, [45, 67, 86]);
    let light = LightCoords::new(l1.block.max(l2.block), l1.sky.max(l2.sky)).unwrap_or(l1);
    Some(WheelState { light })
}

fn detect_millstone(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys) -> Option<MillstoneState> {
    if !level.is_loaded(host, [37, 65, 86]) {
        return None;
    }

    // В старом зале без метки камень стоял на соседней половице.
    // Мебель и камнерез не служат опорами. Валу нужен потолок, а диску — свободное место.
    let x = if level.block(host, [37, 65, 86]) == keys.chiseled_stone_bricks { 37 } else { 36 };
    for y in [65, 69] {
        let block = level.block(host, [x, y, 86])?;
        if keys.is_air(block) || keys.is_water(block) {
            return None;
        }
    }
    for y in 67..=68 {
        if !keys.is_air(level.block(host, [x, y, 86])?) {
            return None;
        }
    }
    for dx in -1..=1 {
        for z in 85..=87 {
            if !keys.is_air(level.block(host, [x + dx, 66, z])?) {
                return None;
            }
        }
    }
    let light = sample_light(host, level, [x, 66, 86]);
    Some(MillstoneState { origin: [x as f64 + 0.5, 66.0, 86.5], light })
}

fn detect_well(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys) -> Option<WellState> {
    let [wx, wz] = WELL_XZ;
    if !level.is_loaded(host, [wx, 69, wz]) {
        return None;
    }

    // Ищем верхний блок воды в шахте колодца (обычно y = 69 или 68).
    let mut water_y = None;
    for y in (66..=71).rev() {
        if level.block(host, [wx, y, wz]).is_some_and(|b| keys.is_water(b)) {
            water_y = Some(y);
            break;
        }
    }
    let wy = water_y?;

    // В проёме не должно остаться старого котла или цепи. Оба конца каждой
    // поперечины должны попадать в настоящие стойки под крышей.
    for y in wy + 1..=wy + 3 {
        if !keys.is_air(level.block(host, [wx, y, wz])?) {
            return None;
        }
    }
    for x in [wx - 1, wx + 1] {
        if !keys.is_air(level.block(host, [x, wy + 3, wz])?) {
            return None;
        }
        for z in [wz - 1, wz + 1] {
            if !keys.is_bracket_fence(level.block(host, [x, wy + 3, z])?) {
                return None;
            }
        }
    }
    let has_roof = (wy + 4..=wy + 6).any(|ry| level.block(host, [wx, ry, wz]).is_some_and(|b| !keys.is_air(b) && !keys.is_water(b)));
    if !has_roof {
        return None;
    }

    let light = sample_light(host, level, [wx, wy + 2, wz]);
    Some(WellState { pivot: [wx as f64 + 0.5, wy as f64 + 3.46, wz as f64 + 0.5], light })
}

fn detect_boats(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys) -> Vec<BoatState> {
    let mut out = Vec::with_capacity(BOAT_SITES.len());
    for (origin, base_yaw, phase) in BOAT_SITES {
        let bx = origin[0].floor() as i32;
        let by = origin[1].floor() as i32;
        let bz = origin[2].floor() as i32;
        if !level.is_loaded(host, [bx, by, bz]) {
            continue;
        }
        let in_water = level.block(host, [bx, by, bz]).is_some_and(|b| keys.is_water(b));
        let air_above = level.block(host, [bx, by + 1, bz]).is_some_and(|b| keys.is_air(b));
        if in_water && air_above {
            let light = sample_light(host, level, [bx, by + 1, bz]);
            out.push(BoatState { origin, base_yaw, phase, light });
        }
    }
    out
}

fn palette_block_name(entry: &str) -> &str {
    entry.split('[').next().unwrap_or(entry)
}

fn scan_chunk(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys, cpos: [i32; 2], now: u64) -> Option<ChunkAnchors> {
    let chunk = level.chunk_ref(host, cpos)?;
    if !chunk.loaded(host) {
        return None;
    }

    // Быстро отсеиваем чанки без единого нужного блока в палитрах секций.
    let mut interesting_sections: HashSet<i32> = HashSet::new();
    for key in [keys.lightning_rod, keys.iron_chain, keys.legacy_chain, keys.iron_bars].into_iter().flatten() {
        if let Some(ys) = chunk.sections_with_block(host, key) {
            interesting_sections.extend(ys);
        }
    }

    let mut result = ChunkAnchors { scanned_tick: now, ..Default::default() };
    if interesting_sections.is_empty() {
        return Some(result);
    }

    let sections = chunk.sections(host)?;
    let base_x = cpos[0] * 16;
    let base_z = cpos[1] * 16;

    for sec in sections {
        if !interesting_sections.contains(&sec.y) || sec.non_empty_blocks == 0 || sec.blocks.len() != 4096 {
            continue;
        }
        // Находим индексы палитры, относящиеся к трём типам якорей.
        let mut rod_idx = Vec::new();
        let mut chain_idx = Vec::new();
        let mut bars_idx = Vec::new();
        for (i, entry) in sec.block_palette.iter().enumerate() {
            match palette_block_name(entry) {
                "minecraft:lightning_rod" => rod_idx.push(i as u16),
                "minecraft:iron_chain" | "minecraft:chain" => chain_idx.push(i as u16),
                "minecraft:iron_bars" => bars_idx.push(i as u16),
                _ => {}
            }
        }
        if rod_idx.is_empty() && chain_idx.is_empty() && bars_idx.is_empty() {
            continue;
        }

        let base_y = sec.y * 16;
        for (idx, &pal) in sec.blocks.iter().enumerate() {
            let is_rod = !rod_idx.is_empty() && rod_idx.contains(&pal);
            let is_chain = !is_rod && !chain_idx.is_empty() && chain_idx.contains(&pal);
            let is_bars = !is_rod && !is_chain && !bars_idx.is_empty() && bars_idx.contains(&pal);
            if !is_rod && !is_chain && !is_bars {
                continue;
            }
            let lx = (idx & 15) as i32;
            let lz = ((idx >> 4) & 15) as i32;
            let ly = ((idx >> 8) & 15) as i32;
            let pos = [base_x + lx, base_y + ly, base_z + lz];

            if is_rod {
                if let Some(v) = validate_vane(host, level, keys, pos) {
                    result.vanes.push(v);
                }
            } else if is_chain {
                if let Some(sg) = validate_sign(host, level, keys, pos) {
                    result.signs.push(sg);
                }
            } else if is_bars && let Some(pn) = validate_pennant(host, level, keys, pos) {
                result.pennants.push(pn);
            }
        }
    }

    Some(result)
}

fn validate_vane(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys, pos: [i32; 3]) -> Option<VaneAnchor> {
    if level.block(host, pos) != keys.lightning_rod {
        return None;
    }
    // Сверху должен быть воздух — флюгер на крыше, а не в подвале или стене.
    if !level.block(host, [pos[0], pos[1] + 1, pos[2]]).is_some_and(|b| keys.is_air(b)) {
        return None;
    }
    let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
    Some(VaneAnchor { block: pos, origin: [pos[0] as f64 + 0.5, pos[1] as f64 + 1.05, pos[2] as f64 + 0.5], light })
}

fn validate_sign(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys, pos: [i32; 3]) -> Option<SignAnchor> {
    if !level.block(host, pos).is_some_and(|b| keys.is_chain(b)) {
        return None;
    }
    // Только вертикальная подвесная цепь (отсекаем горизонтальные верёвки для белья и сетей).
    if level.block_property(host, pos, "axis").as_deref() != Some("y") {
        return None;
    }
    // Под цепью должно быть 2 блока чистого воздуха.
    let air_below = level.block(host, [pos[0], pos[1] - 1, pos[2]]).is_some_and(|b| keys.is_air(b))
        && level.block(host, [pos[0], pos[1] - 2, pos[2]]).is_some_and(|b| keys.is_air(b));
    if !air_below {
        return None;
    }
    // Сбоку на уровне цепи должен быть деревянный забор-кронштейн (`spruce_fence` / `oak_fence`).
    let fence_x = level.block(host, [pos[0] + 1, pos[1], pos[2]]).is_some_and(|b| keys.is_bracket_fence(b))
        || level.block(host, [pos[0] - 1, pos[1], pos[2]]).is_some_and(|b| keys.is_bracket_fence(b));
    let fence_z = level.block(host, [pos[0], pos[1], pos[2] + 1]).is_some_and(|b| keys.is_bracket_fence(b))
        || level.block(host, [pos[0], pos[1], pos[2] - 1]).is_some_and(|b| keys.is_bracket_fence(b));
    if !fence_x && !fence_z {
        return None;
    }
    let light = sample_light(host, level, [pos[0], pos[1] - 1, pos[2]]);
    Some(SignAnchor { block: pos, origin: [pos[0] as f64 + 0.5, pos[1] as f64 + 0.04, pos[2] as f64 + 0.5], axis_x: fence_x, light })
}

fn validate_pennant(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys, pos: [i32; 3]) -> Option<PennantAnchor> {
    let bars = keys.iron_bars?;
    if level.block(host, pos) != Some(bars) {
        return None;
    }
    // Флагшток: вертикальный `iron_bars` минимум 2 блока вверх, вершина с воздухом сверху и по всем 4 сторонам.
    if level.block(host, [pos[0], pos[1] - 1, pos[2]]) != Some(bars) {
        return None;
    }
    let open_top = level.block(host, [pos[0], pos[1] + 1, pos[2]]).is_some_and(|b| keys.is_air(b));
    if !open_top {
        return None;
    }
    for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        if !level.block(host, [pos[0] + dx, pos[1], pos[2] + dz]).is_some_and(|b| keys.is_air(b)) {
            return None;
        }
    }
    let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
    // Цвета Долины: синий с золотом у Высокого Брода, багряный с золотом у Подлужья.
    let primary = if pos[0] < 0 { Part::Red } else { Part::Blue };
    Some(PennantAnchor { block: pos, origin: [pos[0] as f64 + 0.5, pos[1] as f64 + 0.90, pos[2] as f64 + 0.5], primary, light })
}

fn refresh_chunk_anchors(host: &dyn ClientHost, level: LevelRef, keys: &AnchorKeys, chunk: &mut ChunkAnchors) {
    chunk.vanes.retain_mut(|v| {
        let Some(fresh) = validate_vane(host, level, keys, v.block) else { return false };
        v.light = fresh.light;
        true
    });
    chunk.signs.retain_mut(|sg| {
        let Some(fresh) = validate_sign(host, level, keys, sg.block) else { return false };
        sg.light = fresh.light;
        sg.axis_x = fresh.axis_x;
        true
    });
    chunk.pennants.retain_mut(|pn| {
        let Some(fresh) = validate_pennant(host, level, keys, pn.block) else { return false };
        pn.light = fresh.light;
        true
    });
}

// =============================================================================
// 1. Водяное колесо мельницы Ханно (Create-стиль)
// =============================================================================

fn emit_waterwheel(batches: &mut InstanceBatches, time_sec: f64, light: LightCoords) {
    let angle = ((time_sec * WHEEL_OMEGA) % (TAU as f64)) as f32;
    let wheel_rot = mat_rot_x(angle);
    let origin = WHEEL_CENTER;

    // Вал входит в бревно в стене. Щёки вырезаны из цельных дисков.
    batches.push(Part::Beam, origin, box_in_frame(wheel_rot, [0.11, 0.0, 0.0], MAT_IDENTITY, [2.4, 0.42, 0.42]), light);
    batches.push(Part::Iron, origin, box_in_frame(wheel_rot, [1.32, 0.0, 0.0], MAT_IDENTITY, [0.12, 0.50, 0.50]), light);
    for cheek in [-0.65, 0.65] {
        batches.push(Part::Hub, origin, box_in_frame(wheel_rot, [cheek, 0.0, 0.0], mat_rot_z(PI * 0.5), [1.55, 0.34, 1.55]), light);
    }

    for i in 0..8 {
        let a = i as f32 * (TAU / 8.0);
        let spoke = mat_mul(wheel_rot, mat_rot_x(a));
        let brace = mat_mul(wheel_rot, mat_rot_x(a + TAU / 16.0));
        for cheek in [-0.65, 0.65] {
            batches.push(Part::Spoke, origin, box_in_frame(spoke, [cheek, 2.60, 0.0], MAT_IDENTITY, [0.24, 4.16, 0.28]), light);
            batches.push(Part::Brace, origin, box_in_frame(brace, [cheek, 2.55, 0.0], MAT_IDENTITY, [0.18, 0.22, 1.98]), light);
            batches.push(Part::Iron, origin, box_in_frame(spoke, [cheek, 0.68, 0.0], MAT_IDENTITY, [0.38, 0.15, 0.33]), light);
        }
    }

    // Доски обода не пересекаются даже на внутреннем радиусе.
    // На каждом стыке более широкий кованый хомут закрывает клиновидный зазор.
    for i in 0..24 {
        let a = i as f32 * (TAU / 24.0);
        let board = mat_mul(wheel_rot, mat_rot_x(a));
        let joint = mat_mul(wheel_rot, mat_rot_x(a + TAU / 48.0));
        for cheek in [-0.65, 0.65] {
            batches.push(Part::Rim, origin, box_in_frame(board, [cheek, 4.82, 0.0], MAT_IDENTITY, [0.34, 0.48, 1.19]), light);
            batches.push(Part::Iron, origin, box_in_frame(joint, [cheek, 4.85, 0.0], MAT_IDENTITY, [0.39, 0.57, 0.22]), light);
        }
    }

    // Наружный край слегка загнут вверх со стороны падающей воды.
    for i in 0..12 {
        let pad = mat_mul(wheel_rot, mat_rot_x(i as f32 * (TAU / 12.0)));
        batches.push(Part::Paddle, origin, box_in_frame(pad, [0.0, 5.17, 0.0], mat_rot_x(0.24), [1.74, 0.92, 0.16]), light);
        batches.push(Part::Beam, origin, box_in_frame(pad, [0.0, 4.68, 0.0], MAT_IDENTITY, [1.42, 0.18, 0.48]), light);
    }
}

// =============================================================================
// 2. Вращающийся каменный жернов внутри мельницы Ханно
// =============================================================================

fn emit_millstone(batches: &mut InstanceBatches, origin: [f64; 3], time_sec: f64, light: LightCoords) {
    let angle = -((time_sec * MILLSTONE_OMEGA) % (TAU as f64)) as f32;
    let spin = mat_rot_y(angle);

    // Нижний камень неподвижен. Верхний — один диск с единой насечкой.
    batches.push(Part::Runner, origin, box_in_frame(MAT_IDENTITY, [0.0, 0.085, 0.0], MAT_IDENTITY, [2.08, 0.17, 2.08]), light);
    batches.push(Part::Runner, origin, box_in_frame(spin, [0.0, 0.345, 0.0], MAT_IDENTITY, [2.0, 0.36, 2.0]), light);

    // Вал доходит до подпятника в потолочной балке. Четыре коротких
    // плеча входят в вал, не накладываясь друг на друга в центре.
    batches.push(Part::Spoke, origin, box_in_frame(spin, [0.0, 1.73, 0.0], MAT_IDENTITY, [0.28, 2.50, 0.28]), light);
    batches.push(Part::Pitch, origin, box_in_frame(MAT_IDENTITY, [0.0, 2.91, 0.0], MAT_IDENTITY, [0.60, 0.18, 0.60]), light);
    for i in 0..4 {
        let arm = mat_mul(spin, mat_rot_y(i as f32 * PI * 0.5));
        batches.push(Part::Oak, origin, box_in_frame(arm, [0.38, 0.58, 0.0], MAT_IDENTITY, [0.52, 0.12, 0.18]), light);
        batches.push(Part::Iron, origin, box_in_frame(arm, [0.53, 0.62, 0.0], MAT_IDENTITY, [0.09, 0.09, 0.09]), light);
    }

    // Цевочная шестерня из двух щёк с деревянными пальцами.
    for y in [1.97, 2.23] {
        batches.push(Part::Hub, origin, box_in_frame(spin, [0.0, y, 0.0], MAT_IDENTITY, [0.86, 0.10, 0.86]), light);
    }
    for i in 0..8 {
        let tooth = mat_mul(spin, mat_rot_y(i as f32 * TAU / 8.0));
        batches.push(Part::Oak, origin, box_in_frame(tooth, [0.30, 2.10, 0.0], MAT_IDENTITY, [0.09, 0.21, 0.09]), light);
    }
}

// =============================================================================
// 3. Кованый флюгер на крышах (`lightning_rod`)
// =============================================================================

fn emit_weathervane(batches: &mut InstanceBatches, origin: [f64; 3], time_sec: f64, light: LightCoords) {
    let (wind_dir, strength, _) = wind_sample(time_sec, origin[0], origin[2]);
    let phase = (origin[0] * 0.21 + origin[2] * 0.17) as f32;
    let flutter = 0.09 * strength * (time_sec as f32 * 2.2 + phase).sin();
    let yaw = wind_dir + flutter;
    let rot = mat_rot_y(yaw);

    // Неподвижная крестовина сторон света под стрелой.
    batches.push(Part::Pin, origin, box_in_frame(MAT_IDENTITY, [0.0, 0.06, 0.0], mat_rot_z(PI * 0.5), [0.05, 0.62, 0.05]), light);
    for end in [-0.17, 0.17] {
        batches.push(Part::Pin, origin, box_in_frame(MAT_IDENTITY, [0.0, 0.06, end], mat_rot_x(PI * 0.5), [0.05, 0.29, 0.05]), light);
    }

    // Вертикальный шпиндель.
    batches.push(Part::Pin, origin, box_in_frame(rot, [0.0, 0.15, 0.0], MAT_IDENTITY, [0.07, 0.48, 0.07]), light);

    // Горизонтальная стрела.
    batches.push(Part::Pin, origin, box_in_frame(rot, [0.0, 0.30, 0.04], mat_rot_x(PI * 0.5), [0.06, 1.32, 0.06]), light);

    // Наконечник стрелы (+Z, указывает в сторону ветра).
    batches.push(Part::Iron, origin, box_in_frame(rot, [0.0, 0.30, 0.68], mat_rot_x(FRAC_PI_4), [0.07, 0.22, 0.22]), light);
    batches.push(Part::Iron, origin, box_in_frame(rot, [0.0, 0.30, 0.78], mat_rot_x(FRAC_PI_4), [0.05, 0.12, 0.12]), light);

    // Хвостовое оперение (-Z): тёмная деревянно-железная лопасть с раздвоенным хвостом.
    batches.push(Part::Pitch, origin, box_in_frame(rot, [0.0, 0.30, -0.48], MAT_IDENTITY, [0.05, 0.30, 0.36]), light);
    batches.push(Part::Pitch, origin, box_in_frame(rot, [0.0, 0.42, -0.76], MAT_IDENTITY, [0.05, 0.14, 0.20]), light);
    batches.push(Part::Pitch, origin, box_in_frame(rot, [0.0, 0.18, -0.76], MAT_IDENTITY, [0.05, 0.14, 0.20]), light);
}

// =============================================================================
// 4. Колодезный ворот и покачивающееся ведро в Подлужье
// =============================================================================

fn emit_well_windlass(batches: &mut InstanceBatches, pivot: [f64; 3], time_sec: f64, light: LightCoords) {
    let t = time_sec as f32;
    // Плавное живое покачивание-подкручивание барабана.
    let drum_angle = 0.34 * (t * 0.42).sin() + 0.14 * (t * 0.97 + 0.6).sin();
    let drum_rot = mat_rot_x(drum_angle);

    // Две неподвижные поперечины опираются на угловые столбы колодца.
    for x in [-1.0, 1.0] {
        batches.push(Part::Brace, pivot, box_in_frame(MAT_IDENTITY, [x, 0.0, 0.0], MAT_IDENTITY, [0.18, 0.24, 1.97]), light);
        batches.push(Part::Iron, pivot, box_in_frame(MAT_IDENTITY, [x, 0.0, 0.0], MAT_IDENTITY, [0.22, 0.43, 0.43]), light);
    }
    batches.push(Part::Windlass, pivot, box_in_frame(drum_rot, [0.0; 3], MAT_IDENTITY, [2.25, 0.32, 0.32]), light);
    batches.push(Part::Pin, pivot, box_in_frame(drum_rot, [1.16, -0.17, 0.0], MAT_IDENTITY, [0.10, 0.44, 0.10]), light);
    batches.push(Part::Oak, pivot, box_in_frame(drum_rot, [1.36, -0.34, 0.0], MAT_IDENTITY, [0.42, 0.12, 0.12]), light);

    // Верёвка сходит с кромки, на угол поворота выдаётся длина дуги.
    // Ведро движется вместе с дужкой, верх верёвки остаётся у намотки.
    let swing_z = pendulum_angle(time_sec, pivot[0], pivot[2], 1.55, 0.10);
    let swing_x = pendulum_angle(time_sec + 1.7, pivot[0] + 11.0, pivot[2], 1.28, 0.045);
    let pivot_rot = mat_mul(mat_translate(0.0, 0.0, 0.145), mat_mul(mat_rot_z(swing_z), mat_rot_x(swing_x)));
    let length = 0.90 + 0.16 * drum_angle;
    let height = 13.0 / 16.0;
    batches.push(Part::Rope, pivot, box_in_frame(pivot_rot, [0.0, -length * 0.5, 0.0], MAT_IDENTITY, [0.066, length + 0.04, 0.066]), light);
    batches.push(Part::Bucket, pivot, box_in_frame(pivot_rot, [0.0, -length - height * 0.5, 0.0], MAT_IDENTITY, [0.5, height, 0.5]), light);
}

// =============================================================================
// 5. Плавно покачивающиеся на воде деревянные лодки-плоскодонки
// =============================================================================

fn emit_boat(batches: &mut InstanceBatches, base_origin: [f64; 3], base_yaw: f32, phase: f32, time_sec: f64, light: LightCoords) {
    let t = time_sec as f32;
    let bob = 0.055 * (0.65 * (t * 1.35 + phase).sin() + 0.35 * (t * 2.15 + phase * 1.7).sin());
    let roll = (3.5_f32.to_radians()) * (0.70 * (t * 1.10 + phase + 0.4).sin() + 0.30 * (t * 1.85 + phase).sin());
    let pitch = (2.0_f32.to_radians()) * (0.70 * (t * 0.88 + phase + 1.3).sin() + 0.30 * (t * 1.62 + phase).sin());
    let yaw = base_yaw + (4.2_f32.to_radians()) * (t * 0.37 + phase * 0.8).sin();

    let origin = [base_origin[0], base_origin[1] + f64::from(bob), base_origin[2]];
    let boat_rot = mat_mul(mat_rot_y(yaw), mat_mul(mat_rot_x(pitch), mat_rot_z(roll)));

    // Плоское днище и загнутые вверх нос/корма.
    batches.push(Part::Floor, origin, box_in_frame(boat_rot, [0.0, 0.0, 0.0], MAT_IDENTITY, [0.96, 0.12, 1.92]), light);
    batches.push(Part::Oak, origin, box_in_frame(boat_rot, [0.0, 0.10, 1.06], mat_rot_x(-0.34), [0.99, 0.11, 0.36]), light);
    batches.push(Part::Oak, origin, box_in_frame(boat_rot, [0.0, 0.10, -1.06], mat_rot_x(0.34), [0.99, 0.11, 0.36]), light);

    // Слегка разваленные борта из тёмного дуба.
    batches.push(Part::Rim, origin, box_in_frame(boat_rot, [0.52, 0.21, 0.0], mat_rot_z(-0.14), [0.11, 0.38, 2.26]), light);
    batches.push(Part::Rim, origin, box_in_frame(boat_rot, [-0.52, 0.21, 0.0], mat_rot_z(0.14), [0.11, 0.38, 2.26]), light);
    // Носовая и кормовая стенки + железное кольцо привязи на носу.
    batches.push(Part::Pitch, origin, box_in_frame(boat_rot, [0.0, 0.24, 1.14], mat_rot_x(-0.22), [1.04, 0.34, 0.11]), light);
    batches.push(Part::Pitch, origin, box_in_frame(boat_rot, [0.0, 0.24, -1.14], mat_rot_x(0.22), [1.04, 0.34, 0.11]), light);
    batches.push(Part::Iron, origin, box_in_frame(boat_rot, [0.0, 0.34, 1.24], MAT_IDENTITY, [0.12, 0.12, 0.12]), light);

    // Две поперечные лавки.
    batches.push(Part::Oak, origin, box_in_frame(boat_rot, [0.0, 0.24, 0.38], MAT_IDENTITY, [0.97, 0.09, 0.26]), light);
    batches.push(Part::Oak, origin, box_in_frame(boat_rot, [0.0, 0.24, -0.40], MAT_IDENTITY, [0.97, 0.09, 0.26]), light);

    // Лежащее наискосок деревянное весло (черенок + лопасть).
    let oar_rot = mat_rot_y(0.24);
    batches.push(Part::Brace, origin, box_in_frame(boat_rot, [0.148, 0.319, 0.184], oar_rot, [0.07, 0.07, 1.44]), light);
    batches.push(Part::Oak, origin, box_in_frame(boat_rot, [-0.072, 0.319, -0.716], oar_rot, [0.22, 0.05, 0.46]), light);
}

// =============================================================================
// 6А. Подвесная качающаяся вывеска
// =============================================================================

fn emit_hanging_sign(batches: &mut InstanceBatches, origin: [f64; 3], axis_x: bool, time_sec: f64, light: LightCoords) {
    // Маятниковое качание ±8..14° вокруг оси кронштейна.
    let swing = pendulum_angle(time_sec, origin[0], origin[2], 2.05, 13.5_f32.to_radians());
    // Базовая ориентация: ширина доски вдоль оси кронштейна.
    let base_rot = if axis_x { MAT_IDENTITY } else { mat_rot_y(PI * 0.5) };
    let swing_rot = if axis_x { mat_rot_x(swing) } else { mat_rot_z(swing) };
    let sign_rot = mat_mul(swing_rot, base_rot);

    // Верхняя скоба соединяет оба ушка с единственной цепью посередине.
    batches.push(Part::Pin, origin, box_in_frame(sign_rot, [0.0, -0.02, 0.0], mat_rot_z(PI * 0.5), [0.065, 0.66, 0.078]), light);
    for sx in [-0.28f32, 0.28f32] {
        batches.push(Part::Pin, origin, box_in_frame(sign_rot, [sx, -0.10, 0.0], MAT_IDENTITY, [0.06, 0.24, 0.06]), light);
    }
    // Верхняя и нижняя планки тёмной рамы.
    batches.push(Part::Pitch, origin, box_in_frame(sign_rot, [0.0, -0.22, 0.0], MAT_IDENTITY, [0.88, 0.10, 0.11]), light);
    batches.push(Part::Pitch, origin, box_in_frame(sign_rot, [0.0, -0.72, 0.0], MAT_IDENTITY, [0.88, 0.10, 0.11]), light);
    // Левый и правый бруски рамы.
    batches.push(Part::Pitch, origin, box_in_frame(sign_rot, [-0.39, -0.47, 0.0], MAT_IDENTITY, [0.10, 0.40, 0.11]), light);
    batches.push(Part::Pitch, origin, box_in_frame(sign_rot, [0.39, -0.47, 0.0], MAT_IDENTITY, [0.10, 0.40, 0.11]), light);
    // Светлая дубовая доска в центре.
    batches.push(Part::Sign, origin, box_in_frame(sign_rot, [0.0, -0.47, 0.0], MAT_IDENTITY, [0.70, 0.42, 0.07]), light);
}

// =============================================================================
// 6Б. Трёхсегментный развевающийся на ветру вымпел (шарнирная волна ткани)
// =============================================================================

/// Расчёт шарнирной 3-сегментной волны вымпела: возвращает для каждого сегмента
/// `(center_xz, yaw_rad, length, height)`.
pub fn pennant_segments(time_sec: f64, origin: [f64; 3]) -> [([f32; 2], f32, f32, f32); 3] {
    let (wind_dir, strength, _) = wind_sample(time_sec, origin[0], origin[2]);
    let t = time_sec as f32;
    let phase = (origin[0] * 0.19 + origin[2] * 0.27) as f32;
    let omega = 4.2 + 1.4 * strength;
    let base_amp = 0.14 + 0.14 * strength;

    let lengths = [0.68f32, 0.64f32, 0.56f32];
    let heights = [0.64f32, 0.48f32, 0.30f32];
    let lags = [0.0f32, 1.15f32, 2.30f32];
    let gains = [1.0f32, 1.45f32, 1.95f32];

    let mut out = [([0.0f32; 2], 0.0f32, 0.0f32, 0.0f32); 3];
    let mut tip = [0.0f32, 0.0f32];
    for i in 0..3 {
        let wave = base_amp * gains[i] * (t * omega - lags[i] + phase).sin();
        let yaw = wind_dir + wave;
        let len = lengths[i];
        // Направление сегмента по локальной оси +Z после mat_rot_y(yaw): [sin(yaw), cos(yaw)].
        let (s, c) = yaw.sin_cos();
        let center = [tip[0] + s * (len * 0.5), tip[1] + c * (len * 0.5)];
        tip = [tip[0] + s * len, tip[1] + c * len];
        out[i] = (center, yaw, len, heights[i]);
    }
    out
}

fn emit_pennant(batches: &mut InstanceBatches, origin: [f64; 3], primary: Part, time_sec: f64, light: LightCoords) {
    // Золотистое навершие флагштока.
    batches.push(Part::Gold, origin, box_in_frame(MAT_IDENTITY, [0.0, 0.14, 0.0], MAT_IDENTITY, [0.16, 0.16, 0.16]), light);

    let segs = pennant_segments(time_sec, origin);
    for (idx, (center, yaw, len, height)) in segs.into_iter().enumerate() {
        let y = -0.26 - idx as f32 * 0.03;
        let rot = mat_rot_y(yaw);
        // Даже когда вымпел распрямляется, соседние полотнища не лежат в одной плоскости.
        let width = 0.07 - idx as f32 * 0.012;
        let centered = mat_mul(mat_scale(width, height, len + 0.04), mat_translate(-0.5, -0.5, -0.5));
        let m = mat_mul(mat_translate(center[0], y, center[1]), mat_mul(rot, centered));
        batches.push(primary, origin, m, light);

        // Золотистая кайма по верхнему краю вымпела (и кончик хвоста).
        let trim_h = if idx == 2 { height * 0.45 } else { 0.11 };
        let trim_y = y + (height - trim_h) * 0.5 + 0.01;
        let trim_centered = mat_mul(mat_scale(width + 0.018, trim_h, len + 0.06), mat_translate(-0.5, -0.5, -0.5));
        let tm = mat_mul(mat_translate(center[0], trim_y, center[1]), mat_mul(rot, trim_centered));
        batches.push(Part::Gold, origin, tm, light);
    }
}

// =============================================================================
// Unit-тесты
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn centered_box_rotates_around_its_own_center_without_drift() {
        for deg in [0.0f32, 37.0, 90.0, 143.0, 270.0, 359.5] {
            let rad = deg.to_radians();
            for rot in [mat_rot_x(rad), mat_rot_y(rad), mat_rot_z(rad)] {
                let m = box_in_frame(rot, [0.0, 0.0, 0.0], MAT_IDENTITY, [1.5, 0.6, 0.4]);
                let c = mat_apply(m, [0.5, 0.5, 0.5]);
                assert!(approx(c[0], 0.0, 1e-5) && approx(c[1], 0.0, 1e-5) && approx(c[2], 0.0, 1e-5), "deg={deg}, c={c:?}");
            }
        }
    }

    #[test]
    fn wheel_turns_with_falling_water_and_stays_centered() {
        let rotation = mat_rot_x((WHEEL_OMEGA * 0.1) as f32);
        assert!(mat_apply(rotation, [0.0, 0.0, -5.5])[1] < 0.0);
        assert!(mat_apply(rotation, [0.0, -5.5, 0.0])[2] > 0.0);

        // Центр масс всех 24 сегментов обода и 12 лопаток остаётся строго в [0, 0, 0] на любом угле.
        let mut batches = InstanceBatches::default();
        emit_waterwheel(&mut batches, 7.35, LightCoords::FULL_BRIGHT);
        assert!(batches.total > 100 && batches.total < 300, "ожидалась многокомпонентная сборка колеса, получено {}", batches.total);

        let rim = &batches.buckets[Part::Rim as usize];
        let mut sum = [0.0f64; 3];
        for inst in rim {
            let c = mat_apply(inst.transform, [0.5, 0.5, 0.5]);
            sum[0] += f64::from(c[0]);
            sum[1] += f64::from(c[1]);
            sum[2] += f64::from(c[2]);
            assert!(inst.transform.iter().all(|v| v.is_finite()));
        }
        let n = rim.len() as f64;
        assert!((sum[0] / n).abs() < 1e-4 && (sum[1] / n).abs() < 1e-4 && (sum[2] / n).abs() < 1e-4, "смещение центра масс: {sum:?}");
    }

    #[test]
    fn kinetic_models_have_own_skins_and_nonintersecting_solids() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/saga_moves");
        for (index, (part, name)) in Part::ALL.into_iter().enumerate() {
            assert_eq!(index, part as usize);
            let path = root.join(format!("models/block/kinetic/{name}.json"));
            let model: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let solids = model["elements"].as_array().unwrap();
            assert!(!solids.is_empty(), "{name}");
            for (i, solid) in solids.iter().enumerate() {
                for face in solid["faces"].as_object().unwrap().values() {
                    let key = face["texture"].as_str().unwrap().strip_prefix('#').unwrap();
                    let own = model["textures"][key].as_str().unwrap().strip_prefix("saga_moves:block/kinetic/").unwrap();
                    assert!(root.join(format!("textures/block/kinetic/{own}.png")).is_file(), "{name}: {own}");
                    assert!(face["uv"].as_array().unwrap().iter().all(|c| (0.0..=16.0).contains(&c.as_f64().unwrap())));
                }
                for other in &solids[..i] {
                    let apart = (0..3).any(|axis: usize| {
                        solid["from"][axis].as_f64().unwrap() >= other["to"][axis].as_f64().unwrap()
                            || other["from"][axis].as_f64().unwrap() >= solid["to"][axis].as_f64().unwrap()
                    });
                    assert!(apart, "наложение внутри {name}, часть {i}");
                }
            }
        }
    }

    #[test]
    fn paddle_enters_fall_and_clears_riverbed_throughout_turn() {
        let mut batches = InstanceBatches::default();
        for degree in 0..360 {
            batches.clear();
            emit_waterwheel(&mut batches, f64::from(degree).to_radians() / WHEEL_OMEGA.abs(), LightCoords::FULL_BRIGHT);
            let mut wet = false;
            for paddle in &batches.buckets[Part::Paddle as usize] {
                for z in [0.0, 1.0] {
                    let [_, dy, dz] = mat_apply(paddle.transform, [0.5, 1.0, z]);
                    let y = paddle.origin[1] + f64::from(dy);
                    let z = paddle.origin[2] + f64::from(dz);
                    assert!(y > 60.0, "лопатка в гравии при {degree}°");
                    wet |= (63.0..67.6).contains(&y) && (80.0..81.0).contains(&z);
                }
            }
            assert!(wet, "струя не достаёт до лопаток при {degree}°");
        }
    }

    #[test]
    fn bucket_follows_rope_inside_well() {
        let mut batches = InstanceBatches::default();
        for step in 0..600 {
            batches.clear();
            emit_well_windlass(&mut batches, [-145.5, 72.46, 53.5], f64::from(step) / 10.0, LightCoords::FULL_BRIGHT);
            let bucket = batches.buckets[Part::Bucket as usize][0].transform;
            let rope = batches.buckets[Part::Rope as usize][0].transform;
            let handle = mat_apply(bucket, [0.5, 1.0, 0.5]);
            let knot = mat_apply(rope, [0.5, 0.0, 0.5]);
            assert!((0..3).all(|axis| (handle[axis] - knot[axis]).abs() < 0.03));
            for x in [0.0, 1.0] {
                for z in [0.0, 1.0] {
                    let [dx, _, dz] = mat_apply(bucket, [x, 0.0, z]);
                    assert!(dx.abs() < 0.5 && dz.abs() < 0.5, "ведро задевает камень: {dx}, {dz}");
                }
            }
        }
    }

    #[test]
    fn continuous_time_and_angle_have_no_tick_jumps() {
        let t_end = continuous_time_sec(100, 0.999);
        let t_next = continuous_time_sec(101, 0.001);
        assert!((t_next - t_end).abs() < 0.001, "разрыв времени на границе тика: {t_end} -> {t_next}");
        let a1 = (t_end * WHEEL_OMEGA) as f32;
        let a2 = (t_next * WHEEL_OMEGA) as f32;
        assert!((a2 - a1).abs() < 0.001, "скачок угла колеса: {a1} -> {a2}");
    }

    #[test]
    fn pendulum_stays_bounded_and_oscillates() {
        let max_rad = 13.5_f32.to_radians();
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for step in 0..400 {
            let t = step as f64 * 0.05;
            let a = pendulum_angle(t, 12.5, -34.5, 2.05, max_rad);
            assert!(a.is_finite() && a.abs() <= max_rad + 1e-6, "маятник вышел за пределы: {a}");
            min_v = min_v.min(a);
            max_v = max_v.max(a);
        }
        assert!(min_v < -0.05 && max_v > 0.05, "маятник должен качаться в обе стороны: [{min_v}, {max_v}]");
    }

    #[test]
    fn pennant_wave_segments_stay_hinged_and_propagate_phase() {
        let segs = pennant_segments(3.25, [120.5, 84.9, -10.5]);
        // Сегмент 1 начинается точно в конце сегмента 0, сегмент 2 — в конце сегмента 1.
        for i in 0..2 {
            let (c0, y0, l0, _) = segs[i];
            let (c1, y1, l1, _) = segs[i + 1];
            let tip0 = [c0[0] + y0.sin() * (l0 * 0.5), c0[1] + y0.cos() * (l0 * 0.5)];
            let start1 = [c1[0] - y1.sin() * (l1 * 0.5), c1[1] - y1.cos() * (l1 * 0.5)];
            assert!(approx(tip0[0], start1[0], 1e-5) && approx(tip0[1], start1[1], 1e-5), "разрыв шарнира {i}: {tip0:?} vs {start1:?}");
        }
        // На разных фазах углы сегментов различаются (живая бегущая волна ткани).
        let diff_exists = (0..40).any(|k| {
            let s = pennant_segments(k as f64 * 0.1, [120.5, 84.9, -10.5]);
            (s[0].1 - s[2].1).abs() > 0.08
        });
        assert!(diff_exists, "сегменты вымпела должны идти с фазовым сдвигом");
    }

    #[test]
    fn distance_culling_respects_large_and_small_radii() {
        let cam = [0.0, 64.0, 0.0];
        assert!(within_cull(cam, [95.0, 64.0, 0.0], CULL_LARGE_SQ));
        assert!(!within_cull(cam, [97.0, 64.0, 0.0], CULL_LARGE_SQ));
        assert!(within_cull(cam, [63.5, 64.0, 0.0], CULL_SMALL_SQ));
        assert!(!within_cull(cam, [65.0, 64.0, 0.0], CULL_SMALL_SQ));
    }

    #[test]
    fn empty_state_without_anchors_emits_zero_instances() {
        let state = KineticState::default();
        assert!(state.wheel.is_none());
        assert!(state.millstone.is_none());
        assert!(state.well.is_none());
        assert!(state.boats.is_empty());
        assert!(state.chunks.is_empty());
        assert_eq!(state.batches.total, 0);
    }

    #[test]
    fn palette_block_name_strips_state_properties() {
        assert_eq!(palette_block_name("minecraft:lightning_rod[facing=up,powered=false]"), "minecraft:lightning_rod");
        assert_eq!(palette_block_name("minecraft:iron_chain[axis=y,waterlogged=false]"), "minecraft:iron_chain");
        assert_eq!(palette_block_name("minecraft:iron_bars"), "minecraft:iron_bars");
    }
}
