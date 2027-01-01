//! Базовые величины (`Num`, `Spot`, `At`) и язык действий (`Step`, `Steps`, `Bolt`).
use super::fields::{Fields, R};
use crate::cond::Cond;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Число, которое может расти с мастерством: `6` или `[6, 1]` (6 и ещё 1 за ступень).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Num(pub f64, pub f64);

impl Num {
    pub fn at(self, mastery: f64) -> f64 {
        self.0 + self.1 * mastery
    }

    pub(super) fn parse(v: &Value) -> R<Num> {
        if let Some(n) = v.as_f64() {
            return Ok(Num(n, 0.0));
        }
        match v.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
            Some([Some(a), Some(b)]) => Ok(Num(*a, *b)),
            _ => Err(format!("нужно число или [число, прибавка за мастерство], а здесь {v}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// Клетка перед поверхностью, в которую попали.
    Before,
    /// Сам задетый блок.
    On,
    /// Где стоит цель или рассказчик события.
    Here,
}

/// Место: точка карты по имени или числа `[x, y, z, поворот]`.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    Named(String),
    Here([f64; 4]),
}

pub type Steps = Arc<Vec<Step>>;

/// Одно действие. Из них собраны и чары, и сюжет.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Light {
        radius: i32,
        lit: bool,
    },
    Ward {
        fraction: f64,
        seconds: f64,
    },
    /// Кто слабее `health`, бежит от колдующего.
    Scare {
        seconds: Num,
        health: f64,
    },
    Cast {
        spell: String,
        mastery: f64,
    },
    Join(String),
    Leave(String),
    // Мир и чары
    Bolt(Arc<Bolt>),
    Area {
        range: Num,
        angle: f64,
        all: bool,
        steps: Steps,
    },
    Myself(Steps),
    Damage {
        amount: Num,
        kind: String,
    },
    Burn(Num),
    Unburn,
    Push {
        force: Num,
        lift: f64,
    },
    Effect {
        id: String,
        seconds: Num,
        level: i32,
    },
    Block {
        id: String,
        at: At,
        replace: bool,
        only_on: Vec<String>,
    },
    Clear {
        only: Vec<String>,
        radius: i32,
        drop: bool,
    },
    Column {
        height: Num,
        only_on: Vec<String>,
        swap: BTreeMap<String, String>,
    },
    Crumble {
        only: Vec<String>,
        count: Num,
    },
    Particles {
        id: String,
        count: i32,
        spread: f64,
    },
    Sound {
        id: String,
        volume: f64,
        pitch: f64,
    },
    Run(String),
    // История
    Set {
        flag: String,
        value: f64,
    },
    Add {
        flag: String,
        value: f64,
    },
    Learn(String),
    Forget(String),
    Gift(String),
    Mastery {
        school: String,
        value: f64,
    },
    Mana(f64),
    ManaBonus(f64),
    Give(String),
    Craft(String),
    Take(String),
    Goal(String),
    Note(String),
    Say {
        text: String,
        from: String,
    },
    Title {
        title: String,
        subtitle: String,
    },
    Scene(String),
    Close,
    Npc {
        id: String,
        at: Option<Spot>,
        yaw: Option<f64>,
    },
    NpcGone(String),
    Teleport(Spot),
    If {
        conds: Vec<Cond>,
        yes: Steps,
        no: Steps,
    },
    Wait {
        seconds: f64,
        steps: Steps,
    },
    Random(Vec<Steps>),
    // Герой
    Xp(f64),
    Gold(f64),
    Points(f64),
    Stat {
        stat: String,
        by: f64,
    },
    /// Пустое имя — нынешний собеседник.
    Trade(String),
    Teach(String),
    Hospital(String),
    Quest(String),
    Pardon(String),
    Cure,
    HealFull,
    /// Кулачный спор со ставкой (без виры и смерти).
    Duel {
        npc: String,
        bet: f64,
        win: String,
        lose: String,
    },
    /// Игра в кости на деньги.
    Dice {
        npc: String,
        bets: Vec<f64>,
    },
    /// Открыть книгу или записку.
    Book(String),
    /// Состарить / очистить пометку «краденое» со всех вещей за плату.
    Launder(f64),
    /// Кузнечная подгонка оружия в главной руке (`light`, `heavy`, `silver`) за плату.
    Temper {
        kind: String,
        fee: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bolt {
    pub range: Num,
    /// Блоков в секунду; 0 — долетает сразу.
    pub speed: f64,
    pub particle: String,
    pub in_water: bool,
    pub on_entity: Steps,
    pub on_block: Steps,
    pub on_end: Steps,
}

impl Fields<'_> {
    pub(super) fn required_steps(&self) -> R<Steps> {
        let steps = self.steps("do")?;
        if steps.is_empty() { Err("нужны действия do".into()) } else { Ok(steps) }
    }

    pub(super) fn steps(&self, k: &str) -> R<Steps> {
        let v = &self.v[k];
        let list = match v {
            Value::Null => return Ok(Arc::default()),
            Value::Array(a) => a.as_slice(),
            one => std::slice::from_ref(one),
        };
        list.iter()
            .enumerate()
            .map(|(i, s)| Fields { v: s, space: self.space }.step().map_err(|e| format!("{k}, действие {}: {e}", i + 1)))
            .collect::<R<Vec<_>>>()
            .map(Arc::new)
    }

    fn step(&self) -> R<Step> {
        const VERBS: &[(&str, &[&str])] = &[
            ("bolt", &[]),
            ("area", &["angle", "all", "do"]),
            ("self", &[]),
            ("damage", &["kind"]),
            ("burn", &[]),
            ("unburn", &[]),
            ("push", &["lift"]),
            ("effect", &["seconds", "level"]),
            ("block", &["at", "replace", "only_on"]),
            ("clear", &["radius", "drop"]),
            ("column", &["only_on", "swap"]),
            ("crumble", &["count"]),
            ("particles", &["count", "spread"]),
            ("sound", &["volume", "pitch"]),
            ("run", &[]),
            ("set", &["to"]),
            ("add", &["by"]),
            ("learn", &[]),
            ("forget", &[]),
            ("gift", &[]),
            ("light", &[]),
            ("douse", &[]),
            ("ward", &["seconds"]),
            ("scare", &["health"]),
            ("cast", &["mastery"]),
            ("join", &[]),
            ("leave", &[]),
            ("after", &["if", "do", "else"]),
            ("mastery", &["to"]),
            ("mana", &[]),
            ("mana_bonus", &[]),
            ("give", &["crafted"]),
            ("take", &[]),
            ("goal", &[]),
            ("note", &[]),
            ("say", &["from"]),
            ("title", &["subtitle"]),
            ("scene", &[]),
            ("close", &[]),
            ("npc", &["at", "yaw"]),
            ("npc_gone", &[]),
            ("teleport", &[]),
            ("if", &["do", "else"]),
            ("wait", &["do"]),
            ("random", &[]),
            ("xp", &[]),
            ("gold", &[]),
            ("points", &[]),
            ("stat", &["by"]),
            ("trade", &[]),
            ("teach", &[]),
            ("hospital", &[]),
            ("quest", &[]),
            ("pardon", &[]),
            ("cure", &[]),
            ("heal_full", &[]),
            ("duel", &["bet", "win", "lose"]),
            ("dice", &["bets"]),
            ("book", &[]),
            ("launder", &[]),
            ("temper", &["fee"]),
        ];
        let o = self.v.as_object().ok_or("нужен объект { … }")?;
        let (verb, extra) = VERBS
            .iter()
            .find(|(verb, _)| o.contains_key(*verb))
            .ok_or_else(|| format!("незнакомое действие: {}", o.keys().cloned().collect::<Vec<_>>().join(", ")))?;
        let mut known = vec![*verb];
        known.extend(*extra);
        self.only(&known)?;
        let v = &self.v[*verb];
        if matches!(*verb, "unburn" | "close" | "cure" | "heal_full") && v != true {
            return Err(format!("«{verb}»: нужно true"));
        }
        Ok(match *verb {
            "bolt" => {
                let b = Fields { v, space: self.space };
                b.only(&["range", "speed", "particle", "in_water", "on_entity", "on_block", "on_end"])?;
                Step::Bolt(Arc::new(Bolt {
                    range: b.scale("range")?,
                    speed: b.num_or("speed", 0.0)?,
                    particle: b.text_or("particle", "minecraft:enchanted_hit")?,
                    in_water: b.flag("in_water", true)?,
                    on_entity: b.steps("on_entity")?,
                    on_block: b.steps("on_block")?,
                    on_end: b.steps("on_end")?,
                }))
            }
            "area" => Step::Area {
                range: self.scale("area")?,
                angle: self.num_or("angle", 360.0)?,
                all: self.flag("all", false)?,
                steps: self.steps("do")?,
            },
            "self" => Step::Myself(self.steps("self")?),
            "damage" => Step::Damage { amount: self.scale("damage")?, kind: self.text_or("kind", "minecraft:magic")? },
            "burn" => Step::Burn(self.scale("burn")?),
            "unburn" => Step::Unburn,
            "push" => Step::Push { force: self.scale("push")?, lift: self.num_or("lift", 0.25)? },
            "effect" => Step::Effect {
                id: self.text("effect")?,
                seconds: self.scale_or("seconds", 10.0)?,
                level: self.num_or("level", 1.0)? as i32,
            },
            "block" => Step::Block {
                id: self.text("block")?,
                at: match self.text_or("at", "before")?.as_str() {
                    "before" => At::Before,
                    "on" => At::On,
                    "here" => At::Here,
                    other => return Err(format!("at: «{other}», а бывает before, on, here")),
                },
                replace: self.flag("replace", false)?,
                only_on: self.texts("only_on")?,
            },
            "clear" => {
                Step::Clear { only: self.texts("clear")?, radius: self.num_or("radius", 0.0)? as i32, drop: self.flag("drop", false)? }
            }
            "column" => Step::Column {
                height: self.scale("column")?,
                only_on: self.texts("only_on")?,
                swap: self
                    .object("swap")?
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| Ok((k.clone(), v.as_str().ok_or("swap: нужны строки")?.to_string())))
                    .collect::<R<_>>()?,
            },
            "crumble" => Step::Crumble { only: self.texts("crumble")?, count: self.scale_or("count", 1.0)? },
            "particles" => Step::Particles {
                id: self.text("particles")?,
                count: self.num_or("count", 10.0)? as i32,
                spread: self.num_or("spread", 0.3)?,
            },
            "sound" => Step::Sound { id: self.text("sound")?, volume: self.num_or("volume", 1.0)?, pitch: self.num_or("pitch", 1.0)? },
            "run" => Step::Run(self.text("run")?),
            "set" => Step::Set { flag: self.text("set")?, value: self.num_or("to", 1.0)? },
            "add" => Step::Add { flag: self.text("add")?, value: self.num_or("by", 1.0)? },
            "learn" => Step::Learn(self.id("learn")?),
            "forget" => Step::Forget(self.id("forget")?),
            "gift" => Step::Gift(self.text("gift")?),
            "light" | "douse" => Step::Light { radius: self.integer(verb, 0, 10, 0)? as i32, lit: *verb == "light" },
            "ward" => Step::Ward { fraction: self.bound("ward", 0., 1., None)?, seconds: self.bound("seconds", 0.05, 86400., None)? },
            "scare" => Step::Scare { seconds: self.scale("scare")?, health: self.bound("health", 1., 1000., Some(24.))? },
            "cast" => Step::Cast { spell: self.id("cast")?, mastery: self.bound("mastery", 0., 100., Some(0.))? },
            "join" => Step::Join(self.companion(&self.text("join")?)),
            "leave" => Step::Leave(self.companion(&self.text("leave")?)),
            "after" => Step::Wait {
                seconds: self.bound("after", 0., 86400., None)?,
                steps: Arc::new(vec![Step::If { conds: self.conds("if")?, yes: self.required_steps()?, no: self.steps("else")? }]),
            },
            "mastery" => Step::Mastery { school: self.text("mastery")?, value: self.num("to")? },
            "mana" => Step::Mana(self.num("mana")?),
            "mana_bonus" => Step::ManaBonus(self.num("mana_bonus")?),
            "give" if self.flag("crafted", false)? => Step::Craft(self.text("give")?),
            "give" => Step::Give(self.text("give")?),
            "take" => Step::Take(self.text("take")?),
            "goal" => Step::Goal(self.text("goal")?),
            "note" => Step::Note(self.text("note")?),
            "say" => Step::Say { text: self.text("say")?, from: self.text_or("from", "")? },
            "title" => Step::Title { title: self.text("title")?, subtitle: self.text_or("subtitle", "")? },
            "scene" => Step::Scene(self.id("scene")?),
            "close" => Step::Close,
            "npc" => {
                Step::Npc { id: self.id("npc")?, at: self.spot_or("at")?, yaw: self.v.get("yaw").map(|_| self.num("yaw")).transpose()? }
            }
            "npc_gone" => Step::NpcGone(self.id("npc_gone")?),
            "teleport" => Step::Teleport(self.spot("teleport")?),
            "if" => Step::If { conds: self.conds("if")?, yes: self.steps("do")?, no: self.steps("else")? },
            "wait" => Step::Wait { seconds: self.num("wait")?, steps: self.steps("do")? },
            "random" => Step::Random(
                v.as_array()
                    .ok_or("нужен список вариантов")?
                    .iter()
                    .map(|x| Fields { v: &serde_json::json!({ "do": x }), space: self.space }.steps("do"))
                    .collect::<R<_>>()?,
            ),
            "xp" => Step::Xp(self.num("xp")?),
            "gold" => Step::Gold(self.num("gold")?),
            "points" => Step::Points(self.num("points")?),
            "stat" => Step::Stat { stat: self.text("stat")?, by: self.num_or("by", 1.0)? },
            "trade" => Step::Trade(self.partner("trade")?),
            "teach" => Step::Teach(self.partner("teach")?),
            "hospital" => Step::Hospital(self.id("hospital")?),
            "quest" => Step::Quest(self.id("quest")?),
            "pardon" => Step::Pardon(self.id("pardon")?),
            "cure" => Step::Cure,
            "heal_full" => Step::HealFull,
            "duel" => {
                let bet = self.num_or("bet", 10.0)?;
                if bet < 0.0 {
                    return Err("duel: ставка bet не может быть отрицательной".into());
                }
                Step::Duel { npc: self.partner("duel")?, bet, win: self.text_or("win", "")?, lose: self.text_or("lose", "")? }
            }
            "dice" => {
                let bets = if self.v.get("bets").is_some() {
                    self.array("bets")?
                        .iter()
                        .map(|x| x.as_f64().filter(|n| *n > 0.0).ok_or_else(|| "dice.bets: нужны положительные числа".into()))
                        .collect::<R<Vec<_>>>()?
                } else {
                    vec![5.0, 15.0, 30.0]
                };
                if bets.is_empty() {
                    return Err("dice.bets: нужен хотя бы один размер ставки".into());
                }
                Step::Dice { npc: self.partner("dice")?, bets }
            }
            "book" => Step::Book(self.id("book")?),
            "launder" => {
                let fee = self.num("launder")?;
                if fee < 0.0 {
                    return Err("launder: цена не может быть отрицательной".into());
                }
                Step::Launder(fee)
            }
            "temper" => {
                let kind = self.text("temper")?;
                if !matches!(kind.as_str(), "light" | "heavy" | "silver") {
                    return Err(format!("temper: «{kind}», а бывает light, heavy, silver"));
                }
                let fee = self.num_or("fee", 35.0)?;
                if fee < 0.0 {
                    return Err("temper: цена не может быть отрицательной".into());
                }
                Step::Temper { kind, fee }
            }
            _ => unreachable!(),
        })
    }
}
