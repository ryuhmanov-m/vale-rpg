//! Школы магии, заклинания, фокусы и места силы.
use super::fields::{Fields, R};
use super::step::Steps;
use crate::cond::Cond;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct School {
    pub name: String,
    pub color: String,
    pub gather: String,
    /// Звук замаха, лежит рядом с остальными звуками школы.
    pub hum: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spell {
    pub name: String,
    pub about: String,
    pub school: String,
    pub mana: f64,
    pub difficulty: f64,
    pub conds: Vec<Cond>,
    pub cond_text: String,
    /// Сколько секунд надо стоять и творить.
    pub chant: f64,
    pub windup: f64,
    /// Доля скорости шага во время замаха (`0.45` по умолчанию; `>= 0.9` — без замедления и сброса спринта).
    pub move_factor: f64,
    /// Мгновенно прерывает текущий долгий замах другого заклинания ради спасения.
    pub instant_cancel: bool,
    /// Личная перезарядка в секундах (игнорирует общую паузу `pause`).
    pub own_cooldown: f64,
    /// Ветровой рывок в сторону WASD.
    pub dash: bool,
    /// Чары на оружие и стрелы (`"fire"` | `"wind"` | `""`).
    pub enchant: String,
    /// Длительность парящего огонька «Светоч» у плеча в секундах.
    pub wisp: f64,
    pub hold: Option<Hold>,
    pub master: u32,
    pub items: Vec<String>,
    pub near: BTreeMap<String, usize>,
    pub near_radius: i32,
    pub steps: Steps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub every: f64,
    pub mana: f64,
    pub max: f64,
    pub steps: Steps,
}

/// Посох, амулет: помогает своей школе и мешает чужим.
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub item: String,
    pub school: String,
    pub own: [f64; 2],
    pub other: [f64; 2],
}

/// Место, где чары идут иначе.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub conds: Vec<Cond>,
    pub school: String,
    pub cost: f64,
    pub power: f64,
    pub difficulty: f64,
    pub regen: f64,
    pub text: String,
}

pub(super) fn parse_school(f: &Fields, key: &str) -> R<(String, School)> {
    f.only(&["name", "color", "gather"])?;
    // Школа зовётся коротко: `fire`, а не `common:fire`.
    let (space, short) = key.split_once(':').unwrap_or(("", key));
    Ok((
        short.to_string(),
        School {
            hum: if f.text_or("gather", "")?.is_empty() { String::new() } else { format!("{space}:spell.{short}.gather") },
            gather: f.text_or("gather", "")?,
            name: f.text("name")?,
            color: f.text_or("color", "#ffffff")?,
        },
    ))
}

pub(super) fn parse_spell(f: &Fields) -> R<Spell> {
    f.only(&[
        "name",
        "about",
        "school",
        "mana",
        "difficulty",
        "if",
        "if_text",
        "chant",
        "windup",
        "move_factor",
        "instant_cancel",
        "own_cooldown",
        "dash",
        "enchant",
        "wisp",
        "hold",
        "master",
        "items",
        "near",
        "near_radius",
        "do",
    ])?;
    let enchant = match f.text_or("enchant", "")?.as_str() {
        e @ ("" | "fire" | "wind") => e.to_string(),
        other => return Err(format!("enchant: «{other}», а бывает fire, wind")),
    };
    Ok(Spell {
        name: f.text("name")?,
        about: f.text_or("about", "")?,
        school: f.text("school")?,
        mana: f.num("mana")?,
        difficulty: f.num("difficulty")?,
        conds: f.conds("if")?,
        cond_text: f.text_or("if_text", "")?,
        chant: f.num_or("chant", 0.0)?,
        windup: f.bound("windup", 0., 60., Some(0.))?,
        move_factor: f.bound("move_factor", 0., 2., Some(0.45))?,
        instant_cancel: f.flag("instant_cancel", false)?,
        own_cooldown: f.bound("own_cooldown", 0., 3600., Some(0.))?,
        dash: f.flag("dash", false)?,
        enchant,
        wisp: f.bound("wisp", 0., 3600., Some(0.))?,
        master: f.integer("master", 0, 100, 0)?,
        hold: f
            .sub("hold")
            .map(|h| -> R<Hold> {
                h.only(&["every", "mana", "max", "do"])?;
                let every = h.bound("every", 0.05, 3600., None)?;
                Ok(Hold {
                    every,
                    mana: h.bound("mana", 0., 1e6, None)?,
                    max: h.bound("max", every, 3600., None)?,
                    steps: h.required_steps()?,
                })
            })
            .transpose()?,
        items: f.texts("items")?,
        near: match f.object("near")? {
            None => BTreeMap::new(),
            Some(o) => o.iter().map(|(k, n)| Ok((k.clone(), n.as_u64().ok_or("near: нужно число блоков")? as usize))).collect::<R<_>>()?,
        },
        near_radius: f.num_or("near_radius", 4.0)? as i32,
        steps: f.steps("do")?,
    })
}

pub(super) fn parse_focus(f: &Fields) -> R<Focus> {
    f.only(&["item", "school", "own", "other"])?;
    let pair = |name: &str, or: [f64; 2]| -> R<[f64; 2]> {
        let w = &f.v[name];
        if w.is_null() {
            return Ok(or);
        }
        let pair = Fields { v: w, space: f.space };
        pair.only(&["cost", "difficulty"]).map_err(|e| format!("{name}: {e}"))?;
        Ok([pair.num_or("cost", 1.0)?, pair.num_or("difficulty", 0.0)?])
    };
    Ok(Focus { item: f.text("item")?, school: f.text("school")?, own: pair("own", [0.8, -0.25])?, other: pair("other", [1.25, 0.25])? })
}

pub(super) fn parse_place(f: &Fields) -> R<Place> {
    f.only(&["if", "school", "cost", "power", "difficulty", "regen", "text"])?;
    Ok(Place {
        conds: f.conds("if")?,
        school: f.text_or("school", "")?,
        cost: f.num_or("cost", 1.0)?,
        power: f.num_or("power", 1.0)?,
        difficulty: f.num_or("difficulty", 0.0)?,
        regen: f.num_or("regen", 1.0)?,
        text: f.text_or("text", "")?,
    })
}
