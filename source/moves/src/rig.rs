//! Тело: из чисел позы — положения частей модели. Ничего не знает об игре.
//!
//! Оси модели Майнкрафта: x — влево от героя, y — вниз, z — назад; единица — точка (1/16 блока).
//! Поворот x: рука и нога «минус» — вперёд, корпус «плюс» — наклон вперёд. Поворот y «плюс» — вправо.

/// Все числа позы подряд: градусы, а `hips` — точки.
pub const N: usize = 38;
pub type Pose = [f32; N];

/// Имя в файле, где начинается, сколько чисел.
pub const CHANNELS: &[(&str, usize, usize)] = &[
    ("torso", 0, 3),
    ("head", 3, 3),
    ("hips", 6, 3),
    ("turn", 9, 1),
    ("right_arm", 10, 3),
    ("right_elbow", 13, 1),
    ("left_arm", 14, 3),
    ("left_elbow", 17, 1),
    ("right_leg", 18, 3),
    ("right_knee", 21, 1),
    ("left_leg", 22, 3),
    ("left_knee", 25, 1),
    ("right_item", 26, 3),
    ("left_item", 29, 3),
    ("aim", 32, 1),
    // Левая ладонь на оружии правой: насколько (0..1) и где, точки вдоль вещи: `+` — к концу рукояти, `−` — по клинку.
    ("grip", 33, 2),
    // Всё тело набок, на спину или ничком: поворот вокруг пояса. Кто лежит, того кладём на землю.
    ("lie", 35, 3),
];
pub const LEGS: std::ops::Range<usize> = 18..26;
pub const HIPS: std::ops::Range<usize> = 6..10;
pub const AIM: usize = 32;
pub const GRIP: usize = 33;
pub const LIE: usize = 35;

/// Поворот и сдвиг: `p' = m*p + t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub m: [[f32; 3]; 3],
    pub t: [f32; 3],
}

impl Place {
    pub const ONE: Place = Place { m: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], t: [0.; 3] };

    pub fn at(x: f32, y: f32, z: f32) -> Place {
        Place { t: [x, y, z], ..Place::ONE }
    }

    /// Как поворачивает части игра: сначала x, потом y, потом z.
    pub fn turn([x, y, z]: [f32; 3]) -> Place {
        let ((sx, cx), (sy, cy), (sz, cz)) = (x.to_radians().sin_cos(), y.to_radians().sin_cos(), z.to_radians().sin_cos());
        Place {
            m: [
                [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
                [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
                [-sy, cy * sx, cy * cx],
            ],
            t: [0.; 3],
        }
    }

    fn around([x, y, z]: [f32; 3], angle: f32) -> Place {
        let (s, c) = angle.to_radians().sin_cos();
        let a = 1. - c;
        Place {
            m: [
                [c + a * x * x, a * x * y - s * z, a * x * z + s * y],
                [a * x * y + s * z, c + a * y * y, a * y * z - s * x],
                [a * x * z - s * y, a * y * z + s * x, c + a * z * z],
            ],
            ..Place::ONE
        }
    }

    /// Между позой игры и нашей: кратчайший поворот, углы на выходе — в радианах.
    pub fn blend_angles(&self, old: [f32; 3], k: f32) -> [f32; 3] {
        if k >= 1. {
            return self.angles();
        }
        let start = Place::turn(old.map(f32::to_degrees));
        let (axis, deg) = self.then(&start.inverse_turn()).axis();
        Place::around(axis, deg * k).then(&start).angles()
    }

    fn inverse_turn(&self) -> Place {
        Place { m: std::array::from_fn(|j| std::array::from_fn(|k| self.m[k][j])), ..Place::ONE }
    }

    pub fn then(&self, o: &Place) -> Place {
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| self.m[i][k] * o.m[k][j]).sum();
            }
        }
        Place { m, t: self.apply(o.t) }
    }

    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let r = self.dir(p);
        [r[0] + self.t[0], r[1] + self.t[1], r[2] + self.t[2]]
    }

    pub fn dir(&self, p: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| self.m[i][0] * p[0] + self.m[i][1] * p[1] + self.m[i][2] * p[2])
    }

    /// Поворот вокруг точки.
    pub fn about(turn: [f32; 3], p: [f32; 3]) -> Place {
        let r = Place::turn(turn);
        let q = r.dir(p);
        Place { t: [p[0] - q[0], p[1] - q[1], p[2] - q[2]], ..r }
    }

    /// Углы x, y, z в радианах — для части модели.
    pub fn angles(&self) -> [f32; 3] {
        let y = (-self.m[2][0]).clamp(-1.0, 1.0).asin();
        if self.m[2][0].abs() > 0.99999 {
            return [(-self.m[1][2]).atan2(self.m[1][1]), y, 0.0];
        }
        [self.m[2][1].atan2(self.m[2][2]), y, self.m[1][0].atan2(self.m[0][0])]
    }

    /// Ось и угол в градусах — для рисования вещи.
    pub fn axis(&self) -> ([f32; 3], f32) {
        let m = &self.m;
        let cos = ((m[0][0] + m[1][1] + m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
        let v = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 1e-4 {
            return (v.map(|x| x / len), (len / 2.0).atan2(cos).to_degrees());
        }
        if cos > 0.0 {
            return ([0., 1., 0.], 0.0);
        }
        let i = (0..3).max_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b])).unwrap_or(0);
        let mut a = [0.0; 3];
        a[i] = ((m[i][i] + 1.0) / 2.0).max(0.0).sqrt();
        for j in 0..3 {
            if j != i {
                a[j] = m[i][j] / (2.0 * a[i]);
            }
        }
        (a, 180.0)
    }
}

/// Кратчайший поворот от одного направления к другому.
pub(crate) fn swing(a: [f32; 3], b: [f32; 3]) -> Place {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (la, lb) = (dot(a, a).sqrt().max(1e-4), dot(b, b).sqrt().max(1e-4));
    let (a, b) = (a.map(|x| x / la), b.map(|x| x / lb));
    let v = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = dot(a, b).clamp(-1., 1.);
    let n = dot(v, v);
    if n < 1e-10 {
        if c >= 0. {
            return Place::ONE;
        }
        // Ровно пол-оборота: любая перпендикулярная ось, но не отражение.
        let side = if a[0].abs() < 0.8 { [1., 0., 0.] } else { [0., 1., 0.] };
        return swing(side, b).then(&swing(a, side));
    }
    let k = (1. - c) / n;
    let m = [
        [c + k * v[0] * v[0], k * v[0] * v[1] - v[2], k * v[0] * v[2] + v[1]],
        [k * v[1] * v[0] + v[2], c + k * v[1] * v[1], k * v[1] * v[2] - v[0]],
        [k * v[2] * v[0] - v[1], k * v[2] * v[1] + v[0], c + k * v[2] * v[2]],
    ];
    Place { m, t: [0.0; 3] }
}

/// Кисть живого человека: клинок не вытянут в одну линию с рукой и не загнут назад к локтю. Градусы от предплечья.
pub const WRIST: [f32; 2] = [14.0, 122.0];

/// Доворачивает вещь до предела кисти. `arm` — от локтя к кисти.
pub fn wrist(arm: [f32; 3], item: &Place, [least, most]: [f32; 2]) -> Place {
    let blade = item.dir([0.0, 0.0, -1.0]);
    let dot = arm[0] * blade[0] + arm[1] * blade[1] + arm[2] * blade[2];
    let now = dot.clamp(-1.0, 1.0).acos().to_degrees();
    let side: [f32; 3] = std::array::from_fn(|i| blade[i] - arm[i] * dot);
    let long = side[0].hypot(side[1]).hypot(side[2]);
    if (least..=most).contains(&now) {
        return *item;
    }
    let (sin, cos) = now.clamp(least, most).to_radians().sin_cos();
    // Ровно вдоль руки плоскость сгиба задаёт лезвие.
    let side = if long < 1e-5 { item.dir([0., 1., 0.]) } else { side.map(|x| x / long) };
    let to = std::array::from_fn(|i| arm[i] * cos + side[i] * sin);
    Place { t: item.t, ..swing(blade, to).then(&Place { t: [0.0; 3], ..*item }) }
}

/// Если клинок вошёл в часть тела, отводим руку от плеча, не меняя хват.
/// Ищем наименьшее разделение отрезка и коробки в осях части.
fn avoid(shoulder: [f32; 3], item: &Place, length: f32, part: &Place, half: [f32; 3]) -> Option<Place> {
    type V = [f32; 3];
    let sub = |a: V, b: V| -> V { std::array::from_fn(|i| a[i] - b[i]) };
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let local = part.inverse_turn();
    let a = local.dir(sub(item.t, part.t));
    let v = local.dir(item.dir([0., 0., -1.]));
    let mid = (length + 2.) * 0.5;
    let center: V = std::array::from_fn(|i| a[i] + v[i] * mid);
    // Сначала проверяем проекции на все три оси. Пока отрезок вне коробки,
    // не ищем плечо рычага и угол для каждой ещё не отвергнутой оси.
    if (0..3).any(|i| center[i].abs() >= half[i] + (mid - 2.) * v[i].abs()) {
        return None;
    }
    let [x, y, z] = v;
    let mut least = f32::MAX;
    let mut correction = None;
    for axis in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0., -z, y], [z, 0., -x], [-y, x, 0.]] {
        let n = dot(axis, axis).sqrt();
        if n < 1e-5 {
            continue;
        }
        let d = dot(axis, center);
        let gap = (dot(axis.map(f32::abs), half) + (mid - 2.) * dot(axis, v).abs() - d.abs()) / n;
        if gap <= 0. {
            return None;
        }
        for sign in [d.signum(), -d.signum()] {
            let gap = if sign == d.signum() { gap } else { gap + 2. * d.abs() / n };
            let normal = part.dir(axis.map(|x| x * sign / n));
            let along = dot(axis, v) * sign / n;
            let at = if along.abs() < 1e-4 {
                (-dot(a, v)).clamp(2., length)
            } else if along > 0. {
                2.
            } else {
                length
            };
            let from = sub(item.apply([0., 0., -at]), shoulder);
            let radius = dot(from, from).sqrt().max(1e-4);
            let radial = dot(from, normal) / radius;
            let lever = (1. - radial * radial).max(0.).sqrt();
            let angle = (gap + 0.02) / (radius * lever).max(1e-4);
            if angle < least {
                least = angle;
                correction = Some((from, normal, lever, radius, radial));
            }
        }
    }
    correction.map(|(from, normal, lever, radius, radial)| {
        let turn = least.min(0.65).tan() / lever.max(1e-4);
        let to = std::array::from_fn(|i| from[i] + turn * (radius * normal[i] - radial * from[i]));
        swing(from, to)
    })
}

/// Готовая поза частей.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    /// Голова, корпус, правая и левая рука, правая и левая нога — в осях модели, без общего сдвига.
    pub parts: [Place; 6],
    /// Сгибы: правый и левый локоть, правое и левое колено, радианы для игры.
    pub bends: [f32; 4],
    /// Сдвиг всей модели и её поворот (градусы).
    pub shift: [f32; 3],
    pub turn: f32,
    /// Кисти: рукоять в начале осей, клинок смотрит в −z, лезвие в +y. Без общего сдвига.
    pub hands: [Place; 2],
    /// Как лежит всё тело: только поворот.
    pub lie: Place,
}

pub const HEAD: usize = 0;
pub const TORSO: usize = 1;
pub const RIGHT_ARM: usize = 2;
pub const LEFT_ARM: usize = 3;
pub const RIGHT_LEG: usize = 4;
pub const LEFT_LEG: usize = 5;
const WAIST: f32 = 12.0;

/// На сколько точек нога уходит в корпус при таком угле между ними.
pub fn tuck(bend: f32) -> f32 {
    2.0 * bend.to_radians().sin().powi(2)
}

/// `look` — куда смотрит голова относительно тела: вправо и вниз, градусы.
/// `ground` 0..1 — насколько ступни прижаты к земле.
pub fn solve(p: &Pose, look: [f32; 2], ground: f32) -> Body {
    armed(p, look, ground, [0.; 2])
}

/// Длина клинков от кисти. Без оружия проверки столкновений не нужны.
pub fn armed(p: &Pose, look: [f32; 2], ground: f32, blades: [f32; 2]) -> Body {
    let three = |i: usize| [p[i], p[i + 1], p[i + 2]];
    let torso = Place::about(three(0), [0.0, WAIST, 0.0]);
    let neck = torso.apply([0.0; 3]);
    let head = Place { t: neck, ..Place::turn([look[1] + p[3], look[0] + p[4], p[5]]) };
    // Целятся поперёк взгляда, куда бы ни был повёрнут таз.
    let aim = Place::turn([0.0, look[0], 0.0]).then(&Place::turn([look[1] * p[AIM], 0.0, 0.0])).then(&Place::turn([0.0, -look[0], 0.0]));
    let arm = |side: f32, i: usize| {
        let at = torso.apply([5.0 * side, 2.0, 0.0]);
        let r = aim.then(&Place { t: [0.0; 3], ..torso }).then(&Place::turn(three(i)));
        Place { t: at, ..r }
    };
    let mut arms = [arm(-1.0, 10), arm(1.0, 14)];
    // На сгибе у бёдер коробки ног и корпуса расходятся клином: чем круче сгиб, тем глубже нога уходит в корпус.
    let leg = |side: f32, i: usize| Place::at(1.9 * side, WAIST - tuck(p[i] - p[0]), 0.0).then(&Place::turn(three(i)));
    let legs = [leg(-1.0, 18), leg(1.0, 22)];
    let sole = |leg: &Place, knee: f32| {
        let calf = leg.then(&Place::about([knee, 0.0, 0.0], [0.0, 6.0, 0.0]));
        [-1.5f32, 1.5].iter().map(|z| calf.apply([0.0, 12.0, *z])[1]).fold(f32::MIN, f32::max)
    };
    let low = sole(&legs[0], p[21]).max(sole(&legs[1], p[25]));
    let palm = |side: f32, elbow: f32| Place::about([-elbow, 0.0, 0.0], [0.0, 4.0, 0.0]).then(&Place::at(side, 9.0, -0.5));
    let hold = |arm: &Place, side: f32, elbow: f32, i: usize| {
        let palm = arm.then(&palm(side, elbow));
        wrist(palm.dir([0.0, 1.0, 0.0]), &palm.then(&Place::turn(three(i))), WRIST)
    };
    let keep_clear = |arm: &mut Place, side: f32, elbow: f32, i: usize, length: f32| {
        let mut item = hold(arm, side, elbow, i);
        if length > 2. {
            let calf = |leg: Place, knee: f32| leg.then(&Place::at(0., 6., 0.)).then(&Place::turn([knee, 0., 0.]));
            let boxes = [
                (head.then(&Place::at(0., -4., 0.)), [4.; 3]),
                (torso.then(&Place::at(0., 6., 0.)), [4., 6., 2.]),
                (legs[0].then(&Place::at(0., 3., 0.)), [2., 3., 2.]),
                (legs[1].then(&Place::at(0., 3., 0.)), [2., 3., 2.]),
                (calf(legs[0], p[21]).then(&Place::at(0., 3., 0.)), [2., 3., 2.]),
                (calf(legs[1], p[25]).then(&Place::at(0., 3., 0.)), [2., 3., 2.]),
            ];
            for step in 0..12 {
                let Some(turn) = boxes.iter().find_map(|(part, half)| avoid(arm.t, &item, length, part, *half)) else {
                    break;
                };
                if step < 5 {
                    *arm = Place { t: arm.t, ..turn.then(arm) };
                    item = hold(arm, side, elbow, i);
                } else {
                    // Если клинок направлен прямо на своё плечо, поворот плеча не поможет.
                    let v = item.dir([0., 0., -1.]);
                    let out = torso.dir([side * 0.25, 0., -1.]);
                    let tilt = swing(v, std::array::from_fn(|i| v[i] + out[i] * 0.3));
                    let forearm = arm.then(&palm(side, elbow)).dir([0., 1., 0.]);
                    item = wrist(forearm, &Place { t: item.t, ..tilt.then(&item) }, WRIST);
                }
            }
        }
        item
    };
    let right = keep_clear(&mut arms[0], -1., p[13], 26, blades[0]);
    // Вторая рука на том же оружии: ладонь ищет своё место сама, локоть остаётся с той стороны, где записан.
    let mut elbow = p[17];
    if p[GRIP] > 0.001 {
        let (from, free) = (arms[1].t, arms[1].then(&palm(1.0, elbow)).t);
        let on = right.apply([0.0, 0.0, p[GRIP + 1]]);
        let to: [f32; 3] = std::array::from_fn(|i| free[i] + (on[i] - free[i]) * p[GRIP].min(1.0) - from[i]);
        let long = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let (mut lo, mut hi) = (0.0, 150.0);
        for _ in 0..14 {
            elbow = (lo + hi) / 2.0;
            if long(palm(1.0, elbow).t) > long(to) { lo = elbow } else { hi = elbow }
        }
        let was = Place { t: [0.0; 3], ..arms[1] };
        arms[1] = Place { t: from, ..swing(was.dir(palm(1.0, elbow).t), to).then(&was) };
    }
    let left = keep_clear(&mut arms[1], 1., elbow, 29, blades[1]);
    let mut body = Body {
        parts: [head, torso, arms[0], arms[1], legs[0], legs[1]],
        bends: [-p[13].to_radians(), -elbow.to_radians(), p[21].to_radians(), p[25].to_radians()],
        shift: [p[6], p[7] + (24.0 - low) * ground, p[8]],
        turn: p[9],
        hands: [right, left],
        lie: Place::turn(three(LIE)),
    };
    if body.lie != Place::ONE {
        body.shift[1] += (24. - body.low()) * ground;
    }
    body
}

impl Body {
    /// Сдвиг и поворот всей модели: вокруг середины тела.
    pub fn root(&self) -> Place {
        let up = Place::at(0., WAIST, 0.);
        Place { t: self.shift, ..Place::ONE }
            .then(&Place::about([0.0, self.turn, 0.0], [0.0, 12.0, 0.0]))
            .then(&up.then(&self.lie).then(&Place::at(0., -WAIST, 0.)))
    }

    /// Нижняя точка лежащего тела вместе с локтями и коленями.
    fn low(&self) -> f32 {
        let root = self.root();
        let limb = |i: usize, y: f32, bend: f32| {
            let p = root.then(&self.parts[i]);
            [(p, y), (p.then(&Place::about([bend.to_degrees(), 0., 0.], [0., y + 6., 0.])), y + 6.)]
        };
        let mut boxes = vec![
            (root.then(&self.parts[HEAD]), [-4., -8., -4.], [4., 0., 4.]),
            (root.then(&self.parts[TORSO]), [-4., 0., -2.], [4., 12., 2.]),
        ];
        for (i, x, y) in [(RIGHT_ARM, -1., -2.), (LEFT_ARM, 1., -2.), (RIGHT_LEG, 0., 0.), (LEFT_LEG, 0., 0.)] {
            for (p, y) in limb(i, y, self.bends[i - RIGHT_ARM]) {
                boxes.push((p, [x - 2., y, -2.], [x + 2., y + 6., 2.]));
            }
        }
        let corner = |lo: [f32; 3], hi: [f32; 3], c: usize| std::array::from_fn(|k| if c >> k & 1 == 1 { hi[k] } else { lo[k] });
        boxes.iter().flat_map(|(p, lo, hi)| (0..8).map(move |c| p.apply(corner(*lo, *hi, c))[1])).fold(f32::MIN, f32::max)
    }
}

/// То же тело в зеркале: правая рука делает дело левой.
pub fn mirror(p: &Pose) -> Pose {
    let mut q = *p;
    let flip = |v: &[f32]| [v[0], -v[1], -v[2]];
    for i in [0, 3, LIE] {
        q[i..i + 3].copy_from_slice(&flip(&p[i..i + 3]));
    }
    (q[6], q[9]) = (-p[6], -p[9]);
    for (a, b) in [(10, 14), (18, 22), (26, 29)] {
        q[a..a + 3].copy_from_slice(&flip(&p[b..b + 3]));
        q[b..b + 3].copy_from_slice(&flip(&p[a..a + 3]));
    }
    for (a, b) in [(13, 17), (21, 25)] {
        (q[a], q[b]) = (p[b], p[a]);
    }
    q
}

/// Собранная сила отдаётся в руках мелкой дрожью: чем полнее замах, тем сильнее.
pub fn strain(p: &mut Pose, now: f32, charge: f32) {
    let k = charge * charge * 1.3;
    let (a, b) = ((now * 61.).sin() * k, (now * 47. + 1.).sin() * k);
    (p[10], p[13], p[14], p[17]) = (p[10] + a, p[13] + b, p[14] + b, p[17] + a);
    p[1] += b * 0.3;
}

/// Плавный шаг 0..1.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Сглаживание переходов: в миг смены движения запоминает разницу поз и растворяет её.
/// Поза на экране поэтому никогда не прыгает, какие бы движения ни сменялись.
#[derive(Clone, Copy, Debug)]
pub struct Melt {
    diff: Pose,
    eyes: bool,
    left: f32,
    time: f32,
}

impl Default for Melt {
    fn default() -> Self {
        Melt { diff: [0.0; N], eyes: false, left: 0.0, time: 1.0 }
    }
}

impl Melt {
    pub fn eyes(&mut self, shown: &Pose, now: &Pose, time: f32) {
        self.eyes = true;
        self.start(shown, now, time);
    }

    fn turns(&self) -> &'static [usize] {
        if self.eyes { &[6, 15] } else { &[0, 3, 10, 14, 18, 22, 26, 29] }
    }

    // В осях вида из глаз поворот идёт в другом порядке. Циклически переставляем оси.
    fn rotation(&self, p: &Pose, i: usize) -> Place {
        let [x, y, z] = [p[i], p[i + 1], p[i + 2]];
        Place::turn(if self.eyes { [-z, x, -y] } else { [x, y, z] })
    }

    pub fn start(&mut self, shown: &Pose, now: &Pose, time: f32) {
        self.diff = std::array::from_fn(|i| shown[i] - now[i]);
        // Остаток поворота храним вектором: ось и длина дуги до показанной позы.
        for &i in self.turns() {
            let r = self.rotation(now, i);
            let inverse = r.inverse_turn();
            let (axis, deg) = self.rotation(shown, i).then(&inverse).axis();
            self.diff[i..i + 3].copy_from_slice(&axis.map(|x| x * deg));
        }
        self.time = time.max(0.001);
        self.left = self.time;
    }

    pub fn step(&mut self, target: &Pose, dt: f32) -> Pose {
        self.left = (self.left - dt).max(0.0);
        let k = ease(self.left / self.time);
        if k == 0. {
            return *target;
        }
        let mut p: Pose = std::array::from_fn(|i| target[i] + self.diff[i] * k);
        for &i in self.turns() {
            let d = [self.diff[i], self.diff[i + 1], self.diff[i + 2]];
            let angle = d[0].hypot(d[1]).hypot(d[2]);
            if angle < 1e-4 {
                continue;
            }
            let turn = Place::around(d.map(|v| v / angle), angle * k);
            let r = turn.then(&self.rotation(target, i));
            let [x, y, z] = r.angles().map(f32::to_degrees);
            p[i..i + 3].copy_from_slice(&if self.eyes { [y, -z, -x] } else { [x, y, z] });
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 0.01)
    }

    #[test]
    fn angles_give_the_same_turn_back() {
        for a in [[10., 20., 30.], [-100., 45., -60.], [170., -80., 12.], [0., 0., 0.], [-90., 0., 35.], [30., 90., 0.]] {
            let r = Place::turn(a);
            let b = Place::turn(r.angles().map(f32::to_degrees));
            for p in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
                assert!(near(r.dir(p), b.dir(p)), "{a:?}");
            }
        }
    }

    #[test]
    fn axis_gives_the_same_turn() {
        for a in [[10., 20., 30.], [-100., 45., -60.], [180., 0., 0.], [0., 180., 0.], [0., 0., 0.]] {
            let r = Place::turn(a);
            let (k, deg) = r.axis();
            let (s, c) = deg.to_radians().sin_cos();
            for p in [[1f32, 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
                let dot: f32 = (0..3).map(|i| k[i] * p[i]).sum();
                let cross = [k[1] * p[2] - k[2] * p[1], k[2] * p[0] - k[0] * p[2], k[0] * p[1] - k[1] * p[0]];
                let q: [f32; 3] = std::array::from_fn(|i| p[i] * c + cross[i] * s + k[i] * dot * (1.0 - c));
                assert!(near(r.dir(p), q), "{a:?}: {:?} {q:?}", r.dir(p));
            }
        }
    }

    #[test]
    fn the_mirror_returns_the_same_body() {
        let p: Pose = std::array::from_fn(|i| if i < 32 { (i * 7 % 40) as f32 - 15. } else { 0. });
        assert_eq!(mirror(&mirror(&p)), p);
        let (a, b) = (solve(&p, [0.; 2], 0.), solve(&mirror(&p), [0.; 2], 0.));
        let (right, left) = (a.hands[0].t, b.hands[1].t);
        assert!((right[0] + left[0]).abs() < 0.01 && (right[1] - left[1]).abs() < 0.01 && (right[2] - left[2]).abs() < 0.01);
    }

    #[test]
    fn at_rest_everything_is_in_place() {
        let b = solve(&[0.0; N], [0.0; 2], 1.0);
        assert!(near(b.parts[RIGHT_ARM].t, [-5., 2., 0.]) && near(b.parts[LEFT_LEG].t, [1.9, 12., 0.]) && near(b.shift, [0.; 3]));
    }

    #[test]
    fn feet_stay_on_the_ground_when_knees_bend() {
        let mut p = [0.0; N];
        (p[18], p[21], p[22], p[25]) = (-40.0, 60.0, -40.0, 60.0);
        let b = solve(&p, [0.0; 2], 1.0);
        assert!(b.shift[1] > 0.5, "таз должен опуститься: {:?}", b.shift);
    }

    #[test]
    fn the_second_hand_finds_the_weapon() {
        let mut p = [0.0; N];
        (p[1], p[10], p[11], p[13]) = (10.0, -60.0, -40.0, 50.0);
        (p[14], p[17]) = (-40.0, 60.0);
        (p[GRIP], p[GRIP + 1]) = (1.0, 2.0);
        let b = solve(&p, [0.0; 2], 0.0);
        let (is, want) = (b.hands[1].t, b.hands[0].apply([0.0, 0.0, 2.0]));
        assert!((0..3).all(|i| (is[i] - want[i]).abs() < 0.1), "{is:?} {want:?}");
    }

    #[test]
    fn a_change_of_movement_never_jumps() {
        let (a, b) = ([0.0; N], [90.0; N]);
        let mut m = Melt::default();
        m.start(&a, &b, 0.2);
        let mut last = a;
        for _ in 0..40 {
            let p = m.step(&b, 0.01);
            let torso = |p: &Pose| Place::turn([p[0], p[1], p[2]]);
            assert!(torso(&p).then(&torso(&last).inverse_turn()).axis().1 < 8.0);
            last = p;
        }
        assert_eq!(last, b);
    }
}

#[test]
fn straight_back_toward_the_elbow_is_still_limited() {
    let a = [0., 0., 1.];
    let b = wrist(a, &Place::ONE, WRIST).dir([0., 0., -1.]);
    assert!((b[2].acos().to_degrees() - WRIST[1]).abs() < 0.01);
    let r = swing(a, [0., 0., -1.]);
    assert!((r.m[0][0] * r.m[1][1] - r.m[0][1] * r.m[1][0]) < 0., "отражение вместо поворота");
}
