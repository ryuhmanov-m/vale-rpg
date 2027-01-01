//! Живые клиентские частицы Долины (0 нагрузки на сервер):
//! 1. Осенний листопад под листвой.
//! 2. Водяная пыль и брызги у водяного колеса Ханно, фонтана Высокого Брода и `bubble_column`.
//! 3. Искры и угольки у горящих кузниц, печей и костров.
//! 4. Сумеречные и ночные светлячки у воды и камыша.
//! 5. Золотая пыльца у пасек в солнечный день.

use mod_api::*;
use std::sync::{LazyLock, Mutex, OnceLock};

/// Верхний порог живых частиц на клиенте, после которого фоновый эмбиент притихает.
const MAX_AMBIENT_PARTICLES: u32 = 1100;
/// Дистанция, ближе которой работают водяные брызги ориентиров (мельница, фонтан).
const WATER_EFFECT_RADIUS_SQ: f64 = 48.0 * 48.0;

/// Начало и конец окна светлячков (сумерки и ночь) по `day_time % 24000`.
pub const FIREFLY_TIME_START: i64 = 12_300;
pub const FIREFLY_TIME_END: i64 = 23_200;

/// Осенняя палитра для листопада: золото `#D99B26`, янтарь `#C96A1E`, охра `#B84B1C`, медь `#D17D24`.
pub const AUTUMN_PALETTE_HEX: [u32; 4] = [0xD99B26, 0xC96A1E, 0xB84B1C, 0xD17D24];

/// Преобразование `0xRRGGBB` в нормализованный `[r, g, b]`.
#[inline]
pub const fn hex_to_rgb(hex: u32) -> [f32; 3] {
    [((hex >> 16) & 0xFF) as f32 / 255.0, ((hex >> 8) & 0xFF) as f32 / 255.0, (hex & 0xFF) as f32 / 255.0]
}

/// Выбор осеннего оттенка из палитры по индексу.
#[inline]
pub const fn autumn_rgb(index: usize) -> [f32; 3] {
    hex_to_rgb(AUTUMN_PALETTE_HEX[index % AUTUMN_PALETTE_HEX.len()])
}

/// Попадает ли время суток мира в сумеречно-ночное окно светлячков.
#[inline]
pub const fn is_firefly_time(day_time: i64) -> bool {
    let t = day_time.rem_euclid(24_000);
    t >= FIREFLY_TIME_START && t <= FIREFLY_TIME_END
}

/// Зарегистрированные ключи ванильных частиц (только те, что реально есть в реестре игры).
struct ParticlePalette {
    tinted_leaves: Option<ParticleKey>,
    pale_oak_leaves: Option<ParticleKey>,
    cherry_leaves: Option<ParticleKey>,
    dust: Option<ParticleKey>,
    splash: Option<ParticleKey>,
    cloud: Option<ParticleKey>,
    lava: Option<ParticleKey>,
    small_flame: Option<ParticleKey>,
    flame: Option<ParticleKey>,
    firefly: Option<ParticleKey>,
    end_rod: Option<ParticleKey>,
}

static PARTICLES: OnceLock<ParticlePalette> = OnceLock::new();

/// Регистрация ключей частиц с проверкой по реестру `minecraft:particle_type`,
/// чтобы отсутствие новой ванильной частицы никогда не сорвало загрузку мода.
pub fn register(r: &mut dyn Registrar, ctx: &RegistrationContext) {
    let known = ctx.registry("minecraft:particle_type").ok();
    let mut try_key = |id: &str, required_if_unknown: bool| -> Option<ParticleKey> {
        match &known {
            Some(list) => list.iter().any(|s| s == id).then(|| r.particle_key(id)),
            None => required_if_unknown.then(|| r.particle_key(id)),
        }
    };

    let palette = ParticlePalette {
        tinted_leaves: try_key("minecraft:tinted_leaves", false),
        pale_oak_leaves: try_key("minecraft:pale_oak_leaves", false),
        cherry_leaves: try_key("minecraft:cherry_leaves", false),
        dust: try_key("minecraft:dust", true),
        splash: try_key("minecraft:splash", true),
        cloud: try_key("minecraft:cloud", true),
        lava: try_key("minecraft:lava", true),
        small_flame: try_key("minecraft:small_flame", true),
        flame: try_key("minecraft:flame", true),
        firefly: try_key("minecraft:firefly", false),
        end_rod: try_key("minecraft:end_rod", true),
    };
    let _ = PARTICLES.set(palette);
}

/// Кэш `BlockKey` для мгновенного отсечения в `block_animate_tick` (до 1 334 вызовов за тик).
struct AmbientKeys {
    air: Option<BlockKey>,
    cave_air: Option<BlockKey>,
    water: Option<BlockKey>,
    // Листва
    oak_leaves: Option<BlockKey>,
    birch_leaves: Option<BlockKey>,
    dark_oak_leaves: Option<BlockKey>,
    acacia_leaves: Option<BlockKey>,
    spruce_leaves: Option<BlockKey>,
    // Пузырьки
    bubble_column: Option<BlockKey>,
    // Очаги и кузница
    campfire: Option<BlockKey>,
    soul_campfire: Option<BlockKey>,
    blast_furnace: Option<BlockKey>,
    smoker: Option<BlockKey>,
    furnace: Option<BlockKey>,
    // Светлячки
    sugar_cane: Option<BlockKey>,
    short_grass: Option<BlockKey>,
    lily_pad: Option<BlockKey>,
    seagrass: Option<BlockKey>,
    tall_seagrass: Option<BlockKey>,
    lantern: Option<BlockKey>,
    firefly_bush: Option<BlockKey>,
    // Пасеки
    beehive: Option<BlockKey>,
    bee_nest: Option<BlockKey>,
}

impl AmbientKeys {
    fn resolve(host: &dyn ClientHost) -> Self {
        let k = |id: &str| host.block_key(id);
        Self {
            air: k("minecraft:air"),
            cave_air: k("minecraft:cave_air"),
            water: k("minecraft:water"),
            oak_leaves: k("minecraft:oak_leaves"),
            birch_leaves: k("minecraft:birch_leaves"),
            dark_oak_leaves: k("minecraft:dark_oak_leaves"),
            acacia_leaves: k("minecraft:acacia_leaves"),
            spruce_leaves: k("minecraft:spruce_leaves"),
            bubble_column: k("minecraft:bubble_column"),
            campfire: k("minecraft:campfire"),
            soul_campfire: k("minecraft:soul_campfire"),
            blast_furnace: k("minecraft:blast_furnace"),
            smoker: k("minecraft:smoker"),
            furnace: k("minecraft:furnace"),
            sugar_cane: k("minecraft:sugar_cane"),
            short_grass: k("minecraft:short_grass"),
            lily_pad: k("minecraft:lily_pad"),
            seagrass: k("minecraft:seagrass"),
            tall_seagrass: k("minecraft:tall_seagrass"),
            lantern: k("minecraft:lantern"),
            firefly_bush: k("minecraft:firefly_bush"),
            beehive: k("minecraft:beehive"),
            bee_nest: k("minecraft:bee_nest"),
        }
    }

    #[inline]
    fn is_water(&self, key: BlockKey) -> bool {
        self.water == Some(key)
    }

    #[inline]
    fn is_broadleaf(&self, key: BlockKey) -> bool {
        self.oak_leaves == Some(key)
            || self.birch_leaves == Some(key)
            || self.dark_oak_leaves == Some(key)
            || self.acacia_leaves == Some(key)
    }

    #[inline]
    fn is_spruce(&self, key: BlockKey) -> bool {
        self.spruce_leaves == Some(key)
    }

    #[inline]
    fn is_campfire(&self, key: BlockKey) -> bool {
        self.campfire == Some(key) || self.soul_campfire == Some(key)
    }

    #[inline]
    fn is_furnace(&self, key: BlockKey) -> bool {
        self.blast_furnace == Some(key) || self.smoker == Some(key) || self.furnace == Some(key)
    }

    #[inline]
    fn is_wet_firefly_plant(&self, key: BlockKey) -> bool {
        self.sugar_cane == Some(key)
            || self.lily_pad == Some(key)
            || self.seagrass == Some(key)
            || self.tall_seagrass == Some(key)
            || self.firefly_bush == Some(key)
    }

    #[inline]
    fn is_near_water_firefly_host(&self, key: BlockKey) -> bool {
        self.short_grass == Some(key) || self.lantern == Some(key)
    }

    #[inline]
    fn is_hive(&self, key: BlockKey) -> bool {
        self.beehive == Some(key) || self.bee_nest == Some(key)
    }
}

#[derive(Default)]
struct AmbientState {
    keys: Option<AmbientKeys>,
    tick_counter: u64,
    is_firefly_window: bool,
    is_raining: bool,
    /// Подтверждённая точка водной струи фонтана Высокого Брода (None в `probe`).
    fountain_jet: Option<[f64; 3]>,
    last_fountain_check: u64,
    /// Локальный быстрый LCG для клиентского `tick` без системного RNG.
    rng: u64,
}

impl AmbientState {
    fn next_f64(&mut self) -> f64 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    fn next_signed(&mut self) -> f64 {
        self.next_f64() * 2.0 - 1.0
    }
}

static AMBIENT: LazyLock<Mutex<AmbientState>> =
    LazyLock::new(|| Mutex::new(AmbientState { rng: 0xA2C0_9E37_79B9_7F4A, ..Default::default() }));

/// Сброс состояния при выходе или выгрузке мира.
pub fn forget() {
    let mut s = AMBIENT.lock().unwrap();
    s.fountain_jet = None;
    s.last_fountain_check = 0;
    s.is_firefly_window = false;
    s.is_raining = false;
}

/// Лёгкий клиентский тик: обновляет флаг ночи/дождя и испускает брызги колеса и фонтана.
pub fn tick(host: &mut dyn ClientHost) {
    let Some(level) = host.client_session().client_level() else { return };
    let Some(player_pos) = host.local_player().and_then(|p| p.entity().position(host)) else { return };
    let Some(palette) = PARTICLES.get() else { return };

    let mut s = AMBIENT.lock().unwrap();
    s.tick_counter = s.tick_counter.wrapping_add(1);
    let now = s.tick_counter;
    if s.keys.is_none() {
        s.keys = Some(AmbientKeys::resolve(host));
    }

    // Раз в 10 тиков обновляем окно светлячков и дождь.
    if now == 1 || now.is_multiple_of(10) {
        if let Some(day_time) = level.day_time(host) {
            s.is_firefly_window = is_firefly_time(day_time);
        }
        s.is_raining = level.is_raining(host).unwrap_or(false);
    }

    // Раз в 20 тиков проверяем наличие воды в фонтане Высокого Брода (если игрок рядом).
    if now.wrapping_sub(s.last_fountain_check) >= 20 {
        s.last_fountain_check = now;
        let keys = s.keys.as_ref().unwrap();
        s.fountain_jet = detect_fountain(host, level, keys, player_pos);
    }

    // Не перегружаем сцену частицами.
    if host.particle_count() >= MAX_AMBIENT_PARTICLES {
        return;
    }

    // 1. Водяная пыль и брызги у водяного колеса мельницы Ханно (только при подтверждённом якоре колеса).
    let wheel_pos = crate::kinetic::WHEEL_CENTER;
    if crate::kinetic::mill_wheel_active() && dist_sq(player_pos, wheel_pos) <= WATER_EFFECT_RADIUS_SQ {
        if let Some(splash) = palette.splash {
            let opt = ParticleOptions::simple(splash);
            // Падение струи сверху с севера [44.0, 63.3, 80.5] и на гребне лопаток.
            if now.is_multiple_of(2) {
                let px = 44.0 + s.next_signed() * 0.65;
                let py = 63.3 + s.next_signed() * 0.35;
                let pz = 80.5 + s.next_signed() * 0.35;
                let vel = [s.next_signed() * 0.06, 0.08 + s.next_f64() * 0.08, 0.04 + s.next_f64() * 0.06];
                host.add_particle(&opt, [px, py, pz], vel);
            }
            // На выходе лопаток из воды брызги летят за нижней кромкой на юг (+Z).
            if now.is_multiple_of(2) {
                let px = 44.0 + s.next_signed() * 0.78;
                let py = 62.90 + s.next_f64() * 0.35;
                let pz = wheel_pos[2] + 4.5 + s.next_signed() * 0.40;
                let vel = [s.next_signed() * 0.05, 0.06 + s.next_f64() * 0.07, 0.06 + s.next_f64() * 0.06];
                host.add_particle(&opt, [px, py, pz], vel);
            }
        }
        // Лёгкая влажная дымка раз в 8 тиков.
        if now.is_multiple_of(8)
            && let Some(cloud) = palette.cloud
        {
            let opt = ParticleOptions::simple(cloud);
            let px = 44.0 + s.next_signed() * 0.85;
            let py = 63.0 + s.next_f64() * 0.5;
            let pz = wheel_pos[2] + 4.5 + s.next_signed() * 0.55;
            let vel = [s.next_signed() * 0.012, 0.015 + s.next_f64() * 0.012, 0.018];
            host.add_particle(&opt, [px, py, pz], vel);
        }
    }

    // 2. Солнечные брызги у фонтана Высокого Брода (если вода реально найдена в мире).
    if let Some(jet) = s.fountain_jet
        && dist_sq(player_pos, jet) <= WATER_EFFECT_RADIUS_SQ
        && now.is_multiple_of(3)
        && let Some(splash) = palette.splash
    {
        let opt = ParticleOptions::simple(splash);
        let px = jet[0] + s.next_signed() * 0.25;
        let py = jet[1] + s.next_f64() * 0.20;
        let pz = jet[2] + s.next_signed() * 0.25;
        let vel = [s.next_signed() * 0.07, 0.10 + s.next_f64() * 0.06, s.next_signed() * 0.07];
        host.add_particle(&opt, [px, py, pz], vel);
    }
}

/// Быстрый обработчик `block_animate_tick` (до 1 334 вызовов за тик — сначала отсекаем по `BlockKey` и вероятности!).
pub fn block_animate_tick(host: &mut dyn ClientHost, event: &mut BlockAnimateTickEvent<'_>) {
    let Some(palette) = PARTICLES.get() else { return };
    let block = event.state.block();

    // Копируем нужные флаги и классифицируем блок под коротким замком без вызовов к хосту.
    enum Kind {
        Broadleaf,
        Spruce,
        Bubble,
        Campfire,
        Furnace,
        WetFirefly,
        NearWaterFirefly,
        Hive,
    }

    let (kind, water_key, air_keys) = {
        let s = AMBIENT.lock().unwrap();
        let Some(keys) = s.keys.as_ref() else { return };
        let k = if keys.is_broadleaf(block) {
            Kind::Broadleaf
        } else if keys.is_spruce(block) {
            Kind::Spruce
        } else if keys.bubble_column == Some(block) {
            Kind::Bubble
        } else if keys.is_campfire(block) {
            Kind::Campfire
        } else if keys.is_furnace(block) {
            Kind::Furnace
        } else if s.is_firefly_window && keys.is_wet_firefly_plant(block) {
            Kind::WetFirefly
        } else if s.is_firefly_window && keys.is_near_water_firefly_host(block) {
            Kind::NearWaterFirefly
        } else if !s.is_firefly_window && !s.is_raining && keys.is_hive(block) {
            Kind::Hive
        } else {
            return;
        };
        (k, keys.water, (keys.air, keys.cave_air))
    };

    // Сразу бросаем шанс ДО любых запросов к миру, чтобы не тратить WASM-вызовы на 98% тиков.
    let bound = match kind {
        Kind::Broadleaf => 68,        // ~1.47%
        Kind::Spruce => 115,          // ~0.87%
        Kind::Bubble => 18,           // ~5.5%
        Kind::Campfire => 18,         // ~5.5%
        Kind::Furnace => 24,          // ~4.2%
        Kind::WetFirefly => 38,       // ~2.6%
        Kind::NearWaterFirefly => 72, // ~1.4%
        Kind::Hive => 16,             // ~6.2%
    };
    if event.random.next_int_bound(bound).unwrap_or(1) != 0 {
        return;
    }

    if host.particle_count() >= MAX_AMBIENT_PARTICLES {
        return;
    }
    let Some(level) = host.client_session().client_level() else { return };
    let [x, y, z] = event.pos;
    let is_air = |b: BlockKey| air_keys.0 == Some(b) || air_keys.1 == Some(b);

    match kind {
        Kind::Broadleaf | Kind::Spruce => {
            if !level.block(host, [x, y - 1, z]).is_some_and(is_air) {
                return;
            }
            let color_idx = event.random.next_int_bound(AUTUMN_PALETTE_HEX.len() as i32).unwrap_or(0) as usize;
            let rgb = autumn_rgb(color_idx);
            let Some(opt) = leaf_particle_options(palette, rgb) else { return };
            let px = x as f64 + 0.1 + event.random.next_double() * 0.8;
            let py = y as f64 - 0.06;
            let pz = z as f64 + 0.1 + event.random.next_double() * 0.8;
            let vx = (event.random.next_double() - 0.5) * 0.03 + 0.012;
            let vz = (event.random.next_double() - 0.5) * 0.03 + 0.008;
            host.add_particle(&opt, [px, py, pz], [vx, -0.025, vz]);
        }
        Kind::Bubble => {
            let Some(splash) = palette.splash else { return };
            let px = x as f64 + 0.15 + event.random.next_double() * 0.7;
            let py = y as f64 + 0.95;
            let pz = z as f64 + 0.15 + event.random.next_double() * 0.7;
            host.add_particle(&ParticleOptions::simple(splash), [px, py, pz], [0.0, 0.08, 0.0]);
        }
        Kind::Campfire | Kind::Furnace => {
            if level.block_property(host, event.pos, "lit").as_deref() != Some("true") {
                return;
            }
            let use_lava = matches!(kind, Kind::Campfire) && event.random.next_int_bound(3).unwrap_or(1) == 0;
            let key = if use_lava {
                palette.lava.or(palette.small_flame).or(palette.flame)
            } else {
                palette.small_flame.or(palette.flame).or(palette.lava)
            };
            let Some(key) = key else { return };
            let px = x as f64 + 0.25 + event.random.next_double() * 0.5;
            let py = y as f64 + if matches!(kind, Kind::Campfire) { 0.65 } else { 0.95 };
            let pz = z as f64 + 0.25 + event.random.next_double() * 0.5;
            let vx = (event.random.next_double() - 0.5) * 0.02;
            let vy = 0.04 + event.random.next_double() * 0.045;
            let vz = (event.random.next_double() - 0.5) * 0.02;
            host.add_particle(&ParticleOptions::simple(key), [px, py, pz], [vx, vy, vz]);
        }
        Kind::WetFirefly | Kind::NearWaterFirefly => {
            if matches!(kind, Kind::NearWaterFirefly) {
                let Some(wk) = water_key else { return };
                let has_water = [
                    [x + 1, y - 1, z],
                    [x - 1, y - 1, z],
                    [x, y - 1, z + 1],
                    [x, y - 1, z - 1],
                    [x + 2, y - 1, z],
                    [x - 2, y - 1, z],
                    [x, y - 1, z + 2],
                    [x, y - 1, z - 2],
                ]
                .into_iter()
                .any(|p| level.block(host, p) == Some(wk));
                if !has_water {
                    return;
                }
            }
            let Some(opt) = firefly_particle_options(palette) else { return };
            let px = x as f64 + event.random.next_double();
            let py = y as f64 + 0.45 + event.random.next_double() * 1.15;
            let pz = z as f64 + event.random.next_double();
            let vx = (event.random.next_double() - 0.5) * 0.024;
            let vy = 0.008 + event.random.next_double() * 0.016;
            let vz = (event.random.next_double() - 0.5) * 0.024;
            host.add_particle(&opt, [px, py, pz], [vx, vy, vz]);
        }
        Kind::Hive => {
            let Some(dust) = palette.dust else { return };
            let opt = ParticleOptions::dust(dust, [0.96, 0.82, 0.30], 0.58);
            let px = x as f64 - 0.4 + event.random.next_double() * 1.8;
            let py = y as f64 + 0.1 + event.random.next_double() * 1.1;
            let pz = z as f64 - 0.4 + event.random.next_double() * 1.8;
            let vx = (event.random.next_double() - 0.5) * 0.018;
            let vy = 0.006 + event.random.next_double() * 0.012;
            let vz = (event.random.next_double() - 0.5) * 0.018;
            host.add_particle(&opt, [px, py, pz], [vx, vy, vz]);
        }
    }
}

fn leaf_particle_options(palette: &ParticlePalette, rgb: [f32; 3]) -> Option<ParticleOptions> {
    if let Some(tinted) = palette.tinted_leaves {
        return Some(ParticleOptions::colored(tinted, [rgb[0], rgb[1], rgb[2], 1.0]));
    }
    if let Some(pale) = palette.pale_oak_leaves {
        return Some(ParticleOptions::simple(pale));
    }
    if let Some(cherry) = palette.cherry_leaves {
        return Some(ParticleOptions::simple(cherry));
    }
    palette.dust.map(|d| ParticleOptions::dust(d, rgb, 0.78))
}

fn firefly_particle_options(palette: &ParticlePalette) -> Option<ParticleOptions> {
    if let Some(ff) = palette.firefly {
        return Some(ParticleOptions::simple(ff));
    }
    if let Some(end_rod) = palette.end_rod {
        return Some(ParticleOptions::simple(end_rod));
    }
    palette.dust.map(|d| ParticleOptions::dust(d, [0.88, 0.96, 0.42], 0.62))
}

fn detect_fountain(host: &dyn ClientHost, level: LevelRef, keys: &AmbientKeys, player_pos: [f64; 3]) -> Option<[f64; 3]> {
    // Проверяем оба ориентира площади Высокого Брода (ось фонтана (148, *, 2) и (148, *, -8)).
    for [fx, fz] in [[148, 2], [148, -8]] {
        let probe = [fx as f64 + 0.5, 74.5, fz as f64 + 0.5];
        if dist_sq(player_pos, probe) > 64.0 * 64.0 {
            continue;
        }
        if !level.is_loaded(host, [fx, 74, fz]) {
            continue;
        }
        for y in (66..=86).rev() {
            if level.block(host, [fx, y, fz]).is_some_and(|b| keys.is_water(b)) {
                return Some([fx as f64 + 0.5, y as f64 + 0.78, fz as f64 + 0.5]);
            }
        }
    }
    None
}

#[inline]
fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

// =============================================================================
// Unit-тесты
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firefly_night_window_handles_day_dusk_night_and_wrap() {
        // Полдень и ранний вечер — светлячков нет.
        assert!(!is_firefly_time(0));
        assert!(!is_firefly_time(6_000));
        assert!(!is_firefly_time(12_299));
        // Сумерки, полночь и предрассвет — окно открыто.
        assert!(is_firefly_time(12_300));
        assert!(is_firefly_time(18_000));
        assert!(is_firefly_time(23_200));
        // Рассвет — окно закрыто.
        assert!(!is_firefly_time(23_201));
        assert!(!is_firefly_time(24_000));
        // Многодневный счётчик и отрицательные значения через rem_euclid.
        assert!(is_firefly_time(24_000 * 5 + 15_000));
        assert!(!is_firefly_time(24_000 * 5 + 4_000));
        assert!(is_firefly_time(-6_000)); // rem_euclid = 18_000
    }

    #[test]
    fn autumn_palette_is_warm_and_normalized() {
        for i in 0..AUTUMN_PALETTE_HEX.len() {
            let [r, g, b] = autumn_rgb(i);
            assert!((0.0..=1.0).contains(&r) && (0.0..=1.0).contains(&g) && (0.0..=1.0).contains(&b));
            // Осенние листья: тёплый спектр (красный > зелёного > синего).
            assert!(r > g && g > b, "оттенок #{i} должен быть тёплым осенним: [{r}, {g}, {b}]");
        }
        // Точное соответствие заданным оттенкам: золото #D99B26, янтарь #C96A1E, охра #B84B1C.
        assert_eq!(AUTUMN_PALETTE_HEX[0], 0xD99B26);
        assert_eq!(AUTUMN_PALETTE_HEX[1], 0xC96A1E);
        assert_eq!(AUTUMN_PALETTE_HEX[2], 0xB84B1C);
    }
}
