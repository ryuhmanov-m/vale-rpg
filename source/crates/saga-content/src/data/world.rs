//! Области, дома, ворота, замки, статы, лечебницы, чудовища, логова, декорации, звуки и рецепты.
use super::fields::{Fields, R, bare};
use super::npc::{Activity, Attack, parse_activity, parse_attacks};
use super::step::{Spot, Steps};
use crate::cond::Cond;
use crate::is_valid_resource_id;
use serde_json::Value;
use std::collections::BTreeMap;

/// Стат (`skill` — ложь) или умение.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub name: String,
    pub about: String,
    pub skill: bool,
    pub start: f64,
    pub max: f64,
    /// Прибавки за единицу.
    pub attributes: BTreeMap<String, f64>,
    pub mana: f64,
    pub health: f64,
    /// На какую долю сильнее бьют стрелы.
    pub arrow: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hospital {
    pub name: String,
    pub at: Spot,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Beast {
    pub name: String,
    pub entity: String,
    /// Обычные чудовища, за которых тоже дают опыт. Здоровье и урон им не меняем.
    pub fits: Vec<String>,
    pub health: Option<f64>,
    pub damage: Option<f64>,
    pub speed: Option<f64>,
    pub hostile: bool,
    pub xp: f64,
    pub gold: [f64; 2],
    pub loot: Vec<Loot>,
    pub nbt: String,
    /// Что бывает с героем от её укуса: яд, кровь.
    pub hit: Steps,
    pub attacks: Vec<Attack>,
    pub flee: f64,
    pub heft: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loot {
    pub item: String,
    pub count: u32,
    pub chance: f64,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Den {
    pub beast: String,
    pub at: Spot,
    pub radius: f64,
    pub count: u32,
    /// None — в любое время.
    pub night: Option<bool>,
    pub days: f64,
    pub notice: f64,
    pub startle: f64,
    pub alarm: f64,
    pub mood: String,
    pub life: Vec<Activity>,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Props {
    pub blocks: Vec<(Spot, [i32; 3], String)>,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ambience {
    pub at: Spot,
    pub source: Option<Spot>,
    pub radius: f64,
    pub sound: String,
    pub volume: f32,
    pub pitch: f32,
    pub every: [f64; 2],
    pub conds: Vec<Cond>,
    /// Если задан NPC, точка звучит только когда этот житель жив, в пределах 12 блоков и не спит/не в корчме.
    pub near_npc: Option<String>,
}

/// Рецепт варки зелий, противоядий и масел у костра или котла (`saga/recipe/*.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub ingredients: BTreeMap<String, u32>,
    pub result: String,
    pub count: u32,
    /// `"fire"` | `"cauldron"` | `"any"`
    pub station: String,
    pub time: u64,
    pub alchemy: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub lines: BTreeMap<String, Vec<String>>,
    pub name: String,
    pub at: Spot,
    pub radius: f64,
    pub safe: bool,
    pub law: bool,
    pub owner: Vec<Spot>,
    pub lamps: Vec<Spot>,
    pub known: Vec<Cond>,
    pub houses: Vec<House>,
    pub gates: Vec<Gate>,
    pub locks: Vec<Lock>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lock {
    pub at: Spot,
    pub level: u8,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct House {
    pub name: String,
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub doors: Vec<Spot>,
    pub owners: Vec<String>,
    pub open: Option<[f64; 2]>,
    pub invited: Vec<Cond>,
    /// Условие владения домом героем (вход всегда открыт, сундуки внутри — свои).
    pub own: Vec<Cond>,
    /// Сложность замка на двери (1–3; 0 — отмычкой не открыть).
    pub lock: u8,
    /// Имя вещи-ключа, открывающей дверь без взлома.
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub strict: bool,
    pub guard: String,
    pub scene: String,
    pub outside: Spot,
    pub inside: Spot,
    pub width: f64,
    pub pass: Vec<Cond>,
    pub known: Vec<Cond>,
}

pub(super) fn parse_spots(f: &Fields, spots: &mut BTreeMap<String, [f64; 4]>) -> R<()> {
    for (name, at) in f.v.as_object().ok_or("нужен объект {\"имя\": [x, y, z, поворот]}")? {
        let Spot::Here(mut p) =
            Fields { v: &serde_json::json!({ "at": at }), space: f.space }.spot("at").map_err(|e| format!("точка «{name}»: {e}"))?
        else {
            return Err(format!("точка «{name}»: нужны числа"));
        };
        // Целые числа — это клетка, встаём в её середину.
        for i in [0, 2] {
            if at[i].is_i64() {
                p[i] += 0.5;
            }
        }
        if spots.insert(name.clone(), p).is_some() {
            return Err(format!("точка «{name}» уже есть в другом файле"));
        }
    }
    Ok(())
}

pub(super) fn parse_stat(f: &Fields, key: &str) -> R<(String, Stat)> {
    f.only(&["name", "about", "kind", "start", "max", "attributes", "mana", "health", "arrow"])?;
    let skill = match f.text_or("kind", "stat")?.as_str() {
        "stat" => false,
        "skill" => true,
        other => return Err(format!("kind: «{other}», а бывает stat, skill")),
    };
    let short = key.split_once(':').map_or(key, |p| p.1).to_string();
    // Умение `bow` названо в договоре: каждая ступень — ещё четверть урона.
    let arrow = f.num_or("arrow", if short == "bow" { 0.25 } else { 0.0 })?;
    let max = f.num_or("max", if skill { 3.0 } else { 100.0 })?;
    if max < 0.0 {
        return Err("max: предел не может быть отрицательным".into());
    }
    Ok((
        short,
        Stat {
            arrow,
            name: f.text("name")?,
            about: f.text_or("about", "")?,
            skill,
            start: f.num_or("start", 0.0)?,
            max,
            attributes: match &f.v["attributes"] {
                Value::Null => BTreeMap::new(),
                Value::Object(o) => {
                    o.iter().map(|(k, n)| Ok((k.clone(), n.as_f64().ok_or("attributes: нужны числа")?))).collect::<R<_>>()?
                }
                _ => return Err("attributes: нужен объект".into()),
            },
            mana: f.num_or("mana", 0.0)?,
            health: f.num_or("health", 0.0)?,
        },
    ))
}

pub(super) fn parse_hospital(f: &Fields) -> R<Hospital> {
    f.only(&["name", "at"])?;
    Ok(Hospital { name: f.text("name")?, at: f.spot("at")? })
}

pub(super) fn parse_beast(f: &Fields) -> R<Beast> {
    let v = f.v;
    f.only(&[
        "name", "entity", "match", "health", "damage", "speed", "hostile", "xp", "gold", "loot", "nbt", "hit", "cast", "throw", "heft",
        "flee",
    ])?;
    let some = |name: &str| if v[name].is_null() { Ok(None) } else { f.num(name).map(Some) };
    let (entity, fits) = (f.text_or("entity", "")?, f.texts("match")?);
    if entity.is_empty() == fits.is_empty() {
        return Err("нужно одно из двух: entity (своё существо) или match (обычные чудовища)".into());
    }
    let damage = some("damage")?;
    let mut loot = Vec::new();
    for l in f.array("loot")? {
        let bad = || format!("loot: нужно [\"вещь\", сколько, вероятность, \"условие\"], а здесь {l}");
        let l = l.as_array().filter(|l| (1..=4).contains(&l.len())).ok_or_else(bad)?;
        let num = |i: usize| l.get(i).map_or(Some(1.0), Value::as_f64).ok_or_else(bad);
        let conds = match l.get(3) {
            Some(c) => Fields { v: &serde_json::json!({ "if": c }), space: f.space }.conds("if")?,
            None => Vec::new(),
        };
        loot.push(Loot { item: l[0].as_str().ok_or_else(bad)?.into(), count: num(1)? as u32, chance: num(2)?, conds });
    }
    Ok(Beast {
        name: f.text_or("name", "")?,
        hit: f.steps("hit")?,
        attacks: parse_attacks(f)?,
        flee: f.bound("flee", 0., 1., Some(0.))?,
        heft: f.integer("heft", 0, 2, 1)? as u8,
        hostile: f.flag("hostile", damage.is_some_and(|d| d > 0.0))?,
        entity,
        fits,
        health: some("health")?,
        damage,
        speed: some("speed")?,
        xp: f.num_or("xp", 0.0)?,
        gold: match (&v["gold"], v["gold"].as_f64(), v["gold"].as_array().map(Vec::as_slice)) {
            (Value::Null, ..) => [0.0; 2],
            (_, Some(n), _) => [n, n],
            (_, _, Some([a, b])) => [a.as_f64().ok_or("gold: нужны числа")?, b.as_f64().ok_or("gold: нужны числа")?],
            _ => return Err("gold: нужно число или [от, до]".into()),
        },
        loot,
        nbt: bare(&f.text_or("nbt", "")?),
    })
}

pub(super) fn parse_props(f: &Fields) -> R<Props> {
    f.only(&["blocks", "if"])?;
    let mut blocks = Vec::new();
    for b in f.list("blocks")? {
        b.only(&["at", "offset", "block"])?;
        let mut offset = [0; 3];
        if b.v.get("offset").is_some() {
            let a = b.array("offset")?;
            if a.len() != 3 {
                return Err("offset: нужны три целых числа".into());
            }
            for (x, n) in offset.iter_mut().zip(a) {
                *x = n.as_i64().filter(|n| (-30000000..=30000000).contains(n)).ok_or("offset: нужны целые координаты")? as i32;
            }
        }
        let block = b.text("block")?;
        let (id, props) = block.split_once('[').unwrap_or((&block, ""));
        if !is_valid_resource_id(id)
            || (block.contains('[')
                && !props.strip_suffix(']').is_some_and(|s| {
                    s.split(',').all(|field| {
                        field.split_once('=').is_some_and(|(k, v)| {
                            [k, v].iter().all(|x| !x.is_empty() && x.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
                        })
                    })
                }))
        {
            return Err(format!("неверное имя или свойства блока {block}"));
        }
        blocks.push((b.spot("at")?, offset, block));
    }
    if blocks.is_empty() {
        return Err("props: нужны blocks".into());
    }
    Ok(Props { blocks, conds: f.conds("if")? })
}

pub(super) fn parse_den(f: &Fields) -> R<Den> {
    f.only(&["beast", "at", "radius", "count", "time", "days", "notice", "startle", "alarm", "mood", "life", "if"])?;
    Ok(Den {
        beast: f.id("beast")?,
        at: f.spot("at")?,
        radius: f.num_or("radius", 12.0)?.max(1.0),
        count: (f.num_or("count", 1.0)? as u32).min(24),
        night: match f.text_or("time", "any")?.as_str() {
            "any" => None,
            "day" => Some(false),
            "night" => Some(true),
            other => return Err(format!("time: «{other}», а бывает any, day, night")),
        },
        days: f.num_or("days", 2.0)?,
        notice: f.bound("notice", 0., 64., Some(7.))?,
        alarm: f.bound("alarm", 0., 64., Some(10.))?,
        startle: f.bound("startle", 0., 60., Some(1.2))?,
        mood: match f.text_or("mood", "")?.as_str() {
            m @ ("" | "timid" | "wary") => m.into(),
            _ => return Err("mood: timid или wary".into()),
        },
        life: f.list("life")?.iter().map(parse_activity).collect::<R<_>>()?,
        conds: f.conds("if")?,
    })
}

pub(super) fn parse_ambience(f: &Fields) -> R<Ambience> {
    f.only(&["at", "where", "radius", "sound", "volume", "pitch", "every", "if", "near_npc"])?;
    let [lo, hi] = f.array("every")? else { return Err("every: нужны две границы в секундах".into()) };
    let (Some(lo), Some(hi)) = (lo.as_f64(), hi.as_f64()) else { return Err("every: нужны числа".into()) };
    let radius = f.num("radius")?;
    let volume = f.num("volume")? as f32;
    let pitch = f.num("pitch")? as f32;
    let sound = f.id("sound")?;
    if !is_valid_resource_id(&sound) {
        return Err("sound: неверное имя".into());
    }
    if lo <= 0.0 || hi < lo || radius <= 0.0 || !volume.is_finite() || volume <= 0.0 || !(0.0 < pitch && pitch <= 2.0) {
        return Err("нужны 0 < every[0] ≤ every[1], radius и volume > 0, 0 < pitch ≤ 2".into());
    }
    let near_npc = if f.v.get("near_npc").is_some_and(|x| !x.is_null()) { Some(f.id("near_npc")?) } else { None };
    Ok(Ambience {
        at: f.spot("at")?,
        source: f.spot_or("where")?,
        radius,
        sound,
        volume,
        pitch,
        every: [lo, hi],
        conds: f.conds("if")?,
        near_npc,
    })
}

pub(super) fn parse_recipe(f: &Fields) -> R<Recipe> {
    f.only(&["name", "ingredients", "result", "count", "station", "time", "alchemy"])?;
    let Some(ing_obj) = f.object("ingredients")? else {
        return Err("recipe: нужен объект ingredients".into());
    };
    if ing_obj.is_empty() {
        return Err("recipe: ingredients не может быть пустым".into());
    }
    let mut ingredients = BTreeMap::new();
    for (item, n) in ing_obj {
        let count = n.as_u64().filter(|&x| (1..=64).contains(&x)).ok_or("recipe: количество ингредиента 1..=64")? as u32;
        ingredients.insert(item.clone(), count);
    }
    let station = f.text_or("station", "any")?;
    if !matches!(station.as_str(), "fire" | "cauldron" | "any") {
        return Err(format!("recipe: station должен быть fire, cauldron или any, а не «{station}»"));
    }
    let count = (f.num_or("count", 1.0)?.round() as i64).clamp(1, 64) as u32;
    let time = (f.num_or("time", 25.0)?.round() as i64).clamp(1, 1200) as u64;
    let alchemy = (f.num_or("alchemy", 0.0)?.round() as i64).max(0) as u32;
    Ok(Recipe { name: f.text_or("name", "")?, ingredients, result: f.text("result")?, count, station, time, alchemy })
}

pub(super) fn parse_area(f: &Fields) -> R<Area> {
    f.only(&["name", "at", "radius", "safe", "law", "owner", "lamps", "known", "houses", "gate", "gates", "lines", "locks"])?;
    let mut gates = f.list("gates")?.iter().map(parse_gate).collect::<R<Vec<_>>>()?;
    if let Some(gate) = f.v.get("gate") {
        gates.push(parse_gate(&Fields { v: gate, space: f.space })?);
    }
    Ok(Area {
        lines: f.lines()?,
        name: f.text("name")?,
        at: f.spot("at")?,
        radius: f.num("radius")?,
        safe: f.flag("safe", false)?,
        law: f.flag("law", false)?,
        owner: f.points("owner")?,
        lamps: f.points("lamps")?,
        known: f.conds("known")?,
        houses: f.list("houses")?.iter().map(parse_house).collect::<R<_>>()?,
        gates,
        locks: f.list("locks")?.iter().map(parse_lock).collect::<R<_>>()?,
    })
}

fn parse_gate(f: &Fields) -> R<Gate> {
    f.only(&["guard", "scene", "outside", "inside", "width", "if", "known", "strict"]).map_err(|e| format!("gate: {e}"))?;
    let width = f.num_or("width", 6.0)?;
    if width <= 0.0 {
        return Err("gate.width должна быть положительной".into());
    }
    Ok(Gate {
        strict: f.flag("strict", false)?,
        guard: f.id("guard")?,
        scene: f.id("scene")?,
        outside: f.spot("outside")?,
        inside: f.spot("inside")?,
        width,
        pass: f.conds("if")?,
        known: f.conds("known")?,
    })
}

fn parse_house(f: &Fields) -> R<House> {
    f.only(&["name", "min", "max", "doors", "owners", "open", "if", "own", "lock", "key"]).map_err(|e| format!("houses: {e}"))?;
    let corner = |k| match f.spot(k)? {
        Spot::Here(a) => Ok([0, 1, 2].map(|i| a[i].floor() as i32)),
        _ => Err(format!("houses.{k}: нужны три координаты")),
    };
    let (min, max) = (corner("min")?, corner("max")?);
    if (0..3).any(|i| min[i] > max[i]) {
        return Err("houses: min больше max".into());
    }
    let open = if f.v.get("open").is_some() {
        let time = f.array("open")?.iter().map(Value::as_f64).collect::<Option<Vec<_>>>();
        match time.as_deref() {
            Some([a, b]) if (0.0..24.0).contains(a) && (0.0..=24.0).contains(b) => Some([*a, *b]),
            _ => return Err("houses.open: нужны часы [от, до]".into()),
        }
    } else {
        None
    };
    let lock = f.num_or("lock", 1.0)?;
    if lock.fract() != 0.0 || !(0.0..=3.0).contains(&lock) {
        return Err("houses.lock: целое от 0 до 3".into());
    }
    Ok(House {
        name: f.text_or("name", "Дом")?,
        min,
        max,
        doors: f.points("doors")?,
        owners: f.texts("owners")?.iter().map(|s| f.full(s)).collect(),
        open,
        invited: f.conds("if")?,
        own: f.conds("own")?,
        lock: lock as u8,
        key: f.text_or("key", "")?,
    })
}

fn parse_lock(f: &Fields) -> R<Lock> {
    f.only(&["at", "level", "key"]).map_err(|e| format!("locks: {e}"))?;
    let level = f.num_or("level", 1.0)?;
    if level.fract() != 0.0 || !(1.0..=3.0).contains(&level) {
        return Err("locks.level: целое от 1 до 3".into());
    }
    Ok(Lock { at: f.spot("at")?, level: level as u8, key: f.text_or("key", "")? })
}
