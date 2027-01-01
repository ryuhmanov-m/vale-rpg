//! Общие разборщики полей JSON-объектов контента.
use super::quest::GoalLine;
use super::step::{Num, Spot};
use crate::cond::Cond;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) type R<T> = Result<T, String>;

pub(super) const JOBS: &[&str] = &[
    "stir", "squabble", "dance", "dig", "carry", "sleep", "dice", "sit", "poke", "eat", "drink", "taunt", "sulk", "startle", "practice",
    "sniff", "groom", "scratch", "peck", "roll", "lean", "watch", "warm", "polish", "whittle", "count", "yawn",
];

/// Поля одного объекта; `space` дописывается к коротким именам (`elder` → `мод:elder`).
pub(super) struct Fields<'a> {
    pub(super) v: &'a Value,
    pub(super) space: &'a str,
}

impl Fields<'_> {
    pub(super) fn sub(&self, k: &str) -> Option<Fields<'_>> {
        self.v.get(k).map(|v| Fields { v, space: self.space })
    }

    pub(super) fn bound(&self, k: &str, min: f64, max: f64, default: Option<f64>) -> R<f64> {
        let n = match default {
            Some(d) => self.num_or(k, d)?,
            None => self.num(k)?,
        };
        if (min..=max).contains(&n) { Ok(n) } else { Err(format!("{k}: нужно число от {min} до {max}")) }
    }

    pub(super) fn integer(&self, k: &str, min: u32, max: u32, default: u32) -> R<u32> {
        let n = self.bound(k, min as f64, max as f64, Some(default as f64))?;
        if n.fract() != 0. {
            return Err(format!("{k}: нужно целое число"));
        }
        Ok(n as u32)
    }

    pub(super) fn interval(&self, k: &str, min: f64, max: f64) -> R<[f64; 2]> {
        let a = self.array(k)?;
        if let [a, b] = a
            && let (Some(a), Some(b)) = (a.as_f64(), b.as_f64())
            && min <= a
            && a <= b
            && b <= max
            && b > 0.
        {
            return Ok([a, b]);
        }
        Err(format!("{k}: нужны две границы по возрастанию от {min} до {max}"))
    }

    pub(super) fn companion(&self, id: &str) -> String {
        if let Some(b) = id.strip_prefix("beast:") { format!("beast:{}", self.full(b)) } else { self.full(id) }
    }

    pub(super) fn only(&self, known: &[&str]) -> R<()> {
        let o = self.v.as_object().ok_or("нужен объект { … }")?;
        if let Some((k, _)) = o.iter().find(|(k, v)| !k.starts_with('_') && v.is_null()) {
            return Err(format!("«{k}»: значение null недопустимо"));
        }
        match o.keys().find(|k| !known.contains(&k.as_str()) && !k.starts_with('_')) {
            Some(k) => Err(format!("незнакомое поле «{k}», есть только: {}", known.join(", "))),
            None => Ok(()),
        }
    }

    pub(super) fn text(&self, k: &str) -> R<String> {
        self.v[k].as_str().map(str::to_string).ok_or_else(|| format!("нужна строка «{k}»"))
    }

    pub(super) fn text_or(&self, k: &str, or: &str) -> R<String> {
        if self.v.get(k).is_some() { self.text(k) } else { Ok(or.to_string()) }
    }

    pub(super) fn flag(&self, k: &str, or: bool) -> R<bool> {
        self.v.get(k).map_or(Ok(or), |v| v.as_bool().ok_or_else(|| format!("«{k}»: нужно true или false")))
    }

    pub(super) fn object(&self, k: &str) -> R<Option<&serde_json::Map<String, Value>>> {
        self.v.get(k).map(|v| v.as_object().ok_or_else(|| format!("«{k}»: нужен объект"))).transpose()
    }

    pub(super) fn array(&self, k: &str) -> R<&[Value]> {
        self.v.get(k).map_or(Ok(&[]), |v| v.as_array().map(Vec::as_slice).ok_or_else(|| format!("«{k}»: нужен список")))
    }

    pub(super) fn texts(&self, k: &str) -> R<Vec<String>> {
        match &self.v[k] {
            Value::Null => Ok(Vec::new()),
            Value::String(s) => Ok(vec![s.clone()]),
            Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("«{k}»: нужны строки"))).collect(),
            _ => Err(format!("«{k}»: нужна строка или список строк")),
        }
    }

    pub(super) fn num(&self, k: &str) -> R<f64> {
        self.v[k].as_f64().ok_or_else(|| format!("нужно число «{k}»"))
    }

    pub(super) fn num_or(&self, k: &str, or: f64) -> R<f64> {
        if self.v[k].is_null() { Ok(or) } else { self.num(k) }
    }

    pub(super) fn scale(&self, k: &str) -> R<Num> {
        Num::parse(&self.v[k]).map_err(|e| format!("«{k}»: {e}"))
    }

    pub(super) fn scale_or(&self, k: &str, or: f64) -> R<Num> {
        if self.v[k].is_null() { Ok(Num(or, 0.0)) } else { self.scale(k) }
    }

    pub(super) fn conds(&self, k: &str) -> R<Vec<Cond>> {
        let mut all: Vec<Cond> = match &self.v[k] {
            Value::Null => Vec::new(),
            Value::Array(items) => items.iter().map(Cond::parse_value).collect::<R<_>>()?,
            other => vec![Cond::parse_value(other)?],
        };
        for c in &mut all {
            // Короткие имена в условиях тоже относятся к своему моду.
            if let Some((kind @ ("quest" | "done" | "after_dawn" | "kills" | "den_kills" | "hospital" | "knows" | "fine"), id)) =
                c.name.split_once(':')
            {
                c.name = format!("{kind}:{}", self.full(id));
            } else if let Some(id) = c.name.strip_prefix("with:") {
                c.name = format!("with:{}", self.companion(id));
            }
        }
        Ok(all)
    }

    pub(super) fn goals(&self, key: &str) -> R<Vec<GoalLine>> {
        self.list(key)?
            .iter()
            .map(|g| {
                g.only(&["if", "goal"]).map_err(|why| format!("{key}: {why}"))?;
                let conds = g.conds("if")?;
                if conds.is_empty() {
                    return Err(format!("{key}: нужно условие if"));
                }
                Ok(GoalLine { conds, goal: g.text("goal")? })
            })
            .collect()
    }

    pub(super) fn spot_or(&self, k: &str) -> R<Option<Spot>> {
        let v = &self.v[k];
        if v.is_null() {
            return Ok(None);
        }
        if let Some(name) = v.as_str() {
            return Ok(Some(Spot::Named(name.to_string())));
        }
        match v.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
            Some([Some(x), Some(y), Some(z)]) => Ok(Some(Spot::Here([*x, *y, *z, 0.0]))),
            Some([Some(x), Some(y), Some(z), Some(yaw)]) => Ok(Some(Spot::Here([*x, *y, *z, *yaw]))),
            _ => Err(format!("«{k}»: нужно имя точки или место [x, y, z] либо [x, y, z, поворот]")),
        }
    }

    pub(super) fn spot(&self, k: &str) -> R<Spot> {
        self.spot_or(k)?.ok_or_else(|| format!("«{k}»: нужно имя точки или место [x, y, z]"))
    }

    pub(super) fn list(&self, k: &str) -> R<Vec<Fields<'_>>> {
        match &self.v[k] {
            Value::Null => Ok(Vec::new()),
            Value::Array(a) => Ok(a.iter().map(|v| Fields { v, space: self.space }).collect()),
            _ => Err(format!("«{k}»: нужен список")),
        }
    }

    pub(super) fn points(&self, name: &str) -> R<Vec<Spot>> {
        self.array(name)?
            .iter()
            .map(|at| Fields { v: &serde_json::json!({"at": at}), space: self.space }.spot("at").map_err(|e| format!("{name}: {e}")))
            .collect()
    }

    pub(super) fn lines(&self) -> R<BTreeMap<String, Vec<String>>> {
        let mut lines = BTreeMap::new();
        if let Some(fields) = self.sub("lines") {
            fields
                .only(&[
                    "greet",
                    "armed",
                    "warn",
                    "alarm",
                    "fear",
                    "forgive",
                    "stranger",
                    "inside",
                    "knock",
                    "count",
                    "hearsay",
                    "refuse",
                    "hearsay_theft",
                    "hearsay_blow",
                    "hearsay_entry",
                    "hearsay_killing",
                    "refuse_theft",
                    "refuse_blow",
                    "refuse_entry",
                    "refuse_killing",
                ])
                .map_err(|e| format!("lines: {e}"))?;
            for key in fields.v.as_object().ok_or("lines: нужен объект")?.keys() {
                let values = fields.texts(key)?;
                if values.is_empty() || values.iter().any(|v| v.trim().is_empty()) {
                    return Err(format!("lines.{key}: нет слов"));
                }
                lines.insert(key.clone(), values);
            }
        }
        Ok(lines)
    }

    pub(super) fn id(&self, k: &str) -> R<String> {
        self.text(k).map(|t| self.full(&t))
    }

    pub(super) fn full(&self, id: &str) -> String {
        if id.contains(':') { id.to_string() } else { format!("{}:{id}", self.space) }
    }

    pub(super) fn partner(&self, k: &str) -> R<String> {
        let id = self.text(k)?;
        Ok(if id.is_empty() { id } else { self.full(&id) })
    }
}

/// Данные существа без внешних скобок.
pub(super) fn bare(nbt: &str) -> String {
    let t = nbt.trim();
    t.strip_prefix('{').and_then(|e| e.strip_suffix('}')).unwrap_or(t).trim().to_string()
}
