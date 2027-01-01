//! Что игра помнит об одном игроке. Хранится в сохранении мира и переживает смерть.
use mod_api::serde_json::{self, Value, json};
use mod_api::{AttachmentCodec, AttachmentError, AttachmentStore, AttachmentType, Compound, OwnerAttachmentType, ServerHost, Tag};
use saga_protocol::attachments as att;
use saga_protocol::locale::tr;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// История, которая уже началась для этого игрока.
    pub story: String,
    pub mana: f64,
    /// Прибавка к наибольшей мане сверх правил.
    pub mana_bonus: f64,
    /// Долг: сколько маны взято у собственного тела.
    pub strain: f64,
    pub mastery: BTreeMap<String, f64>,
    pub gifts: BTreeSet<String>,
    pub spells: Vec<String>,
    pub chosen: String,
    /// Заклинание на быстрой кнопке `R` (творится без смены предмета в руке).
    pub quick_spell: String,
    pub flags: BTreeMap<String, f64>,
    pub goal: String,
    pub notes: Vec<String>,
    pub level: u32,
    /// Опыт, набранный на этом уровне.
    pub xp: f64,
    pub gold: f64,
    pub points: f64,
    /// Только то, что уже менялось: остальное берётся из `start`.
    pub stats: BTreeMap<String, f64>,
    pub kills: BTreeMap<String, f64>,
    pub quests: BTreeMap<String, Progress>,
    pub done: BTreeSet<String>,
    /// Время и итог завершённых поручений (для дневника; не нарушает формат старых сохранений).
    pub done_meta: BTreeMap<String, DoneMeta>,
    /// Поручение, цель которого показана на экране.
    pub tracked: String,
    pub hospital: String,
    /// Время мира в миг смерти, от которой ещё не оправился.
    pub wounded_at: Option<f64>,
    /// Что игрок сам положил в девять ячеек панели; пустое имя — ничего. `None` — ещё не разбирали.
    pub panel: Option<Vec<String>>,
    /// Ячейка панели, занятая щелчком «взять в руку»: следующая такая вещь ляжет туда же.
    pub drawn: Option<u32>,
    /// Продолжения истории без команд. У старых героев этого поля нет.
    pub wait: Vec<Value>,
    pub companion: String,
    /// Системная практика навыков (0 → 100+) и открытые учителями пороги (20 / 40 / 60 / 80).
    pub practices: BTreeMap<String, f64>,
    pub caps: BTreeMap<String, u8>,
    /// Незнакомые поля той же версии возвращаем без изменений.
    pub extra: BTreeMap<String, Value>,
}

/// Место в поручении: номер шага, сколько кого было убито к его началу, и отметки для дневника.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub step: usize,
    pub kills: BTreeMap<String, f64>,
    pub when: String,
    pub updated: u64,
    pub result: String,
}

/// Запись о завершённом поручении в дневнике.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DoneMeta {
    pub when: String,
    pub updated: u64,
    pub result: String,
}

impl State {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "version": 1, "story": self.story, "mana": self.mana, "mana_bonus": self.mana_bonus,
            "strain": self.strain, "mastery": self.mastery, "gifts": self.gifts,
            "spells": self.spells, "chosen": self.chosen, "flags": self.flags,
            "goal": self.goal, "notes": self.notes,
            "level": self.level, "xp": self.xp, "gold": self.gold, "points": self.points,
            "stats": self.stats, "kills": self.kills, "done": self.done, "tracked": self.tracked,
            "quests": self.quests.iter().map(|(id, q)| {
                let mut m = serde_json::Map::new();
                m.insert("step".into(), json!(q.step));
                m.insert("kills".into(), json!(q.kills));
                if !q.when.is_empty() {
                    m.insert("when".into(), json!(q.when));
                }
                if q.updated > 0 {
                    m.insert("updated".into(), json!(q.updated));
                }
                if !q.result.is_empty() {
                    m.insert("result".into(), json!(q.result));
                }
                (id.clone(), Value::Object(m))
            }).collect::<serde_json::Map<_, _>>(),
            "hospital": self.hospital, "wounded_at": self.wounded_at,
            "panel": self.panel, "drawn": self.drawn,
        });
        for (k, x) in &self.extra {
            v[k] = x.clone();
        }
        if !self.companion.is_empty() {
            v["companion"] = json!(self.companion);
        }
        if !self.quick_spell.is_empty() {
            v["quick_spell"] = json!(self.quick_spell);
        }
        if !self.wait.is_empty() {
            v["wait"] = json!(self.wait);
        }
        if !self.practices.is_empty() {
            v["practices"] = json!(self.practices);
        }
        if !self.caps.is_empty() {
            v["caps"] = json!(self.caps);
        }
        if !self.done_meta.is_empty() {
            let dm: serde_json::Map<String, Value> = self
                .done_meta
                .iter()
                .map(|(id, d)| {
                    let mut m = serde_json::Map::new();
                    if !d.when.is_empty() {
                        m.insert("when".into(), json!(d.when));
                    }
                    if d.updated > 0 {
                        m.insert("updated".into(), json!(d.updated));
                    }
                    if !d.result.is_empty() {
                        m.insert("result".into(), json!(d.result));
                    }
                    (id.clone(), Value::Object(m))
                })
                .collect();
            v["done_meta"] = Value::Object(dm);
        }
        v
    }

    pub fn from_json(v: &Value) -> State {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let list =
            |k: &str| -> Vec<String> { v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect() };
        let nums_in = |v: &Value, k: &str| -> BTreeMap<String, f64> {
            v[k].as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_f64()?))).collect()
        };
        let nums = |k: &str| nums_in(v, k);
        let caps: BTreeMap<String, u8> =
            v["caps"].as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_u64()?.min(255) as u8))).collect();
        State {
            companion: text("companion"),
            practices: nums("practices"),
            caps,
            extra: v
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "version"
                            | "story"
                            | "mana"
                            | "mana_bonus"
                            | "strain"
                            | "mastery"
                            | "gifts"
                            | "spells"
                            | "chosen"
                            | "quick_spell"
                            | "flags"
                            | "goal"
                            | "notes"
                            | "level"
                            | "xp"
                            | "gold"
                            | "points"
                            | "stats"
                            | "kills"
                            | "done"
                            | "tracked"
                            | "quests"
                            | "hospital"
                            | "wounded_at"
                            | "panel"
                            | "drawn"
                            | "wait"
                            | "companion"
                            | "practices"
                            | "caps"
                            | "done_meta"
                    )
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            story: text("story"),
            wait: v["wait"].as_array().cloned().unwrap_or_default(),
            mana: v["mana"].as_f64().unwrap_or(0.0),
            mana_bonus: v["mana_bonus"].as_f64().unwrap_or(0.0),
            strain: v["strain"].as_f64().unwrap_or(0.0),
            mastery: nums("mastery"),
            gifts: list("gifts").into_iter().collect(),
            spells: list("spells"),
            chosen: text("chosen"),
            quick_spell: text("quick_spell"),
            flags: nums("flags"),
            goal: text("goal"),
            notes: list("notes"),
            level: v["level"].as_u64().unwrap_or(0) as u32,
            xp: v["xp"].as_f64().unwrap_or(0.0),
            gold: v["gold"].as_f64().unwrap_or(0.0),
            points: v["points"].as_f64().unwrap_or(0.0),
            stats: nums("stats"),
            kills: nums("kills"),
            quests: v["quests"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(id, q)| {
                    (
                        id.clone(),
                        Progress {
                            step: q["step"].as_u64().unwrap_or(0) as usize,
                            kills: nums_in(q, "kills"),
                            when: q["when"].as_str().unwrap_or_default().to_string(),
                            updated: q["updated"].as_u64().unwrap_or(0),
                            result: q["result"].as_str().unwrap_or_default().to_string(),
                        },
                    )
                })
                .collect(),
            done: list("done").into_iter().collect(),
            done_meta: v["done_meta"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(id, d)| {
                    (
                        id.clone(),
                        DoneMeta {
                            when: d["when"].as_str().unwrap_or_default().to_string(),
                            updated: d["updated"].as_u64().unwrap_or(0),
                            result: d["result"].as_str().unwrap_or_default().to_string(),
                        },
                    )
                })
                .collect(),
            tracked: text("tracked"),
            hospital: text("hospital"),
            wounded_at: v["wounded_at"].as_f64(),
            panel: v["panel"]
                .is_array()
                .then(|| v["panel"].as_array().into_iter().flatten().map(|x| x.as_str().unwrap_or_default().to_string()).collect()),
            drawn: v["drawn"].as_u64().map(|n| n as u32),
        }
    }

    pub fn mastery(&self, school: &str) -> f64 {
        self.mastery.get(school).copied().unwrap_or(0.0)
    }

    pub fn flag(&self, name: &str) -> f64 {
        self.flags.get(name).copied().unwrap_or(0.0)
    }

    pub fn learn(&mut self, spell: &str) {
        if !self.spells.iter().any(|s| s == spell) {
            self.spells.push(spell.to_string());
        }
        if self.chosen.is_empty() {
            self.chosen = spell.to_string();
        }
        if self.quick_spell.is_empty() && matches!(spell, "common:dash" | "common:repulse" | "common:blade_heat" | "common:wind_edge") {
            self.quick_spell = spell.to_string();
        }
    }

    pub fn forget(&mut self, spell: &str) {
        self.spells.retain(|s| s != spell);
        if self.chosen == spell {
            self.chosen = self.spells.first().cloned().unwrap_or_default();
        }
        if self.quick_spell == spell {
            self.quick_spell.clear();
        }
    }

    /// Следующее или предыдущее известное заклинание по кругу.
    pub fn cycle(&mut self, step: isize) {
        if self.spells.is_empty() {
            return;
        }
        let n = self.spells.len() as isize;
        let at = self.spells.iter().position(|s| *s == self.chosen).unwrap_or(0) as isize;
        self.chosen = self.spells[(at + step).rem_euclid(n) as usize].clone();
    }
}

fn pack(v: &Value) -> Compound {
    [("json".into(), Tag::String(v.to_string().as_str().into()))].into()
}

fn unpack(c: &Compound) -> Result<Value, AttachmentError> {
    match c.get(&"json".into()) {
        Some(Tag::String(s)) => {
            let text = s.to_string().map_err(|_| AttachmentError::Decode)?;
            serde_json::from_str(&text).map_err(|_| AttachmentError::Decode)
        }
        _ => Err(AttachmentError::Decode),
    }
}

fn decode_state(c: &Compound) -> Result<State, AttachmentError> {
    let mut v = unpack(c)?;
    if v["wait"].as_array().is_some_and(Vec::is_empty)
        && let Some(map) = v.as_object_mut()
    {
        map.remove("wait");
    }
    let bad = AttachmentError::Decode;
    // До версии 1 отсутствующие поля получали начальные значения. Неверный тип
    // имеющегося поля (особенно номер шага) нельзя принимать за начало игры.
    let old = v.get("version").is_none();
    if !v["story"].is_string() || (!old && v["version"] != 1) {
        return Err(bad);
    }
    let s = State::from_json(&v);
    if s.level > 1000 || s.drawn.is_some_and(|n| n >= 9) || s.panel.as_ref().is_some_and(|p| p.len() > 9) {
        return Err(bad);
    }
    fn matches(saved: &Value, read: &Value, old: bool) -> bool {
        match (saved, read) {
            (Value::Object(a), Value::Object(b)) => {
                (old || a.len() == b.len()) && a.iter().all(|(k, x)| b.get(k).is_some_and(|y| matches(x, y, old)))
            }
            (Value::Number(x), Value::Number(y)) if y.is_f64() => x.as_f64() == y.as_f64(),
            _ => saved == read,
        }
    }
    if !matches(&v, &s.to_json(), old) || s.quests.iter().any(|(id, _)| !v["quests"][id]["step"].is_u64() || s.done.contains(id)) {
        return Err(bad);
    }
    Ok(s)
}

// serde_json превращает бесконечность в null. Такую запись сам движок уже не прочтёт.
fn encode_state(s: &State) -> Result<Compound, AttachmentError> {
    let numbers = [s.mana, s.mana_bonus, s.strain, s.xp, s.gold, s.points];
    if numbers
        .iter()
        .chain(&s.wounded_at)
        .chain(s.mastery.values())
        .chain(s.flags.values())
        .chain(s.stats.values())
        .chain(s.kills.values())
        .chain(s.quests.values().flat_map(|q| q.kills.values()))
        .any(|n| !n.is_finite())
    {
        return Err(AttachmentError::Encode);
    }
    Ok(pack(&s.to_json()))
}

static STATE: OwnerAttachmentType<State> = OwnerAttachmentType::new(
    att::STATE.namespace,
    att::STATE.name,
    State::default,
    AttachmentCodec { encode: encode_state, decode: decode_state },
)
.copy_on_death();

/// Готовая строка для экрана игрока: клиент не читает файлы истории, ему всё присылает сервер.
pub static VIEW: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::VIEW.namespace,
    att::VIEW.name,
    || Value::Null,
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

/// Импульсы камеры (рывок, мощный каст, кольцо углей). Читается модом камеры отдельно от `saga:view`.
pub static CAMERA_FX: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::CAMERA_FX.namespace,
    att::CAMERA_FX.name,
    || Value::Null,
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

/// Признак «без песочницы» для клиентской части самого движка. `view` и `window` на клиенте
/// читает только мод экрана: копию записи получает один мод.
pub static PLAIN: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::PLAIN.namespace,
    att::PLAIN.name,
    || Value::Null,
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

/// Открытое окно: разговор, торговля, обучение, герой.
pub static WINDOW: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::WINDOW.namespace,
    att::WINDOW.name,
    || Value::Null,
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

/// Движения видны каждому наблюдателю, пока идёт замах.
pub static SWINGS: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::SWINGS.namespace,
    att::SWINGS.name,
    || json!([]),
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

/// Дерущиеся с этим героем люди. Только им ПКМ адресует удар вместо разговора.
pub static FOES: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::FOES_ENGINE.namespace,
    att::FOES_ENGINE.name,
    || json!([]),
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

// Клиентская копия достаётся одному читателю. Все три списка меняются одной сделкой.
pub static FOES_MOVES: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::FOES_MOVES.namespace,
    att::FOES_MOVES.name,
    || json!([]),
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

pub static FOES_UI: OwnerAttachmentType<Value> = OwnerAttachmentType::new(
    att::FOES_UI.namespace,
    att::FOES_UI.name,
    || json!([]),
    AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack },
);

pub fn foe(host: &mut dyn mod_api::ClientHost, entity: u32) -> bool {
    host.local_player()
        .and_then(|p| FOES.get_existing(host, p.uuid()).ok().flatten())
        .is_some_and(|ids| ids.as_array().is_some_and(|a| a.iter().any(|id| id.as_u64() == Some(u64::from(entity)))))
}

/// Что помнит сам мир: для нор — сколько зверей убито и когда погиб последний.
pub static WORLD: AttachmentType<BTreeMap<String, (u32, f64)>> = AttachmentType {
    namespace: "saga",
    name: "world",
    default: BTreeMap::new,
    codec: Some(AttachmentCodec {
        encode: |m| Ok(pack(&json!(m))),
        decode: |c| {
            let v = unpack(c)?;
            Ok(v.as_object()
                .into_iter()
                .flatten()
                .map(|(k, x)| (k.clone(), (x[0].as_u64().unwrap_or(0) as u32, x[1].as_f64().unwrap_or(0.0))))
                .collect())
        },
    }),
    copy_on_death: false,
    sync: false,
};

pub static PROPS: AttachmentType<Value> = AttachmentType {
    namespace: "saga",
    name: "props",
    default: || json!({}),
    codec: Some(AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack }),
    copy_on_death: false,
    sync: false,
};

/// До какого рассвета отсутствует павший защитник.
pub static FALLEN: AttachmentType<Value> = AttachmentType {
    namespace: "saga",
    name: "fallen",
    default: || json!({}),
    codec: Some(AttachmentCodec { encode: |v| Ok(pack(v)), decode: unpack }),
    copy_on_death: false,
    sync: false,
};

/// Блок, изменённый чарами на время: где, что было, до какого времени мира.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub dimension: String,
    pub at: [i32; 3],
    pub was: String,
    pub until: i64,
}

/// Лежит в сохранении мира: блоки вернутся и после выхода из игры.
pub static TRACES: AttachmentType<Vec<Trace>> = AttachmentType {
    namespace: "saga",
    name: "traces",
    default: Vec::new,
    codec: Some(AttachmentCodec {
        encode: |all| Ok(pack(&all.iter().map(|t| json!([t.dimension, t.at, t.was, t.until])).collect())),
        decode: |c| {
            let v = unpack(c)?;
            Ok(v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| {
                    let n = |i: usize| t[1][i].as_i64().map(|n| n as i32);
                    Some(Trace {
                        dimension: t[0].as_str()?.into(),
                        at: [n(0)?, n(1)?, n(2)?],
                        was: t[2].as_str()?.into(),
                        until: t[3].as_i64()?,
                    })
                })
                .collect())
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Координата хранилища для сохранения исходного содержимого и восстановления при «Новой игре».
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChestCoord {
    pub dimension: String,
    pub at: [i32; 3],
}

impl ChestCoord {
    pub fn new(dimension: impl Into<String>, at: [i32; 3]) -> Self {
        Self { dimension: dimension.into(), at }
    }

    pub fn key(&self) -> String {
        format!("{}|{},{},{}", self.dimension, self.at[0], self.at[1], self.at[2])
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (dim, coords) = s.rsplit_once('|')?;
        if dim.is_empty() {
            return None;
        }
        let mut parts = coords.split(',');
        let x = parts.next()?.parse().ok()?;
        let y = parts.next()?.parse().ok()?;
        let z = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { dimension: dim.to_string(), at: [x, y, z] })
    }
}

/// Исходный NBT сундуков, бочек, мешков и полок мира (записывается один раз на координату, переживает «Новую игру»).
pub static CHEST_ORIG: AttachmentType<BTreeMap<ChestCoord, Compound>> = AttachmentType {
    namespace: "saga",
    name: "chest_orig",
    default: BTreeMap::new,
    codec: Some(AttachmentCodec {
        encode: |all| {
            let mut out = Compound::new();
            for (coord, data) in all {
                out.insert(coord.key().as_str().into(), Tag::Compound(data.clone()));
            }
            Ok(out)
        },
        decode: |c| {
            let mut out = BTreeMap::new();
            for (k, v) in c.iter() {
                let key = k.to_string().map_err(|_| AttachmentError::Decode)?;
                let coord = ChestCoord::parse(&key).ok_or(AttachmentError::Decode)?;
                let Tag::Compound(data) = v else { return Err(AttachmentError::Decode) };
                out.insert(coord, data.clone());
            }
            Ok(out)
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Хранилища, чьи чанки были не загружены в момент «Новой игры»: восстанавливаются при загрузке или открытии.
pub static CHEST_PENDING: AttachmentType<BTreeSet<ChestCoord>> = AttachmentType {
    namespace: "saga",
    name: "chest_pending",
    default: BTreeSet::new,
    codec: Some(AttachmentCodec {
        encode: |all| {
            let list = all.iter().map(|c| Tag::String(c.key().as_str().into())).collect();
            Ok([("coords".into(), Tag::List(list))].into())
        },
        decode: |c| {
            let Some(Tag::List(list)) = c.get(&"coords".into()) else {
                return Ok(BTreeSet::new());
            };
            let mut out = BTreeSet::new();
            for t in list {
                let Tag::String(s) = t else { return Err(AttachmentError::Decode) };
                let key = s.to_string().map_err(|_| AttachmentError::Decode)?;
                let coord = ChestCoord::parse(&key).ok_or(AttachmentError::Decode)?;
                out.insert(coord);
            }
            Ok(out)
        },
    }),
    copy_on_death: false,
    sync: false,
};

// Отдельная копия исходного NBT, в том числе если внутри даже не JSON.
static BACKUP: AttachmentType<Compound> = AttachmentType {
    namespace: "saga",
    name: "state_backup",
    default: Compound::new,
    codec: Some(AttachmentCodec { encode: |v| Ok(v.clone()), decode: |v| Ok(v.clone()) }),
    copy_on_death: true,
    sync: false,
};

fn read_or_copy(host: &mut dyn ServerHost, me: u128) -> Result<State, (AttachmentError, bool)> {
    STATE.get_existing(host, me).map(Option::unwrap_or_default).map_err(|e| {
        let holder = mod_api::Holder::Player(me);
        let copied = host.saved(holder, "saga", "state").ok().flatten().is_some_and(|raw| BACKUP.set(host, holder, raw).is_ok());
        (e, copied)
    })
}

pub fn restore(host: &mut dyn ServerHost, player: mod_api::PlayerRef) -> Option<State> {
    let me = player.uuid();
    match read_or_copy(host, me) {
        Ok(s) => Some(s),
        Err((e, copied)) => {
            crate::play::note(host, &format!("запись героя {me} не прочитана: {e:?}, копия saga:state_backup: {copied}"));
            let _ = player.tell(
                host,
                mod_api::Text::literal(tr(
                    "Не удалось прочитать запись героя. История остановлена, запись оставлена без изменений.",
                    "Could not read your character data. The story has stopped. Your save is unchanged.",
                )),
            );
            None
        }
    }
}

pub fn save(host: &mut dyn ServerHost, player: u128, s: State) -> Result<(), ()> {
    STATE.set(host, player, s).map_err(drop)
}

pub fn load(host: &mut dyn ServerHost, player: u128) -> State {
    STATE.get(host, player).unwrap_or_default()
}

/// Прочитать, изменить, записать. Внутри `change` к игре не обращаться.
pub fn change<R>(host: &mut dyn ServerHost, player: u128, change: impl FnOnce(&mut State) -> R) -> R {
    let Ok(old) = STATE.get(host, player) else {
        return change(&mut State::default());
    };
    let mut new = old.clone();
    let out = change(&mut new);
    if new != old {
        if let Err(e) = STATE.set(host, player, new) {
            crate::play::note(host, &format!("не удалось обновить запись героя {player}: {e:?}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_or_future_state_is_never_a_new_hero() {
        for v in [
            json!(null),
            json!({}),
            json!({"story":"a:x","gold":"?"}),
            json!({"story":"a:x","version":2}),
            json!({"story":"a:x","quests":{"a:q":{"step":-1}}}),
            json!({"story":"a:x","drawn":42}),
        ] {
            assert!(decode_state(&pack(&v)).is_err(), "{v}");
        }
    }

    #[test]
    fn old_state_keeps_quest_and_purse() {
        let v = json!({"story":"a:x","gold":7,"quests":{"a:q":{"step":2}}});
        let s = decode_state(&pack(&v)).unwrap();
        assert_eq!((s.gold, s.quests["a:q"].step, s.panel.clone()), (7.0, 2, None));
        assert_eq!(decode_state(&pack(&s.to_json())).unwrap(), s);
    }

    #[test]
    fn companion_and_unknown_fields_survive() {
        let mut v = State { story: "x:main".into(), ..Default::default() }.to_json();
        v["unknown"] = json!({"next":27});
        v["companion"] = json!("beast:x:hound");
        assert_eq!(decode_state(&pack(&v)).unwrap().to_json(), v);
    }

    #[test]
    fn old_version_one_and_pending_story_both_round_trip() {
        let mut s = State { story: "a:main".into(), ..Default::default() };
        assert!(s.to_json().get("wait").is_none());
        assert_eq!(decode_state(&encode_state(&s).unwrap()).unwrap(), s);
        s.wait.push(json!({"path":"start/1","left":12,"at":null,"pos":[0.0,64.0,1.0]}));
        assert_eq!(decode_state(&encode_state(&s).unwrap()).unwrap(), s);
    }

    #[test]
    fn never_save_a_number_as_null() {
        let mut s = State { gold: f64::INFINITY, ..State::default() };
        assert!(encode_state(&s).is_err());
        s.gold = 10.0;
        s.flags.insert("overflow".into(), f64::NAN);
        assert!(encode_state(&s).is_err());
    }

    #[test]
    fn survives_saving() {
        let mut s = State { story: "a:b".into(), mana: 12.5, ..Default::default() };
        s.learn("a:x");
        s.learn("a:y");
        s.learn("a:x");
        s.flags.insert("met".into(), 1.0);
        s.gifts.insert("fire".into());
        s.quests.insert(
            "a:q".into(),
            Progress {
                step: 1,
                kills: [("a:wolf".into(), 2.0)].into(),
                when: "День 2, вечер".into(),
                updated: 38000,
                result: String::new(),
            },
        );
        s.done.insert("a:old".into());
        s.done_meta.insert("a:old".into(), DoneMeta { when: "День 1, утро".into(), updated: 1000, result: "Хлеб разнесён.".into() });
        s.wounded_at = Some(1000.0);
        s.panel = Some(vec!["a:sword".into(), String::new()]);
        s.drawn = Some(0);
        s.level = 3;
        assert_eq!(s.spells.len(), 2);
        assert_eq!(State::from_json(&s.to_json()), s);
    }

    #[test]
    fn traces_survive_saving() {
        let all = vec![Trace {
            dimension: "minecraft:overworld".into(),
            at: [1, -2, 3],
            was: "minecraft:oak_log[axis=y]".into(),
            until: 1234567,
        }];
        let codec = TRACES.codec.as_ref().unwrap();
        assert_eq!((codec.decode)(&(codec.encode)(&all).unwrap()).unwrap(), all);
    }

    #[test]
    fn chest_snapshots_and_pending_survive_saving() {
        let c1 = ChestCoord::new("minecraft:overworld", [12, 70, -8]);
        let c2 = ChestCoord::new("minecraft:overworld", [-44, 65, 19]);
        let mut orig = BTreeMap::new();
        let data: Compound =
            [("Items".into(), Tag::List(vec![Tag::compound([("Slot", Tag::Byte(0)), ("id", Tag::String("common:bread".into()))])]))].into();
        orig.insert(c1.clone(), data);
        orig.insert(c2.clone(), Compound::new());
        let orig_codec = CHEST_ORIG.codec.as_ref().unwrap();
        assert_eq!((orig_codec.decode)(&(orig_codec.encode)(&orig).unwrap()).unwrap(), orig);

        let pending = BTreeSet::from([c1, c2]);
        let pend_codec = CHEST_PENDING.codec.as_ref().unwrap();
        assert_eq!((pend_codec.decode)(&(pend_codec.encode)(&pending).unwrap()).unwrap(), pending);
    }

    #[test]
    fn choosing_goes_round_and_forgetting_keeps_a_choice() {
        let mut s = State::default();
        s.cycle(1);
        s.learn("a");
        s.learn("b");
        s.cycle(-1);
        assert_eq!(s.chosen, "b");
        s.cycle(1);
        assert_eq!(s.chosen, "a");
        s.forget("a");
        assert_eq!(s.chosen, "b");
    }
}

/// С кем герой говорит, торгует или учится: номер существа, 0 — ни с кем. Для камеры, она читает эту запись одна.
static PARTNER: OwnerAttachmentType<i32> = OwnerAttachmentType::new(
    att::PARTNER.namespace,
    att::PARTNER.name,
    || 0,
    AttachmentCodec {
        encode: |n| Ok([("npc".into(), Tag::Int(*n))].into()),
        decode: |c| match c.get(&"npc".into()) {
            Some(Tag::Int(n)) => Ok(*n),
            _ => Err(AttachmentError::Decode),
        },
    },
);

/// Отдаёт игроку запись открытого окна; `Null` — окна нет.
pub fn show_window(host: &mut dyn ServerHost, player: mod_api::PlayerRef, v: Value) {
    let _ = PARTNER.set(host, player.uuid(), v["npc"].as_i64().unwrap_or(0) as i32);
    let _ = WINDOW.set(host, player.uuid(), v);
}

#[test]
fn broken_original_and_backup_remain_after_an_update() {
    let mut host = mod_api::testing::FakeHost::new();
    host.join(7, 17);
    let raw = pack(&json!({"version":999,"story":"a:x","gold":999}));
    host.attachments
        .read_saved_over([("saga".into(), Tag::compound([("state", Tag::compound([("value", Tag::Compound(raw.clone()))]))]))].into());
    let server: &mut dyn ServerHost = &mut host;
    let result = read_or_copy(server, 7);
    assert!(matches!(result, Err((_, true))), "{result:?}");
    change(server, 7, |s| s.gold = 3.0);
    let holder = mod_api::Holder::Player(7);
    assert_eq!(server.saved(holder, "saga", "state").unwrap(), Some(raw.clone()));
    assert_eq!(BACKUP.get_existing(server, holder).unwrap(), Some(raw));
}
