//! Ноги: шаг в любую сторону, стойка, перенос веса в ударе, присед. Чистая математика, об игре не знает.
//!
//! Ступня ставится в точку, а бедро и колено подбираются под неё. Стоящая ступня едет назад ровно
//! со скоростью героя, поэтому по земле не скользит, а таз движется отдельно от неё.
use crate::clip::clip;
use crate::rig::{N, Pose, ease, mirror, tuck};
use std::f32::consts::{PI, TAU};

/// Точек модели в одном блоке мира.
const DOTS: f32 = 16.0 / 0.9375;
const LEG: f32 = 12.0;

/// Боевая стойка и то, как в ударе ходит вес: у неумелого и мастера разные, числа — в файле движения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feet {
    /// Насколько ступни шире бёдер, где передняя (`−` — вперёд) и задняя, высота таза; точки.
    pub wide: f32,
    pub front: f32,
    pub back: f32,
    pub high: f32,
    /// Во сколько раз сильнее обычного вес уходит в удар.
    pub push: f32,
    /// 0..1: после удара заносит, и герой переступает, чтобы не упасть.
    pub stumble: f32,
}

impl Default for Feet {
    fn default() -> Self {
        Feet { wide: 1.1, front: -3.3, back: 2.9, high: 10.9, push: 1.0, stumble: 0.0 }
    }
}

impl Feet {
    /// Плавно к другой стойке.
    pub fn go(&mut self, to: &Feet, k: f32) {
        for (a, b) in [
            (&mut self.wide, to.wide),
            (&mut self.front, to.front),
            (&mut self.back, to.back),
            (&mut self.high, to.high),
            (&mut self.push, to.push),
            (&mut self.stumble, to.stumble),
        ] {
            *a += (b - *a) * k;
        }
    }
}

/// Какая нога вышла вперёд при отрыве. До приземления шаг больше не меняет сторону.
#[derive(Clone, Copy, Default, Debug)]
pub struct Flight {
    pub weight: f32,
    time: f32,
    pub descent: f32,
    run: f32,
    right: bool,
    landing: Option<f32>,
}

impl Flight {
    pub fn advance(&mut self, dt: f32, ground: bool, rising: bool, phase: f32, speed: f32) {
        if ground {
            if self.time > 0.26 && self.landing.is_none() {
                self.landing = Some(0.);
            }
            if let Some(t) = &mut self.landing {
                *t += dt;
                if *t >= clip("land").unwrap().length {
                    self.landing = None;
                }
            }
            self.weight = (self.weight - dt / 0.10).max(0.);
            if self.weight == 0. {
                self.time = 0.;
            }
        } else {
            if self.time == 0. || self.landing.is_some() {
                self.run = ease((speed - 1.) / 4.);
                self.right = speed > 1. && (0.18..0.68).contains(&phase);
                self.descent = 0.;
                self.time = 0.;
                self.landing = None;
            }
            self.time += dt;
            if !rising {
                self.descent += dt;
            }
            self.weight = ease((self.time - 0.035) / 0.115);
        }
    }

    pub fn pose(&self) -> Pose {
        let mut p = [0.; N];
        if self.weight > 0. {
            // Сход с уступа без толчка сразу начинается со снижения.
            if self.descent < self.time {
                clip("jump").unwrap().over(&mut p, self.time, 1.);
                clip("run_jump").unwrap().over(&mut p, self.time, self.run);
            }
            let fall = if self.descent >= self.time { 1. } else { ease(self.descent / 0.19) };
            clip("fall").unwrap().over(&mut p, self.descent, fall);
        }
        if self.right { mirror(&p) } else { p }
    }

    pub fn land(&self) -> Pose {
        let mut p = [0.; N];
        if let Some(t) = self.landing {
            clip("land").unwrap().over(&mut p, t, 1.);
        }
        p
    }
}

/// Чем заняты ноги в этом кадре.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gait {
    /// Доля круга шагов: в 0 левая ступня ставится вперёд, в 0.5 правая.
    pub phase: f32,
    pub flight: Flight,
    /// Куда идёт относительно таза: 0 — вперёд, `+` — вправо, радианы.
    pub to: f32,
    /// Блоков в секунду.
    pub speed: f32,
    /// Доли 0..1: идёт, бежит, присел, настороже.
    pub walk: f32,
    pub run: f32,
    pub crouch: f32,
    pub warm: f32,
    /// Переступает на месте, поворачиваясь.
    pub pivot: f32,
    /// Удар: время, миг попадания, длина, тяжесть 0..1.
    pub blow: Option<[f32; 4]>,
    /// Насколько ниже обычного таз прямо сейчас, точки.
    pub dip: f32,
    /// Наклон корпуса, градусы.
    pub lean: f32,
    pub feet: Feet,
}

/// Числа для каналов `right_leg … left_knee` и сдвиг таза (вправо-влево, вниз, вперёд-назад).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Legs {
    pub joints: [f32; 8],
    pub hips: [f32; 3],
}

/// Длина круга из двух шагов, блоки: чем быстрее, тем шире шаг, вбок — короче.
pub fn stride(speed: f32, to: f32) -> f32 {
    (0.4 + 0.33 * speed.min(7.0)) * (1.0 - 0.35 * to.sin().abs())
}

/// На сколько таз поворачивается от взгляда к движению; `way` — движение от взгляда, градусы.
/// Вбок герой идёт полубоком, назад пятится. `back` — пятился ли только что: на границе не мечется.
pub fn hip_turn(way: f32, most: f32, back: bool) -> (f32, bool) {
    let back = way.abs() > if back { 85.0 } else { 105.0 };
    let turn = if back { -(180.0 - way.abs()) } else { way.abs() } * 0.8;
    (turn.clamp(-most, most) * way.signum(), back)
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Бедро и колено, при которых ступня стоит в `to` от бедра; `toe` — носок вправо.
fn reach(to: [f32; 3], toe: f32) -> [f32; 4] {
    let [x, y, z] = to;
    // Дальше длины ноги не тянемся: ступня приподнимается, а не отъезжает.
    let z = z.clamp(-10.5, 10.5);
    let y = y.min((LEG * LEG - 0.1 - z * z - x * x).max(1.0).sqrt());
    let d = (x * x + y * y + z * z).sqrt().clamp(3.0, LEG);
    let knee = 2.0 * (d / LEG).acos();
    let (sin, cos) = toe.to_radians().sin_cos();
    let s = (z / cos).clamp(-d, d);
    let c = (d * d - s * s).max(0.0).sqrt();
    let roll = y.atan2(x) - c.atan2(s * sin);
    [((s / d).asin() - knee / 2.0).to_degrees(), toe, roll.to_degrees(), knee.to_degrees()]
}

/// У зомби бедро поворачивает игра, а колено — модель. Ведём оба от
/// одного шага: при подъёме пятки бедро уже возвращается под таз.
pub fn undead_step(angle: f32, amount: f32, joint: bool) -> [f32; 2] {
    let (sin, cos) = angle.sin_cos();
    let speed = amount.clamp(0., 1.);
    let knee = if joint { (sin + 0.3 * cos).max(0.).powi(2) * speed } else { 0. };
    [0.68 * speed * cos - 0.38 * knee, knee]
}

pub fn legs(g: &Gait) -> Legs {
    let still = 1.0 - g.walk;
    let (sin, cos) = g.to.sin_cos();
    // Чем быстрее, тем меньше доля круга, когда ступня на земле.
    let run = g.run * (1. - g.crouch);
    let duty = mix(0.46, 0.34, ease((g.speed - 2.5) / 3.0)) - run * 0.05;
    let sweep = stride(g.speed, g.to) * DOTS * duty / 2.0;
    let lift = mix(1.5, 3.2, ease((g.speed - 1.0) / 4.5)) * (1. - 0.45 * g.crouch);
    // Приземляемся ближе под себя, чем отталкиваемся. Скорость опоры
    // не меняется. При движении боком и назад сохраняем симметрию.
    let drive = run * cos.max(0.).powi(2);
    let trail = sweep * 0.32 * drive;

    let mut hips = [0.0, 0.0, 0.0];
    // Высота таза над ступнями: стоя, в стойке, в приседе; в шаге качается дважды за круг.
    let mut high = mix(mix(11.9, g.feet.high, g.warm), 9.1 - 0.4 * g.warm, g.crouch);
    let bob = (g.phase * 2.0 * TAU - PI * (1.0 - 2.0 * duty)).cos();
    let moving = mix(mix(10.9, g.feet.high.min(11.3), g.warm * 0.6) - 0.45 * bob, 9.1 - 0.11 * bob, g.crouch);
    // На бегу вес опускается над опорной ногой, а между толчком и
    // следующим приземлением обе ноги отрываются от земли.
    let spring = (2. * TAU * (g.phase - duty * 0.45)).cos();
    high = mix(high, mix(moving, 10.35 - 1.1 * spring, run), g.walk);
    hips[0] = 0.56 * drive * g.walk * (TAU * (g.phase - duty * 0.45)).cos();

    high -= g.dip * mix(1.0, 0.5, g.walk);
    high -= g.flight.land()[7] * (1. - 0.55 * g.crouch) * (1. - 0.35 * run);

    // Удар стоя: вес назад, потом вперёд, передняя ступня подшагивает и возвращается.
    let (mut lunge, mut hop) = (0.0, 0.0);
    // Неумелого заносит вслед за клинком: задняя нога догоняет, таз уводит вбок.
    let mut catch = [0.0, 0.0];
    if let Some([t, hit, length, heavy]) = g.blow {
        let part = |from: f32, to: f32| ((t - from) / (to - from).max(0.01)).clamp(0.0, 1.0);
        let (back, go, home) = (part(0.0, hit * 0.6), part(hit * 0.55, hit), part(mix(hit, length, 0.35), length));
        let amp = mix(2.0, 3.6, heavy) * still * g.feet.push;
        hips[2] += amp * (0.55 * ease(back) - 1.65 * ease(go) + 1.1 * ease(home));
        high -= amp * (0.12 * ease(back) * (1.0 - ease(go)) + 0.38 * ease(go)) * (1.0 - ease(home));
        lunge = mix(2.6, 4.6, heavy) * still * g.feet.push * (ease(go) - ease(home));
        if g.feet.stumble > 0.0 {
            let k = g.feet.stumble * still;
            let (fall, save) = (part(hit, mix(hit, length, 0.4)), part(mix(hit, length, 0.45), length));
            let off = k * ease(fall) * (1.0 - ease(save));
            hips[2] -= 2.6 * off;
            hips[0] += 1.7 * off;
            high -= 0.9 * off;
            catch = [-4.2 * off, k * ((fall * PI).sin() * 2.0 + (save * PI).sin() * 1.4)];
        }
        hop = still * ((go * PI).sin() * mix(1.4, 2.2, heavy) + (home * PI).sin() * 0.8);
    }
    // Корпус в приседе наклонён: таз уходит назад, чтобы вес остался над ступнями.
    hips[2] += 2.2 * g.crouch;

    let mut joints = [0.0; 8];
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        // У мастера впереди правая нога. Подшагивает та, что уже ближе к цели.
        let left = i == 1;
        let front = left == (g.feet.front <= g.feet.back);
        // Где ступня стоит без ходьбы.
        let wide = mix(0.2, g.feet.wide, g.warm.max(g.crouch));
        let step =
            if left { mix(-0.2, g.feet.front, g.warm.max(g.crouch * 0.8)) } else { mix(0.2, g.feet.back, g.warm.max(g.crouch * 0.6)) };
        let mut at = [side * (1.9 + wide), 0.0, step];
        if front {
            (at[2], at[1]) = (at[2] - lunge, hop);
        } else {
            (at[2], at[1]) = (at[2] + catch[0], catch[1]);
        }
        let turn = (g.phase + if left { 0.0 } else { 0.5 }).rem_euclid(1.0);
        at[1] += g.pivot * still * (turn * TAU).sin().max(0.0) * 1.4;
        // И где она в шаге.
        let (along, up) = if turn < duty {
            (sweep * (1.0 - 2.0 * turn / duty), 0.0)
        } else {
            let q = (turn - duty) / (1.0 - duty);
            // После отрыва пятка ещё уходит назад. Поднятое колено
            // обгоняет таз до того, как голень распрямляется к посадке.
            let arc = (q * PI).sin();
            let swing = q - drive * 0.11 * (q * TAU).sin();
            let back = 2.6 * drive * (q * TAU).sin() * (1. - q);
            (sweep * (2. * ease(swing) - 1.) - back, arc * (lift + 4.6 * run))
        };
        let along = along - trail;
        let wide = (0.3 + sin.abs() * 0.7 + g.crouch * 0.5 + (g.feet.wide - 1.1) * 0.6 * g.warm).max(-0.6);
        let go = [side * (1.9 + wide) - sin * along, up, -cos * along];
        for k in 0..3 {
            at[k] = mix(at[k], go[k], g.walk);
        }
        let toe = mix(mix(4.0, if front { 4.0 } else { 20.0 }, g.warm.max(g.crouch * 0.5)), 3.0, g.walk) * -side;
        let foot = [at[0] - side * 1.9 - hips[0], high - at[1], at[2] - hips[2]];
        // Нога чуть утоплена в корпус: на столько же дальше до земли, а от этого чуть другой и угол.
        let (mut leg, mut deep) = (reach(foot, toe), 0.0);
        for _ in 0..6 {
            deep += (tuck(leg[0] - g.lean) - deep) * 0.6;
            leg = reach([foot[0], foot[1] + deep, foot[2]], toe);
        }
        joints[i * 4..i * 4 + 4].copy_from_slice(&leg);
    }
    hips[1] = LEG - high;
    if g.flight.weight > 0. {
        let air = g.flight.pose();
        for (joint, v) in joints.iter_mut().zip(&air[crate::rig::LEGS]) {
            *joint = mix(*joint, *v, g.flight.weight);
        }
        for h in &mut hips {
            *h *= 1. - g.flight.weight;
        }
    }
    Legs { joints, hips }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{HIPS, LEFT_LEG, LEGS, N, Place, RIGHT_LEG, solve};

    /// Ступни в точках модели, вместе со сдвигом таза.
    fn feet(g: &Gait) -> [[f32; 3]; 2] {
        let l = legs(g);
        let mut p = [0.0; N];
        p[0] = g.lean;
        p[LEGS].copy_from_slice(&l.joints);
        p[HIPS.start..HIPS.start + 3].copy_from_slice(&l.hips);
        let b = solve(&p, [0.0; 2], 0.0);
        [(RIGHT_LEG, 21), (LEFT_LEG, 25)].map(|(part, knee)| {
            b.root().then(&b.parts[part]).then(&Place::about([p[knee], 0.0, 0.0], [0.0, 6.0, 0.0])).apply([0.0, 12.0, 0.0])
        })
    }

    #[test]
    fn run_jump_keeps_the_leading_leg_until_the_landing() {
        for (phase, lead, rear) in [(0.3, 0, 4), (0.8, 4, 0)] {
            let mut g = Gait { walk: 1., run: 1., speed: 5.6, phase, ..Gait::default() };
            g.flight.advance(0.2, false, true, phase, g.speed);
            let peak = legs(&g);
            assert!(peak.joints[lead] < -60. && peak.joints[rear] > 0.);
            assert!(feet(&g).iter().all(|p| p[1] < 22.));
            g.flight.advance(0.09, false, false, phase + 0.5, 0.);
            assert!(legs(&g).joints[lead] < legs(&g).joints[rear]);
            g.flight.advance(0.1, true, false, phase, g.speed);
            assert!(g.flight.land()[7] > 1.8);
            g.flight.advance(0.25, true, false, phase, g.speed);
            assert_eq!(legs(&g), legs(&Gait { flight: Flight::default(), ..g }));
        }
    }

    #[test]
    fn a_planted_foot_does_not_slide() {
        for (speed, crouch) in [(1.3, 1.0), (2.8, 0.0), (4.3, 0.0)] {
            for deg in [0.0f32, 40.0, 90.0, 180.0, -140.0] {
                let mut g = Gait { to: deg.to_radians(), speed, walk: 1.0, crouch, phase: 0.05, ..Gait::default() };
                let a = feet(&g)[1];
                g.phase = 0.25;
                let b = feet(&g)[1];
                // За это время герой прошёл столько же, сколько ступня отъехала назад.
                let went = 0.2 * stride(speed, g.to) * DOTS;
                let moved = (b[0] - a[0]).hypot(b[2] - a[2]);
                assert!((moved - went).abs() < 0.5, "{speed} {deg}: {moved} против {went}");
                assert!((a[1] - 24.0).abs() < 0.8 && (b[1] - 24.0).abs() < 0.8, "ступня на земле: {a:?} {b:?}");
                let back = (b[0] - a[0]) * -g.to.sin() + (b[2] - a[2]) * -g.to.cos();
                assert!(back < 0.0, "ступня едет против движения");
            }
        }
    }

    #[test]
    fn sprint_pushes_off_and_lands_on_alternate_feet() {
        let run = |phase| Gait { phase, speed: 5.6, walk: 1., run: 1., lean: 24., ..Gait::default() };
        for (phase, foot) in [(0.13, 1), (0.63, 0)] {
            let (support, flight) = (run(phase), run(phase + 0.25));
            assert!((feet(&support)[foot][1] - 24.).abs() < 0.3);
            assert!(feet(&flight).iter().all(|f| f[1] < 23.));
            assert!(legs(&support).hips[1] - legs(&flight).hips[1] > 1.);
        }
    }

    #[test]
    fn sprint_extends_the_trailing_thigh_and_lifts_the_other_knee() {
        for (phase, rear, lead) in [(0.33, 4, 0), (0.83, 0, 4)] {
            let l = legs(&Gait { phase, speed: 5.6, walk: 1., run: 1., lean: 27., ..Gait::default() });
            assert!(l.joints[rear] > 30. && l.joints[lead] < -50.);
            assert!(l.joints[lead + 3] > 60.);
        }
    }

    #[test]
    fn standing_feet_are_on_the_ground() {
        for warm in [0.0, 1.0] {
            for crouch in [0.0, 1.0] {
                for f in feet(&Gait { warm, crouch, ..Gait::default() }) {
                    assert!((f[1] - 24.0).abs() < 0.3, "{warm} {crouch}: {f:?}");
                }
            }
        }
    }

    #[test]
    fn a_lunge_advances_the_leading_foot_in_either_stance() {
        for name in ["learn_1", "learn_chop", "fine_1", "fine_chop", "fine_big_thrust"] {
            let c = crate::clip::clip(name).unwrap();
            let hit = c.mark("hit").unwrap();
            let g = Gait { warm: 1., feet: c.feet.unwrap(), ..Gait::default() };
            let start = feet(&g);
            let strike = feet(&Gait { blow: Some([hit, hit, c.length, if c.length > 1. { 1. } else { 0. }]), ..g });
            let lead = usize::from(start[1][2] < start[0][2]);
            assert!(strike[lead][2] < start[lead][2] - 2., "{name}: шаг передней ноги");
            assert!((strike[1 - lead][2] - start[1 - lead][2]).abs() < 0.1, "{name}: опорная нога уехала");
        }
    }

    #[test]
    fn a_blow_moves_the_weight_and_returns() {
        let at = |t: f32| legs(&Gait { warm: 1.0, blow: Some([t, 0.2, 0.6, 0.0]), ..Gait::default() }).hips[2];
        assert!(at(0.1) > 0.5 && at(0.2) < -1.5 && at(0.6).abs() < 0.05);
    }

    #[test]
    fn hips_follow_the_way_but_never_face_backwards() {
        assert_eq!(hip_turn(90.0, 50.0, false).0, 50.0);
        assert_eq!(hip_turn(-90.0, 50.0, false).0, -50.0);
        assert_eq!(hip_turn(180.0, 50.0, false).0.abs(), 0.0);
        assert!(hip_turn(135.0, 50.0, false).0 < 0.0);
    }
}
