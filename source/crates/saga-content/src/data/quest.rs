//! Поручения, сцены разговоров, события-триггеры и книги.
use super::fields::{Fields, R};
use super::step::{Spot, Steps};
use crate::cond::Cond;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct GoalLine {
    pub conds: Vec<Cond>,
    pub goal: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestStep {
    pub goal: String,
    /// Первая подходящая формулировка заменяет цель, не меняя сам шаг.
    pub updates: Vec<GoalLine>,
    /// Подробности со слов собеседника остаются только в журнале.
    pub journal: String,
    pub conds: Vec<Cond>,
    pub steps: Steps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub title: String,
    pub from: String,
    pub steps: Vec<QuestStep>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub to: String,
    pub conds: Vec<Cond>,
    pub steps: Steps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub speaker: String,
    pub text: Vec<String>,
    pub steps: Steps,
    pub answers: Vec<Answer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub start: String,
    pub locked: bool,
    pub nodes: BTreeMap<String, Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum On {
    Check,
    Enter { at: Spot, radius: f64 },
    Cast(String),
    Struck { spell: String, school: String, block: String, beast: String, at: Option<Spot>, radius: f64 },
    Kill(String),
    Use(String),
    Touch { block: String, at: Option<Spot>, radius: f64 },
    Sleep,
    Respawn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub on: On,
    pub conds: Vec<Cond>,
    pub once: bool,
    pub steps: Steps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub item: String,
    pub pages: Vec<String>,
    pub stat: String,
    pub by: f64,
    pub set: String,
}

pub(super) fn parse_scene(f: &Fields) -> R<Scene> {
    f.only(&["speaker", "start", "locked", "nodes"])?;
    let speaker = f.text_or("speaker", "")?;
    let mut nodes = BTreeMap::new();
    for (name, n) in f.v["nodes"].as_object().ok_or("нужны реплики nodes")? {
        let at = |e: String| format!("реплика «{name}»: {e}");
        let n = Fields { v: n, space: f.space };
        n.only(&["speaker", "text", "do", "answers"]).map_err(at)?;
        let mut answers = Vec::new();
        for a in n.array("answers").map_err(at)? {
            let a = Fields { v: a, space: f.space };
            a.only(&["text", "to", "if", "do"]).map_err(at)?;
            answers.push(Answer {
                text: a.text("text").map_err(at)?,
                to: a.text_or("to", "")?,
                conds: a.conds("if").map_err(at)?,
                steps: a.steps("do").map_err(at)?,
            });
        }
        nodes.insert(
            name.clone(),
            Node {
                speaker: n.text_or("speaker", &speaker)?,
                text: n.texts("text").map_err(at)?,
                steps: n.steps("do").map_err(at)?,
                answers,
            },
        );
    }
    Ok(Scene { start: f.text_or("start", "start")?, locked: f.flag("locked", false)?, nodes })
}

pub(super) fn parse_trigger(f: &Fields) -> R<Trigger> {
    let v = f.v;
    let event = f.text("on")?;
    let mut fields = vec!["on", "if", "once", "do"];
    match event.as_str() {
        "enter" => fields.extend(["at", "radius"]),
        "touch" => fields.extend(["at", "radius", "block"]),
        "struck" => fields.extend(["at", "radius", "spell", "school", "block", "beast"]),
        "cast" => fields.push("spell"),
        "kill" => fields.push("entity"),
        "use" => fields.push("item"),
        _ => {}
    }
    f.only(&fields).map_err(|e| format!("on «{event}»: {e}"))?;
    let on = match event.as_str() {
        "check" => On::Check,
        "struck" => On::Struck {
            spell: v.get("spell").map(|_| f.id("spell")).transpose()?.unwrap_or_default(),
            school: f.text_or("school", "")?,
            block: f.text_or("block", "")?,
            beast: v.get("beast").map(|_| f.id("beast")).transpose()?.unwrap_or_default(),
            at: f.spot_or("at")?,
            radius: f.bound("radius", 0., 1e6, Some(0.))?,
        },
        "enter" => On::Enter { at: f.spot("at")?, radius: f.num_or("radius", 4.0)? },
        "cast" => On::Cast(if v["spell"].is_null() { String::new() } else { f.id("spell")? }),
        "kill" => On::Kill(f.text("entity")?),
        "use" => On::Use(f.text("item")?),
        "touch" => On::Touch { block: f.text_or("block", "")?, at: f.spot_or("at")?, radius: f.num_or("radius", 0.0)? },
        "sleep" => On::Sleep,
        "respawn" => On::Respawn,
        other => return Err(format!("нет события «{other}»")),
    };
    Ok(Trigger { on, conds: f.conds("if")?, once: f.flag("once", true)?, steps: f.steps("do")? })
}

pub(super) fn parse_quest(f: &Fields) -> R<Quest> {
    f.only(&["title", "from", "steps"])?;
    let mut steps = Vec::new();
    for s in f.list("steps")? {
        s.only(&["goal", "if", "do", "updates", "journal"])?;
        let conds = s.conds("if")?;
        if conds.is_empty() {
            return Err(format!("шаг {}: нужно условие if — когда он выполнен", steps.len() + 1));
        }
        steps.push(QuestStep {
            goal: s.text("goal")?,
            updates: s.goals("updates")?,
            journal: s.text_or("journal", "")?,
            conds,
            steps: s.steps("do")?,
        });
    }
    if steps.is_empty() {
        return Err("нужны шаги steps".into());
    }
    Ok(Quest { title: f.text("title")?, from: f.text_or("from", "")?, steps })
}

pub(super) fn parse_book(f: &Fields) -> R<Book> {
    f.only(&["title", "author", "item", "pages", "stat", "by", "set"])?;
    let pages = f.texts("pages")?;
    if pages.is_empty() {
        return Err("book: нужна хотя бы одна страница pages".into());
    }
    Ok(Book {
        title: f.text("title")?,
        author: f.text_or("author", "")?,
        item: f.text_or("item", "")?,
        pages,
        stat: f.text_or("stat", "")?,
        by: f.num_or("by", 1.0)?,
        set: f.text_or("set", "")?,
    })
}
