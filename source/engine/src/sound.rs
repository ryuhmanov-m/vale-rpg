//! Звуки мира. В журнал попадают только принятые игрой вызовы.
use crate::play::{ENGINE, Engine, distance};
use crate::state::{self, State};
use mod_api::serde_json::json;
use mod_api::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;

struct Sent {
    tick: u64,
    sound: String,
    at: [f64; 3],
    entity: Option<u32>,
    player: Option<u32>,
    place: Option<String>,
}

static LOG: Mutex<VecDeque<Sent>> = Mutex::new(VecDeque::new());

fn record(sound: &str, at: [f64; 3], entity: Option<u32>, player: Option<PlayerRef>, place: Option<&str>) {
    let mut log = LOG.lock().unwrap();
    if log.len() == 64 {
        log.pop_front();
    }
    log.push_back(Sent {
        tick: ENGINE.now(),
        sound: sound.into(),
        at,
        entity,
        player: player.map(|p| p.entity().id()),
        place: place.map(str::to_owned),
    });
}

pub fn report(host: &mut dyn ServerHost) -> Flow {
    let rows: Vec<_> = LOG
        .lock()
        .unwrap()
        .iter()
        .map(|s| json!({"tick":s.tick,"sound":s.sound,"at":s.at,"entity":s.entity,"player":s.player,"place":s.place}))
        .collect();
    let _ = host.commands().feedback(Text::literal(json!({"tick":ENGINE.now(),"sounds":rows}).to_string()));
    Flow::Cancel
}

pub fn reset() {
    LOG.lock().unwrap().clear();
    FEET.lock().unwrap().clear();
}

pub fn world(host: &mut dyn ServerHost, entity: EntityRef, sound: &str, volume: f32) -> bool {
    let (Some(level), Some(at)) = (entity.level(host), entity.position(host)) else { return false };
    // Лёгкий естественный разброс высоты звука (±5%), чтобы шаги не звучали одинаково.
    let mut x = ENGINE.now().wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(entity.id());
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let pitch = 0.95 + ((x & 0xff) as f32 / 255.0) * 0.10;
    let sent = level.play_sound(host, sound, at, SoundSource::Neutral, volume, pitch);
    if sent {
        record(sound, at, Some(entity.id()), None, None);
    }
    sent
}

fn personal(host: &mut dyn ServerHost, p: PlayerRef, sound: &str, volume: f32) {
    if let Some(at) = p.entity().position(host)
        && p.play_sound(host, sound, SoundSource::Players, volume, 1.)
    {
        record(sound, at, None, Some(p), None);
    }
}

#[derive(Default)]
pub struct Ear {
    current: String,
    next: u64,
    purse: Option<u64>,
    last_bell_slot: i64,
    last_rooster_day: i64,
    next_clapper: u64,
    next_bg: u64,
    next_music: u64,
}

fn rand01(seed: u128, now: u64, salt: u64) -> f64 {
    let mut x = (seed as u64) ^ ((seed >> 64) as u64) ^ now.wrapping_mul(0x9e3779b97f4a7c15) ^ salt;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x as f64 / u64::MAX as f64
}

impl Ear {
    fn due(&mut self, place: &str, now: u64, every: [f64; 2], seed: u128) -> bool {
        if place.is_empty() {
            self.current.clear();
            return false;
        }
        if place == self.current && now < self.next {
            return false;
        }
        self.current = place.to_owned();
        // Свой бросок, чтобы шумы не меняли последовательность добычи и боя.
        let seconds = every[0] + (every[1] - every[0]) * rand01(seed, now, 0);
        self.next = now.saturating_add((seconds * 20.).round().max(1.) as u64);
        true
    }
}

/// Выбирает ситуативный музыкальный трек Долины. Ночью на воле — тишина (только природа).
pub fn pick_music(area_id: &str, in_tavern: bool, in_danger: bool, night: bool) -> Option<&'static str> {
    let a = area_id.split_once(':').map_or(area_id, |p| p.1);
    if in_danger
        || matches!(a, "barrows" | "cave" | "goblin_hills" | "swamp" | "ruins" | "mine" | "isle" | "tower")
        || a.contains("crypt")
        || a.contains("lair")
    {
        return Some("common:music.lair");
    }
    if in_tavern || a == "inn" || a.contains("tavern") {
        return Some("common:music.tavern");
    }
    if night {
        return None;
    }
    if matches!(a, "village" | "town" | "mill" | "fishers" | "apiary" | "ford") || a.contains("village") || a.contains("town") {
        return Some("common:music.village_day");
    }
    Some("common:music.wilds")
}

/// Подложка фона мира между точками `ambience`.
pub fn pick_bg_pad(area_id: &str, biome: &str, night: bool) -> &'static str {
    if night {
        return "common:world.amb_night";
    }
    let a = area_id.split_once(':').map_or(area_id, |p| p.1);
    if a.contains("forest")
        || a.contains("blackwood")
        || a.contains("loggers")
        || a.contains("edge")
        || a.contains("hermit")
        || a.contains("swamp")
        || biome.contains("forest")
        || biome.contains("taiga")
        || biome.contains("swamp")
    {
        "common:world.amb_forest_day"
    } else {
        "common:world.amb_fields_day"
    }
}

/// Фоновые подложки `amb_*` длятся 16 с (320 тактов): перезапускаем с мягким перекрытием,
/// чтобы не было многосекундных провалов в тишину.
fn next_bg_delay_ticks(seed: u128, now: u64) -> u64 {
    let secs = 14.0 + 1.5 * rand01(seed, now, 23);
    (secs * 20.0).round() as u64
}

/// Для непрерывного гула певчей травы (`singing_grass.ogg` = 3.55 с) не допускаем длинных дыр между повторами.
fn effective_every(sound: &str, every: [f64; 2]) -> [f64; 2] {
    if sound == "common:world.singing_grass" { [every[0].min(2.9), every[1].min(3.3)] } else { every }
}

/// Минимальная слышимость точечного звука внутри его радиуса: у `playsound` при `volume < 1`
/// ванильная дальность равна `16 * volume`, иначе на краю зоны (например, 11–15 блоков от камней) звук гаснет в ноль.
fn source_min_volume(volume: f32, dist: f64, radius: f64) -> f32 {
    let falloff = (1.0 - (dist / radius.max(1.0)) as f32).clamp(0.0, 1.0);
    (volume * (0.18 + 0.45 * falloff)).clamp(0.05, volume.max(0.05))
}

pub fn ambience(engine: &Engine, host: &mut dyn ServerHost, p: PlayerRef, now: u64) {
    let lib = engine.lib();
    let here = p.entity().position(host).filter(|_| p.dimension(host).is_some_and(|d| d.to_string() == "minecraft:overworld"));
    let Some(at) = here else { return };
    let closest = lib
        .ambience
        .iter()
        .filter_map(|(id, a)| {
            let pt = lib.point(&a.at)?;
            let d = distance(at, pt);
            if d > a.radius || !engine.check(host, p, &a.conds) {
                return None;
            }
            if let Some(npc_id) = &a.near_npc
                && !engine.npc_working_near(host, npc_id, pt, 12.0)
            {
                return None;
            }
            Some((id, a, d))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2));

    let mut active_place_id = String::new();
    if let Some((id, a, dist)) = closest {
        active_place_id = id.clone();
        let every = effective_every(&a.sound, a.every);
        if engine.live(p.uuid(), |l| l.ear.due(id, now, every, p.uuid())) {
            let (pos, ok) = if let Some(source) = &a.source {
                if let Some([x, y, z]) = lib.point(source) {
                    let min_vol = source_min_volume(a.volume, dist, a.radius);
                    let cmd = format!("playsound {} ambient @s {x} {y} {z} {} {} {min_vol:.3}", a.sound, a.volume, a.pitch);
                    ([x, y, z], p.entity().run_command_silent(host, &cmd, PermissionLevel::Gamemasters))
                } else {
                    (at, false)
                }
            } else {
                (at, p.play_sound(host, &a.sound, SoundSource::Ambient, a.volume, a.pitch))
            };
            if ok {
                record(&a.sound, pos, None, Some(p), Some(id));
            }
        }
    } else {
        engine.live(p.uuid(), |l| l.ear.current.clear());
    }

    if !engine.plain_for(host, p) || lib.story.is_none() {
        return;
    }

    let clock = engine.clock(host, p);
    let day = (clock / crate::rules::DAY).floor().max(0.0) as i64;
    let tod = clock.rem_euclid(crate::rules::DAY);
    let night = (13000.0..23000.0).contains(&tod);
    let area_id = engine.live(p.uuid(), |l| l.area.clone());
    let area_short = area_id.split_once(':').map_or(area_id.as_str(), |p| p.1);

    // 1. Время суток на слух: городской колокол (рассвет / полдень / закат).
    let bell_slot = if tod <= 400.0 {
        Some(day * 3)
    } else if (5800.0..=6200.0).contains(&tod) {
        Some(day * 3 + 1)
    } else if (11800.0..=12200.0).contains(&tod) {
        Some(day * 3 + 2)
    } else {
        None
    };
    if let Some(slot) = bell_slot {
        let near_town = area_short.contains("town")
            || lib
                .areas
                .iter()
                .any(|(id, a)| id.contains("town") && lib.point(&a.at).is_some_and(|pt| distance(at, pt) <= a.radius + 90.0));
        if near_town {
            let fire = engine.live(p.uuid(), |l| {
                if l.ear.last_bell_slot == slot + 1 {
                    return false;
                }
                l.ear.last_bell_slot = slot + 1;
                true
            });
            if fire && p.play_sound(host, "common:world.bell_town", SoundSource::Ambient, 0.65, 1.0) {
                record("common:world.bell_town", at, None, Some(p), Some(&area_id));
            }
        }
    }

    // 2. Петух на рассвете (~23500..400) в Подлужье и на хуторах.
    if tod >= 23500.0 || tod <= 400.0 {
        let rural = matches!(area_short, "village" | "mill" | "apiary" | "fishers" | "meadow" | "inn")
            || area_short.contains("village")
            || area_short.contains("farm")
            || lib
                .areas
                .iter()
                .any(|(id, a)| id.contains("village") && lib.point(&a.at).is_some_and(|pt| distance(at, pt) <= a.radius + 40.0));
        let rooster_day = if tod >= 23500.0 { day + 1 } else { day };
        if rural {
            let fire = engine.live(p.uuid(), |l| {
                if l.ear.last_rooster_day == rooster_day + 1 {
                    return false;
                }
                l.ear.last_rooster_day = rooster_day + 1;
                true
            });
            if fire && p.play_sound(host, "common:world.rooster", SoundSource::Ambient, 0.55, 1.0) {
                record("common:world.rooster", at, None, Some(p), Some(&area_id));
            }
        }
    }

    // 3. Колотушка ночного сторожа ночью в городе (раз в ~45–70с).
    if night && area_short.contains("town") {
        let due = engine.live(p.uuid(), |l| {
            if l.ear.next_clapper == 0 {
                l.ear.next_clapper = now + 200;
                return false;
            }
            if now < l.ear.next_clapper {
                return false;
            }
            let secs = 45.0 + 25.0 * rand01(p.uuid(), now, 11);
            l.ear.next_clapper = now.saturating_add((secs * 20.0).round() as u64);
            true
        });
        if due && p.play_sound(host, "common:world.watchman_clapper", SoundSource::Ambient, 0.45, 1.0) {
            record("common:world.watchman_clapper", at, None, Some(p), Some(&area_id));
        }
    }

    // 4. Непрерывная тихая фоновая подложка (14–15.5с под 16с лупы, без провалов и без отмены точечными звуками).
    let bg_due = engine.live(p.uuid(), |l| {
        if now < l.ear.next_bg {
            return false;
        }
        l.ear.next_bg = now.saturating_add(next_bg_delay_ticks(p.uuid(), now));
        true
    });
    if bg_due {
        let biome = p.level(host).and_then(|l| l.biome_at(host, at.map(|x| x.floor() as i32))).unwrap_or_default();
        let pad = pick_bg_pad(&area_id, &biome, night);
        if p.play_sound(host, pad, SoundSource::Ambient, 0.24, 1.0) {
            record(pad, at, None, Some(p), Some(&area_id));
        }
    }

    // 5. Ситуативная музыка Долины (редкие спокойные включения с паузами 50–90с, через SoundSource::Music).
    let in_tavern = active_place_id.contains("tavern") || active_place_id.contains("inn_hall");
    let in_danger = engine.live(p.uuid(), |l| now < l.combat_until);
    if let Some(track) = pick_music(&area_id, in_tavern, in_danger, night) {
        let due = engine.live(p.uuid(), |l| {
            if l.ear.next_music == 0 {
                // Короткая пауза после входа, чтобы музыка вступала спокойно.
                l.ear.next_music = now + 240;
                return false;
            }
            if now < l.ear.next_music {
                return false;
            }
            // Учитываем длину трека (~45с) + спокойную паузу 50–90с, чтобы треки не накладывались.
            let gap = 45.0 + 50.0 + 40.0 * rand01(p.uuid(), now, 37);
            l.ear.next_music = now.saturating_add((gap * 20.0).round() as u64);
            true
        });
        if due && p.play_sound(host, track, SoundSource::Music, 0.55, 1.0) {
            record(track, at, None, Some(p), Some(&area_id));
        }
    }
}

#[derive(Default)]
struct Walk {
    at: Option<[f64; 3]>,
    length: f64,
    speed: f64,
    last: u64,
    sets: u16,
}

impl Walk {
    /// Возвращает громкость шага (тише и реже при медленной ходьбе, чаще и плотнее на бегу).
    fn advance(&mut self, pos: [f64; 3], ground: bool, now: u64) -> Option<f32> {
        if !ground {
            self.at = None;
            self.length = 0.;
            self.speed = 0.;
            return None;
        }
        let Some(old) = self.at.replace(pos) else { return None };
        let d = (pos[0] - old[0]).hypot(pos[2] - old[2]);
        if d > 1.5 || (old[1] - pos[1]).abs() > 1.1 {
            self.length = 0.;
            self.speed = 0.;
            return None;
        }
        if d < 0.004 {
            self.speed *= 0.5;
            return None;
        }
        self.length += d;
        // Замер каждые 2 такта (0.1с): скорость в блоках/сек.
        let inst = (10. * d).min(7.);
        self.speed = if self.speed < 0.05 { inst } else { self.speed * 0.5 + inst * 0.5 };
        // Реалистичный шаг человека: спокойная ходьба ~1.6–2.0 шага/с, бег ~3.5–4 шага/с.
        let stride = (0.72 + 0.085 * self.speed).max(0.75);
        let gap: u64 = if self.speed < 2.2 {
            11
        } else if self.speed < 3.6 {
            8
        } else {
            5
        };
        if self.length < stride || now.saturating_sub(self.last) < gap {
            return None;
        }
        self.length = (self.length - stride).min(stride * 0.4);
        self.last = now;
        let vol = (0.42 + 0.11 * self.speed).clamp(0.45, 1.0) as f32;
        Some(vol)
    }

    fn key(&mut self, material: usize) -> String {
        let bit = 1 << material;
        self.sets ^= bit;
        format!("common:step.{}.{}", MATERIALS[material], if self.sets & bit != 0 { "a" } else { "b" })
    }
}

const MATERIALS: [&str; 11] = ["wood", "stone", "gravel", "grass", "leaves", "mud", "sand", "snow", "water", "cloth", "metal"];

fn material(id: &str) -> usize {
    let id = id.trim_start_matches("minecraft:");
    if matches!(id, "water" | "bubble_column" | "water_cauldron") {
        8
    } else if id.contains("leaves") || id.contains("leaf_litter") {
        4
    } else if id.contains("snow") {
        7
    } else if id.contains("mud") || id == "soul_soil" {
        5
    } else if id == "sand" || id.ends_with("_sand") {
        6
    } else if id.contains("wool") || id.contains("carpet") {
        9
    } else if id.contains("iron") || id.contains("copper") || id.contains("gold_block") || id.contains("chain") {
        10
    } else if id.contains("grass") || id.contains("moss") || id == "fern" {
        3
    } else if id.contains("dirt") || matches!(id, "gravel" | "farmland" | "podzol" | "rooted_dirt") {
        2
    } else if [
        "oak", "spruce", "acacia", "cherry", "mangrove", "birch", "jungle", "bamboo", "planks", "wood", "log", "barrel", "chest",
        "crimson", "warped",
    ]
    .iter()
    .any(|k| id.contains(k))
    {
        0
    } else {
        1
    }
}

static FEET: Mutex<BTreeMap<u32, Walk>> = Mutex::new(BTreeMap::new());

pub fn steps(engine: &Engine, host: &mut dyn ServerHost, players: &[PlayerRef], now: u64) {
    if now % 2 != 0 {
        return;
    }
    let mut near = HashMap::new();
    for p in players {
        if p.dimension(host).is_none_or(|d| d.to_string() != "minecraft:overworld") {
            continue;
        }
        let Some(at) = p.entity().position(host) else { continue };
        for (_, e, pos) in engine.nearby_people(host, at, 16.) {
            let d = distance(at, pos);
            let row = near.entry(e.id()).or_insert((d, e, pos));
            row.0 = row.0.min(d);
        }
    }
    let mut walks = std::mem::take(&mut *FEET.lock().unwrap());
    walks.retain(|n, _| near.contains_key(n));
    let mut near: Vec<_> = near.into_values().collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id().cmp(&b.1.id())));
    let mut sent = 0;
    for (_, e, pos) in near {
        let walk = walks.entry(e.id()).or_default();
        if walk.at == Some(pos) {
            continue;
        }
        let Some(vol) = walk.advance(pos, e.on_ground(host) == Some(true) && !engine.is_seated(e), now) else {
            continue;
        };
        if sent >= 4 {
            continue;
        }
        let Some(level) = e.level(host) else { continue };
        let cell = pos.map(|x| x.floor() as i32);
        let feet = level.block(host, cell).map(|k| material(&k.id(host)));
        let floor = match feet {
            Some(m @ (8 | 4 | 7)) => m,
            _ if e.is_in_water(host) == Some(true) => 8,
            _ => {
                let mut below = cell;
                below[1] = (pos[1] - 0.05).floor() as i32;
                let Some(k) = level.block(host, below) else { continue };
                material(&k.id(host))
            }
        };
        let old = walk.sets;
        if world(host, e, &walk.key(floor), vol) {
            sent += 1
        } else {
            walk.sets = old;
        }
    }
    *FEET.lock().unwrap() = walks;
}

fn purse(engine: &Engine, host: &mut dyn ServerHost, p: PlayerRef) {
    let now = engine.now();
    if engine.live(p.uuid(), |l| {
        if l.ear.purse.is_some_and(|t| now.saturating_sub(t) < 10) {
            return false;
        }
        l.ear.purse = Some(now);
        true
    }) {
        personal(host, p, "common:coin.purse", 0.95)
    }
}

pub fn rewards(old: &State, new: &State, start: bool, coin: bool) -> Vec<&'static str> {
    let mut keys = Vec::new();
    if coin && new.gold > old.gold {
        keys.push("common:coin.purse")
    }
    if !start && old.hospital != new.hospital {
        keys.push("common:hospital.register")
    }
    if old.wounded_at.is_some() && new.wounded_at.is_none() {
        keys.push("common:hospital.cure")
    }
    for id in new.quests.keys() {
        if !old.quests.contains_key(id) {
            keys.push("common:quest.accept")
        }
    }
    keys
}
pub fn committed(engine: &Engine, host: &mut dyn ServerHost, p: PlayerRef, keys: Vec<&str>) {
    for key in keys {
        if key == "common:coin.purse" { purse(engine, host, p) } else { personal(host, p, key, 1.) }
    }
}
pub fn earned(engine: &Engine, host: &mut dyn ServerHost, p: PlayerRef, gold: f64) {
    let Some(mut s) = state::restore(host, p) else { return };
    s.gold += gold;
    if state::save(host, p.uuid(), s).is_ok() {
        purse(engine, host, p)
    } else {
        crate::play::note(host, "не удалось записать награду за зверя")
    }
}
pub fn recover(host: &mut dyn ServerHost, p: PlayerRef, s: &State) {
    let mut next = s.clone();
    next.wounded_at = None;
    if state::save(host, p.uuid(), next).is_ok() {
        personal(host, p, "common:hospital.cure", 1.)
    } else {
        crate::play::note(host, "не удалось записать выздоровление")
    }
}
pub fn balance(host: &mut dyn ServerHost, p: PlayerRef, sells: bool, pay: f64) -> Option<f64> {
    Some(state::restore(host, p)?.gold + if sells { -pay } else { pay })
}

pub fn deal(host: &mut dyn ServerHost, p: PlayerRef, sells: bool, balance: Option<f64>) {
    if balance.is_none() || balance != state::restore(host, p).map(|s| s.gold) {
        return;
    }
    personal(host, p, if sells { "common:coin.buy" } else { "common:coin.sell" }, 1.)
}
pub fn quest(host: &mut dyn ServerHost, p: PlayerRef, last: bool) {
    if last { personal(host, p, "common:quest.complete", 1.) } else { personal(host, p, "common:ui.quest_step", 0.7) }
}

/// Мягкий звук получения награды без золота (вещь и/или опыт).
pub fn reward_chime(host: &mut dyn ServerHost, p: PlayerRef) {
    if let Some(at) = p.entity().position(host)
        && p.play_sound(host, "minecraft:entity.item.pickup", SoundSource::Players, 0.35, 1.05)
    {
        record("minecraft:entity.item.pickup", at, None, Some(p), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entry_repeat_switch_and_return() {
        let mut ear = Ear::default();
        for n in 1..=100 {
            let at = n * 2000;
            assert!(ear.due("well", at, [25., 45.], 12));
            assert!((at + 500..=at + 900).contains(&ear.next));
            let next = ear.next;
            assert!(!ear.due("well", next - 1, [25., 45.], 12));
            assert!(ear.due("well", next, [25., 45.], 12));
            assert!(ear.due("smith", next + 10, [10., 10.], 12));
            assert_eq!(ear.next, next + 210);
            assert!(!ear.due("", next + 20, [10., 10.], 12));
            assert!(ear.due("smith", next + 30, [10., 10.], 12));
        }
    }

    #[test]
    fn feet_follow_support_and_alternate_per_material() {
        let mut w = Walk::default();
        assert_eq!(w.key(material("minecraft:oak_slab")), "common:step.wood.a");
        assert_eq!(w.key(material("stone_slab")), "common:step.stone.a");
        assert_eq!(w.key(material("spruce_stairs")), "common:step.wood.b");
        assert_eq!(w.key(material("cobblestone")), "common:step.stone.b");
        let at = |x| [x, 64., 0.];
        assert!(w.advance(at(0.), true, 0).is_none());
        assert!(w.advance(at(0.4), true, 2).is_none());
        assert!(w.advance(at(0.8), true, 4).is_none());
        assert!(w.advance(at(1.2), true, 6).is_some());
        assert!(w.advance(at(1.4), true, 8).is_none());
        assert!(w.advance(at(1.5), false, 10).is_none());
        assert!(w.advance(at(1.6), true, 12).is_none());
        assert!(w.advance(at(7.), true, 14).is_none());
        assert_eq!(w.length, 0.);

        // Медленная ходьба (1.5 блока/сек): спокойный ритм (~1.8 шага/с) и мягкая громкость.
        let mut slow = Walk::default();
        let mut steps = 0;
        let mut max_vol = 0.0f32;
        for step in 0..=20 {
            if let Some(v) = slow.advance([step as f64 * 0.15, 64., 0.], true, step * 2) {
                steps += 1;
                max_vol = max_vol.max(v);
            }
        }
        assert!(steps <= 4, "too fast for slow walk: {steps} steps in 2s");
        assert!(steps >= 2, "too silent for slow walk: {steps} steps in 2s");
        assert!(max_vol < 0.65, "slow walk too loud: {max_vol}");
    }

    #[test]
    fn only_transitions_sound() {
        let mut old = State::default();
        old.wounded_at = Some(10.);
        let mut new = old.clone();
        new.gold = 10.;
        new.wounded_at = None;
        new.hospital = "town".into();
        new.quests.insert("quest".into(), Default::default());
        assert_eq!(
            rewards(&old, &new, false, true),
            ["common:coin.purse", "common:hospital.register", "common:hospital.cure", "common:quest.accept"]
        );
        assert!(rewards(&new, &new, false, true).is_empty());
        assert_eq!(rewards(&old, &new, true, false), ["common:hospital.cure", "common:quest.accept"]);
    }

    #[test]
    fn situational_music_and_background_pads_respect_night_and_places() {
        assert_eq!(pick_music("vale:village", false, false, false), Some("common:music.village_day"));
        assert_eq!(pick_music("vale:village", false, false, true), None);
        assert_eq!(pick_music("vale:inn", false, false, true), Some("common:music.tavern"));
        assert_eq!(pick_music("vale:town", true, false, true), Some("common:music.tavern"));
        assert_eq!(pick_music("vale:blackwood", false, false, false), Some("common:music.wilds"));
        assert_eq!(pick_music("vale:blackwood", false, false, true), None);
        assert_eq!(pick_music("vale:barrows", false, false, true), Some("common:music.lair"));
        assert_eq!(pick_music("vale:village", false, true, true), Some("common:music.lair"));

        assert_eq!(pick_bg_pad("vale:blackwood", "minecraft:forest", false), "common:world.amb_forest_day");
        assert_eq!(pick_bg_pad("vale:cross", "minecraft:plains", false), "common:world.amb_fields_day");
        assert_eq!(pick_bg_pad("vale:cross", "minecraft:plains", true), "common:world.amb_night");
    }

    #[test]
    fn background_pad_and_singing_grass_never_drop_into_silence() {
        for tick in (0..2000).step_by(37) {
            let delay = next_bg_delay_ticks(42, tick);
            assert!((280..=310).contains(&delay), "bg delay {delay} must overlap 16s (320t) loop");
        }
        assert_eq!(effective_every("common:world.singing_grass", [7.0, 12.0]), [2.9, 3.3]);
        assert_eq!(effective_every("common:place.smithy", [14.0, 25.0]), [14.0, 25.0]);
        let near = source_min_volume(0.65, 3.0, 15.0);
        let edge = source_min_volume(0.65, 14.5, 15.0);
        assert!(near > edge && edge >= 0.05 && near <= 0.65);
    }
}
