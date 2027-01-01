//! Жители, расписание дня, торговля, обучение, карманы, стража, спутники и занятия.
use super::fields::{Fields, JOBS, R, bare};
use super::step::{Spot, Steps};
use crate::cond::Cond;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Attack {
    pub range: [f64; 2],
    pub every: [f64; 2],
    pub windup: f64,
    pub conds: Vec<Cond>,
    pub kind: AttackKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AttackKind {
    Cast { spell: String, mastery: f64 },
    Throw { item: String, damage: f64, steps: Steps },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ally {
    pub weapon: String,
    pub health: f64,
    pub damage: f64,
    pub attacks: Vec<Attack>,
    pub barks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub job: String,
    pub at: Vec<Spot>,
    pub block: String,
    pub count: usize,
    pub seconds: [f64; 2],
    pub hand: String,
    pub barks: Vec<String>,
    pub conds: Vec<Cond>,
    pub then: Option<Box<Activity>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub name: String,
    pub entity: String,
    pub nbt: String,
    /// Первая подходящая сцена.
    pub scenes: Vec<(Vec<Cond>, String)>,
    /// Где живёт. Без этого поля персонажа ставит только действие `npc`.
    pub at: Option<Spot>,
    /// Час и место по порядку часов.
    pub day: Vec<Hour>,
    pub barks: Vec<String>,
    pub guard: Option<Guard>,
    pub ally: Option<Ally>,
    pub area: String,
    pub weapon: String,
    pub damage: f64,
    pub health: f64,
    pub home: Option<Spot>,
    /// Куда бежит в дождь (например, в трактир), если не домой.
    pub shelter: Option<Spot>,
    pub child: bool,
    pub chat: Vec<Chat>,
    pub lines: BTreeMap<String, Vec<String>>,
    pub sell: Vec<Ware>,
    pub buy: Vec<Ware>,
    /// Скупщик: берёт краденое за полцены.
    pub fence: bool,
    /// Что можно вытянуть из кармана.
    pub pockets: Vec<Pocket>,
    pub teach: Vec<Lesson>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pocket {
    pub item: String,
    pub name: String,
    pub gold: f64,
    pub count: u32,
    pub diff: u8,
    pub once: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Guard {
    pub area: String,
    pub reach: f64,
    pub chief: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chat {
    pub with: String,
    pub conds: Vec<Cond>,
    pub text: Vec<String>,
}

/// Где житель с этого часа и чем занят: имя длительного движения из мода `saga_moves` или пусто.
#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub walk: Vec<Spot>,
    pub pause: f64,
    pub with: String,
    pub from: f64,
    pub at: Spot,
    pub job: String,
    pub school: String,
    pub weapon: Option<String>,
    pub conds: Vec<Cond>,
}

/// Вещь на продажу или в скупку: `count` штук за `price`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ware {
    pub item: String,
    pub name: String,
    pub count: u32,
    pub price: f64,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Stat(String),
    Mastery(String),
    Spell(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    pub what: Subject,
    pub by: f64,
    pub points: f64,
    pub gold: f64,
    /// Выше этого учитель не научит.
    pub max: f64,
    pub conds: Vec<Cond>,
    /// Что нужно для ещё недоступного урока. Пусто — скрыть его как прежде.
    pub requires: String,
}

pub(super) fn parse_attacks(f: &Fields) -> R<Vec<Attack>> {
    let mut attacks = vec![];
    for (a, throw) in f.list("cast")?.into_iter().map(|a| (a, false)).chain(f.sub("throw").map(|a| (a, true))) {
        let kind = if throw {
            a.only(&["item", "range", "every", "windup", "damage", "do", "if"])?;
            AttackKind::Throw { item: a.text("item")?, damage: a.bound("damage", 0., 1e6, None)?, steps: a.steps("do")? }
        } else {
            a.only(&["spell", "range", "every", "windup", "mastery", "if"])?;
            AttackKind::Cast { spell: a.id("spell")?, mastery: a.bound("mastery", 0., 100., Some(0.))? }
        };
        attacks.push(Attack {
            kind,
            range: a.interval("range", 0., 128.)?,
            every: a.interval("every", 0.05, 86400.)?,
            windup: a.bound("windup", 0., 60., Some(0.))?,
            conds: a.conds("if")?,
        });
    }
    Ok(attacks)
}

pub(super) fn parse_activity(f: &Fields) -> R<Activity> {
    f.only(&["do", "at", "block", "count", "seconds", "hand", "barks", "if", "then"])?;
    let job = f.text("do")?;
    if !JOBS.contains(&job.as_str()) {
        return Err(format!("life: нет занятия «{job}»"));
    }
    let at = if f.v["at"].is_array() && !f.v["at"][0].is_number() {
        let points = f.points("at")?;
        if points.is_empty() {
            return Err("life: пустой путь".into());
        }
        points
    } else {
        f.spot_or("at")?.into_iter().collect()
    };
    Ok(Activity {
        job,
        at,
        block: f.text_or("block", "")?,
        count: f.integer("count", 1, 24, 1)? as usize,
        seconds: f.interval("seconds", 0.05, 86400.)?,
        hand: f.text_or("hand", "")?,
        barks: f.texts("barks")?,
        conds: f.conds("if")?,
        then: f.sub("then").map(|a| parse_activity(&a).map(Box::new)).transpose()?,
    })
}

pub(super) fn parse_npc(f: &Fields) -> R<Npc> {
    let v = f.v;
    let space = f.space;
    f.only(&[
        "name", "entity", "nbt", "scene", "scenes", "at", "day", "barks", "trade", "teach", "skin", "guard", "area", "weapon", "damage",
        "health", "home", "shelter", "child", "chat", "greet", "armed", "warn", "alarm", "fear", "refuse", "forgive", "stranger", "inside",
        "knock", "count", "ally", "lines", "pockets",
    ])?;
    let guard = if let Some(g) = v.get("guard") {
        let g = Fields { v: g, space };
        g.only(&["area", "reach", "chief"]).map_err(|e| format!("guard: {e}"))?;
        let reach = g.num_or("reach", 24.0)?;
        if reach <= 0.0 {
            return Err("guard.reach должен быть положительным".into());
        }
        Some(Guard { area: g.id("area")?, reach, chief: g.flag("chief", false)? })
    } else {
        None
    };
    let area = v.get("area").map(|_| f.id("area")).transpose()?.unwrap_or_default();
    if guard.as_ref().is_some_and(|g| !area.is_empty() && g.area != area) {
        return Err("guard.area и area должны совпадать".into());
    }
    let mut lines = f.lines()?;
    for name in ["greet", "armed", "warn", "alarm", "fear", "refuse", "forgive", "stranger", "inside", "knock", "count"] {
        if v.get(name).is_some() {
            lines.entry(name.into()).or_insert(f.texts(name)?);
        }
    }
    let mut chat = Vec::new();
    for c in f.list("chat")? {
        if let Some(t) = c.v.as_str() {
            chat.push(Chat { with: String::new(), conds: vec![], text: vec![t.into()] });
            continue;
        }
        c.only(&["with", "if", "text"]).map_err(|e| format!("chat: {e}"))?;
        let text = c.texts("text")?;
        if text.is_empty() {
            return Err("chat: нет реплик text".into());
        }
        let with = c.v.get("with").map(|_| c.id("with")).transpose()?.unwrap_or_default();
        chat.push(Chat { with, conds: c.conds("if")?, text });
    }
    let damage = f.num_or("damage", 4.0)?;
    let health = f.num_or("health", if guard.is_some() { 30.0 } else { 20.0 })?;
    if damage <= 0.0 || health <= 0.0 {
        return Err("damage и health должны быть положительными".into());
    }
    let mut scenes = Vec::new();
    for s in f.array("scenes")? {
        let s = Fields { v: s, space };
        s.only(&["if", "scene"])?;
        scenes.push((s.conds("if")?, s.id("scene")?));
    }
    if !v["scene"].is_null() {
        scenes.push((Vec::new(), f.id("scene")?));
    }
    let mut day = Vec::new();
    for d in f.list("day")? {
        d.only(&["from", "at", "do", "weapon", "school", "walk", "pause", "with", "if"])?;
        let from = d.num("from")?;
        if !(0.0..24.0).contains(&from) {
            return Err("day: час from — от 0 до 24".into());
        }
        let job = d.text_or("do", "")?;
        if !matches!(job.as_str(), "" | "cast" | "hammer" | "sweep" | "talk") && !JOBS.contains(&job.as_str()) {
            return Err(format!("day: занятие do — одно из {}, а не «{job}»", JOBS.join(", ")));
        }
        let school = if job == "cast" { d.text("school")? } else { d.text_or("school", "")? };
        let walk = d.points("walk")?;
        if walk.is_empty() && (d.v.get("walk").is_some() || d.v.get("pause").is_some()) {
            return Err("day: для обхода нужен непустой walk".into());
        }
        let pause = d.num_or("pause", 3.0)?;
        if pause < 0.0 {
            return Err("day: pause не может быть отрицательной".into());
        }
        let at = if d.v.get("at").is_some() { d.spot("at")? } else { walk.first().cloned().ok_or("day: нужны at или walk")? };
        day.push(Hour {
            walk,
            pause,
            with: d.v.get("with").map(|_| d.id("with")).transpose()?.unwrap_or_default(),
            school,
            from,
            at,
            job,
            weapon: d.v.get("weapon").map(|_| d.text("weapon")).transpose()?,
            conds: d.conds("if")?,
        });
    }
    day.sort_by(|a, b| a.from.total_cmp(&b.from));
    let trade = Fields { v: &v["trade"], space };
    if !trade.v.is_null() {
        trade.only(&["sell", "buy", "fence"]).map_err(|e| format!("trade: {e}"))?;
    }
    let entity = f.text_or("entity", "minecraft:villager")?;
    let mut nbt = bare(&f.text_or("nbt", "")?);
    let skin = f.text_or("skin", "")?;
    if !skin.is_empty() {
        // Существа на основе жителя берут облик отсюда, остальные поле не замечают.
        let look = format!("VillagerData:{{type:\"minecraft:plains\",profession:\"{skin}\",level:1}}");
        nbt = if nbt.is_empty() { look } else { format!("{nbt},{look}") };
    }
    Ok(Npc {
        name: f.text("name")?,
        entity,
        nbt,
        scenes,
        at: match f.spot_or("at")? {
            None => day.last().map(|d| d.at.clone()),
            at => at,
        },
        day,
        barks: f.texts("barks")?,
        ally: f
            .sub("ally")
            .map(|a| -> R<Ally> {
                a.only(&["weapon", "damage", "health", "cast", "barks"])?;
                Ok(Ally {
                    weapon: a.text_or("weapon", "")?,
                    health: a.bound("health", 0.01, 1e6, Some(health))?,
                    damage: a.bound("damage", 0., 1e6, Some(damage))?,
                    attacks: parse_attacks(&a)?,
                    barks: a.texts("barks")?,
                })
            })
            .transpose()?,
        guard,
        area,
        lines,
        chat,
        damage,
        health,
        weapon: f.text_or("weapon", "")?,
        home: f.spot_or("home")?,
        shelter: f.spot_or("shelter")?,
        child: f.flag("child", false)?,
        sell: parse_wares(&trade, "sell")?,
        buy: parse_wares(&trade, "buy")?,
        fence: if trade.v.is_null() { false } else { trade.flag("fence", false)? },
        pockets: f.list("pockets")?.iter().map(parse_pocket).collect::<R<_>>()?,
        teach: f.list("teach")?.iter().map(parse_lesson).collect::<R<_>>()?,
    })
}

fn parse_pocket(f: &Fields) -> R<Pocket> {
    f.only(&["item", "name", "gold", "count", "diff", "once"]).map_err(|e| format!("pockets: {e}"))?;
    let item = f.text_or("item", "")?;
    let gold = f.num_or("gold", 0.0)?;
    if item.is_empty() && gold <= 0.0 {
        return Err("pockets: нужна вещь item или золото gold".into());
    }
    if gold < 0.0 {
        return Err("pockets.gold не может быть отрицательным".into());
    }
    let count = f.num_or("count", 1.0)?;
    if count.fract() != 0.0 || !(1.0..=64.0).contains(&count) {
        return Err("pockets.count: целое от 1 до 64".into());
    }
    let diff = f.num_or("diff", 1.0)?;
    if diff.fract() != 0.0 || !(1.0..=3.0).contains(&diff) {
        return Err("pockets.diff: целое от 1 до 3".into());
    }
    Ok(Pocket { item, name: f.text_or("name", "")?, gold, count: count as u32, diff: diff as u8, once: f.flag("once", false)? })
}

fn parse_wares(f: &Fields, k: &str) -> R<Vec<Ware>> {
    f.list(k)?
        .iter()
        .map(|w| {
            w.only(&["item", "name", "count", "price", "if"])?;
            let (price, count) = (w.num("price")?, w.num_or("count", 1.0)?);
            if price < 0.0 || count.fract() != 0.0 || !(1.0..=f64::from(u32::MAX)).contains(&count) {
                return Err(format!("{k}: цена price не меньше 0, количество count — целое от 1 до 4294967295"));
            }
            Ok(Ware { item: w.text("item")?, name: w.text_or("name", "")?, count: count as u32, price, conds: w.conds("if")? })
        })
        .collect()
}

fn parse_lesson(f: &Fields) -> R<Lesson> {
    f.only(&["what", "by", "points", "gold", "max", "if", "requires"])?;
    let what = f.text("what")?;
    let (kind, name) = what.split_once(':').unwrap_or((&what, ""));
    let what = match kind {
        "stat" => Subject::Stat(name.into()),
        "mastery" => Subject::Mastery(name.into()),
        "spell" => Subject::Spell(f.full(name)),
        _ => return Err(format!("what: «{what}», а нужно stat:имя, mastery:школа или spell:имя")),
    };
    let (points, gold, by) = (f.num_or("points", 0.0)?, f.num_or("gold", 0.0)?, f.num_or("by", 1.0)?);
    if points < 0.0 || gold < 0.0 || by <= 0.0 {
        return Err("teach: плата не меньше 0, прибавка by больше 0".into());
    }
    Ok(Lesson { what, by, points, gold, max: f.num_or("max", f64::INFINITY)?, conds: f.conds("if")?, requires: f.text_or("requires", "")? })
}
