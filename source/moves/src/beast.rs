//! Звери и гоблины: скелет из файла модели, движения clips/beast по именам костей.
//! Чего у породы нет — ни кости, ни движения, — того просто не видно: остаётся прежний выпад.
use crate::clip::Clip;
use crate::rig::{Body, HEAD, LEFT_ARM, LEFT_LEG, Place, RIGHT_ARM, RIGHT_LEG, TORSO, ease};
use mod_api::serde_json::{Map, Value, from_str, json};
use mod_api::{FrameModelPoseEdit, PartPose};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Debug)]
pub struct Bone {
    pub name: String,
    pub up: Option<usize>,
    pub at: [f32; 3],
    pub turn: [f32; 3],
    pub scale: f32,
    /// Коробка кости в её осях; пустая кость — точка.
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

/// Скелет породы. Игра зовёт кости `cem#номер` в порядке обхода файла.
#[derive(Debug, Default)]
pub struct Bones {
    pub list: Vec<Bone>,
    /// Склад тела: у кого нет своего движения, берёт общее.
    pub kin: &'static str,
    /// Движения записаны для зверя с крестцом на высоте 10 точек.
    pub size: f32,
}

fn three(v: &Value) -> [f32; 3] {
    std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.) as f32)
}

impl Bones {
    /// Имя породы и её скелет. У людей и пустых файлов корня `carrier` нет.
    pub fn read(text: &str) -> Option<(String, Self)> {
        let file: Value = from_str(text).ok()?;
        let name = file["texture"].as_str()?.trim_end_matches(".png").rsplit('/').next()?.to_string();
        let mut bones = Self::default();
        for model in file["models"].as_array()? {
            bones.add(model, None);
        }
        if bones.list.first()?.name != "carrier" {
            return None;
        }
        let has = |n: &str| bones.find(n).is_some();
        bones.kin = if has("fang_r") {
            "spider"
        } else if has("s0") {
            "snake"
        } else if has("throat") {
            "toad"
        } else if has("leg_r2") {
            "beetle"
        } else if has("leg_fr") {
            "four"
        } else if has("arm_r") && has("leg_r") {
            "two"
        } else if has("wing_r") {
            "bird"
        } else {
            "blob"
        };
        let hip = bones.find("body").map_or(-10., |b| bones.list[b].at[1]);
        // Пауки и жуки носят тело низко, но велики в размахе ног.
        let floor = if bones.kin == "beetle" || bones.kin == "toad" { 0.5 } else { 0.3 };
        bones.size = (-hip / 10.).clamp(floor, 2.);
        Some((name, bones))
    }

    fn add(&mut self, v: &Value, up: Option<usize>) {
        let boxes = v["boxes"].as_array().map(Vec::as_slice).unwrap_or_default();
        let bound = |far: bool, pick: fn(f32, f32) -> f32| -> [f32; 3] {
            std::array::from_fn(|i| {
                let side = |b: &Value| {
                    let c = &b["coordinates"];
                    (c[i].as_f64().unwrap_or(0.) + if far { c[i + 3].as_f64().unwrap_or(0.) } else { 0. }) as f32
                };
                boxes.iter().map(side).reduce(pick).unwrap_or(0.)
            })
        };
        let me = self.list.len();
        self.list.push(Bone {
            name: v["id"].as_str().unwrap_or_default().trim_start_matches("b_").to_string(),
            up,
            at: three(&v["translate"]),
            turn: three(&v["rotate"]),
            scale: v["scale"].as_f64().unwrap_or(1.) as f32,
            lo: bound(false, f32::min),
            hi: bound(true, f32::max),
        });
        for kid in v["submodels"].as_array().into_iter().flatten() {
            self.add(kid, Some(me));
        }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|b| b.name == name)
    }

    /// Оружие, вылепленное вместе с фигурой: дитя правой кисти, не само предплечье и не лохмотья.
    pub fn tool(&self) -> Option<usize> {
        let hand = self.find("fore_r").or_else(|| self.find("arm_r"))?;
        self.list.iter().position(|b| b.up == Some(hand) && !b.name.starts_with("fore_") && !b.name.starts_with("hang_"))
    }

    pub fn rest(&self) -> Pose {
        self.list
            .iter()
            .map(|b| {
                let [x, y, z] = b.at;
                let r = b.turn.map(f32::to_radians);
                let mut p = PartPose::offset_and_rotation(x, y, z, r[0], r[1], r[2]);
                (p.x_scale, p.y_scale, p.z_scale) = (b.scale, b.scale, b.scale);
                p
            })
            .collect()
    }

    /// Место кости в осях корня, земля на нуле.
    pub fn world(&self, pose: &Pose, i: usize) -> Place {
        let p = place(&pose[i]);
        let p = Place { m: p.m.map(|r| r.map(|x| x * pose[i].x_scale)), ..p };
        match self.list[i].up {
            // Сам корень (`carrier`) остаётся за игрой: он стоит на земле и валит мёртвых.
            Some(up) if up != 0 => self.world(pose, up).then(&p),
            _ => p,
        }
    }

    /// Самая низкая точка тела. Уши, хвост и оружие земли не держат, а мнутся о неё.
    pub fn low(&self, pose: &Pose) -> f32 {
        const BODY: [&str; 9] = ["body", "chest", "head", "abdomen", "arm_", "fore_", "leg_", "shin_", "all"];
        let mut low = f32::MIN;
        let solid = |b: &Bone| b.lo != b.hi && b.up.is_some() && BODY.iter().any(|n| b.name.starts_with(n));
        for (i, b) in self.list.iter().enumerate().skip(1).filter(|(_, b)| solid(b)) {
            let w = self.world(pose, i);
            for c in 0..8 {
                low = low.max(w.apply(std::array::from_fn(|k| if c >> k & 1 == 1 { b.hi[k] } else { b.lo[k] }))[1]);
            }
        }
        low
    }
}

pub type Pose = Vec<PartPose>;

fn place(p: &PartPose) -> Place {
    Place { t: [p.x, p.y, p.z], ..Place::turn([p.x_rot, p.y_rot, p.z_rot].map(f32::to_degrees)) }
}

fn turned(p: &mut PartPose, to: &Place) {
    let a = to.angles();
    (p.x_rot, p.y_rot, p.z_rot) = (a[0], a[1], a[2]);
}

/// Движение зверя: каналы набраны по именам костей из самого файла.
/// `"leg_*0"` — обе стороны разом, числа записаны для правой; `"head.at"` — сдвиг, точки;
/// `rear` — подъём переда вокруг задних ног, градусы; `ground` — прижать к земле.
pub struct Move {
    pub clip: Clip,
    pub parts: Vec<(String, usize)>,
    size: usize,
    ground: bool,
}

impl Move {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut file: Value = from_str(text).map_err(|e| e.to_string())?;
        let mut parts: Vec<(String, usize, usize)> = Vec::new();
        let length = file["length"].clone();
        let looped = file["loop"] == true;
        let keys = file["keys"].as_array_mut().ok_or("нет keys")?;
        for key in keys.iter() {
            for (name, v) in key.as_object().into_iter().flatten().filter(|(n, _)| *n != "t") {
                if !parts.iter().any(|p| p.0 == *name) {
                    let n = v.as_array().map_or(1, Vec::len);
                    if n != if name == "rear" { 1 } else { 3 } {
                        return Err(format!("{name}: не то число чисел"));
                    }
                    let at = parts.last().map_or(0, |p| p.1 + p.2);
                    parts.push((name.clone(), at, n));
                }
            }
        }
        // Удар начинается и кончается покоем, писать это в каждом файле незачем.
        if !looped {
            for t in [json!(0.), length] {
                let i = keys.iter().position(|k| k["t"].as_f64() == t.as_f64()).unwrap_or_else(|| {
                    let i = if t.as_f64() == Some(0.) { 0 } else { keys.len() };
                    keys.insert(i, Value::Object(Map::from_iter([("t".into(), t.clone())])));
                    i
                });
                for (name, _, n) in &parts {
                    if keys[i].get(name).is_none() {
                        keys[i][name] = if *n == 1 { json!(0.) } else { json!([0., 0., 0.]) };
                    }
                }
            }
        }
        let ground = file["ground"] == true;
        let channels: Vec<(&str, usize, usize)> = parts.iter().map(|(n, at, k)| (n.as_str(), *at, *k)).collect();
        let clip = Clip::read(&file.to_string(), &channels)?;
        let size = parts.last().map_or(0, |p| p.1 + p.2);
        Ok(Self { clip, size, ground, parts: parts.into_iter().map(|p| (p.0, p.1)).collect() })
    }

    /// Поза в миг `t` поверх `base`: там исходные места костей, а у головы — куда зверь смотрел.
    /// Второй список — какие кости движение взяло себе.
    pub fn pose(&self, bones: &Bones, base: &Pose, t: f32, force: f32) -> (Pose, Vec<bool>) {
        let mut v = vec![0.; self.size];
        self.clip.over(&mut v, t, 1.);
        let mut out = base.clone();
        let mut mine = vec![false; base.len()];
        let mut rear = 0.;
        for (name, at) in &self.parts {
            if name == "rear" {
                rear = v[*at] * force;
                continue;
            }
            let (name, shift) = name.strip_suffix(".at").map_or((name.as_str(), false), |n| (n, true));
            let sides: &[(&str, f32)] = if name.contains('*') { &[("r", 1.), ("l", -1.)] } else { &[("", 1.)] };
            for (side, sign) in sides {
                let Some(i) = (if name == "tool" { bones.tool() } else { bones.find(&name.replace('*', side)) }) else { continue };
                let n: [f32; 3] = std::array::from_fn(|k| v[at + k] * force);
                let p = &mut out[i];
                mine[i] = true;
                if shift {
                    let n = n.map(|x| x * bones.size);
                    (p.x, p.y, p.z) = (p.x + n[0] * sign, p.y + n[1], p.z + n[2]);
                } else {
                    let n = n.map(f32::to_radians);
                    (p.x_rot, p.y_rot, p.z_rot) = (p.x_rot + n[0], p.y_rot + n[1] * sign, p.z_rot + n[2] * sign);
                }
            }
        }
        if rear != 0.
            && let Some(hip) = bones.find("leg_br")
        {
            let pivot = Place::about([rear, 0., 0.], [0., bones.list[hip].at[1], bones.list[hip].at[2]]);
            for (i, b) in bones.list.iter().enumerate() {
                // Передние лапы поднимаются вместе с грудью, а под припавшей грудью стоят где стояли.
                if b.name == "body" || rear < 0. && b.name.starts_with("leg_f") {
                    let p = &mut out[i];
                    let q = pivot.apply([p.x, p.y, p.z]);
                    (p.x, p.y, p.z, mine[i]) = (q[0], q[1], q[2], true);
                    p.x_rot += rear.to_radians();
                }
            }
        }
        if self.ground {
            settle(bones, &mut out, &mut mine);
        }
        (out, mine)
    }
}

fn settle(bones: &Bones, pose: &mut Pose, mine: &mut [bool]) {
    let low = bones.low(pose);
    if pose.len() > 1 && low > f32::MIN {
        pose[1].y -= low;
        mine[1] = true;
    }
}

/// Поза человека на двуногой твари: свои пропорции, короткие ноги без колен, оружие в правой лапе.
pub fn human(bones: &Bones, base: &Pose, body: &Body, walks: bool) -> (Pose, Vec<bool>) {
    let mut out = base.clone();
    let mut mine = vec![false; base.len()];
    let free = |p: &Place| Place { t: [0.; 3], ..*p };
    let back = |p: Place| {
        // Кости с масштабом портят обратный поворот, поэтому делим на длину строки.
        let long = (p.m[0][0].powi(2) + p.m[1][0].powi(2) + p.m[2][0].powi(2)).sqrt().max(1e-4);
        Place { m: std::array::from_fn(|i| std::array::from_fn(|j| p.m[j][i] / long)), t: [0.; 3] }
    };
    let hip = bones.find("leg_r").map_or(6., |i| -bones.list[i].at[1]);
    let k = hip / 12.;
    let mut set = |name: Option<usize>, out: &mut Pose, to: &Place, shift: [f32; 3]| {
        let Some(i) = name else { return };
        let up = bones.list[i].up.map_or(Place::ONE, |u| if u == 0 { Place::ONE } else { back(bones.world(out, u)) });
        let local = up.then(&free(to));
        turned(&mut out[i], &local);
        (out[i].x, out[i].y, out[i].z) = (out[i].x + shift[0], out[i].y + shift[1], out[i].z + shift[2]);
        mine[i] = true;
    };
    if !walks {
        let shift = [body.shift[0] * k, 0., body.shift[2] * k];
        let turn = Place::turn([0., body.turn, 0.]).then(&body.lie);
        set(bones.find("all"), &mut out, &turn, shift);
        // Ноги без колен: вытягиваем вдоль бедра с половиной сгиба, у сидящего — почти по бедру.
        for (name, i, knee) in [("leg_r", RIGHT_LEG, body.bends[2]), ("leg_l", LEFT_LEG, body.bends[3])] {
            let up = body.parts[i].dir([0., 1., 0.])[1] < 0.35;
            let leg = body.parts[i].then(&Place::turn([knee.to_degrees() * if up { 0.1 } else { 0.5 }, 0., 0.]));
            set(bones.find(name), &mut out, &turn.then(&leg), [0.; 3]);
        }
        set(bones.find("body"), &mut out, &turn.then(&body.parts[TORSO]), [0.; 3]);
    } else {
        // На ходу всю фигуру ведёт походка, а наклон корпуса берём.
        set(bones.find("body"), &mut out, &body.parts[TORSO], [0.; 3]);
    }
    let root = if walks { Place::ONE } else { Place::turn([0., body.turn, 0.]).then(&body.lie) };
    set(bones.find("head"), &mut out, &root.then(&body.parts[HEAD]), [0.; 3]);
    let (fore, tool) = (bones.find("fore_r"), bones.tool());
    for (side, arm, bend) in [("r", RIGHT_ARM, body.bends[0]), ("l", LEFT_ARM, body.bends[1])] {
        let arm = root.then(&body.parts[arm]);
        set(bones.find(&format!("arm_{side}")), &mut out, &arm, [0.; 3]);
        set(bones.find(&format!("fore_{side}")), &mut out, &arm.then(&Place::turn([bend.to_degrees(), 0., 0.])), [0.; 3]);
    }
    // Рукоять людской вещи смотрит в −z, а вылепленное оружие растёт вверх.
    set(tool.filter(|_| fore.is_none()), &mut out, &root.then(&body.hands[0]).then(&Place::turn([90., 0., 0.])), [0.; 3]);
    if !walks {
        settle(bones, &mut out, &mut mine);
    }
    (out, mine)
}

/// Рукоять в кулаке: рука смотрит вниз, вещь — вперёд и чуть вверх, как у опущенной людской руки.
pub fn grip(hand: Place) -> Place {
    hand.then(&Place::turn([12., 0., 0.]))
}

/// Где у двуногой твари кулак. Земля на 24, как у моделей игры.
pub fn hand(bones: &Bones, pose: &Pose) -> Option<Place> {
    let i = bones.find("fore_r").or_else(|| bones.find("arm_r"))?;
    let w = bones.world(pose, i);
    let b = &bones.list[i];
    let t = w.apply([(b.lo[0] + b.hi[0]) / 2., b.hi[1] - 0.8, (b.lo[2] + b.hi[2]) / 2.]);
    Some(Place { t: [t[0], t[1] + 24., t[2]], ..w })
}

static ALL: LazyLock<Mutex<HashMap<String, Arc<Bones>>>> = LazyLock::new(Mutex::default);

pub fn learn(all: Vec<(String, Bones)>) {
    *ALL.lock().unwrap() = all.into_iter().map(|(n, b)| (n, Arc::new(b))).collect();
}

/// Скелет по виду существа: `common:grey_wolf` нарисован в `grey_wolf.png`.
pub fn of(kind: &str) -> Option<Arc<Bones>> {
    ALL.lock().unwrap().get(kind.rsplit(':').next()?).cloned()
}

pub static BEAST: LazyLock<BTreeMap<&'static str, Move>> = LazyLock::new(|| {
    crate::clip::BEAST_FILES
        .iter()
        .filter_map(|&(name, text)| match Move::read(text) {
            Ok(m) => Some((name, m)),
            Err(e) => {
                eprintln!("saga_moves: движение зверя {name}: {e}");
                None
            }
        })
        .collect()
});

/// Самое точное движение для породы: `goblin_chief`, потом `chief`, `goblin`, потом общее для склада тела.
pub fn find(breed: &str, kin: &str, what: &str) -> Option<(&'static str, &'static Move)> {
    let breed = breed.rsplit(':').next().unwrap_or_default();
    let words = [breed, breed.rsplit('_').next().unwrap_or_default(), breed.split('_').next().unwrap_or_default(), kin];
    words.iter().find_map(|w| BEAST.get_key_value(format!("{w}_{what}").as_str()).map(|(k, m)| (*k, m)))
}

/// Время удара: замах растягивается до серверного срока, сам удар всегда резок, возврат идёт своим чередом.
pub fn moment(c: &Clip, start: i64, hit: i64, now: f32) -> Option<f32> {
    let top = c.mark("hit")?;
    let hold = c.mark("hold").unwrap_or(top * 0.7).min(top);
    let long = (hit - start) as f32 / 20.;
    let left = (hit - start) as f32 / 20. - now / 20.;
    if left <= 0. {
        let t = top - left;
        return (t < c.length).then_some(t);
    }
    let snap = (top - hold).min(long * 0.45);
    if left <= snap {
        return Some(top - left * (top - hold) / snap.max(1e-3));
    }
    // Тяжёлый зверь успевает замереть на вершине замаха.
    let k = ((long - left) / (long - snap).min(hold * 1.7).max(1e-3)).min(1.);
    Some(hold * k)
}

/// Что зверь делает сейчас.
pub enum Act<'a> {
    Move { name: &'static str, of: &'a Move, t: f32, force: f32 },
    Human { name: &'static str, body: Body, walks: bool },
}

/// Кукла одного зверя: гасит разницу поз при любой смене движения.
#[derive(Default)]
pub struct Puppet {
    key: Option<(&'static str, i64)>,
    base: Pose,
    shown: Pose,
    diff: Vec<[f32; 6]>,
    rising_or_lying: bool,
    left: f32,
    time: f32,
}

fn nums(p: &PartPose) -> [f32; 6] {
    [p.x, p.y, p.z, p.x_rot, p.y_rot, p.z_rot]
}

fn from_nums(p: &mut PartPose, n: [f32; 6]) {
    [p.x, p.y, p.z, p.x_rot, p.y_rot, p.z_rot] = n;
}

// При повороте прямой ноги копыто описывает дугу ниже обеих крайних поз.
// Во время укладывания и подъёма убираем только провал, сохраняя отрыв от земли.
fn lift_feet(bones: &Bones, pose: &mut Pose) {
    if pose.len() > 1 {
        pose[1].y -= bones.low(pose).max(0.);
    }
}

impl Puppet {
    /// Переход между движениями ещё не догорел.
    pub fn busy(&self) -> bool {
        self.key.is_some() || self.left > 0.
    }

    /// `start` отличает второй такой же удар от продолжения первого. `no_tool` — в лапе чужая вещь, вылепленная спрятана.
    pub fn show(&mut self, bones: &Bones, model: &mut FrameModelPoseEdit, act: Option<Act<'_>>, start: i64, dt: f32, no_tool: bool) {
        static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| (0..96).map(|i| format!("cem#{i}")).collect());
        let at: Vec<Option<usize>> = (0..bones.list.len()).map(|i| model.index(NAMES.get(i)?)).collect();
        let rest = bones.rest();
        let live: Pose = at.iter().zip(&rest).map(|(i, r)| i.and_then(|i| model.pose(i)).unwrap_or(*r)).collect();
        let key = act.as_ref().map(|a| match a {
            Act::Move { name, .. } | Act::Human { name, .. } => (*name, start),
        });
        let changed = key != self.key;
        if changed {
            self.rising_or_lying = [self.key, key]
                .into_iter()
                .flatten()
                .any(|(name, _)| name.ends_with("_sleep") && BEAST.get(name).is_some_and(|m| m.ground));
            // Голова и шея начинают оттуда, куда зверь смотрел; остальные кости — с исходных мест.
            self.base = rest;
            if matches!(&act, Some(Act::Move { of, .. }) if !of.clip.looped) {
                for i in ["head", "neck"].into_iter().filter_map(|n| bones.find(n)) {
                    self.base[i] = live[i];
                }
            }
        }
        let blend = match &act {
            Some(Act::Move { of, .. }) => of.clip.blend,
            _ => 0.25,
        };
        let (goal, mine) = match act {
            Some(Act::Move { of, t, force, .. }) => of.pose(bones, &self.base, t, force),
            Some(Act::Human { body, walks, .. }) => human(bones, &live, &body, walks),
            None => (live.clone(), vec![false; live.len()]),
        };
        // Чего движение не тронуло, то живёт дальше: походка, дыхание, уши.
        let goal: Pose = goal.iter().zip(&live).zip(&mine).map(|((g, l), m)| if *m { *g } else { *l }).collect();
        if changed {
            if self.shown.len() == goal.len() && (self.key.is_some() || self.left > 0.) {
                self.diff = self.shown.iter().zip(&goal).map(|(a, b)| near(nums(a), nums(b))).collect();
            } else {
                self.diff = live.iter().zip(&goal).map(|(a, b)| near(nums(a), nums(b))).collect();
            }
            (self.left, self.time, self.key) = (blend.max(0.01), blend.max(0.01), key);
        }
        self.left = (self.left - dt).max(0.);
        let k = ease(self.left / self.time.max(0.01));
        self.shown = goal;
        for (p, d) in self.shown.iter_mut().zip(&self.diff) {
            let mut n = nums(p);
            for (n, d) in n.iter_mut().zip(d) {
                *n += d * k;
            }
            from_nums(p, n);
        }
        if self.rising_or_lying && self.left > 0. {
            lift_feet(bones, &mut self.shown);
        }
        if no_tool && let Some(i) = bones.tool() {
            (self.shown[i].x_scale, self.shown[i].y_scale, self.shown[i].z_scale) = (0., 0., 0.);
        }
        for (i, p) in at.iter().zip(&self.shown) {
            if let (Some(i), true) = (*i, self.key.is_some() || self.left > 0. || no_tool) {
                model.set_pose(i, *p);
            }
        }
    }

    pub fn hand(&self, bones: &Bones) -> Option<Place> {
        (self.shown.len() == bones.list.len()).then(|| hand(bones, &self.shown)).flatten()
    }
}

/// Разница поз, углы — кратчайшим путём.
fn near(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
    use std::f32::consts::{PI, TAU};
    std::array::from_fn(|i| if i < 3 { a[i] - b[i] } else { (a[i] - b[i] + PI).rem_euclid(TAU) - PI })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(id: &str, at: [f32; 3], size: f32, kids: &[Value]) -> Value {
        let c = [-size / 2., 0., -size / 2., size, size, size];
        json!({"id": id, "translate": at, "boxes": [{"coordinates": c}], "submodels": kids})
    }

    fn model(breed: &str, bones: &[Value]) -> (String, Bones) {
        let all = bone("all", [0.; 3], 0., bones);
        let file = json!({"texture": format!("textures/{breed}.png"), "models": [{"id": "carrier", "submodels": [all]}]});
        Bones::read(&file.to_string()).unwrap()
    }

    fn goblin() -> Bones {
        let club = bone("club", [0., 6., 0.], 2., &[]);
        let leg = |n: &str, x: f32| bone(n, [x, -5., 0.], 5., &[]);
        let head = bone("head", [0., -7., 0.], 6., &[bone("ear_r", [-3., 0., 0.], 9., &[])]);
        let body =
            bone("body", [0., -5., 0.], 5., &[head, bone("arm_r", [-3., -6., 0.], 6., &[club]), bone("arm_l", [3., -6., 0.], 6., &[])]);
        model("goblin_brute", &[body, leg("leg_r", -2.), leg("leg_l", 2.)]).1
    }

    fn boar() -> Bones {
        let leg = |n: &str, x: f32, z: f32| bone(n, [x, -6., z], 6., &[]);
        let legs = [leg("leg_fr", -2., -5.), leg("leg_fl", 2., -5.), leg("leg_br", -2., 5.), leg("leg_bl", 2., 5.)];
        let body = bone("body", [0., -10., 5.], 4., &[bone("head", [0., 0., -10.], 4., &[])]);
        model("forest_boar", &[[body].as_slice(), &legs].concat()).1
    }

    fn at(p: &PartPose) -> [f32; 6] {
        nums(p)
    }

    #[test]
    fn bones_are_numbered_the_way_the_game_names_them() {
        let b = goblin();
        let names: Vec<&str> = b.list.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["carrier", "all", "body", "head", "ear_r", "arm_r", "club", "arm_l", "leg_r", "leg_l"]);
        assert_eq!((b.kin, b.tool(), boar().kin), ("two", Some(6), "four"));
        assert!(Bones::read(r#"{"texture":"human.png","models":[{"id":"head"}]}"#).is_none() && Bones::read("не модель").is_none());
    }

    #[test]
    fn every_beast_movement_is_read_and_strikes_have_a_windup() {
        assert_eq!(BEAST.len(), crate::clip::BEAST_FILES.len());
        for (name, m) in BEAST.iter() {
            let c = &m.clip;
            assert!(!m.parts.is_empty() && c.length > 0., "{name}");
            if name.ends_with("_strike") || name.ends_with("_bare") {
                let (hold, hit) = (c.mark("hold").unwrap(), c.mark("hit").unwrap());
                assert!(!c.looped && 0.1 < hold && hold < hit && hit + 0.15 < c.length, "{name}: замах, удар, возврат");
            }
        }
    }

    /// Удар начинается и кончается покоем, круг сходится, а между кадрами ничего не проскакивает.
    #[test]
    fn beast_movements_never_snap() {
        let mut bad = vec![];
        for (name, m) in BEAST.iter() {
            let at = |t: f32| {
                let mut v = vec![0.; m.size];
                m.clip.over(&mut v, t, 1.);
                v
            };
            let end = m.clip.length - 1e-4;
            // Перекат кончается полным оборотом: это та же поза.
            let turned = |a: f32, b: f32| ((a - b + 180.).rem_euclid(360.) - 180.).abs();
            let (a, b) = (at(0.), at(end));
            if m.clip.looped && a.iter().zip(&b).any(|(a, b)| turned(*a, *b) > 1.) {
                bad.push(format!("{name}: круг не сходится"));
            }
            if !m.clip.looped && a.iter().chain(&b).any(|v| v.abs() > 0.5) {
                bad.push(format!("{name}: не из покоя"));
            }
            for i in 1..(end * 60.) as usize {
                let (a, b) = (at((i - 1) as f32 / 60.), at(i as f32 / 60.));
                let jump = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
                if jump > 48. {
                    bad.push(format!("{name}: рывок {jump:.0} в {:.2} с", i as f32 / 60.));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn the_blow_lands_on_the_hit_whatever_the_windup() {
        for (name, m) in BEAST.iter().filter(|(_, m)| m.clip.mark("hit").is_some()) {
            let top = m.clip.mark("hit").unwrap();
            for ticks in [4, 8, 16, 30] {
                let mut last = 0.;
                for i in 0..ticks * 10 {
                    let t = moment(&m.clip, 100, 100 + ticks, i as f32 / 10.).unwrap();
                    assert!(t >= last && t < top, "{name} {ticks}");
                    last = t;
                }
                assert!((moment(&m.clip, 100, 100 + ticks, ticks as f32).unwrap() - top).abs() < 1e-3, "{name}");
                assert_eq!(moment(&m.clip, 100, 100 + ticks, ticks as f32 + m.clip.length * 20.), None, "{name}: возврат кончается");
            }
        }
    }

    #[test]
    fn the_breed_chooses_its_own_movement_first() {
        let name = |breed: &str, kin: &str, what: &str| find(breed, kin, what).map(|f| f.0);
        assert_eq!(name("goblin_brute", "two", "strike"), Some("brute_strike"));
        assert_eq!(name("common:forest_bear", "four", "strike"), Some("bear_strike"));
        assert_eq!(name("forest_deer", "four", "strike"), Some("four_strike"));
        assert_eq!(name("common:forest_deer", "four", "sleep"), Some("deer_sleep"));
        assert_eq!(name("forest_boar", "four", "sleep"), Some("four_sleep"));
        assert_eq!(name("nobody", "blob", "strike"), None);
    }

    /// У чужой модели может не быть ни ног, ни головы: движение берёт что есть.
    #[test]
    fn a_missing_bone_is_simply_not_moved() {
        let blob = model("jelly", &[bone("body", [0., -4., 0.], 4., &[])]).1;
        for bones in [&blob, &goblin(), &boar()] {
            let rest = bones.rest();
            for m in BEAST.values() {
                let (pose, mine) = m.pose(bones, &rest, m.clip.length * 0.5, 1.);
                assert!(pose.len() == bones.list.len() && pose.iter().all(|p| at(p).iter().all(|n| n.is_finite())));
                for (i, own) in mine.iter().enumerate().filter(|(_, m)| !**m) {
                    assert_eq!(at(&pose[i]), at(&rest[i]), "чужая кость {own}");
                }
            }
        }
    }

    #[test]
    fn a_heavier_blow_swings_wider() {
        let (bones, m) = (boar(), &BEAST["four_strike"]);
        let rest = bones.rest();
        let sweep = |force: f32| {
            let hold = m.clip.mark("hold").unwrap();
            m.pose(&bones, &rest, hold, force).0.iter().zip(&rest).map(|(a, b)| near(at(a), at(b)).map(f32::abs).iter().sum::<f32>()).sum()
        };
        let [light, usual, heavy]: [f32; 3] = [0.85, 1., 1.15].map(sweep);
        assert!(0. < light && light < usual && usual < heavy);
    }

    #[test]
    fn folded_legs_do_not_dip_below_the_floor_during_the_blend() {
        let leg = |n: &str, x: f32, z: f32| bone(n, [x, -13., z], 13., &[]);
        let legs = [leg("leg_fr", -2., -6.), leg("leg_fl", 2., -6.), leg("leg_br", -2., 6.), leg("leg_bl", 2., 6.)];
        let bones = model("forest_deer", &legs).1;
        let rest = bones.rest();
        let (asleep, _) = BEAST["deer_sleep"].pose(&bones, &rest, 0., 1.);
        let mut needed = false;
        for i in 0..=20 {
            let mut pose = rest.clone();
            for ((p, a), b) in pose.iter_mut().zip(&asleep).zip(&rest) {
                let d = near(nums(a), nums(b));
                let n = nums(b);
                from_nums(p, std::array::from_fn(|j| n[j] + d[j] * i as f32 / 20.));
            }
            let low = bones.low(&pose);
            needed |= low > 0.1;
            lift_feet(&bones, &mut pose);
            assert!((bones.low(&pose) - low.min(0.)).abs() < 0.01);
        }
        assert!(needed);
    }

    #[test]
    fn a_lying_beast_rests_on_the_ground() {
        for (bones, kin) in [(boar(), "four"), (goblin(), "two")] {
            for m in BEAST.iter().filter(|(n, m)| n.starts_with(kin) && m.ground).map(|m| m.1) {
                for i in 0..8 {
                    let (pose, _) = m.pose(&bones, &bones.rest(), m.clip.length * i as f32 / 8., 1.);
                    assert!(bones.low(&pose).abs() < 0.01);
                }
            }
        }
    }

    /// Людское занятие садится на гоблина: рука смотрит туда же, вылепленная дубина остаётся в кулаке.
    #[test]
    fn a_goblin_takes_a_human_pose() {
        let bones = goblin();
        for (name, c) in crate::clip::LIFE.iter() {
            for i in 0..6 {
                let mut p = [0.; crate::rig::N];
                c.over(&mut p, c.length * i as f32 / 6., 1.);
                let body = crate::rig::solve(&p, [0.; 2], 1.);
                let arm = body.root().then(&body.parts[RIGHT_ARM]).dir([0., 1., 0.]);
                let (pose, mine) = human(&bones, &bones.rest(), &body, false);
                let mine_arm = bones.world(&pose, bones.find("arm_r").unwrap()).dir([0., 1., 0.]);
                let off = arm.iter().zip(mine_arm).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
                assert!(mine[6] && off < 0.02, "{name}: {off} {arm:?} {mine_arm:?}");
                assert!(bones.low(&pose).abs() < 0.01, "{name}");
                assert!(hand(&bones, &pose).is_some());
            }
        }
    }
}
