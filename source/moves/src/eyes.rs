//! Руки, какими герой видит их из глаз: своя постановка, не тело со стороны. Чистая математика.
//!
//! Место кисти: [вправо, вверх, вперёд] в точках от глаза. Углы: [вверх, вправо, по часовой] — градусы.
//! `both` — левая рука на том же оружии: насколько (0..1) и где, точки от правой к концу рукояти.
//! `blade` — куда смотрит клинок. `elbow` — отвод локтя от обычного места при рубке и уколе.
//! `twist`, `off_twist` — доворот правого и левого предплечья вокруг своей оси.
//! `clear` — отвести щит из-под клинка (0..1), если он в левой руке.
//! Предплечье тянется от локтя к кисти, поворот кулака следует за рукоятью.
use crate::rig::{Place, Pose, swing, wrist};

/// Из глаз прямая рука с клинком сливаются в палку, поэтому запас больше, чем со стороны.
const WRIST: [f32; 2] = [24.0, 120.0];

pub const CHANNELS: &[(&str, usize, usize)] = &[
    ("hand", 0, 3),
    ("elbow", 3, 3),
    ("blade", 6, 3),
    ("off_hand", 9, 3),
    ("off_elbow", 12, 3),
    ("off_blade", 15, 3),
    ("both", 18, 2),
    ("twist", 20, 1),
    ("clear", 21, 1),
    ("off_twist", 22, 1),
];

/// От хвата до локтя и от локтя до края рукава, в точках. Плечо кончается уже за краем экрана.
pub const FOREARM: f32 = (12. - 2.) * 0.8;
#[allow(dead_code)]
pub const UPPER: f32 = 8. * 4. * 0.8;

/// Насколько согнут локоть у вынесенной вперёд руки и у прижатой к груди, градусы от прямой к плечу.
const BEND: [f32; 2] = [24., 33.];

/// Плечи от глаза: правый и левый, когда у каждой руки своё дело, и когда обе на одной рукояти.
const SHOULDERS: [[f32; 3]; 2] = [[15.0, -14.0, 3.0], [-15.0, -14.0, 3.0]];
const TOGETHER: [[f32; 3]; 2] = [[17.0, -15.0, 2.0], [-12.0, -17.0, 2.0]];

/// Поза из глаз: оси x вправо, y вверх, z назад, единица — точка.
#[derive(Clone, Copy, Debug)]
pub struct Hands {
    /// Правый и левый кулак: предплечье уходит в +z.
    pub fists: [Place; 2],
    /// Правое и левое плечо: начало в локте, к корпусу уходит в +z.
    pub uppers: [Place; 2],
    /// Вещь: рукоять в начале осей, конец в −z, лезвие в +y.
    pub item: Place,
    pub off_item: Place,
}

pub fn aim([up, right, roll]: [f32; 3]) -> Place {
    Place::turn([0.0, -right, 0.0]).then(&Place::turn([up, 0.0, 0.0])).then(&Place::turn([0.0, 0.0, -roll]))
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let long = v[0].hypot(v[1]).hypot(v[2]).max(1e-3);
    v.map(|x| x / long)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Локоть: предплечье отходит от прямой «кисть — плечо» наружу и вниз. Чем ближе кисть, тем сильнее сгиб.
fn elbow(at: [f32; 3], shoulder: [f32; 3], out: [f32; 3]) -> [f32; 3] {
    let way: [f32; 3] = std::array::from_fn(|i| shoulder[i] - at[i]);
    let far = ((-at[2] - 13.) / 9.).clamp(0., 1.);
    let z = unit(way);
    let bend = (BEND[1] + (BEND[0] - BEND[1]) * far).to_radians();
    // Рука поперёк экрана уже идёт наружу: там сгиб сам сходит на нет, без перескока.
    let k = dot(out, z);
    let v = unit(std::array::from_fn(|i| z[i] * bend.cos() + (out[i] - z[i] * k) * bend.sin()));
    std::array::from_fn(|i| at[i] + v[i] * FOREARM)
}

/// Кулак в точке `at`: предплечье от локтя, верх кулака — вдоль рукояти.
fn fist(at: [f32; 3], elbow: [f32; 3], blade: [f32; 3]) -> Place {
    let z = unit(std::array::from_fn(|i| elbow[i] - at[i]));
    // Рукоять почти вдоль руки кулака не поворачивает.
    let along = |v: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| v[i] - z[i] * dot(v, z)) };
    let (a, b) = (along(blade), along([0.0, 1.0, 0.0]));
    // Угол рукава не должен перескочить на пол-оборота в момент укола.
    let y = unit(std::array::from_fn(|i| b[i] + a[i] * 0.48));
    let x = [y[1] * z[2] - y[2] * z[1], y[2] * z[0] - y[0] * z[2], y[0] * z[1] - y[1] * z[0]];
    Place { m: std::array::from_fn(|i| [x[i], y[i], z[i]]), t: at }
}

/// `away` отодвигает руки от глаза: дальше — мельче. `free` — левая рука ничем не занята и может лечь на оружие.
pub fn hands(p: &Pose, away: f32, free: bool) -> Hands {
    let held = |hand: usize, blade: usize| {
        Place::at(p[hand], p[hand + 1], -p[hand + 2] - away)
            .then(&aim([p[blade], p[blade + 1], p[blade + 2]]))
            .then(&Place::turn([0.0, 0.0, 180.0]))
    };
    let (item, off_item) = (held(0, 6), held(9, 15));

    let both = if free { p[18].clamp(0.0, 1.0) } else { 0.0 };
    let mix = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * both) };
    let tip = |h: &Place| h.dir([0.0, 0.0, -1.0]);
    // В движениях задано направление от кисти к локтю. Само плечо
    // остаётся у корпуса, даже когда кисть пересекает экран.
    let mut shoulders = [0, 1].map(|j| mix(SHOULDERS[j], TOGETHER[j]));
    let offsets = [3, 12].map(|i| [p[i], p[i + 1], -p[i + 2]]);
    let guide = |j: usize, shoulder: [f32; 3]| std::array::from_fn(|i| shoulder[i] + offsets[j][i]);
    // Одноручное оружие ограничивает запястье. При общем хвате локти
    // разводим относительно обеих рук уже на самой рукояти.
    let hold = |h: &Place, elbow: [f32; 3], k: f32| {
        let limits = [WRIST[0] * k, 180. - (180. - WRIST[1]) * k];
        wrist(unit(std::array::from_fn(|i| h.t[i] - elbow[i])), h, limits)
    };
    let item = hold(&item, guide(0, shoulders[0]), 1. - both);
    let mut off_item = hold(&off_item, guide(1, shoulders[1]), 1.);
    let mut left = mix(off_item.t, item.apply([0.0, 0.0, p[19]]));
    // Куда отводить локоть: наружу и чуть вниз, на общей рукояти — прочь от другой руки.
    let mut apart = [[1., -0.3, 0.], [-1., -0.3, 0.]];
    if left[1] >= -17. && item.t[1] >= -17. {
        // Между кулаками — плоскость. Каждое предплечье должно остаться со своей стороны.
        let delta = std::array::from_fn(|i| item.t[i] - left[i]);
        let span = dot(delta, delta).sqrt();
        let normal = if span < 1e-3 { [1., 0., 0.] } else { unit(delta) };
        let width = 3.2 * crate::fight::RULES.eyes_arm;
        if span < width {
            left = std::array::from_fn(|i| item.t[i] - normal[i] * width);
            if both == 0. {
                off_item.t = left;
            }
        }
        // Обе кисти уже на рукояти. Отводим локти в разные стороны плавно,
        // в том числе когда взгляд направлен почти вдоль топорища.
        let cos = (width / span.max(width)).max(normal[0]);
        let sin = (1. - cos * cos).max(0.).sqrt();
        let tangent = unit([1. - normal[0] * normal[0], -normal[0] * normal[1], -normal[0] * normal[2]]);
        let n = std::array::from_fn(|i| normal[i] * cos + tangent[i] * sin);
        apart = [mix(apart[0], n), mix(apart[1], n.map(|v: f32| -v))];
        for ((e, at), sign) in shoulders.iter_mut().zip([item.t, left]).zip([1., -1.]) {
            let v = unit(std::array::from_fn(|i| e[i] - at[i]));
            let over = dot(v, n);
            if sign * over < 0. {
                // Когда кисти идут поперёк экрана, ведём предплечье к нижнему
                // краю, а не вытягиваем его до противоположной стороны.
                let down = [0.35, -1., 0.25];
                let k = if sign > 0. { over.abs() * 1.65 } else { 0. };
                let axis = over + k * dot(n, down);
                let way = unit(std::array::from_fn(|i| v[i] + down[i] * k - axis * n[i]));
                // Сохраняем расстояние до плеча: иначе при касании плоскости
                // тот же отвод локтя внезапно даёт другой угол.
                let reach = if both > 0. { (e[0] - at[0]).hypot(e[1] - at[1]).hypot(e[2] - at[2]) } else { 30. };
                *e = std::array::from_fn(|i| at[i] + way[i] * reach);
            }
        }
    }
    let mut straight =
        [fist(item.t, guide(0, shoulders[0]), tip(&item)), fist(left, guide(1, shoulders[1]), mix(tip(&off_item), tip(&item)))];
    for (arm, roll) in straight.iter_mut().zip([p[20], p[22]]) {
        if roll != 0. {
            *arm = arm.then(&Place::turn([0., 0., roll]));
        }
    }
    let (mut fists, mut uppers) = (straight, straight);
    for (j, apart) in apart.into_iter().enumerate() {
        // В стойке локоть отведён наружу. При замахе его ведёт сама дуга
        // удара: второй сгиб поверх уже заданного вывернул бы предплечье.
        let f = &straight[j];
        let rest = elbow(f.t, shoulders[j], unit(apart));
        let shift = dot(offsets[j], offsets[j]);
        let weight = shift / (shift + FOREARM * FOREARM);
        let mut guided = f.apply([0., 0., FOREARM]);
        // На общем хвате локоть может идти вниз за ударом, но не сквозь вторую кисть.
        if both > 0. && shift > 0. {
            let n = unit(apart);
            let across = dot(f.dir([0., 0., 1.]), n).min(0.) * FOREARM * both;
            guided = std::array::from_fn(|i| guided[i] - across * n[i]);
        }
        let dir = unit(std::array::from_fn(|i| rest[i] - f.t[i] + weight * (guided[i] - rest[i])));
        let bent = std::array::from_fn(|i| f.t[i] + FOREARM * dir[i]);
        let turn = |to: [f32; 3], from: [f32; 3]| {
            let way = std::array::from_fn(|i| to[i] - from[i]);
            Place { t: from, ..swing(f.dir([0., 0., 1.]), way).then(&Place { t: [0.; 3], ..*f }) }
        };
        (fists[j], uppers[j]) = (turn(bent, f.t), turn(shoulders[j], bent));
    }
    Hands { fists, uppers, item, off_item }
}

pub const LOOK_DOWN: f32 = 55.;

/// Бёдра и голени в осях вида из глаз. Пояс остаётся за нижним краем даже при
/// отвесном взгляде. На границе видимости убираем за край и вынесенную в беге ногу.
pub fn lower_body(pitch: f32, gait: &crate::legs::Gait) -> Option<[[Place; 2]; 2]> {
    if pitch <= LOOK_DOWN {
        return None;
    }
    let retreat = 12. * (1. - crate::rig::ease((pitch - LOOK_DOWN) / 12.));
    let view = Place::turn([pitch, 0., 0.])
        .then(&Place::at(0., -13. + 2. * gait.crouch, 13. + retreat))
        .then(&Place::turn([35., 0., 0.]))
        .then(&Place::turn([0., 0., 180.]));
    let legs = crate::legs::legs(gait);
    let [x, y, z] = legs.hips;
    let hips = view.then(&Place::at(x, y, z));
    Some([0, 1].map(|i| {
        let [pitch, yaw, roll, knee] = std::array::from_fn(|j| legs.joints[i * 4 + j]);
        let thigh = hips.then(&Place::at(if i == 0 { -2.35 } else { 2.35 }, 0., 0.)).then(&Place::turn([pitch, yaw, roll]));
        let calf = thigh.then(&Place::at(0., 6., 0.)).then(&Place::turn([knee, 0., 0.]));
        [thigh, calf]
    }))
}

/// Время удара со стороны → время того же удара из глаз: попадание совпадает.
pub fn same_time(t: f32, hit: f32, length: f32, first_hit: f32, first_length: f32) -> f32 {
    if t < hit { t / hit * first_hit } else { first_hit + (t - hit) / (length - hit).max(0.01) * (first_length - first_hit) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feet_enter_from_below_only_when_looking_down() {
        let gait = crate::legs::Gait::default();
        for pitch in [-90., 0., 45., 55.] {
            assert!(lower_body(pitch, &gait).is_none());
        }
        let sole = |pitch| lower_body(pitch, &gait).unwrap()[0][1].apply([0., 6., 0.]);
        let visible = |[_, y, z]: [f32; 3]| z < 0. && y > 0.7 * z;
        assert!(!visible(sole(55.01)));
        assert!(visible(sole(80.)) && visible(sole(90.)));
        let step = |phase| {
            let g = crate::legs::Gait { phase, speed: 4., walk: 1., ..gait };
            lower_body(90., &g).unwrap().map(|[_, calf]| calf.apply([0., 6., 0.])[1])
        };
        assert!(step(0.)[0] < step(0.)[1] && step(0.5)[0] > step(0.5)[1]);
    }

    #[test]
    fn elbows_stay_below_the_axe_and_fists_guard_the_face() {
        let at = |name: &str, t| {
            let mut p = [0.; crate::rig::N];
            crate::clip::FIRST["rest_none"].over(&mut p, 0., 1.);
            crate::clip::FIRST[name].over(&mut p, t, 1.);
            hands(&p, crate::fight::RULES.eyes_away, true)
        };
        for name in ["axe_down", "axe_return", "axe_sweep"] {
            for i in 0..=120 {
                let h = at(name, i as f32 / 120.);
                for (f, u) in h.fists.iter().zip(h.uppers) {
                    assert!(u.t[1] < f.t[1], "{name} {i}");
                    let blade = h.item.apply([0., 0., -9.]);
                    let delta = std::array::from_fn(|j| blade[j] - u.t[j]);
                    assert!(dot(delta, delta) > 25.);
                }
            }
        }
        let guard = at("guard_fist", 0.);
        for (f, u) in guard.fists.iter().zip(guard.uppers) {
            assert!(f.t[1] > -1. && f.t[2] > -13. && u.t[1] < f.t[1] - 6.);
        }
        for (name, j) in [("punch_left", 1), ("punch_right", 0), ("punch_big", 0)] {
            let hit = crate::clip::FIRST[name].mark("hit").unwrap();
            let windup = at(name, hit * 0.6);
            let h = at(name, hit);
            let [x, y, z] = h.fists[j].t;
            assert!(x.hypot(y) < 2.2 && z < -19.0 && h.fists[1 - j].t[1] > -4.);
            // Кулак идёт чётко вперёд к цели, а не задирается вверх.
            let dz = windup.fists[j].t[2] - z;
            let dy = y - windup.fists[j].t[1];
            assert!(dz > 5.0 && dz > dy * 1.5, "{name}: удар идёт вверх вместо вперёд (dz={dz:.2}, dy={dy:.2})");
            let forearm = h.fists[j].dir([0., 0., 1.]);
            let upper = h.uppers[j].dir([0., 0., 1.]);
            let fore_pitch = (-forearm[1]).atan2(forearm[2].max(1e-4)).to_degrees();
            let up_pitch = (-upper[1]).atan2(upper[2].max(1e-4)).to_degrees();
            assert!(fore_pitch < 35. && fore_pitch - up_pitch < 8., "{name}: изгиб вперёд-вверх ({fore_pitch:.1}° / {up_pitch:.1}°)");
            assert!(forearm[0].abs().atan2(forearm[2].max(1e-4)).to_degrees() < 43., "{name}: удар вбок {forearm:?}");
            let bend = dot(forearm, upper).clamp(-1., 1.).acos().to_degrees();
            assert!((6. ..=25.).contains(&bend), "{name}: неестественный сгиб локтя {bend:.1}°");
            let elbow = h.uppers[j].t;
            assert!(elbow[1] / -elbow[2] / 35f32.to_radians().tan() < -0.45, "{name}: локоть вылез вверх {elbow:?}");
        }
    }

    #[test]
    fn the_blade_points_where_the_file_says() {
        let mut p = [0.0; crate::rig::N];
        p[6] = 90.0;
        let up = hands(&p, 0.0, true).item.dir([0.0, 0.0, -1.0]);
        assert!(up[1] > 0.99, "{up:?}");
        (p[6], p[7]) = (0.0, 90.0);
        let right = hands(&p, 0.0, true).item.dir([0.0, 0.0, -1.0]);
        assert!(right[0] > 0.95, "{right:?}");
        // Лезвие ведёт взмах влево, когда вещь повёрнута на 90 по часовой.
        (p[7], p[8]) = (0.0, 90.0);
        assert!(hands(&p, 0.0, true).item.dir([0.0, 1.0, 0.0])[0].abs() > 0.9);
    }

    #[test]
    fn thrusts_extend_along_the_blade() {
        for (name, c) in crate::clip::FIRST.iter().filter(|(name, _)| name.ends_with("thrust")) {
            let at = |t| {
                let mut p = [0.; crate::rig::N];
                crate::clip::FIRST["rest_none"].over(&mut p, 0., 1.);
                c.over(&mut p, t, 1.);
                hands(&p, crate::fight::RULES.eyes_away, true)
            };
            let hit = c.mark("hit").unwrap();
            let (start, end) = (at(hit * 0.81), at(hit));
            let blade = |h: &Hands| h.item.dir([0., 0., -1.]);
            let push = std::array::from_fn(|i| end.item.t[i] - start.item.t[i]);
            assert!(dot(push, blade(&end)) > 5. && dot(blade(&start), blade(&end)) > 0.99, "{name}");
            assert!(end.uppers[0].t[2] < start.uppers[0].t[2] - 2., "{name}: локоть остался на месте");
        }
    }

    #[test]
    fn the_blow_lands_at_the_same_moment() {
        assert!((same_time(0.21, 0.21, 0.625, 0.36, 1.0) - 0.36).abs() < 1e-5);
        assert!((same_time(0.625, 0.21, 0.625, 0.36, 1.0) - 1.0).abs() < 1e-5);
    }
}

#[test]
fn the_arm_bends_outward_and_reaches_the_shoulder() {
    let mut p = [0.; crate::rig::N];
    crate::clip::FIRST["rest_axe"].over(&mut p, 0., 1.);
    (p[18], p[19]) = (1., 4.3);
    let h = hands(&p, crate::fight::RULES.eyes_away, true);
    let (fist, upper) = (h.fists[0], h.uppers[0]);
    let end = fist.apply([0., 0., FOREARM]);
    assert!((0..3).all(|i| (end[i] - upper.t[i]).abs() < 1e-3));
    let way: [f32; 3] = unit(std::array::from_fn(|i| TOGETHER[0][i] - upper.t[i]));
    assert!(dot(way, upper.dir([0., 0., 1.])) > 0.999);
    let bend = dot(fist.dir([0., 0., 1.]), way).acos().to_degrees();
    assert!((20. ..=80.).contains(&bend) && fist.dir([0., 0., 1.])[0] > way[0], "{bend}");
}

#[test]
fn the_sleeve_tracks_the_punch_in_screen_space() {
    // Малый угол в пространстве ещё может дать заметный излом на экране.
    let slope = |a: [f32; 3], b: [f32; 3]| (a[1] / -a[2] - b[1] / -b[2]).atan2((a[0] / -a[2] - b[0] / -b[2]).abs()).to_degrees();
    for (name, j) in [("punch_left", 1), ("punch_right", 0), ("punch_big", 0)] {
        let c = &crate::clip::FIRST[name];
        let mut idle = [0.; crate::rig::N];
        crate::clip::FIRST["rest_fist"].over(&mut idle, 0., 1.);
        for frame in 0..=240 {
            let t = frame as f32 * c.length / 240.;
            let mut p = idle;
            c.over(&mut p, t, 1.);
            if frame == 0 || frame == 240 {
                assert_eq!(p, idle, "{name}: стык со стойкой");
            }
            let h = hands(&p, crate::fight::RULES.eyes_away, false);
            let f = h.fists[j].t;
            let elbow = h.uppers[j].t;
            let connected = h.fists[j].apply([0., 0., FOREARM]);
            assert!((0..3).all(|i| (connected[i] - elbow[i]).abs() < 1e-3));
            if elbow[1] > elbow[2] * 0.9 {
                let delta = slope(f, elbow) - slope(elbow, h.uppers[j].apply([0., 0., 4.]));
                assert!(delta.abs() < 2., "{name} {t}: излом рукава {delta:.1}°");
            }
        }
    }
}
