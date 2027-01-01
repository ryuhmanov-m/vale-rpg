//! Расчёты камеры без игры: сглаживание, стены, прицел. Проверяются испытаниями ниже.
use crate::tune::*;

pub type V3 = [f64; 3];
/// `[min_x, min_y, min_z, max_x, max_y, max_z]` в мире.
pub type Box6 = [f64; 6];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn mix(a: V3, b: V3, k: f64) -> V3 {
    add(a, mul(sub(b, a), k))
}
/// Разница углов от -180 до 180.
pub fn turn(from: f64, to: f64) -> f64 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}
pub fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let k = ((x - a) / (b - a)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}
/// Доля пути за `dt` при времени сглаживания `time`: одинаково при любой частоте кадров.
pub fn ease(dt: f64, time: f64) -> f64 {
    1.0 - (-dt / time).exp()
}
/// Следование за целью, которая за кадр прошла от `was` до `now` ровным ходом. Точное решение,
/// поэтому отставание не зависит от частоты кадров.
pub fn follow(at: f64, was: f64, now: f64, dt: f64, time: f64) -> f64 {
    if dt <= 0.0 {
        return at;
    }
    let lag = (now - was) / dt * time;
    now - lag + (at - was + lag) * (-dt / time).exp()
}

pub fn forward(yaw: f64, pitch: f64) -> V3 {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}
pub fn right(yaw: f64) -> V3 {
    let y = yaw.to_radians();
    [-y.cos(), 0.0, -y.sin()]
}
/// Поворот и наклон взгляда вдоль `d`.
pub fn angles(d: V3) -> [f64; 2] {
    [(-d[0]).atan2(d[2]).to_degrees(), (-d[1]).atan2(d[0].hypot(d[2])).to_degrees()]
}

/// Сколько шар радиуса `r` пройдёт из `from` вдоль `dir`, не дальше `most`.
pub fn sweep(boxes: &[Box6], from: V3, dir: V3, most: f64, r: f64) -> f64 {
    let mut best = most.max(0.0);
    for b in boxes {
        let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
        // Насколько глубоко начало уже внутри и двигаемся ли мы наружу по ближайшей стороне.
        let (mut depth, mut out) = (f64::INFINITY, false);
        for i in 0..3 {
            let (lo, hi) = (b[i] - r, b[i + 3] + r);
            for (d, o) in [(from[i] - lo, dir[i] <= 1e-9), (hi - from[i], dir[i] >= -1e-9)] {
                if d < depth {
                    (depth, out) = (d, o);
                }
            }
            if dir[i].abs() < 1e-12 {
                if from[i] <= lo || from[i] >= hi {
                    near = f64::INFINITY;
                }
                continue;
            }
            let (a, c) = ((lo - from[i]) / dir[i], (hi - from[i]) / dir[i]);
            near = near.max(a.min(c));
            far = far.min(a.max(c));
        }
        if near >= far || far <= 0.0 {
            continue;
        }
        if near >= 0.0 {
            best = best.min(near);
        } else if !out {
            best = 0.0;
        }
    }
    best
}

/// Длина отрезка внутри коробок и начало первой: сквозь сколько листвы смотрит камера.
fn through(boxes: &[Box6], from: V3, dir: V3, most: f64) -> (f64, f64) {
    let (mut inside, mut first) = (0.0, most);
    for b in boxes {
        let (mut near, mut far) = (0f64, most);
        for i in 0..3 {
            if dir[i].abs() < 1e-12 {
                if from[i] <= b[i] || from[i] >= b[i + 3] {
                    far = -1.0;
                }
                continue;
            }
            let (a, c) = ((b[i] - from[i]) / dir[i], (b[i + 3] - from[i]) / dir[i]);
            near = near.max(a.min(c));
            far = far.min(a.max(c));
        }
        if far > near {
            inside += far - near;
            first = first.min(near);
        }
    }
    (inside, first)
}

#[derive(Default, Clone)]
pub struct Boxes {
    pub solid: Vec<Box6>,
    pub leaves: Vec<Box6>,
}

/// Что камере надо знать о кадре.
#[derive(Clone, Copy)]
pub struct Frame {
    pub dt: f64,
    pub feet: V3,
    /// Высота глаз.
    pub eye: f64,
    pub yaw: f64,
    pub pitch: f64,
    /// Правое плечо — 1, левое — -1.
    pub side: f64,
    pub distance: f64,
    pub shoulder: f64,
    /// Обычный вид пешком. В седле и с натянутым луком своя композиция.
    pub on_foot: bool,
    /// Насколько камера въехала в глаза: 0 — на своём месте, 1 — первое лицо.
    pub inside: f64,
}

/// Состояние камеры между кадрами.
#[derive(Clone, Debug)]
pub struct Rig {
    fresh: bool,
    was: V3,
    yaw: f64,
    at: V3,
    eye: f64,
    side: f64,
    shoulder: f64,
    want: f64,
    /// Доля горизонтального сдвига, на которую хватило места.
    room: f64,
    /// Сколько места за спиной — плавно, и сколько ждём до отхода.
    back: f64,
    wait: f64,
    leaf: f64,
    /// Откуда камера отъезжает назад, насколько, и голова героя.
    pub pivot: V3,
    pub reach: f64,
    head: V3,
    /// Доля сдвига с учётом стены и въезда в глаза.
    shift: f64,
    lift: f64,
    /// Плавный переход между обычной камерой и особыми ракурсами (лук, седло).
    foot: f64,
    /// Подъём над глазами с учётом въезда.
    up: f64,
    /// Поправка у поверхности воды, общая для объектива и луча прицела.
    water_lift: f64,
}

impl Default for Rig {
    fn default() -> Self {
        let zero = [0.0; 3];
        Self {
            fresh: true,
            was: zero,
            yaw: 0.,
            at: zero,
            eye: 1.62,
            side: 1.0,
            shoulder: SHOULDER,
            want: DISTANCE,
            room: 1.0,
            back: 0.0,
            wait: 0.0,
            leaf: DISTANCE_MAX,
            pivot: zero,
            reach: 0.0,
            head: zero,
            shift: 0.0,
            lift: 0.0,
            foot: 0.0,
            up: 0.0,
            water_lift: 0.,
        }
    }
}

impl Rig {
    /// Начать заново: из глаз героя, а не с места, где камера была раньше.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    // Сначала выносим линию прицела перед героем, затем плавно убираем плечо.
    // Сдвиг задаёт сам наклон, без запаздывания при обратном движении мыши.
    fn offset(&self, yaw: f64, pitch: f64) -> V3 {
        let across = self.side * self.shoulder * (1. - self.foot * smooth(42., 67., pitch));
        let front = LOW_AHEAD * self.foot * smooth(10., 55., pitch);
        add(mul(right(yaw), across), mul(forward(yaw, 0.), front))
    }

    /// Свободная точка над плечом, откуда камера отошла назад.
    pub fn shoulder(&self, yaw: f64, pitch: f64) -> V3 {
        add(self.pivot, add([0.0, self.up, 0.0], mul(self.offset(yaw, pitch), self.shift)))
    }

    /// Объектив и прицел всегда смотрят туда, куда игрок повернул мышь.
    pub fn camera(&self, yaw: f64, pitch: f64) -> V3 {
        let mut at = add(self.shoulder(yaw, pitch), mul(forward(yaw, pitch), -self.reach));
        at[1] += self.water_lift;
        at
    }

    /// Стена уже проделала часть пути. Сам въезд уменьшает reach, поэтому
    /// оцениваем тесноту до умножения на оставшуюся долю пути.
    pub fn entry_time(&self) -> f64 {
        if self.fresh {
            return INSIDE_TIME;
        }
        let room = smooth(HIDE.0, INDOOR_DISTANCE, self.back);
        INSIDE_TIGHT_TIME + (INSIDE_TIME - INSIDE_TIGHT_TIME) * room
    }

    /// С поверхности нельзя поднимать объектив сквозь настил моста.
    /// Если он мешает, останавливаемся перед ним на пути от плеча.
    pub fn above_water(&mut self, f: &Frame, solid: &[Box6], at: V3, surface: f64) -> V3 {
        let lift = (surface + WATER_GAP - at[1]).max(0.);
        if lift == 0. || f.inside >= 1. {
            return at;
        }
        let from = self.shoulder(f.yaw, f.pitch);
        let path = sub(add(at, [0., lift, 0.]), from);
        let far = len(path);
        let fraction = if far < 1e-6 { 1. } else { sweep(solid, from, mul(path, 1. / far), far, WALL_GAP) / far };
        self.reach *= fraction;
        self.water_lift = lift * fraction;
        self.camera(f.yaw, f.pitch)
    }

    pub fn update(&mut self, f: &Frame, boxes: &Boxes) -> V3 {
        let dt = f.dt.clamp(0.0, 0.25);
        let foot = if f.on_foot { 1. } else { 0. };
        if self.fresh || len(sub(f.feet, self.was)) > 4.0 {
            let (back, fresh) = (self.back, self.fresh);
            self.was = f.feet;
            self.yaw = f.yaw;
            self.at = f.feet;
            self.eye = f.eye;
            self.foot = foot;
            (self.side, self.shoulder, self.want) = (f.side, f.shoulder, f.distance);
            self.back = if fresh { 0.0 } else { back };
            self.fresh = false;
        }
        // По земле сама игра уже интерполирует шаг. Второе отставание даёт
        // наезд при остановке. Смягчаем только высоту ступеней и прыжков.
        let y = follow(self.at[1], self.was[1], f.feet[1], dt, FOLLOW_HEIGHT);
        self.at = [f.feet[0], y.clamp(f.feet[1] - LAG_HEIGHT, f.feet[1] + LAG_HEIGHT), f.feet[2]];
        let speed = if dt > 0.0 { mul(sub(f.feet, self.was), 1.0 / dt) } else { [0.0; 3] };
        self.was = f.feet;
        self.eye += (f.eye - self.eye) * ease(dt, CROUCH_TIME);
        self.side += (f.side - self.side) * ease(dt, SHOULDER_TIME);
        self.shoulder += (f.shoulder - self.shoulder) * ease(dt, DISTANCE_TIME);
        self.want += (f.distance - self.want) * ease(dt, DISTANCE_TIME);
        self.foot += (foot - self.foot) * ease(dt, SHOULDER_TIME);

        let solid = &boxes.solid;
        let go = |from: V3, by: V3| {
            let far = len(by);
            if far < 1e-9 {
                return from;
            }
            let dir = mul(by, 1.0 / far);
            add(from, mul(dir, sweep(solid, from, dir, far, WALL_GAP)))
        };
        // Глаза героя всегда в свободном месте; оттуда — к сглаженной точке, вверх и вбок.
        self.head = add(f.feet, [0.0, f.eye - 0.06, 0.0]);
        self.pivot = go(self.head, sub(add(self.at, [0.0, self.eye - 0.06, 0.0]), self.head));
        let out = 1.0 - f.inside;
        self.pivot = mix(self.pivot, [f.feet[0], f.feet[1] + self.eye, f.feet[2]], f.inside);

        let by = self.offset(f.yaw, f.pitch);
        let offset = len(by);
        let side = mul(by, 1. / offset.max(1e-9));
        let clear = |by: f64| sweep(solid, self.pivot, side, by, WALL_GAP);
        // Волос запаса: иначе у косяка луч назад начинался бы впритирку к стене.
        let hard = (clear(offset + 0.01) - 0.01).max(0.0);
        // Прыжки и ступеньки не в счёт, а в долгом падении край уступа поднимется над камерой.
        let falling = speed[1] < -FALLING;
        let mut path = [[0.; 3]; 5];
        let moving = falling || speed[0].hypot(speed[2]) > 1e-6;
        let mut ahead = offset;
        if moving {
            for (i, start) in path.iter_mut().enumerate() {
                let t = LOOK_AHEAD * (i + 1) as f64 / 5.;
                let down = if falling { speed[1] * t - GRAVITY / 2.0 * t * t } else { 0.0 };
                *start = go(self.pivot, [speed[0] * t, down, speed[2] * t]);
                ahead = sweep(solid, *start, side, ahead, WALL_GAP);
            }
        }
        let fraction = |space: f64| if offset > 1e-6 { space / offset } else { 1. };
        let room = fraction(hard.min(ahead));
        let old = self.room;
        self.room += (room - self.room) * ease(dt, if room < self.room { WALL_IN } else { WALL_OUT });
        if self.room > old {
            // За плечо отходим, только если оттуда видно не хуже: в дверях сдвиг упёрся бы в косяк.
            let from = add(self.pivot, add(mul(side, (offset * self.room).min(hard)), [0.0, self.lift, 0.0]));
            if sweep(solid, from, mul(forward(f.yaw, f.pitch), -1.0), self.back, WALL_GAP) < self.back - 0.02 {
                self.room = old;
            }
        }
        let sideways = (offset * self.room).min(hard);
        self.shift = fraction(sideways) * out;
        let lift = LIFT + LIFT_NO_ROOM * (1.0 - smooth(0.0, 0.8, sideways / SHOULDER));
        let from = add(self.pivot, mul(by, self.shift));
        self.lift += (lift - self.lift) * ease(dt, WALL_IN);
        self.lift = self.lift.min((sweep(solid, from, [0.0, 1.0, 0.0], lift + 0.01, WALL_GAP) - 0.01).max(0.0));
        self.up = self.lift * out;
        let from = add(from, [0.0, self.up, 0.0]);

        let back = mul(forward(f.yaw, f.pitch), -1.0);
        let hard = sweep(solid, from, back, self.want, WALL_GAP);
        // Объектив у плеча может пройти сбоку от столба, за которым
        // полностью скроется герой. Учитываем и просвет напротив головы.
        let mut soft = sweep(solid, self.head, back, hard, WALL_GAP);
        // Во время облёта смотрим вперёд по дуге. Неподвижная камера
        // не реагирует на стены по сторонам от свободного луча.
        let spin = turn(self.yaw, f.yaw);
        self.yaw = f.yaw;
        if dt > 0. && spin.abs() > 1e-6 {
            let arc = (spin / dt * LOOK_AHEAD).clamp(-55., 55.);
            for i in 1..=8 {
                let yaw = f.yaw + arc * f64::from(i) / 8.;
                let start = go(go(self.pivot, mul(self.offset(yaw, f.pitch), self.shift)), [0., self.up, 0.]);
                soft = soft.min(sweep(solid, start, mul(forward(yaw, f.pitch), -1.), self.want, WALL_GAP));
            }
        }
        // Притолока в узком проходе: при подъёме точки обзора после
        // выхода из двери камера должна уже пройти за героем.
        if self.room < 0.95 {
            soft = soft.min(sweep(solid, from, mul(forward(f.yaw, (f.pitch + 10.).min(89.9)), -1.), self.want, WALL_GAP) * 1.15);
        }
        // Дверь, угол или стена, за которые герой зайдёт через миг.
        // Падая, самое тесное место он проходит по дороге, поэтому смотрим весь путь.
        if moving {
            for pivot in path {
                let start = go(go(pivot, mul(side, sideways)), [0.0, self.lift, 0.0]);
                soft = sweep(solid, start, back, soft, WALL_GAP);
            }
        }
        if soft < self.back {
            self.wait = WALL_WAIT;
            self.back += (soft - self.back) * ease(dt, if falling { FALL_IN } else { WALL_IN });
        } else {
            // Ожидание могло кончиться внутри кадра: отходим только за остаток.
            let left = (dt - self.wait).max(0.0);
            self.wait = (self.wait - dt).max(0.0);
            self.back += (soft - self.back) * ease(left, WALL_OUT);
        }
        self.back = self.back.min(hard);
        let (inside, first) = through(&boxes.leaves, from, back, self.want);
        let leaf = if inside > LEAVES_THROUGH { (first - 0.1).max(LEAVES_NEAREST) } else { self.want.max(LEAVES_NEAREST) };
        self.leaf += (leaf - self.leaf) * ease(dt, LEAVES_TIME);
        self.reach = self.back.min(self.leaf) * out;
        self.water_lift = 0.;
        add(from, mul(back, self.reach))
    }

    /// Даже со свободным плечом вблизи герой закрывает обзор.
    pub fn hidden(&self, gap: f64, pitch: f64, was: bool) -> bool {
        if gap < if was { HIDE.1 } else { HIDE.0 } {
            return true;
        }
        // Вплотную к стене выносить прицел вперёд некуда. Если голова всё же
        // перекрыла его, прячем героя, не отводя взгляд от цели.
        if self.shift >= 0.99 || self.foot < 0.5 || pitch < 42. {
            return false;
        }
        let [x, y, z] = self.head;
        let head = [x - 0.31, y - 0.13, z - 0.31, x + 0.31, y + 0.5, z + 0.31];
        let far = self.reach + 1.;
        sweep(&[head], self.camera(self.yaw, pitch), forward(self.yaw, pitch), far, if was { 0.09 } else { 0.03 }) < far
    }

    /// Сколько от камеры до туловища героя: вплотную он не рисуется.
    pub fn gap(&self, camera: V3) -> f64 {
        // Ближайшая точка туловища: от пояса до макушки.
        let top = self.head;
        let y = camera[1].clamp(top[1] - 1.0, top[1] + 0.1);
        len(sub(camera, [top[0], y, top[2]]))
    }
}

/// Угол стены между двумя свободными местами. Если прямая закрыта, пройдём через глаза.
pub fn clear_path(solid: &[Box6], me: V3, from: V3, to: V3, k: f64) -> V3 {
    let path = sub(to, from);
    let far = len(path);
    if far < 1e-6 || sweep(solid, from, mul(path, 1. / far), far, WALL_GAP) >= far - 1e-6 {
        return mix(from, to, k);
    }
    let a = len(sub(me, from));
    let b = len(sub(me, to));
    let along = k * (a + b);
    if along < a { mix(from, me, along / a) } else { mix(me, to, (along - a) / b.max(1e-6)) }
}

/// Где на луче камеры начинать искать цель: на уровне героя, а не между камерой и ним.
pub fn aim_start(camera: V3, dir: V3, eye: V3) -> f64 {
    dot(sub(eye, camera), dir).max(0.0)
}

/// Куда повернуть тело, если игрок жмёт стороны света относительно камеры.
pub fn heading(yaw: f64, ahead: f64, left: f64) -> Option<f64> {
    (ahead != 0.0 || left != 0.0).then(|| yaw - left.atan2(ahead).to_degrees())
}

/// При промахе sweep возвращает предел поиска. Он может быть ближе дальней стены.
pub fn aim_hit(bounds: Box6, from: V3, dir: V3, far: f64) -> Option<f64> {
    let limit = far.min(AIM_ALIVE);
    let hit = sweep(&[bounds], from, dir, limit, 0.0);
    (hit > 0.0 && hit < limit).then_some(hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_the_ray_does_not_shorten_a_long_shot() {
        let ray = |bounds, far| aim_hit(bounds, [0.; 3], [0., 0., 1.], far);
        assert_eq!(ray([0.2, -1., 3., 0.8, 1., 4.], AIM_FAR), None);
        let target = [-0.3, -1., 3., 0.3, 1., 4.];
        assert_eq!(ray(target, AIM_FAR), Some(3.));
        assert_eq!(ray(target, 2.), None);
        assert_eq!(ray(target, 2.95), None);
    }

    fn frame(dt: f64, feet: V3, yaw: f64) -> Frame {
        Frame { dt, feet, eye: 1.62, yaw, pitch: 0.0, side: 1.0, distance: DISTANCE, shoulder: SHOULDER, on_foot: true, inside: 0.0 }
    }
    fn settle(rig: &mut Rig, f: Frame, boxes: &Boxes) -> V3 {
        let mut at = [0.0; 3];
        for _ in 0..400 {
            at = rig.update(&Frame { dt: 0.016, ..f }, boxes);
        }
        at
    }
    fn walls(solid: &[Box6]) -> Boxes {
        Boxes { solid: solid.to_vec(), leaves: vec![] }
    }
    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} и {b}");
    }

    #[test]
    fn looking_up_while_swimming_keeps_the_aim_with_the_lens_and_clears_a_bridge() {
        let f = Frame { pitch: -12., ..frame(1. / 60., [0.; 3], 0.) };
        for bridge in [false, true] {
            let mut rig = Rig::default();
            let mut boxes = Boxes::default();
            if bridge {
                boxes.solid.push([-2., 1.86, -4., 2., 2.2, -2.]);
            }
            let low = settle(&mut rig, f, &boxes);
            assert!(low[1] < 1.6);
            let at = rig.above_water(&f, &boxes.solid, low, 1.6);
            assert_eq!(at, rig.camera(f.yaw, f.pitch));
            if bridge {
                assert!(at[2] >= -2. + WALL_GAP - 1e-6 && at[1] > 1.6);
            } else {
                near(at[1], 1.6 + WATER_GAP, 1e-6);
                near(at[2], low[2], 1e-6);
            }
            let diving = rig.update(&f, &boxes);
            assert!(diving[1] < 1.6 && len(sub(rig.camera(f.yaw, f.pitch), diving)) < 1e-6);
        }
    }

    #[test]
    fn only_a_cramped_arm_shortens_the_entry() {
        let mut rig = Rig::default();
        let f = frame(0., [0.; 3], 0.);
        settle(&mut rig, f, &Boxes::default());
        near(rig.entry_time(), INSIDE_TIME, 1e-6);
        settle(&mut rig, Frame { inside: 0.9, ..f }, &Boxes::default());
        near(rig.entry_time(), INSIDE_TIME, 1e-6);
        settle(&mut rig, f, &walls(&[[-3., 0., -2., 3., 4., -1.]]));
        near(rig.entry_time(), INSIDE_TIGHT_TIME, 1e-6);
    }

    #[test]
    fn camera_stands_behind_the_right_shoulder() {
        // Взгляд на юг (+z): справа — запад (-x), сзади — север.
        let at = settle(&mut Rig::default(), frame(0.0, [0.0, 0.0, 0.0], 0.0), &walls(&[]));
        near(at[0], -SHOULDER, 1e-3);
        near(at[1], 1.62 - 0.06 + LIFT, 1e-3);
        near(at[2], -DISTANCE, 1e-3);
        let left = settle(&mut Rig::default(), Frame { side: -1.0, ..frame(0.0, [0.0; 3], 0.0) }, &walls(&[]));
        near(left[0], SHOULDER, 1e-3);
    }

    /// Ладонь в срыве (модель колдует рукой со стороны камеры) и первые шаги полёта видны мимо головы.
    #[test]
    fn the_head_does_not_cover_the_palm_that_casts() {
        for side in [-1., 1.] {
            for (pitch, distance) in [(0., DISTANCE), (-15., DISTANCE), (10., DISTANCE), (0., DISTANCE_MAX), (0., DISTANCE_MIN)] {
                let f = Frame { side, pitch, distance, shoulder: SPELL_SHOULDER, ..frame(0., [0.; 3], 0.) };
                let at = settle(&mut Rig::default(), f, &walls(&[]));
                let head = [-0.25, 1.43, -0.25, 0.25, 1.95, 0.25];
                // Сами чары движок пускает из глаз: через два блока их уже видно.
                let bolt = add([0., 1.62, 0.], mul(forward(0., pitch), 2.));
                let bolt = (distance <= DISTANCE).then_some(bolt);
                for point in [[-0.35, 1.35, 0.75], [-0.42, 1.55, 0.55]].into_iter().chain(bolt) {
                    let to = sub([point[0] * side, point[1], point[2]], at);
                    assert_eq!(sweep(&[head], at, mul(to, 1. / len(to)), len(to), 0.03), len(to), "{side} {pitch} {point:?}: {at:?}");
                }
            }
        }
    }

    /// Чары выбирают заранее: сдвиг доезжает плавно и дальше стоит.
    #[test]
    fn the_wider_shoulder_glides_out_and_stays() {
        let mut rig = Rig::default();
        let mut last = settle(&mut rig, frame(0., [0.; 3], 0.), &walls(&[]));
        for i in 0..240 {
            let at = rig.update(&Frame { shoulder: SPELL_SHOULDER, ..frame(1. / 60., [0.; 3], 0.) }, &walls(&[]));
            let step = len(sub(at, last));
            assert!(step < if i < 90 { 0.04 } else { 1e-3 }, "кадр {i}: {step}");
            last = at;
        }
        near(last[0], -SPELL_SHOULDER, 1e-3);
    }

    #[test]
    fn steep_view_separates_a_floor_target_from_the_heroes_head() {
        let head = [-0.31, 1.43, -0.31, 0.31, 2.06, 0.31];
        for side in [-1., 1.] {
            for distance in [DISTANCE_MIN, DISTANCE, DISTANCE_MAX] {
                for (pitch, z) in [(68., 1.33), (59., 1.65), (PITCH_DOWN, 0.83)] {
                    let f = Frame { side, pitch, distance, ..frame(0., [0.; 3], 0.) };
                    let mut rig = Rig::default();
                    let at = settle(&mut rig, f, &walls(&[]));
                    let dir = forward(f.yaw, pitch);
                    let to = sub([0., 0.2, z], at);
                    assert_eq!(sweep(&[head], at, mul(to, 1. / len(to)), len(to), 0.065), len(to), "{pitch}: {at:?}");
                    // Перекрестие действительно попадает в маленькую цель перед ногами.
                    let rat = [-0.22, 0., z - 0.2, 0.22, 0.4, z + 0.2];
                    assert!(aim_hit(rat, at, dir, AIM_FAR).is_some(), "{pitch}: {at:?}");
                }
            }
        }
    }

    #[test]
    fn tilting_down_and_back_retraces_the_same_path() {
        for side in [-1., 1.] {
            let f = Frame { side, ..frame(1. / 60., [0.; 3], -721.) };
            let mut rig = Rig::default();
            let open = walls(&[]);
            let mut last = settle(&mut rig, f, &open);
            let mut path = vec![last];
            let mut floor = f64::INFINITY;
            for i in 1..=PITCH_DOWN as i32 {
                let pitch = f64::from(i);
                let dir = forward(f.yaw, pitch);
                let at = rig.update(&Frame { pitch, ..f }, &open);
                near(len(sub(rig.camera(f.yaw, pitch), at)), 0., 1e-8);
                near(rig.reach, DISTANCE, 1e-6);
                assert!(len(sub(at, last)) < 0.09, "{pitch}: {at:?}");
                let across = dot(at, right(f.yaw)) * side;
                assert!((-1e-8..=SHOULDER + 1e-8).contains(&across));
                let hit = add(at, mul(dir, -at[1] / dir[1]));
                let ahead = dot(hit, forward(f.yaw, 0.));
                assert!(ahead > 0. && ahead < floor, "{pitch}: {ahead} после {floor}");
                floor = ahead;
                path.push(at);
                last = at;
            }
            assert!(floor < 1.);
            for (i, &was) in path.iter().enumerate().rev() {
                let at = rig.update(&Frame { pitch: i as f64, ..f }, &open);
                near(len(sub(at, was)), 0., 1e-6);
            }
        }
    }

    #[test]
    fn a_wall_in_front_cannot_push_the_head_under_the_crosshair() {
        let wall = walls(&[[-3., 0., 0.35, 3., 6., 1.35]]);
        let mut rig = Rig::default();
        let f = Frame { pitch: PITCH_DOWN, ..frame(0., [0.; 3], 0.) };
        let at = settle(&mut rig, f, &wall);
        assert!(at[2] <= 0.35 - WALL_GAP && rig.gap(at) > HIDE.1);
        assert!(rig.hidden(rig.gap(at), f.pitch, false));
        let at = settle(&mut rig, f, &walls(&[]));
        assert!(!rig.hidden(rig.gap(at), f.pitch, true));
    }

    #[test]
    fn looking_down_during_a_jump_keeps_the_floor_and_ceiling_clear() {
        let ground = [-9., -1., -9., 9., 0., 9.];
        for scene in [walls(&[ground]), walls(&[ground, [-9., 3.5, -9., 9., 4.5, 9.]])] {
            for fps in [30, 60, 144] {
                let f = Frame { pitch: PITCH_DOWN, ..frame(1. / f64::from(fps), [0.; 3], 0.) };
                let mut rig = Rig::default();
                let mut last = settle(&mut rig, f, &scene);
                for i in 1..=fps {
                    let t = f64::from(i) * f.dt;
                    let feet = [0., (8. * t - 14. * t * t).max(0.), 0.];
                    let at = rig.update(&Frame { feet, ..f }, &scene);
                    near(at[0], 0., 1e-8);
                    assert!(at[1] >= WALL_GAP && len(sub(at, last)) < 9. * f.dt, "{fps}, {i}: {last:?} → {at:?}");
                    if scene.solid.len() == 1 {
                        near(rig.reach, DISTANCE, 1e-6);
                    } else {
                        assert!(at[1] <= 3.5 - WALL_GAP + 1e-8);
                    }
                    last = at;
                }
            }
        }
    }

    #[test]
    fn angles_and_forward_agree() {
        for (y, p) in [(0.0, 0.0), (37.0, -20.0), (-140.0, 55.0), (179.0, 3.0)] {
            let [a, b] = angles(forward(y, p));
            near(turn(a, y), 0.0, 1e-9);
            near(b, p, 1e-9);
        }
        assert_eq!(heading(10.0, 1.0, 0.0), Some(10.0));
        near(turn(heading(0.0, 0.0, 1.0).unwrap(), -90.0), 0.0, 1e-9); // влево
        near(turn(heading(0.0, -1.0, 0.0).unwrap(), 180.0), 0.0, 1e-9);
        assert_eq!(heading(0.0, 0.0, 0.0), None);
    }

    /// Взгляд героя сходится с перекрестием на цели при любом расстоянии до неё.
    #[test]
    fn the_hero_aims_where_the_crosshair_is() {
        let mut rig = Rig::default();
        let cam = settle(&mut rig, frame(0.0, [0.0; 3], 25.0), &walls(&[]));
        assert!(len(sub(cam, rig.camera(25.0, 0.0))) < 1e-9);
        let (eye, dir) = ([0.0, 1.62, 0.0], forward(25.0, 0.0));
        let start = aim_start(cam, dir, eye);
        for far in [1.5, 3.0, 12.0, 60.0] {
            let target = add(cam, mul(dir, start + far));
            let [y, p] = angles(sub(target, eye));
            let hit = add(eye, mul(forward(y, p), len(sub(target, eye))));
            near(len(sub(hit, target)), 0.0, 1e-9);
        }
    }

    /// Бег, прыжок и остановка: при 30, 60 и 144 кадрах камера в одно время в одном месте.
    #[test]
    fn smoothing_does_not_depend_on_frame_rate() {
        let feet = |t: f64| {
            let x = 5.6 * t.min(1.5);
            let j = t - 0.5;
            let y = if (0.0..0.6).contains(&j) { 8.0 * j - 13.3 * j * j } else { 0.0 };
            [x, y.max(0.0), 0.0]
        };
        let run = |fps: usize| {
            let (mut rig, mut out) = (Rig::default(), vec![]);
            for i in 0..=fps * 2 {
                let t = i as f64 / fps as f64;
                let at = rig.update(&frame(if i == 0 { 0.0 } else { 1.0 / fps as f64 }, feet(t), 90.0), &walls(&[]));
                if i % (fps / 6) == 0 {
                    out.push(at);
                }
            }
            out
        };
        let (a, b, c) = (run(30), run(60), run(144));
        for i in 0..a.len() {
            assert!(len(sub(a[i], c[i])) < 0.04, "{i}: {:?} {:?}", a[i], c[i]);
            assert!(len(sub(b[i], c[i])) < 0.02, "{i}: {:?} {:?}", b[i], c[i]);
        }
    }

    #[test]
    fn steps_are_softened() {
        let mut rig = Rig::default();
        settle(&mut rig, frame(0.0, [0.0; 3], 0.0), &walls(&[]));
        let mut last = rig.camera(0.0, 0.0)[1];
        let from = last;
        for i in 0..60 {
            let y = rig.update(&frame(1.0 / 60.0, [0.0, 0.5, 0.0], 0.0), &walls(&[]))[1];
            assert!(y - last < 0.07 && y >= last - 1e-9, "кадр {i}: {}", y - last);
            last = y;
        }
        near(last - from, 0.5, 0.01);
    }

    #[test]
    fn camera_never_enters_a_wall() {
        // Комната 5×5, потолок на трёх блоках; герой обходит её, вертясь.
        let room = walls(&[
            [-3.0, -1.0, -3.0, 3.0, 0.0, 3.0],
            [-3.0, 3.0, -3.0, 3.0, 4.0, 3.0],
            [-3.0, 0.0, -3.0, -2.0, 3.0, 3.0],
            [2.0, 0.0, -3.0, 3.0, 3.0, 3.0],
            [-3.0, 0.0, -3.0, 3.0, 3.0, -2.0],
            [-3.0, 0.0, 2.0, 3.0, 3.0, 3.0],
        ]);
        let mut rig = Rig::default();
        for i in 0..4000 {
            let t = i as f64 / 60.0;
            let feet = [1.7 * (t * 0.9).sin(), 0.0, 1.7 * (t * 0.63).cos()];
            let f = Frame { pitch: 60.0 * (t * 0.7).sin(), ..frame(1.0 / 60.0, feet, t * 71.0) };
            let at = rig.update(&f, &room);
            for k in [0, 2] {
                assert!(at[k].abs() < 2.0 - 0.1, "{i}: {at:?}");
            }
            assert!((0.1..2.9).contains(&at[1]), "{i}: {at:?}");
        }
    }

    #[test]
    fn shoulder_can_clear_a_post_while_the_post_hides_the_hero() {
        let post = walls(&[[-0.5, 0., -2.25, 0.5, 4., -1.25]]);
        let mut rig = Rig::default();
        let at = settle(&mut rig, frame(0., [0.; 3], 0.), &post);
        assert!(at[2] > -1.25 && rig.hidden(rig.gap(at), 0., false), "{at:?}");
    }

    #[test]
    fn orbit_past_a_post_brakes_before_contact() {
        let post = walls(&[[-0.5, 0., -2., 0.5, 4., -1.]]);
        for fps in [30., 60., 144.] {
            let mut rig = Rig::default();
            settle(&mut rig, frame(0., [0.; 3], -90.), &post);
            let mut worst = 0f64;
            for i in 1..=fps as i32 * 2 {
                let old = rig.reach;
                rig.update(&frame(1. / fps, [0.; 3], -90. + 90. * f64::from(i) / fps), &post);
                worst = worst.max((old - rig.reach) * fps);
            }
            assert!(worst < 30., "{fps}: {worst}");
        }
    }

    /// Герой идёт вдоль стены с углом: камера подбирается заранее, без скачка.
    #[test]
    fn a_corner_does_not_make_the_camera_jump() {
        let wall = walls(&[[1.0, 0.0, -30.0, 2.0, 4.0, 0.0]]);
        for fps in [30.0, 60.0, 144.0] {
            let mut rig = Rig::default();
            let f = |z: f64, dt: f64| Frame { yaw: 60.0, ..frame(dt, [0.3, 0.0, z], 60.0) };
            settle(&mut rig, f(8.0, 0.0), &wall);
            let (mut z, mut last, mut worst) = (8.0, rig.reach, 0f64);
            while z > -6.0 {
                z -= 4.3 / fps;
                rig.update(&f(z, 1.0 / fps), &wall);
                worst = worst.max((rig.reach - last).abs() * fps);
                last = rig.reach;
            }
            assert!(worst < 33.0, "{fps}: {worst} блоков в секунду");
        }
    }

    /// Герой срывается с уступа в пять блоков: край между ним и камерой не дёргает её.
    #[test]
    fn falling_off_a_ledge_does_not_make_the_camera_jump() {
        for run in [2.2, 3.5, 5.6] {
            falling(run);
        }
    }

    fn falling(run: f64) {
        let ledge = walls(&[[-6.0, 0.0, -9.0, 6.0, 5.0, 0.0], [-9.0, -1.0, 0.0, 9.0, 0.0, 9.0]]);
        for fps in [30.0, 60.0, 144.0] {
            let look = |dt, feet| Frame { pitch: 10.0, ..frame(dt, feet, 0.0) };
            let mut rig = Rig::default();
            settle(&mut rig, look(0.0, [0.0, 5.0, -0.5]), &ledge);
            let (mut last, mut worst, mut t) = (rig.reach, 0f64, 0.0);
            while t < 1.2 {
                t += 1.0 / fps;
                let air = (t - 0.2f64).max(0.0);
                rig.update(&look(1.0 / fps, [0.0, (5.0 - 14.0 * air * air).max(0.0), -0.5 + run * t]), &ledge);
                worst = worst.max((rig.reach - last).abs());
                last = rig.reach;
            }
            assert!(worst < 0.32 || worst * fps < 25.0, "{fps}, ход {run}: {} блоков в секунду", worst * fps);
        }
    }

    /// Вход в дом через дверь шириной в блок и выход спиной вперёд: ни одного скачка.
    #[test]
    fn a_doorway_does_not_make_the_camera_jump() {
        let house = walls(&[
            [-6.0, 0.0, 0.0, -0.5, 4.0, 1.0],
            [0.5, 0.0, 0.0, 6.0, 4.0, 1.0],
            [-0.5, 2.0, 0.0, 0.5, 4.0, 1.0],
            [-6.0, 4.0, 0.0, 6.0, 5.0, 9.0],
        ]);
        for fps in [30.0, 60.0, 144.0] {
            for (from, to, pitch) in
                [(-3.0, 6.0, 0.0), (6.0, -3.0, 0.0), (-3.0, 6.0, 5.0), (6.0, -3.0, 5.0), (-3.0, 6.0, 15.0), (6.0, -3.0, 15.0)]
            {
                let frame = |dt, feet, yaw| Frame { pitch, ..frame(dt, feet, yaw) };
                let mut rig = Rig::default();
                let mut last = settle(&mut rig, frame(0.0, [0.0, 0.0, from], 0.0), &house);
                let (step, mut z, mut worst) = ((to - from).signum() * 4.3 / fps, from, (0f64, 0.0));
                while (to - z).abs() > 0.2 {
                    z += step;
                    let at = rig.update(&frame(1.0 / fps, [0.0, 0.0, z], 0.0), &house);
                    let jump = len(sub(at, last)) * fps;
                    if jump > worst.0 {
                        worst = (jump, z);
                    }
                    last = at;
                }
                assert!(worst.0 < 36.0, "{fps}, из {from}, наклон {pitch}: {worst:?} блоков в секунду");
            }
        }
    }

    #[test]
    fn back_to_the_wall_the_camera_comes_close_and_the_hero_hides() {
        let wall = walls(&[[-9.0, 0.0, -1.3, 9.0, 4.0, -0.3]]);
        let mut rig = Rig::default();
        let at = settle(&mut rig, frame(0.0, [0.0; 3], 0.0), &wall);
        assert!(at[2] > -0.3 && rig.gap(at) < HIDE.0, "{at:?} {}", rig.gap(at));
        let mut free = Rig::default();
        let at = settle(&mut free, frame(0.0, [0.0; 3], 0.0), &walls(&[]));
        assert!(free.gap(at) > HIDE.1);
    }

    #[test]
    fn a_few_leaves_are_not_a_wall() {
        let leaf = |z: f64| [-3.0, 0.0, z - 1.0, 3.0, 4.0, z];
        let mut rig = Rig::default();
        settle(&mut rig, frame(0.0, [0.0; 3], 0.0), &Boxes { solid: vec![], leaves: vec![leaf(-1.0)] });
        near(rig.reach, DISTANCE, 1e-3);
        settle(&mut rig, frame(0.0, [0.0; 3], 0.0), &Boxes { solid: vec![], leaves: vec![leaf(-1.0), leaf(-2.0)] });
        near(rig.reach, LEAVES_NEAREST, 1e-3);
    }

    #[test]
    fn running_into_or_beside_a_wall_does_not_move_a_clear_camera() {
        let wall = walls(&[[-9., 0., 0., 9., 4., 1.], [0.35, 0., -12., 1.35, 4., 0.]]);
        for fps in [30., 60., 144.] {
            let mut rig = Rig::default();
            let start = [0., 0., -8.];
            let base = sub(settle(&mut rig, frame(0., start, 0.), &wall), start);
            near(base[2], -DISTANCE, 1e-4);
            for i in 1..=2 * fps as i32 {
                let feet = [0., 0., (-8. + 5.6 * f64::from(i) / fps).min(-0.3)];
                let at = rig.update(&frame(1. / fps, feet, 0.), &wall);
                near(len(sub(sub(at, feet), base)), 0., 1e-5);
            }
        }
    }

    #[test]
    fn it_goes_into_the_eyes_in_one_motion_and_back() {
        // Комната: стена близко за спиной и у плеча, герой идёт.
        let room = walls(&[[-2.0, 0.0, -3.0, 6.0, 4.0, -2.0], [-1.5, 0.0, -3.0, -1.0, 4.0, 40.0], [-9.0, 3.0, -9.0, 9.0, 4.0, 40.0]]);
        for fps in [30.0, 120.0] {
            let (mut rig, dt) = (Rig::default(), 1.0 / fps);
            let mut old = settle(&mut rig, frame(0.0, [0.0; 3], 0.0), &room);
            let n = (INSIDE_TIME * fps) as i32;
            for i in 0..=2 * n {
                let k = 1.0 - f64::from((i - n).abs()) / f64::from(n);
                let feet = [0.0, 0.0, 2.0 * f64::from(i) * dt];
                let at = rig.update(&Frame { inside: crate::inside::way(k).0, ..frame(dt, feet, 0.0) }, &room);
                assert!(len(sub(at, old)) < 9.0 * dt + 0.02, "скачок на {k}: {}", len(sub(at, old)));
                if i == n {
                    assert!(len(sub(at, add(feet, [0.0, 1.62, 0.0]))) < 1e-6 && len(sub(rig.camera(70.0, 20.0), at)) < 1e-6);
                }
                old = at;
            }
        }
    }
}

#[test]
fn the_way_to_bed_goes_around_the_corner() {
    let (a, b) = ([0., 1.5, -2.], [2., 1.5, 0.]);
    let wall = [[0.6, 0., -1.6, 1.4, 3., -0.6]];
    for i in 0..=50 {
        let p = clear_path(&wall, [0., 1.5, 0.], a, b, i as f64 / 50.);
        assert!(p[0] < 0.6 || p[2] > -0.6, "{p:?}");
    }
}
