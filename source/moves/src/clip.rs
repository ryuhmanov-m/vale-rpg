//! Движения из файлов clips/<имя>.json: ключевые кадры и плавная кривая между ними.
use crate::legs::Feet;
use crate::rig::{CHANNELS, Pose};
use mod_api::serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

include!("clip_files.rs");

#[derive(Debug, Clone, Default)]
pub struct Clip {
    pub length: f32,
    pub looped: bool,
    /// Отметки: `hit` — попадание, `hold` — где ждать, `from`/`to` — след клинка
    pub marks: BTreeMap<String, f32>,
    /// За сколько секунд перейти в это движение.
    pub blend: f32,
    /// Как тот же удар выглядит из глаз: файл clips/first/<имя>.json.
    pub first: Option<String>,
    /// Ноги ведёт само движение: сел, встал на колено, приземлился. Иначе они живут отдельно, см. legs.rs.
    pub legs: bool,
    /// Как стоят ноги: `"feet": {…}`.
    pub feet: Option<Feet>,
    /// Насколько корпус и руки качаются в шаге.
    pub sway: f32,
    /// Числа прибавляются к позе, которую герой держит: отдача в защите.
    pub add: bool,
    curves: Vec<Curve>,
}

#[derive(Debug, Clone)]
struct Curve {
    at: usize,
    keys: Vec<[f32; 3]>, // время, значение, наклон
}

impl Curve {
    /// Монотонная кривая: проходит через ключи и не перелетает их.
    fn new(at: usize, points: Vec<(f32, f32)>, looped: bool, length: f32) -> Curve {
        let n = points.len();
        let slope = |i: usize, j: usize| (points[j].1 - points[i].1) / (points[j].0 - points[i].0).max(1e-4);
        let bend = |a: f32, b: f32| if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) };
        let keys = (0..n)
            .map(|i| {
                let d = match (i > 0, i + 1 < n) {
                    (true, true) => bend(slope(i - 1, i), slope(i, i + 1)),
                    // У замкнутого движения последний ключ — тот же, что первый.
                    _ if looped && n > 2 && points[n - 1].0 >= length - 1e-3 && points[0].0 <= 1e-3 => {
                        bend(slope(n - 2, n - 1), slope(0, 1))
                    }
                    _ => 0.0,
                };
                [points[i].0, points[i].1, d]
            })
            .collect();
        Curve { at, keys }
    }

    fn value(&self, t: f32) -> f32 {
        let k = &self.keys;
        let i = k.partition_point(|x| x[0] <= t);
        if i == 0 {
            return k[0][1];
        }
        if i == k.len() {
            return k[i - 1][1];
        }
        let (a, b) = (k[i - 1], k[i]);
        let h = b[0] - a[0];
        let s = (t - a[0]) / h;
        let (s2, s3) = (s * s, s * s * s);
        a[1] * (2.0 * s3 - 3.0 * s2 + 1.0) + a[2] * h * (s3 - 2.0 * s2 + s) + b[1] * (3.0 * s2 - 2.0 * s3) + b[2] * h * (s3 - s2)
    }
}

impl Clip {
    #[cfg(test)]
    pub fn parse(text: &str) -> Result<Clip, String> {
        Clip::read(text, CHANNELS)
    }

    pub fn read(text: &str, channels: &[(&str, usize, usize)]) -> Result<Clip, String> {
        let v: Value = mod_api::serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut clip = Clip {
            length: v["length"].as_f64().ok_or("нет length")? as f32,
            looped: v["loop"].as_bool().unwrap_or(false),
            blend: v["blend"].as_f64().unwrap_or(0.12) as f32,
            legs: v["legs"].as_bool().unwrap_or(false),
            feet: v["feet"].as_object().map(|f| {
                let n = |k: &str, d: f32| f.get(k).and_then(Value::as_f64).map_or(d, |x| x as f32);
                let d = Feet::default();
                Feet {
                    wide: n("wide", d.wide),
                    front: n("front", d.front),
                    back: n("back", d.back),
                    high: n("high", d.high),
                    push: n("push", d.push),
                    stumble: n("stumble", d.stumble),
                }
            }),
            sway: v["sway"].as_f64().unwrap_or(0.0) as f32,
            add: v["add"].as_bool().unwrap_or(false),
            first: v["first"].as_str().map(String::from),
            ..Clip::default()
        };
        for (k, x) in v["marks"].as_object().into_iter().flatten() {
            clip.marks.insert(k.clone(), x.as_f64().ok_or("отметка — число секунд")? as f32);
        }
        // `"mirror": true` в файле не нужно: зеркальные движения дешевле написать ключами.
        let size = channels.iter().map(|c| c.1 + c.2).max().unwrap_or(0);
        let mut points: Vec<Vec<(f32, f32)>> = vec![Vec::new(); size];
        let mut last = -1.0;
        for key in v["keys"].as_array().ok_or("нет keys")? {
            let t = key["t"].as_f64().ok_or("у ключа нет t")? as f32;
            if t <= last || t > clip.length + 1e-3 {
                return Err(format!("ключ {t}: время должно расти и не выходить за length"));
            }
            last = t;
            for (name, x) in key.as_object().into_iter().flatten().filter(|(n, _)| *n != "t") {
                let &(_, at, n) = channels.iter().find(|c| c.0 == name).ok_or(format!("нет части {name}"))?;
                let nums: Vec<f32> = match x {
                    Value::Array(a) => a.iter().filter_map(Value::as_f64).map(|x| x as f32).collect(),
                    _ => x.as_f64().map(|x| x as f32).into_iter().collect(),
                };
                if nums.len() != n {
                    return Err(format!("ключ {t}, {name}: нужно чисел {n}"));
                }
                for (i, x) in nums.into_iter().enumerate() {
                    points[at + i].push((t, x));
                }
            }
        }
        let (looped, length) = (clip.looped, clip.length);
        clip.curves =
            points.into_iter().enumerate().filter(|(_, p)| !p.is_empty()).map(|(i, p)| Curve::new(i, p, looped, length)).collect();
        Ok(clip)
    }

    /// Кладёт позу в миг `t` поверх `into` с силой `k`; части, которых в файле нет, не трогает.
    pub fn over(&self, into: &mut [f32], t: f32, k: f32) {
        let t = if self.looped { t.rem_euclid(self.length) } else { t };
        for c in &self.curves {
            into[c.at] += (c.value(t) - into[c.at]) * k;
        }
    }

    /// Прибавляет позу к `into`.
    pub fn add_to(&self, into: &mut Pose, t: f32, k: f32) {
        for c in &self.curves {
            into[c.at] += c.value(t) * k;
        }
    }

    /// Если в левой руке вещь, обе камеры показывают удар свободной правой.
    pub fn free_punch(&self, occupied: bool) -> Option<&str> {
        self.first.as_deref().filter(|n| occupied && n.starts_with("punch_"))
    }

    /// Время тела и обеих рук. Пауза при попадании занимает ровно свою долю кадра.
    pub fn advance(&self, t: &mut f32, bite: &mut f32, speed: f32, dt: f32) {
        let hit = self.mark("hit").unwrap_or(f32::MAX);
        let past = (dt - (hit - *t).max(0.) / speed).max(0.);
        let pause = past.min(*bite);
        *bite -= pause;
        *t += (dt - pause) * speed;
    }

    pub fn mark(&self, name: &str) -> Option<f32> {
        self.marks.get(name).copied()
    }
}

fn load(files: &[(&'static str, &str)], channels: &[(&str, usize, usize)]) -> BTreeMap<&'static str, Clip> {
    let read = |&(name, text): &(&'static str, &str)| match Clip::read(text, channels) {
        Ok(c) => Some((name, c)),
        Err(e) => {
            eprintln!("saga_moves: clips/{name}.json: {e}");
            None
        }
    };
    files.iter().filter_map(read).collect()
}

pub static CLIPS: LazyLock<BTreeMap<&'static str, Clip>> = LazyLock::new(|| load(CLIP_FILES, CHANNELS));
/// Движения рук, какими их видно из глаз.
pub static FIRST: LazyLock<BTreeMap<&'static str, Clip>> = LazyLock::new(|| load(FIRST_FILES, crate::eyes::CHANNELS));

/// Занятия: что делают подолгу. Имя занятия может совпасть с движением героя (`eat`), поэтому живут отдельно.
pub static LIFE: LazyLock<BTreeMap<&'static str, Clip>> = LazyLock::new(|| load(LIFE_FILES, CHANNELS));

pub fn clip(name: &str) -> Option<&'static Clip> {
    CLIPS.get(name)
}

/// Удерживаемое движение: сначала занятие, потом обычное с тем же именем.
pub fn held(name: &str) -> Option<&'static Clip> {
    LIFE.get(name).or_else(|| clip(name))
}

/// Второй клинок в левой руке: в покое зеркалит походку, в бою — собранную стойку.
pub fn dual_stance(p: &mut Pose, ready: bool, dagger: bool, now: f32) {
    p[crate::rig::GRIP] = 0.0;
    if !ready {
        let mut carry = [0.0; crate::rig::N];
        if let Some(c) = clip("carry") {
            c.over(&mut carry, now, 1.0);
        }
        let mirrored = crate::rig::mirror(&carry);
        p[14..18].copy_from_slice(&mirrored[14..18]);
        p[29..32].copy_from_slice(&mirrored[29..32]);
    } else if dagger {
        let mirrored = crate::rig::mirror(p);
        p[14..18].copy_from_slice(&mirrored[14..18]);
        p[29..32].copy_from_slice(&mirrored[29..32]);
    } else {
        // Второй клинок к мечу держим собранно впереди-слева, остриём вперёд-вверх.
        p[14..18].copy_from_slice(&[-34.0, 10.0, -16.0, 64.0]);
        p[29..32].copy_from_slice(&[48.0, -14.0, -4.0]);
    }
}

/// Шаг и бег с одноручным клинком (и вторым клинком в противофазе, если он есть).
pub fn blade_stride(p: &mut Pose, walk: f32, run_k: f32, k: f32, dual: bool) {
    if k <= 0.001 {
        return;
    }
    let mut step = *p;
    if let Some(c) = clip("walk_blade") {
        c.over(&mut step, walk, 1.0);
    }
    if run_k > 0.001
        && let Some(c) = clip("run_blade")
    {
        c.over(&mut step, walk, run_k);
    }
    for i in [10, 11, 12, 13, 26, 27, 28] {
        p[i] += (step[i] - p[i]) * k;
    }
    if dual {
        let opp = (walk + 0.5).rem_euclid(1.0);
        let mut left = [0.0; crate::rig::N];
        if let Some(c) = clip("walk_blade") {
            c.over(&mut left, opp, 1.0);
        }
        if run_k > 0.001
            && let Some(c) = clip("run_blade")
        {
            c.over(&mut left, opp, run_k);
        }
        let left = crate::rig::mirror(&left);
        for i in [14, 15, 16, 17, 29, 30, 31] {
            p[i] += (left[i] - p[i]) * k;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{N, Place};

    #[test]
    fn every_file_is_read() {
        for (name, text) in CLIP_FILES {
            let c = Clip::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(c.length > 0.0 && !c.curves.is_empty(), "{name}");
            for (m, t) in &c.marks {
                assert!(*t >= 0.0 && *t <= c.length, "{name}: отметка {m} за концом");
            }
        }
    }

    #[test]
    fn every_first_person_file_is_read() {
        assert_eq!(FIRST.len(), FIRST_FILES.len());
    }

    #[test]
    fn a_curve_goes_through_keys_and_never_overshoots() {
        let c = Clip::parse(r#"{"length":1,"keys":[{"t":0,"turn":0},{"t":0.3,"turn":10},{"t":0.6,"turn":80},{"t":1,"turn":70}]}"#).unwrap();
        let at = |t: f32| {
            let mut p = [0.0; N];
            c.over(&mut p, t, 1.0);
            p[9]
        };
        assert!((at(0.3) - 10.0).abs() < 0.01 && (at(0.6) - 80.0).abs() < 0.01);
        assert!((0..=100).all(|i| (-0.01..=80.01).contains(&at(i as f32 / 100.0))));
    }

    /// Между соседними кадрами (60 в секунду) ни одна часть не проскакивает больше, чем бывает в резком ударе.
    #[test]
    fn no_clip_snaps() {
        let mut bad = Vec::new();
        for (name, c) in CLIPS.iter() {
            if let Some(f) = &c.first {
                assert!(FIRST.contains_key(f.as_str()), "{name}: нет clips/first/{f}.json");
            }
            let mut last: Option<Pose> = None;
            for i in 0..=(c.length * 60.0) as usize {
                let mut p = [0.0; N];
                c.over(&mut p, i as f32 / 60.0, 1.0);
                if let Some(l) = last {
                    // Плечи и кисти — настоящим поворотом: одни и те же углы бывают записаны по-разному.
                    const TURNS: [usize; 5] = [0, 10, 14, 26, 29];
                    let turn = |p: &Pose, i: usize| Place::turn([p[i], p[i + 1], p[i + 2]]);
                    let turned = TURNS.map(|i| {
                        let (a, b) = (turn(&p, i), turn(&l, i));
                        let same: f32 = (0..3).flat_map(|r| (0..3).map(move |c| (r, c))).map(|(r, c)| a.m[r][c] * b.m[r][c]).sum();
                        ((same - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
                    });
                    let jump = (0..N)
                        .filter(|i| !TURNS.iter().any(|t| (*t..t + 3).contains(i)))
                        .map(|i| (p[i] - l[i]).abs())
                        .chain(turned)
                        .fold(0.0, f32::max);
                    if jump >= 48.0 {
                        bad.push(format!("{name}: рывок {jump:.0} в {:.2} с", i as f32 / 60.0));
                    }
                }
                last = Some(p);
            }
            if c.looped {
                let (mut a, mut b) = ([0.0; N], [0.0; N]);
                c.over(&mut a, 0.0, 1.0);
                c.over(&mut b, c.length - 1e-4, 1.0);
                assert!((0..N).all(|i| (a[i] - b[i]).abs() < 1.0), "{name}: конец круга не сходится с началом");
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn dual_daggers_mirror_left_hand_in_rest_ready_and_stride() {
        for (ready, name) in [(false, "carry"), (true, "ready_dagger")] {
            let mut p = [0.0; N];
            clip("idle").unwrap().over(&mut p, 0.0, 1.0);
            clip(name).unwrap().over(&mut p, 0.0, 1.0);
            dual_stance(&mut p, ready, true, 0.0);
            assert_eq!(p[crate::rig::GRIP], 0.0);
            assert!((p[14] - p[10]).abs() < 0.01 && (p[15] + p[11]).abs() < 0.01 && (p[16] + p[12]).abs() < 0.01);
            assert!((p[17] - p[13]).abs() < 0.01);
            assert!((p[29] - p[26]).abs() < 0.01 && (p[30] + p[27]).abs() < 0.01 && (p[31] + p[28]).abs() < 0.01);
        }
        let step_left = |phase, run_k| {
            let mut p = [0.0; N];
            clip("idle").unwrap().over(&mut p, 0.0, 1.0);
            clip(if run_k > 0.5 { "run" } else { "walk" }).unwrap().over(&mut p, phase, 1.0);
            clip("carry").unwrap().over(&mut p, 0.0, 1.0);
            dual_stance(&mut p, false, true, 0.0);
            blade_stride(&mut p, phase, run_k, 1.0, true);
            crate::rig::armed(&p, [0.0; 2], 0.0, [11.0; 2]).hands[1].t
        };
        let (l0, l5) = (step_left(0.0, 1.0), step_left(0.5, 1.0));
        assert!((l0[2] - l5[2]).abs() > 5.0, "левая рука с кинжалом застыла на бегу: {l0:?} → {l5:?}");
        assert!(l0[0] > 5.0 && l5[0] > 5.0, "левая кисть прижата к корпусу: {l0:?} {l5:?}");
    }
}
