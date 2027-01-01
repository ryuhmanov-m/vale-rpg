//! Правила ближнего боя: общие для экрана и сервера, читаются из fight.json. Об игре не знает.
use crate::clip::{Clip, clip};
use mod_api::serde_json::{self, Value};
use std::sync::LazyLock;

pub static RULES: LazyLock<Rules> =
    LazyLock::new(|| Rules::read(include_str!("../fight.json")).unwrap_or_else(|e| panic!("saga_moves: fight.json: {e}")));

pub const SIDES: [&str; 5] = ["stand", "forward", "left", "right", "back"];
pub const TICK: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    pub damage: f32,
    pub time: f32,
    pub reach: f32,
    pub arc: f32,
    pub targets: usize,
    pub push: f32,
    pub step: f32,
    pub slow: f32,
    pub rest: f32,
    pub behind: f32,
}

#[derive(Debug)]
pub struct Class {
    pub name: String,
    /// Двуручное: где левая рука, точки от правой к концу рукояти. С занятой левой держат одной.
    pub two: Option<f32>,
    like: Vec<String>,
    unlike: Vec<String>,
    pub reach: f32,
    pub time: f32,
    pub damage: f32,
    /// Клинок от рукояти: начало и конец, точки.
    pub blade: [f32; 2],
    pub size: f32,
    /// Где за вещь держатся: доля от середины картинки к углу рукояти.
    pub grip: f32,
    /// Правая кнопка остаётся за вещью (посох: чары).
    pub right_is_use: bool,
    /// Мастерство, от которого зависит стиль: свойство `saga_moves:<имя>`. Пусто — стиль один, средний.
    pub skill: String,
    /// Стиль по ступеням мастерства.
    pub styles: [Style; 4],
    pub blows: [[Blow; 5]; 2],
}

/// Как держат и бьют на одной ступени мастерства.
#[derive(Debug)]
pub struct Style {
    pub ready: String,
    pub carry: String,
    /// Блок самим оружием и блок щитом; пусто — общий из `guard`.
    pub guard: String,
    pub shield: String,
    /// Покой руки из глаз; пусто — общий для вида оружия.
    pub first: String,
    /// Слабый и сильный, по сторонам.
    pub moves: [[Vec<String>; 5]; 2],
}

/// Ступень тех, о чьём мастерстве ничего не известно.
pub const MIDDLE: usize = 2;

/// Числа ступени: множители к числам удара и передышка после последнего удара связки, секунды.
#[derive(Debug, Clone, Copy)]
pub struct Mastery {
    pub time: f32,
    pub pause: f32,
    pub reach: f32,
    pub step: f32,
    pub slow: f32,
}

#[derive(Debug)]
pub struct Guard {
    pub clip: String,
    pub take: f32,
    pub arc: f32,
    pub slow: f32,
    pub arrows: bool,
}

#[derive(Debug)]
pub struct Rules {
    pub directions: bool,
    pub guard_key: bool,
    pub parry: [u64; 4],
    pub rearm: u64,
    pub slack: u64,
    pub stagger: u64,
    /// Сколько секунд после удара серия ещё продолжается.
    pub chain: f32,
    pub pair_heavy: f32,
    pub pair_left: f32,
    pub pair_dps: f32,
    pub classes: Vec<Class>,
    pub mastery: [Mastery; 4],
    /// Щит, оружие, кулаки.
    pub guards: [Guard; 3],
    pub use_blocks: Vec<String>,
    pub use_entities: Vec<String>,
    pub spare: Vec<String>,
    /// Блоки, которые в руке остаются плоской картинкой: факел.
    pub flat: Vec<String>,
    /// Толщина вещей в руке: доля одной точки картинки.
    pub thin: f32,
    /// Первое лицо: насколько руки дальше записанного в движениях и во сколько раз меньше оружие.
    pub eyes_away: f32,
    pub eyes_size: f32,
    pub eyes_shield: f32,
    pub eyes_arm: f32,
    pub eyes_out: f32,
    /// Вещи, которые лежат на ладони: чары.
    pub palm: Vec<String>,
}

/// Имя с `*` в начале, конце или середине; без пространства имён подходит к любому.
pub fn like(pattern: &str, id: &str) -> bool {
    let id = if pattern.contains(':') { id } else { id.split_once(':').map_or(id, |x| x.1) };
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = id.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for p in parts {
        let Some(at) = rest.find(p) else { return false };
        rest = &rest[at + p.len()..];
    }
    rest.ends_with(last)
}

pub fn any(patterns: &[String], id: &str) -> bool {
    patterns.iter().any(|p| like(p, id))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

impl Rules {
    pub fn read(text: &str) -> Result<Rules, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let pair = |name: &str| {
            v["pair"][name]
                .as_f64()
                .filter(|n| *n > 0.0 && *n <= 2.0)
                .map(|n| n as f32)
                .ok_or_else(|| format!("pair.{name}: нужно число от 0 (не включая) до 2"))
        };
        let blow = |class: &Value, kind: &str, side: &str| -> Result<Blow, String> {
            let own = &class["blows"][kind][side];
            let b = |name: &str| own.get(name).unwrap_or(&v["blows"][kind][side][name]);
            let n = |name: &str| b(name).as_f64().map(|x| x as f32).ok_or(format!("blows.{kind}.{side}.{name}: нужно число"));
            let or = |name: &str, d: f32| b(name).as_f64().map_or(d, |x| x as f32);
            Ok(Blow {
                damage: n("damage")?,
                time: n("time")?,
                reach: n("reach")?,
                arc: n("arc")?,
                targets: n("targets")? as usize,
                push: n("push")?,
                step: n("step")?,
                slow: n("slow")?,
                rest: or("rest", 1.0),
                behind: or("behind", 1.0),
            })
        };
        let side = |c: &Value, kind: &str| -> Result<[Blow; 5], String> {
            Ok([
                blow(c, kind, SIDES[0])?,
                blow(c, kind, SIDES[1])?,
                blow(c, kind, SIDES[2])?,
                blow(c, kind, SIDES[3])?,
                blow(c, kind, SIDES[4])?,
            ])
        };
        let mut classes = Vec::new();
        for (name, c) in v["classes"].as_object().ok_or("нет classes")? {
            let n = |k: &str, d: f32| c[k].as_f64().map_or(d, |x| x as f32);
            let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
            // Ступень берёт своё из learn, а чего там нет — общее.
            let styles = [0, 1, 2, 3].map(|i| {
                let own = &c["learn"][i];
                let s = |k: &str| own[k].as_str().or(c[k].as_str()).unwrap_or("").to_string();
                let moves = ["light", "heavy"]
                    .map(|kind| SIDES.map(|side| strings(if own[kind][side].is_array() { &own[kind][side] } else { &c[kind][side] })));
                Style { ready: s("ready"), carry: s("carry"), guard: s("guard"), shield: s("shield"), first: s("first"), moves }
            });
            for style in &styles {
                for m in style.moves.iter().flatten().flatten().chain([&style.ready, &style.carry, &style.guard, &style.shield]) {
                    if !m.is_empty() && clip(m).is_none() {
                        return Err(format!("{name}: нет движения clips/{m}.json"));
                    }
                }
                for m in style.moves.iter().flatten().flatten() {
                    clip(m).and_then(|c| c.mark("hit")).ok_or(format!("{name}: в движении {m} нет отметки hit"))?;
                }
                if style.moves[0][0].is_empty() {
                    return Err(format!("{name}: нет light.stand"));
                }
            }
            let blade = [c["blade"][0].as_f64().unwrap_or(0.0) as f32, c["blade"][1].as_f64().unwrap_or(0.0) as f32];
            classes.push(Class {
                name: name.clone(),
                two: c["two"].as_f64().map(|x| x as f32),
                like: strings(&c["match"]),
                unlike: strings(&c["not"]),
                reach: n("reach", 0.0),
                time: n("time", 1.0),
                damage: n("damage", 1.0),
                blade,
                size: n("size", 1.0),
                grip: n("grip", 0.68),
                right_is_use: c["right"] == "use",
                skill: s("skill"),
                styles,
                blows: [side(c, "light")?, side(c, "heavy")?],
            });
        }
        let guard = |kind: &str| {
            let g = &v["guard"][kind];
            let n = |k: &str| g[k].as_f64().map(|x| x as f32).ok_or(format!("guard.{kind}.{k}: нужно число"));
            Ok::<_, String>(Guard {
                clip: g["clip"].as_str().unwrap_or("").into(),
                take: n("take")?,
                arc: n("arc")?,
                slow: n("slow")?,
                arrows: g["arrows"].as_bool().unwrap_or(false),
            })
        };
        let step = |i: usize| {
            let m = &v["mastery"][i];
            let n = |k: &str| m[k].as_f64().map(|x| x as f32).ok_or(format!("mastery, ступень {i}, {k}: нужно число"));
            Ok::<_, String>(Mastery { time: n("time")?, pause: n("pause")?, reach: n("reach")?, step: n("step")?, slow: n("slow")? })
        };
        let ticks =
            |x: &Value, lo, hi| x.as_u64().filter(|n| (lo..=hi).contains(n)).ok_or_else(|| format!("parry: нужно от {lo} до {hi} тактов"));
        let parry = &v["parry"];
        let window = |i: usize| ticks(&parry["window"][i], 1, 40);
        Ok(Rules {
            parry: [window(0)?, window(1)?, window(2)?, window(3)?],
            rearm: ticks(&parry["rearm"], 1, 100)?,
            slack: ticks(&parry["slack"], 0, 2)?,
            stagger: ticks(&parry["stagger"], 1, 100)?,
            mastery: [step(0)?, step(1)?, step(2)?, step(3)?],
            directions: v["directions"].as_bool().ok_or("directions: true или false")?,
            guard_key: v["guard_key"].as_bool().ok_or("guard_key: true или false")?,
            pair_heavy: pair("heavy")?,
            pair_left: pair("left")?,
            pair_dps: pair("dps")?,
            chain: v["chain"].as_f64().unwrap_or(0.5) as f32,
            classes,
            guards: [guard("shield")?, guard("weapon")?, guard("fist")?],
            use_blocks: strings(&v["use_blocks"]),
            use_entities: strings(&v["use_entities"]),
            spare: strings(&v["spare"]),
            palm: strings(&v["palm"]),
            flat: strings(&v["flat"]),
            thin: v["thin"].as_f64().unwrap_or(1.0) as f32,
            eyes_away: v["eyes"]["away"].as_f64().unwrap_or(0.0) as f32,
            eyes_size: v["eyes"]["size"].as_f64().unwrap_or(1.0) as f32,
            eyes_shield: v["eyes"]["shield"].as_f64().unwrap_or(1.0) as f32,
            eyes_arm: v["eyes"]["arm"].as_f64().unwrap_or(1.0) as f32,
            eyes_out: v["eyes"]["out"].as_f64().unwrap_or(0.0) as f32,
        })
    }

    /// Чем бьёт рука с такой вещью; пустая рука — "".
    pub fn class(&self, item: &str) -> Option<usize> {
        self.classes.iter().position(|c| {
            if item.is_empty() {
                c.like.iter().any(String::is_empty)
            } else {
                c.like.iter().any(|p| !p.is_empty() && like(p, item)) && !any(&c.unlike, item)
            }
        })
    }
}

/// Один удар, полностью описанный: одинаково на экране и на сервере.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    pub class: usize,
    pub off: Option<usize>,
    /// Урон левой относительно правой в начале замаха. Сервер вычисляет сам.
    pub relative: f32,
    pub heavy: bool,
    pub side: usize,
    /// Который по счёту в серии.
    pub step: usize,
    /// Ступень мастерства, 0..3.
    pub tier: usize,
}

/// Имена всех свойств мастерства, какие есть у оружия.
pub fn skills() -> Vec<&'static str> {
    let mut all: Vec<&str> = RULES.classes.iter().map(|c| c.skill.as_str()).filter(|s| !s.is_empty()).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Ступень по прибавкам к свойству мастерства; ни одной прибавки — мастерство неизвестно.
pub fn tier(added: impl IntoIterator<Item = f64>) -> usize {
    added.into_iter().reduce(|a, b| a + b).map_or(MIDDLE, |n| n.round().clamp(0.0, 3.0) as usize)
}

/// Время удара в секундах.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub total: f32,
    pub hit: f32,
    /// Во сколько раз движение идёт быстрее, чем записано.
    pub speed: f32,
}

/// Пара возможна только с двумя одноручными клинками.
pub fn pair(main: &Class, other: &str) -> Option<usize> {
    let fits = |c: &Class| c.two.is_none() && matches!(c.name.as_str(), "sword" | "dagger");
    if !fits(main) || other.is_empty() {
        return None;
    }
    RULES.class(other).filter(|i| fits(&RULES.classes[*i]))
}

impl Clip {
    /// Ответ сервера приходит примерно на такт раньше удара. Оставляем запас
    /// на округление и кадр, но не останавливаем выход или постороннее движение.
    pub fn bite(&self, t: f32, speed: f32, time: f32) -> f32 {
        // Отметка hit есть и у сбора трав, и у чар. Берём только движения бойца.
        static STRIKES: LazyLock<Vec<&Clip>> = LazyLock::new(|| {
            RULES
                .classes
                .iter()
                .flat_map(|class| &class.styles)
                .flat_map(|style| style.moves.iter().flatten().flatten())
                .map(String::as_str)
                .chain(["pair_left", "pair_right", "pair_heavy", "dagger_pair_left", "dagger_pair_right", "dagger_pair_heavy"])
                .filter_map(clip)
                .collect()
        });
        if let Some(hit) = self.mark("hit")
            && (-0.15..=0.1).contains(&((t - hit) / speed))
            && STRIKES.iter().any(|&c| std::ptr::eq(c, self))
        {
            time
        } else {
            0.
        }
    }
}

impl Strike {
    pub fn left(&self) -> bool {
        self.off.is_some() && !self.heavy && self.step % 2 == 1
    }

    /// Левая слабее правой. Сильный удар общий, а не два независимых попадания.
    pub fn power(&self, relative: f32) -> f32 {
        let Some(i) = self.off else { return self.damage() };
        let left = self.blow().damage * RULES.classes[i].damage * relative;
        if self.heavy {
            self.damage() + left * RULES.pair_heavy
        } else if self.left() {
            left * RULES.pair_left
        } else {
            self.damage()
        }
    }

    fn following(mut self, last: Option<(Strike, f64)>, now: f64) -> Self {
        self.step = match last {
            Some((s, end))
                if s.class == self.class
                    && s.off == self.off
                    && s.tier == self.tier
                    && s.heavy == self.heavy
                    && s.side == self.side
                    && now - end < f64::from(RULES.chain) =>
            {
                s.step + 1
            }
            _ => 0,
        };
        self
    }

    pub fn valid(&self) -> bool {
        RULES
            .classes
            .get(self.class)
            .is_some_and(|c| self.side < 5 && self.tier < 4 && (!self.heavy || !c.styles[self.tier].moves[1][0].is_empty()))
    }

    fn class(&self) -> &'static Class {
        &RULES.classes[self.class]
    }

    fn mastery(&self) -> Mastery {
        RULES.mastery[self.tier]
    }

    pub fn blow(&self) -> Blow {
        let weapon = if self.left() { &RULES.classes[self.off.unwrap()] } else { self.class() };
        let (b, m) = (weapon.blows[self.heavy as usize][self.side], self.mastery());
        Blow { step: b.step * m.step, slow: (b.slow * m.slow).min(1.0), ..b }
    }

    /// Связка: движения по порядку.
    fn series(&self) -> &'static [String] {
        let m = &self.class().styles[self.tier].moves[self.heavy as usize];
        if m[self.side].is_empty() { &m[0] } else { &m[self.side] }
    }

    pub fn clip_name(&self) -> &'static str {
        if self.off.is_some() {
            if self.class().name == "dagger" {
                return if self.heavy {
                    "dagger_pair_heavy"
                } else if self.left() {
                    "dagger_pair_left"
                } else {
                    "dagger_pair_right"
                };
            }
            return if self.heavy {
                "pair_heavy"
            } else if self.left() {
                "pair_left"
            } else {
                "pair_right"
            };
        }
        let list = self.series();
        &list[self.step % list.len()]
    }

    pub fn clip(&self) -> &'static Clip {
        clip(self.clip_name()).expect("проверено при чтении")
    }

    /// `rate` — свойство attack_speed: ударов в секунду.
    pub fn timing(&self, rate: f32) -> Timing {
        let clip = self.clip();
        let m = self.mastery();
        let moves = self.class().time * self.blow().time * m.time / rate.clamp(0.4, 8.0);
        // Каждый клинок тратит время соразмерно своему урону. Прерывание серии
        // после сильной руки не должно ускорять следующий удар.
        let pace = if !self.heavy && self.off.is_some() {
            (self.power(self.relative) / self.damage()).clamp(0.35, 3.0) / RULES.pair_dps
        } else {
            1.0
        };
        let speed = clip.length / (moves * pace);
        // После последнего удара связки нужно собраться; чем выше мастерство, тем меньше.
        let len = self.series().len();
        // В чётной серии пауза всегда пришлась бы на левую. Считаем её
        // по двум рукам, чтобы быстрый кинжал не срезал отдых ученика.
        let rest = if self.left() && len % 2 == 0 { (pace + 1.0 / RULES.pair_dps) * 0.5 } else { pace };
        let total = moves * pace + if self.step % len == len - 1 { m.pause * rest } else { 0.0 };
        Timing { total, hit: clip.mark("hit").unwrap_or(0.0) / speed, speed }
    }

    pub fn damage(&self) -> f32 {
        self.class().damage * self.blow().damage
    }

    pub fn reach(&self, base: f32) -> f32 {
        let main = self.class().reach;
        let length = match self.off {
            Some(i) if self.left() => RULES.classes[i].reach,
            Some(i) if self.heavy => main.min(RULES.classes[i].reach),
            _ => main,
        };
        base + length + self.blow().reach + self.mastery().reach
    }
}

/// Нажатия одного такта.
#[derive(Debug, Clone, Copy, Default)]
pub struct Buttons {
    pub off: Option<usize>,
    pub light_click: bool,
    pub light_down: bool,
    pub heavy_click: bool,
    pub heavy_down: bool,
}

/// Очередь ударов на экране игрока: зажатие повторяет, щелчок во время удара запоминает один следующий.
#[derive(Debug, Default)]
pub struct Hands {
    until: f64,
    next: Option<bool>,
    pub pressed: bool,
    last: Option<(Strike, f64)>,
}

impl Hands {
    /// Начинается ли в этом такте удар.
    #[cfg(test)]
    pub fn tick(&mut self, now: f64, b: Buttons, class: usize, tier: usize, side: usize, rate: f32) -> Option<Strike> {
        self.start(now, b, class, tier, side, rate, || 1.)
    }

    pub fn start(
        &mut self,
        now: f64,
        b: Buttons,
        class: usize,
        tier: usize,
        side: usize,
        rate: f32,
        relative: impl FnOnce() -> f32,
    ) -> Option<Strike> {
        if b.heavy_click {
            self.next = Some(true);
        } else if b.light_click {
            self.next = Some(false);
        }
        if now + 1e-3 < self.until {
            return None;
        }
        self.pressed = self.next.is_some();
        let heavy = self.next.take().or(b.heavy_down.then_some(true)).or(b.light_down.then_some(false))?;
        let side = if RULES.directions { side } else { 0 };
        let mut s = Strike { class, off: b.off, relative: 1., heavy, side, step: 0, tier }.following(self.last, now);
        if s.left() {
            s.relative = relative();
        }
        if !s.valid() {
            return None;
        }
        // Следующий удар — от конца этого, а не от такта, иначе округление съедало бы скорость.
        let start = if now - self.until < 0.051 && self.last.is_some() { self.until } else { now };
        self.until = start + f64::from(s.timing(rate).total);
        self.last = Some((s, self.until));
        Some(s)
    }

    pub fn cancel_pending(&mut self) {
        self.next = None;
        self.pressed = false;
    }

    pub fn stop(&mut self) {
        self.cancel_pending();
        self.last = None;
    }
}

/// Сторож на сервере: не даёт бить чаще, чем позволяет время удара, сколько бы нажатий ни прислали.
#[derive(Debug, Default)]
pub struct Gate {
    last: Option<Strike>,
    until: f64,
}

impl Gate {
    /// Номер удара и паузу в конце связки определяет сервер.
    pub fn accept(&mut self, now: f64, strike: Strike, rate: f32) -> Option<(Strike, Timing)> {
        let s = strike.following(self.last.map(|s| (s, self.until)), now);
        let time = s.timing(rate);
        if !self.pass(now, time.total) {
            return None;
        }
        self.last = Some(s);
        Some((s, time))
    }

    /// Запас — задержка связи; он не копится: конец считается от конца прошлого удара.
    pub fn pass(&mut self, now: f64, total: f32) -> bool {
        const SLACK: f64 = 0.15;
        if now + SLACK < self.until {
            return false;
        }
        self.until = self.until.max(now) + f64::from(total);
        true
    }
}

/// Попадает ли цель. Отдаёт расстояние от глаз до ближайшей точки её коробки и угол от взгляда.
pub fn reaches(eye: [f64; 3], yaw: f32, pitch: f32, lo: [f64; 3], hi: [f64; 3], reach: f32, arc: f32) -> Option<(f64, f64)> {
    let near: [f64; 3] = std::array::from_fn(|i| eye[i].clamp(lo[i], hi[i]) - eye[i]);
    let far = (near[0] * near[0] + near[1] * near[1] + near[2] * near[2]).sqrt();
    if far > f64::from(reach) {
        return None;
    }
    // Глаза внутри коробки: в упор центр может оказаться даже за плечом.
    if far == 0. {
        return Some((0., 0.));
    }
    let mid = [(lo[0] + hi[0]) / 2.0 - eye[0], (lo[2] + hi[2]) / 2.0 - eye[2]];
    let flat = mid[0].hypot(mid[1]);
    let half = (hi[0] - lo[0]).max(hi[2] - lo[2]) / 2.0;
    let turn = f64::from(yaw).to_radians();
    let off = ((-mid[0]).atan2(mid[1]) - turn + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    // Ширина цели тоже считается: задеть бок — попасть.
    let slack = half.atan2(flat.max(0.3));
    if flat > half && off.abs() > f64::from(arc).to_radians() / 2.0 + slack {
        return None;
    }
    // По высоте: удар идёт туда, куда смотрят, с запасом в полроста.
    let aim = eye[1] - far * f64::from(pitch).to_radians().sin();
    (aim > lo[1] - 1.0 && aim < hi[1] + 1.0).then_some((far, if flat > half { off.abs() } else { 0.0 }))
}

/// Держит ли защита удар с этой стороны: `to` — от героя к обидчику.
pub fn faces(yaw: f32, to: [f64; 2], arc: f32) -> bool {
    let off = ((-to[0]).atan2(to[1]).to_degrees() - f64::from(yaw) + 180.0).rem_euclid(360.0) - 180.0;
    off.abs() <= f64::from(arc) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sword() -> usize {
        RULES.class("common:sword_iron").unwrap()
    }

    #[test]
    fn contact_only_holds_the_cut_near_impact_in_real_time() {
        let c = clip("learn_1").unwrap();
        let hit = c.mark("hit").unwrap();
        for speed in [0.6, 1., 1.8] {
            for (seconds, expected) in [(-0.16, 0.), (-0.13, 0.055), (0., 0.055), (0.09, 0.055), (0.11, 0.)] {
                assert_eq!(c.bite(hit + seconds * speed, speed, 0.055), expected);
            }
        }
        for name in ["fist_1", "pair_right", "axe_1"] {
            let c = clip(name).unwrap();
            assert_eq!(c.bite(c.mark("hit").unwrap(), 1., 0.1), 0.1, "{name}");
        }
        for name in ["guard_hit", "gather", "cast_fire", "bow_shoot"] {
            let c = clip(name).unwrap();
            assert_eq!(c.bite(c.mark("hit").unwrap_or(0.), 1., 0.1), 0., "{name}");
        }
    }

    #[test]
    fn weapons_keep_their_own_reach_and_sweep_at_every_tier() {
        for tier in 0..4 {
            for side in 0..5 {
                for heavy in [true, false] {
                    let strike = |item| Strike { class: RULES.class(item).unwrap(), off: None, relative: 1., heavy, side, step: 0, tier };
                    let knife = strike("common:dagger");
                    assert!(knife.blow().arc <= 70. && knife.blow().targets <= 2);
                    assert!(knife.clip().mark("hit").is_some());
                    if !heavy {
                        assert!(knife.clip_name().starts_with("dagger_"));
                    } else {
                        for id in ["common:staff_fire", "common:spear_goblin"] {
                            let s = strike(id);
                            assert!(s.valid() && s.clip_name() == "staff_thrust");
                            assert!(s.blow().targets == 1 && s.blow().push >= 0.55 && s.reach(3.) > 3.8);
                        }
                    }
                    for id in ["common:mace_iron", "common:axe_wood"] {
                        assert!(strike(id).blow().push > strike("common:sword_iron").blow().push);
                    }
                }
            }
        }
    }

    #[test]
    fn hands_know_their_weapons() {
        let name = |i: &str| RULES.class(i).map(|c| RULES.classes[c].name.as_str());
        assert_eq!(name("common:sword_iron"), Some("sword"));
        assert_eq!(name("common:axe_wood"), Some("axe"));
        assert_eq!(name("minecraft:iron_axe"), Some("axe"));
        assert_eq!(name("minecraft:iron_pickaxe"), None);
        assert_eq!(name("common:pickaxe"), Some("axe"));
        assert_eq!(name("common:shovel"), Some("axe"));
        assert_eq!(name("common:sickle"), Some("dagger"));
        assert_eq!(name("common:spear_goblin"), Some("spear"));
        assert_eq!(name("common:dagger"), Some("dagger"));
        assert_eq!(name("common:staff_fire"), Some("staff"));
        assert_eq!(name(""), Some("fist"));
        for i in ["minecraft:bow", "common:bow_hunter", "minecraft:bread", "saga:spell", "minecraft:torch", "common:potion_heal"] {
            assert_eq!(name(i), None, "{i}");
        }
    }

    /// Урон в секунду: сколько ударов за минуту и на сколько.
    fn rate(b: Buttons, clicks: bool) -> (u32, f32) {
        let (mut hands, mut gate, mut n, mut sum) = (Hands::default(), Gate::default(), 0, 0.0);
        for t in 0..1200 {
            let now = f64::from(t) * 0.05;
            let b = if clicks { Buttons { light_click: b.light_down, heavy_click: b.heavy_down, ..Buttons::default() } } else { b };
            if let Some(s) = hands.tick(now, b, sword(), MIDDLE, 0, 1.6) {
                assert!(gate.pass(now, s.timing(1.6).total), "сервер отказал честному удару на {now}");
                (n, sum) = (n + 1, sum + s.damage());
            }
        }
        (n, sum)
    }

    #[test]
    fn clicking_is_no_faster_than_holding() {
        for b in [Buttons { light_down: true, ..Buttons::default() }, Buttons { heavy_down: true, ..Buttons::default() }] {
            assert_eq!(rate(b, false), rate(b, true));
        }
        let (n, light) = rate(Buttons { light_down: true, ..Buttons::default() }, false);
        let (_, heavy) = rate(Buttons { heavy_down: true, ..Buttons::default() }, false);
        assert!((95..=97).contains(&n), "ударов в минуту мечом: {n}");
        assert!((0.9..1.0).contains(&(heavy / light)), "сильный к слабому: {}", heavy / light);
    }

    #[test]
    fn client_cannot_skip_the_pause_by_repeating_step_zero() {
        let mut gate = Gate::default();
        let s = Strike { class: sword(), relative: 1., off: None, heavy: false, side: 0, step: 0, tier: 1 };
        let (_, first) = gate.accept(0.0, s, 1.6).unwrap();
        let (second, time) = gate.accept(first.total.into(), s, 1.6).unwrap();
        assert_eq!(second.step, 1);
        assert!(time.total > first.total);
        assert!(gate.accept(2.0 * f64::from(first.total) - 0.1, s, 1.6).is_none());
    }

    #[test]
    fn a_flood_of_messages_gains_nothing() {
        let (mut gate, mut n) = (Gate::default(), 0);
        for t in 0..12000 {
            n += gate.pass(f64::from(t) * 0.005, 0.625) as u32;
        }
        assert!(n <= 97, "{n}");
    }

    #[test]
    fn a_click_during_a_blow_is_kept_once() {
        let mut h = Hands::default();
        let click = Buttons { light_click: true, ..Buttons::default() };
        let mut n = 0;
        for t in 0..60 {
            n += h.tick(f64::from(t) * 0.05, if t < 6 { click } else { Buttons::default() }, sword(), MIDDLE, 0, 1.6).is_some() as u32;
        }
        assert_eq!(n, 2);
    }

    #[test]
    fn two_blades_alternate_and_share_the_heavy_blow() {
        let off = pair(&RULES.classes[sword()], "common:dagger");
        assert!(off.is_some());
        assert_eq!(pair(&RULES.classes[sword()], "common:axe_wood"), None);
        assert_eq!(pair(&RULES.classes[sword()], "common:shield_wood"), None);
        let right = Strike { class: sword(), relative: 0.5, off, heavy: false, side: 0, step: 0, tier: 3 };
        let left = right.following(Some((right, 1.0)), 1.0);
        let heavy = Strike { heavy: true, ..right };
        assert_eq!([right.clip_name(), left.clip_name(), heavy.clip_name()], ["pair_right", "pair_left", "pair_heavy"]);
        assert!(left.reach(3.0) < right.reach(3.0));
        assert!(left.power(0.5) < right.damage() * 0.5);
        assert!((heavy.power(0.5) / heavy.damage() - 1.10).abs() < 1e-5);
        assert_eq!(right.following(Some((left, 2.0)), 2.0).clip_name(), "pair_right");

        let dagger = RULES.class("common:dagger").unwrap();
        let d_off = pair(&RULES.classes[dagger], "common:dagger");
        assert!(d_off.is_some());
        let d_right = Strike { class: dagger, relative: 1.0, off: d_off, heavy: false, side: 0, step: 0, tier: 2 };
        let d_left = d_right.following(Some((d_right, 1.0)), 1.0);
        let d_heavy = Strike { heavy: true, ..d_right };
        assert_eq!(
            [d_right.clip_name(), d_left.clip_name(), d_heavy.clip_name()],
            ["dagger_pair_right", "dagger_pair_left", "dagger_pair_heavy"]
        );
        for name in ["dagger_pair_right", "dagger_pair_left", "dagger_pair_heavy"] {
            let c = clip(name).unwrap();
            assert_eq!(c.bite(c.mark("hit").unwrap(), 1., 0.08), 0.08, "{name}");
            assert!(crate::clip::FIRST.contains_key(c.first.as_deref().unwrap()), "{name}");
        }
    }

    #[test]
    fn paired_damage_and_cadence_come_from_both_blades() {
        for tier in 0..4 {
            for (name, relative, bonus) in [("common:dagger", 0.5, 1.10), ("common:sword_iron", 1., 1.20)] {
                let off = pair(&RULES.classes[sword()], name);
                let base = Strike { class: sword(), relative, off, heavy: true, side: 0, step: 0, tier };
                assert!((base.power(relative) / base.damage() - bonus).abs() < 1e-5);
                let dps = |off| {
                    let (mut damage, mut seconds) = (0., 0.);
                    for step in 0..24 {
                        let s = Strike { heavy: false, step, off, ..base };
                        damage += s.power(relative);
                        seconds += s.timing(1.6).total;
                    }
                    damage / seconds
                };
                assert!((dps(off) / dps(None) - 1.15).abs() < 0.02);
            }
        }
    }

    #[test]
    fn only_a_new_click_confirms_a_blow_against_a_person() {
        let mut h = Hands::default();
        let held = Buttons { light_down: true, ..Buttons::default() };
        let click = Buttons { light_click: true, ..held };
        for (now, b, pressed) in [(0.0, click, true), (0.65, held, false), (1.3, held, false)] {
            h.tick(now, b, sword(), MIDDLE, 0, 1.6).unwrap();
            assert_eq!(h.pressed, pressed);
        }
        assert!(h.tick(1.4, click, sword(), MIDDLE, 0, 1.6).is_none());
        h.tick(1.9, held, sword(), MIDDLE, 0, 1.6).unwrap();
        assert!(h.pressed);
        h.tick(2.55, held, sword(), MIDDLE, 0, 1.6).unwrap();
        assert!(!h.pressed);
    }

    #[test]
    fn guard_abandons_a_queued_blow_without_resetting_its_predecessor() {
        let mut h = Hands::default();
        let click = Buttons { light_click: true, ..Default::default() };
        assert_eq!(h.tick(0., click, sword(), MIDDLE, 0, 1.6).unwrap().step, 0);
        assert!(h.tick(0.1, click, sword(), MIDDLE, 0, 1.6).is_none());
        h.cancel_pending();
        assert!(h.tick(0.2, Buttons::default(), sword(), MIDDLE, 0, 1.6).is_none());
        assert!(h.tick(0.65, Buttons::default(), sword(), MIDDLE, 0, 1.6).is_none());
        assert_eq!(h.tick(0.7, click, sword(), MIDDLE, 0, 1.6).unwrap().step, 1);
    }

    #[test]
    fn stopped_hands_forget_the_combo_but_keep_the_cooldown() {
        let mut h = Hands::default();
        let held = Buttons { light_down: true, ..Buttons::default() };
        h.tick(0.0, held, sword(), MIDDLE, 0, 1.6).unwrap();
        h.stop();
        assert!(h.tick(0.1, held, sword(), MIDDLE, 0, 1.6).is_none());
        assert_eq!(h.tick(0.65, held, sword(), MIDDLE, 0, 1.6).unwrap().step, 0);
    }

    #[test]
    fn the_series_goes_round_and_starts_over() {
        let mut h = Hands::default();
        let hold = Buttons { light_down: true, ..Buttons::default() };
        let mut seen = vec![];
        for t in 0..52 {
            seen.extend(h.tick(f64::from(t) * 0.05, hold, sword(), MIDDLE, 0, 1.6).map(|s| s.clip_name()));
        }
        assert_eq!(seen, ["sword_1", "sword_2", "sword_3", "sword_1", "sword_2"]);
        assert_eq!(h.tick(9.0, hold, sword(), MIDDLE, 0, 1.6).unwrap().clip_name(), "sword_1");
    }

    #[test]
    fn learning_changes_the_style_and_never_the_damage_of_a_blow() {
        assert_eq!((tier([]), tier([0.0]), tier([1.0]), tier([2.0, 1.0]), tier([9.0])), (MIDDLE, 0, 1, 3, 3));
        let of = |tier: usize, step: usize| Strike { class: sword(), relative: 1., off: None, heavy: false, side: 0, step, tier };
        for step in 0..3 {
            assert_eq!(of(0, step).damage(), of(3, step).damage());
        }
        // Связки: один удар, два, три, четыре.
        let long = |t: usize| of(t, 0).series().len();
        assert_eq!([long(0), long(1), long(2), long(3)], [1, 2, 3, 4]);
        let minute = |t: usize| (0..long(t)).map(|i| of(t, i).timing(1.6).total).sum::<f32>() / long(t) as f32;
        assert!(minute(0) > minute(1) && minute(1) > minute(2) && minute(2) > minute(3));
        assert!(minute(0) < 1.6 * minute(3), "без учёбы играть можно: {} против {}", minute(0), minute(3));
        // На каждой ступени своя стойка, походка, блок и удары.
        for (i, a) in RULES.classes[sword()].styles.iter().enumerate() {
            for b in &RULES.classes[sword()].styles[i + 1..] {
                assert!(a.ready != b.ready && a.carry != b.carry && a.guard != b.guard);
                for (x, y) in a.moves.iter().flatten().zip(b.moves.iter().flatten()) {
                    assert!(x.is_empty() || x != y, "{x:?}");
                }
            }
        }
    }

    #[test]
    fn an_enemy_touching_the_eye_cannot_disappear_into_a_corner() {
        let eye = [0., 1.62, 0.];
        // Взгляд уже внутри угла коробки, хотя центр цели остался сбоку.
        assert_eq!(reaches(eye, 0., 0., [-0.04, 0., -0.56], [0.56, 1.8, 0.04], 3., 36.), Some((0., 0.)));
        assert_eq!(reaches(eye, 0., 0., [-0.04, 0., -0.66], [0.56, 1.8, -0.06], 3., 36.), None);
    }

    #[test]
    fn the_arc_and_the_reach() {
        let eye = [0.0, 1.6, 0.0];
        let hit = |x: f64, z: f64, reach: f32, arc: f32| {
            reaches(eye, 0.0, 0.0, [x - 0.3, 0.0, z - 0.3], [x + 0.3, 1.8, z + 0.3], reach, arc).is_some()
        };
        assert!(hit(0.0, 3.0, 3.0, 40.0)); // yaw 0 смотрит на +z
        assert!(!hit(0.0, 3.6, 3.0, 40.0) && hit(0.0, 3.6, 3.9, 40.0));
        assert!(!hit(0.0, -2.0, 3.0, 170.0), "за спиной");
        assert!(hit(2.0, 1.0, 3.0, 150.0) && !hit(2.0, 1.0, 3.0, 36.0));
        assert!(faces(0.0, [0.0, 1.0], 130.0) && !faces(0.0, [0.0, -1.0], 130.0) && !faces(90.0, [1.0, 0.0], 130.0));
    }
}
