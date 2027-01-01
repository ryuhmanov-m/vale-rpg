//! Закон хвата: проверяет все движения всех видов оружия с обеих камер. Только для проверок.
use crate::clip::{Clip, FIRST, clip};
use crate::eyes::{FOREARM, UPPER, hands};
use crate::fight::RULES;
use crate::rig::{Body, GRIP, Melt, N, Place, RIGHT_ARM, solve};
use std::collections::BTreeMap;

type V = [f32; 3];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn len(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn angle(a: V, b: V) -> f32 {
    (dot(a, b) / len(a) / len(b)).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Кисть в один миг: ось вещи (клинок в −z, лезвие в +y) и куда идёт предплечье от локтя к кисти.
struct Hand {
    item: Place,
    arm: V,
}

fn side(c: &Clip, ready: &Clip, t: f32) -> Hand {
    let mut p = [0.0; N];
    clip("idle").unwrap().over(&mut p, 0.0, 1.0);
    ready.over(&mut p, 0.0, 1.0);
    p[GRIP] = 0.0;
    c.over(&mut p, t, 1.0);
    let b = solve(&p, [0.0; 2], 0.0);
    let arm = b.parts[RIGHT_ARM].then(&Place::turn([-p[13], 0.0, 0.0])).dir([0.0, 1.0, 0.0]);
    Hand { item: b.hands[0], arm }
}

fn eye(c: &Clip, t: f32) -> Hand {
    let mut p = [0.0; N];
    FIRST["rest_none"].over(&mut p, 0.0, 1.0);
    c.over(&mut p, t, 1.0);
    let h = hands(&p, RULES.eyes_away, true);
    Hand { item: h.item, arm: h.fists[0].dir([0.0, 0.0, -1.0]) }
}

/// Самый прямой и самый заломленный угол между рукой и клинком: 0 — клинок продолжает руку, 90 — поперёк.
fn wrist(at: &dyn Fn(f32) -> Hand, length: f32) -> (f32, f32) {
    (0..=40).map(|i| at(length * i as f32 / 40.0)).fold((180.0, 0.0), |(lo, hi), h| {
        let a = angle(h.arm, h.item.dir([0.0, 0.0, -1.0]));
        (a.min(lo), a.max(hi))
    })
}

/// Насколько лезвие ведёт удар в миг попадания: 1 — ровно, 0 — плашмя, −1 — обухом; None — укол.
fn edge(at: &dyn Fn(f32) -> Hand, hit: f32) -> Option<f32> {
    let (a, b, h) = (at(hit - 0.02), at(hit + 0.005), at(hit));
    let tip = |h: &Hand| h.item.apply([0.0, 0.0, -14.0]);
    let (v, way) = (sub(tip(&b), tip(&a)), h.item.dir([0.0, 0.0, -1.0]));
    let across: V = std::array::from_fn(|i| v[i] - way[i] * dot(v, way));
    (len(across) > 0.7 * len(v)).then(|| dot(across, h.item.dir([0.0, 1.0, 0.0])) / len(across))
}

/// Сколько точек клинка в этот миг внутри головы, корпуса или ног. Голова — без шапки, ноги — как стоят.
fn inside(c: &Clip, ready: &Clip, t: f32, long: f32) -> f32 {
    let mut p = [0.0; N];
    clip("idle").unwrap().over(&mut p, 0.0, 1.0);
    ready.over(&mut p, 0.0, 1.0);
    p[GRIP] = 0.0;
    c.over(&mut p, t, 1.0);
    depth(&solve(&p, [0.0; 2], 0.0), 0, long)
}

fn depth(b: &Body, hand: usize, long: f32) -> f32 {
    let calf = |i: usize| b.parts[4 + i].then(&Place::at(0., 6., 0.)).then(&Place::turn([b.bends[2 + i].to_degrees(), 0., 0.]));
    let boxes = [
        (&b.parts[0], [-3.8, -7.8, -3.8], [3.8, -0.2, 3.8]),
        (&b.parts[1], [-3.8, 0.2, -1.8], [3.8, 11.8, 1.8]),
        (&b.parts[4], [-1.8, 0.0, -1.8], [1.8, 6.0, 1.8]),
        (&b.parts[5], [-1.8, 0.0, -1.8], [1.8, 6.0, 1.8]),
        (&calf(0), [-1.8, 0., -1.8], [1.8, 6., 1.8]),
        (&calf(1), [-1.8, 0., -1.8], [1.8, 6., 1.8]),
    ];
    // Отрезок клинка в осях каждой части, без пропусков между пробами.
    let item = b.hands[hand];
    boxes
        .into_iter()
        .map(|(part, lo, hi)| {
            let local = |v: V| -> V { std::array::from_fn(|k| (0..3).map(|r| part.m[r][k] * v[r]).sum()) };
            let a = local(sub(item.t, part.t));
            let v = local(item.dir([0., 0., -1.]));
            let (mut from, mut to) = (2f32, long);
            for i in 0..3 {
                if v[i].abs() < 1e-6 {
                    if a[i] < lo[i] || a[i] > hi[i] {
                        return 0.;
                    }
                } else {
                    let (u, w) = ((lo[i] - a[i]) / v[i], (hi[i] - a[i]) / v[i]);
                    from = from.max(u.min(w));
                    to = to.min(u.max(w));
                }
            }
            (to - from).max(0.)
        })
        .fold(0., f32::max)
}

/// На сколько градусов довернуть вещь вокруг клинка, чтобы лезвие вело удар.
fn roll(at: &dyn Fn(f32) -> Hand, hit: f32) -> f32 {
    let (a, b, h) = (at(hit - 0.02), at(hit + 0.005), at(hit));
    let tip = |h: &Hand| h.item.apply([0.0, 0.0, -14.0]);
    let v = sub(tip(&b), tip(&a));
    (-dot(v, h.item.dir([1.0, 0.0, 0.0]))).atan2(dot(v, h.item.dir([0.0, 1.0, 0.0]))).to_degrees()
}

/// Один закон для всех видов оружия, ступеней умения и обеих камер.
#[test]
fn weapons_are_held_like_a_living_hand_holds_them() {
    let show = std::env::var("LAW").is_ok();
    let mut bad: BTreeMap<String, String> = BTreeMap::new();
    for c in RULES.classes.iter().filter(|c| c.name != "fist") {
        for s in &c.styles {
            let ready = clip(&s.ready).unwrap();
            let guard = if s.guard.is_empty() { &RULES.guards[1].clip } else { &s.guard };
            for name in [&s.ready, &s.carry, guard, if s.shield.is_empty() { &RULES.guards[0].clip } else { &s.shield }] {
                let m = clip(name).unwrap();
                let (a, b) = wrist(&|t| side(m, ready, t), m.length);
                let deep = (0..=20).map(|i| inside(m, ready, m.length * i as f32 / 20.0, c.blade[1])).fold(0.0, f32::max);
                let row = format!("кисть {a:.0}..{b:.0}, в теле {deep}");
                if show {
                    println!("{:7} {name:18} {row}", c.name);
                }
                if a < 30.0 || b > 122.5 || deep > 1.0 {
                    bad.insert(format!("{} {name}", c.name), row);
                }
            }
            let f = &FIRST[s.first.as_str()];
            let (a, b) = wrist(&|t| eye(f, t), f.length);
            if show {
                println!("{:7} из глаз {:18} кисть {a:.0}..{b:.0}", c.name, s.first);
            }
            if a < 45.0 || b > 115.0 {
                bad.insert(format!("{} из глаз {}", c.name, s.first), format!("кисть {a:.0}..{b:.0}"));
            }
            for name in s.moves.iter().flatten().flatten() {
                let m = clip(name).unwrap();
                let hit = m.mark("hit").unwrap();
                let at = |t: f32| side(m, ready, t);
                let deep = (0..=60).map(|i| inside(m, ready, m.length * i as f32 / 60.0, c.blade[1])).fold(0.0, f32::max);
                let cut = edge(&at, hit).filter(|_| !name.contains("thrust") && !["fine_4", "dagger_2"].contains(&name.as_str()));
                let row = format!("лезвие {:.2}, довернуть {:.0}, в теле {deep}", cut.unwrap_or(1.0), roll(&at, hit));
                if show {
                    println!("{:7} {name:18} {row}", c.name);
                    for i in 0..=60 {
                        let t = m.length * i as f32 / 60.0;
                        let d = inside(m, ready, t, c.blade[1]);
                        if d > 0.0 {
                            let h = at(t);
                            println!("    {t:.2} с: {d}, кисть {:.0?}, клинок {:.1?}", h.item.t, h.item.dir([0.0, 0.0, -1.0]));
                        }
                    }
                }
                if cut.is_some_and(|e| e < 0.7) || deep > 1.0 {
                    bad.insert(format!("{} {name}", c.name), row);
                }
                let f = crate::first::action_view(m, &s.first);
                if let Some(e) = edge(&|t| eye(f, t), f.mark("hit").unwrap())
                    && e < 0.7
                    && !name.contains("thrust")
                {
                    bad.insert(format!("{} из глаз {}", c.name, m.first.as_ref().unwrap()), format!("лезвие {e:.2}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn between_moves() {
    let mut bad = BTreeMap::new();
    for class in RULES.classes.iter().filter(|c| c.name != "fist") {
        for s in &class.styles {
            let guard = if s.guard.is_empty() { &RULES.guards[1].clip } else { &s.guard };
            let shield = if s.shield.is_empty() { &RULES.guards[0].clip } else { &s.shield };
            let mut list = vec![s.ready.as_str(), &s.carry, guard, shield];
            list.extend(s.moves.iter().flatten().flatten().map(String::as_str));
            if class.name == "dagger" {
                list.extend(["dagger_pair_left", "dagger_pair_right", "dagger_pair_heavy", "guard_pair"]);
            } else if class.name == "sword" {
                list.extend(["pair_left", "pair_right", "pair_heavy", "guard_pair"]);
            }
            list.sort_unstable();
            list.dedup();
            let at = |c: &Clip, t: f32| {
                let mut p = [0.; N];
                clip("idle").unwrap().over(&mut p, t, 1.);
                clip(&s.ready).unwrap().over(&mut p, t, 1.);
                p[GRIP] = 0.;
                c.over(&mut p, t, 1.);
                p
            };
            for &a in &list {
                let c = clip(a).unwrap();
                let blades = [class.blade[1], if a.contains("pair") { 19. } else { 0. }];
                let test = |p: &[f32; N], look: [f32; 2]| {
                    let b = crate::rig::armed(p, look, 0., blades);
                    depth(&b, 0, blades[0]).max(if blades[1] > 0. { depth(&b, 1, blades[1]) } else { 0. })
                };
                for i in 0..=10 {
                    let phase = i as f32 / 10.;
                    for (air, crouch) in [(true, false), (false, true), (false, false)] {
                        let mut p = crate::draw::moving(s, a, c.length * phase, phase, air, crouch);
                        // Толчок спереди и сбоку.
                        if !air && !crouch {
                            p[0] -= 16.;
                            p[2] += 14.;
                            p[3] += 10.;
                            p[5] += 12.;
                        }
                        let d = test(&p, [0.; 2]);
                        if d > 1. {
                            bad.insert(format!("{} {a} прыжок {air} присед {crouch} {phase}", class.name), d);
                        }
                    }
                }
                for i in 0..=20 {
                    for [yaw, pitch] in [[0., -85.], [0., 85.], [-70., -55.], [70., 55.], [-85., 10.], [85., 10.]] {
                        let mut p = at(c, c.length * i as f32 / 20.);
                        p[1] += yaw;
                        let d = test(&p, [yaw, pitch]);
                        if d > 1. {
                            bad.insert(format!("{} {a} {yaw} {pitch}", class.name), d);
                        }
                    }
                }
                let shown = at(c, c.length);
                for &b in &list {
                    if a.contains("pair") != b.contains("pair") && a != s.ready && b != s.ready {
                        continue;
                    }
                    let new = clip(b).unwrap();
                    let mut melt = Melt::default();
                    melt.start(&shown, &at(new, 0.), new.blend);
                    let mut worst = 0f32;
                    for i in 1..=10 {
                        let p = melt.step(&at(new, new.blend * i as f32 / 10.), new.blend / 10.);
                        worst = worst.max(test(&p, [0.; 2]));
                    }
                    if worst > 1.0 {
                        bad.insert(format!("{} {a} -> {b}", class.name), worst);
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

/// Ближайшая точка к глазу на отрезке a..b.
fn nearest(a: V, b: V) -> f32 {
    let v = sub(b, a);
    let k = (-dot(a, v) / dot(v, v).max(0.0001)).clamp(0., 1.);
    len(std::array::from_fn(|i| a[i] + v[i] * k))
}

#[test]
fn hands_in_view() {
    let mut bad = BTreeMap::new();
    let at = |c: &Clip, t: f32| {
        let mut p = [0.; N];
        FIRST["rest_none"].over(&mut p, 0., 1.);
        if c.add {
            FIRST["rest_sword"].over(&mut p, t, 1.);
            c.add_to(&mut p, t, 1.);
        } else {
            c.over(&mut p, t, 1.);
        }
        p
    };
    let mut check = |name: &str, p: &[f32; N]| {
        let h = hands(p, RULES.eyes_away, true);
        for (f, u) in h.fists.iter().zip(&h.uppers) {
            let [x, y, z] = u.apply([0., 0., UPPER]);
            if f.t[1] >= -17. && z < -0.8 && x.abs() < -z * 1.245 && y > z * 0.7 {
                bad.insert(format!("{name}: конец руки"), z);
            }
            let d = nearest(f.apply([0., 0., -1.6]), u.t).min(nearest(u.t, u.apply([0., 0., UPPER])));
            if d < 3. {
                bad.insert(format!("{name}: глаз"), d);
            }
        }
        if h.fists.iter().all(|f| f.t[1] >= -17.) {
            // Точка на руке, считая от кисти через локоть к плечу.
            let on = |i: usize, z: f32| {
                if z <= FOREARM { h.fists[i].apply([0., 0., z]) } else { h.uppers[i].apply([0., 0., z - FOREARM]) }
            };
            for j in 0..=(FOREARM + UPPER) as i32 {
                let rel = |z| sub(on(1, z), on(0, j as f32));
                let d = nearest(rel(0.), rel(FOREARM)).min(nearest(rel(FOREARM), rel(FOREARM + UPPER)));
                if d < 3.2 * RULES.eyes_arm - 1e-4 {
                    bad.entry(format!("{name}: руки")).and_modify(|v| *v = v.min(d)).or_insert(d);
                }
            }
        }
        for item in [h.item, h.off_item] {
            let d = nearest(item.apply([0., 0., -20.]), item.apply([0., 0., 8.]));
            if d < 3. {
                bad.insert(format!("{name}: вещь"), d);
            }
        }
    };
    for (&name, c) in FIRST.iter().filter(|(_, c)| c.add) {
        for (&base, guard) in FIRST.iter().filter(|(n, _)| n.starts_with("guard_") || n.starts_with("rest_") || **n == "pair_block") {
            for i in 0..=60 {
                let t = c.length * i as f32 / 60.;
                let mut p = at(guard, t);
                c.add_to(&mut p, t, 1.);
                check(&format!("{base} + {name}"), &p);
            }
        }
    }
    for (&name, c) in FIRST.iter() {
        for i in 0..=60 {
            check(name, &at(c, c.length * i as f32 / 60.));
        }
        let from = at(c, c.length);
        for (&next, new) in FIRST.iter() {
            let mut melt = Melt::default();
            melt.eyes(&from, &at(new, 0.), new.blend);
            let pair = format!("{name} -> {next}");
            for i in 1..=8 {
                let t = new.blend * i as f32 / 8.;
                check(&pair, &melt.step(&at(new, t), new.blend / 8.));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Тот же расчёт, что в кадре жителя, разбойника и нежити с цельной рукой.
#[test]
fn the_guard_and_workers_obey_the_same_grip() {
    use crate::gear::{Gear, body};
    for (item, job, attack) in [
        ("common:sword_guard", None, "sword_1"),
        ("common:axe_wood", None, "axe_1"),
        ("common:dagger", None, "dagger_2"),
        ("common:staff_fire", None, "staff_1"),
        ("common:bow_hunter", None, "fist_1"),
        ("", Some("hammer"), "hammer"),
        ("", Some("sweep"), "sweep"),
    ] {
        let gear = Gear::of(item, job);
        assert_ne!(gear, Gear::Empty);
        let length = gear.length(None);
        for elbows in [false, true] {
            if !elbows && job.is_some() {
                continue;
            }
            for name in [gear.stance(false), gear.stance(true), attack] {
                let c = clip(name).unwrap();
                let at = |t: f32, look: [f32; 2]| {
                    let mut p = [0.; N];
                    clip("idle").unwrap().over(&mut p, t, 1.);
                    clip(gear.stance(name != gear.stance(false))).unwrap().over(&mut p, t, 1.);
                    c.over(&mut p, t, 1.);
                    gear.prepare(&mut p);
                    let b = body(p, look, name == gear.stance(false), elbows, length);
                    let arm = b.parts[RIGHT_ARM].then(&Place::turn([b.bends[0].to_degrees(), 0., 0.])).dir([0., 1., 0.]);
                    (Hand { item: b.hands[0], arm }, depth(&b, 0, length))
                };
                for i in 0..=60 {
                    for look in [[0., 0.], [68., 40.], [-68., -40.]] {
                        let (h, d) = at(c.length * i as f32 / 60., look);
                        let a = angle(h.arm, h.item.dir([0., 0., -1.]));
                        assert!(d <= 1. && (13.9..=122.5).contains(&a), "{item} {name} {elbows} {i} {look:?} кисть {a}, в теле {d}");
                    }
                }
                if matches!(name, "sword_1" | "axe_1" | "staff_1")
                    && let Some(e) = edge(&|t| at(t, [0.; 2]).0, c.mark("hit").unwrap())
                {
                    assert!(e >= 0.7, "{item} {name} {elbows} лезвие {e}");
                }
            }
        }
    }
}

#[test]
fn parry_and_recoil_keep_every_grip() {
    let mut bad = Vec::new();
    for class in RULES.classes.iter().filter(|c| c.name != "fist") {
        for style in &class.styles {
            let guard = if style.guard.is_empty() { &RULES.guards[1].clip } else { &style.guard };
            let shield = if style.shield.is_empty() { &RULES.guards[0].clip } else { &style.shield };
            for (base, action) in [
                (guard.as_str(), "parry_weapon"),
                (shield.as_str(), "parry_shield"),
                (&style.ready, "stagger"),
                ("guard_pair", "parry_weapon"),
            ] {
                if base == "guard_pair" && !matches!(class.name.as_str(), "sword" | "dagger") {
                    continue;
                }
                let c = clip(action).unwrap();
                for i in 0..=48 {
                    let t = c.length * i as f32 / 48.;
                    let mut p = [0.; N];
                    clip("idle").unwrap().over(&mut p, t, 1.);
                    clip(&style.ready).unwrap().over(&mut p, t, 1.);
                    clip(base).unwrap().over(&mut p, t, 1.);
                    if c.add {
                        c.add_to(&mut p, t, 1.);
                    } else {
                        c.over(&mut p, t, 1.);
                    }
                    if action == "parry_shield" || base == "guard_pair" {
                        p[GRIP] = 0.;
                    } else if let Some(at) = class.two {
                        (p[GRIP], p[GRIP + 1]) = (1., at);
                    }
                    let lengths = [class.blade[1], if base == "guard_pair" { 19. } else { 0. }];
                    for look in [[0., 0.], [-60., -60.], [60., 60.]] {
                        let b = crate::rig::armed(&p, look, 1., lengths);
                        for (hand, len) in lengths.into_iter().enumerate().filter(|(_, l)| *l > 0.) {
                            let arm = b.parts[RIGHT_ARM + hand].then(&Place::turn([b.bends[hand].to_degrees(), 0., 0.])).dir([0., 1., 0.]);
                            let a = angle(arm, b.hands[hand].dir([0., 0., -1.]));
                            let d = depth(&b, hand, len);
                            if !(13.9..=122.5).contains(&a) || d > 1. {
                                bad.push(format!("{} {base} {action} {hand} t={t} угол {a}, внутри {d} {look:?}", class.name));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Вздрогнуть можно в любой миг отступления. Для кулака берём радиус в две точки
/// и тот же допуск в одну точку, что и у клинка. Расстояние до повёрнутой головы.
#[test]
fn stagger_with_pain_keeps_the_fist_and_weapon_clear() {
    use crate::gear::{Gear, body, flinch};
    let c = clip("stagger").unwrap();
    let mut bad = BTreeMap::<_, f32>::new();
    for gear in (0..RULES.classes.len()).map(Gear::Weapon).chain([Gear::Bow]) {
        let length = gear.length(None);
        for i in 0..=50 {
            let t = c.length * i as f32 / 50.;
            let mut p = [0.; N];
            clip("idle").unwrap().over(&mut p, t, 1.);
            clip(gear.stance(true)).unwrap().over(&mut p, t, 1.);
            c.over(&mut p, t, 1.);
            gear.prepare(&mut p);
            for j in 0..=8 {
                let (s, cos) = (j as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                let mut pose = p;
                flinch(&mut pose, if j == 8 { [0.; 2] } else { [-cos, s] });
                for look in [[0., 0.], [68., 40.], [-68., 40.], [68., -40.], [-68., -40.], [0., 60.], [0., -60.]] {
                    for elbows in [false, true] {
                        let b = body(pose, look, false, elbows, length);
                        let head = b.parts[0].then(&Place::at(0., -4., 0.));
                        let fist = |hand: Place| {
                            let rel = sub(hand.t, head.t);
                            let delta: V = std::array::from_fn(|k| ((0..3).map(|r| head.m[r][k] * rel[r]).sum::<f32>().abs() - 4.).max(0.));
                            2. - len(delta)
                        };
                        for (part, d) in [("клинок", depth(&b, 0, length)), ("кулак", fist(b.hands[0])), ("левая", fist(b.hands[1]))]
                        {
                            if d > 1. {
                                bad.entry(format!("{gear:?} {part}, локти {elbows}, шаг {i}")).and_modify(|v| *v = v.max(d)).or_insert(d);
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Смотрим на окончательный поворот в мире. Малые углы каждого сустава
/// в отдельности не гарантируют, что собранное оружие не кувыркнётся.
fn turn_between(a: Place, b: Place) -> f32 {
    let trace: f32 = a.m.iter().flatten().zip(b.m.iter().flatten()).map(|(x, y)| x * y).sum();
    ((trace - 1.) / 2.).clamp(-1., 1.).acos().to_degrees()
}

#[test]
fn the_blade_never_spins_and_both_hands_stay_on_a_shared_handle() {
    for class in RULES.classes.iter().filter(|c| matches!(c.name.as_str(), "axe" | "sword" | "dagger")) {
        for style in &class.styles {
            let two = class.two.is_some() || style.first == "rest_raw";
            for name in style.moves.iter().flatten().flatten() {
                let movement = clip(name).unwrap();
                let mut last = None;
                let mut rolled = 0.;
                for i in 0..=240 {
                    let t = movement.length * i as f32 / 240.;
                    let mut p = [0.; N];
                    clip("idle").unwrap().over(&mut p, t, 1.);
                    clip(&style.ready).unwrap().over(&mut p, t, 1.);
                    movement.over(&mut p, t, 1.);
                    assert_eq!(p[GRIP], if two { 1. } else { 0. }, "{name}");
                    let [right, left] = crate::rig::armed(&p, [0.; 2], 0., [class.blade[1], 0.]).hands;
                    if two {
                        let want = right.apply([0., 0., p[GRIP + 1]]);
                        assert!(len(sub(left.t, want)) < 0.5, "{name} {t}: кисть соскочила с рукояти");
                    }
                    if let Some(prev) = last {
                        let step = turn_between(right, prev);
                        assert!(step < 11., "{name} {t}: рывок на {step}°");
                        if t >= movement.mark("hit").unwrap() {
                            // Поворот вокруг оси рукояти, без самого взмаха.
                            let sin = dot(right.dir([0., 1., 0.]), prev.dir([1., 0., 0.]));
                            rolled += sin.clamp(-1., 1.).asin().abs().to_degrees();
                        }
                    }
                    last = Some(right);
                }
                assert!(rolled < 120., "{name}: поворот на {rolled}° после попадания");
            }
        }
    }
}

#[test]
fn a_cut_crosses_the_body_and_leads_into_the_backhand() {
    let sword = RULES.classes.iter().find(|c| c.name == "sword").unwrap();
    for style in &sword.styles {
        let series = &style.moves[0][0];
        let cut = clip(&series[0]).unwrap();
        let shown = crate::first::action_view(cut, &style.first);
        let hit = shown.mark("hit").unwrap();
        let before = eye(shown, hit * 0.65);
        let after = eye(shown, hit + (shown.length - hit) * 0.35);
        assert!(before.item.t[0] > 9. && after.item.t[0] < -2.5, "{}: короткая дуга", series[0]);
        if style.first == "rest_raw" {
            continue;
        }
        let back = clip(&series[1]).unwrap();
        let hit = cut.mark("hit").unwrap();
        let sample = |t| {
            let mut p = [0.; N];
            cut.over(&mut p, t, 1.);
            p
        };
        let wind = sample(hit * 0.64);
        let impact = sample(hit);
        let end = sample(hit + (cut.length - hit) * 0.32);
        assert!(wind[1] > 40. && end[1] < -40. && wind[13] > impact[13] + 25., "{}", series[0]);
        let stance = clip(&style.ready).unwrap();
        let next = crate::first::action_view(back, &style.first);
        for (from, to) in [(side(cut, stance, cut.length), side(back, stance, 0.)), (eye(shown, shown.length), eye(next, 0.))] {
            assert!(len(sub(from.item.t, to.item.t)) < 0.1 && turn_between(from.item, to.item) < 1., "{} → {}", series[0], series[1]);
        }
        for n in style.moves.iter().flat_map(|m| m[2..=3].iter().flatten()) {
            let c = crate::first::action_view(clip(n).unwrap(), &style.first);
            let first = eye(c, 0.).item;
            let last = eye(c, c.length).item;
            assert!(len(sub(first.t, last.t)) < 0.1 && turn_between(first, last) < 1., "{n}: повтор начинается с рывка");
        }
    }
}

#[test]
fn first_person_melee_moves_continuously_through_the_crosshair() {
    let mut seen = std::collections::BTreeSet::new();
    for class in RULES.classes.iter().filter(|c| matches!(c.name.as_str(), "axe" | "sword" | "dagger" | "fist")) {
        for style in &class.styles {
            for name in style.moves.iter().flatten().flatten() {
                let body = clip(name).unwrap();
                if !seen.insert((class.name.as_str(), name)) {
                    continue;
                }
                let shown = crate::first::action_view(body, &style.first);
                let at = |t| {
                    let mut p = [0.; N];
                    FIRST["rest_none"].over(&mut p, 0., 1.);
                    FIRST[style.first.as_str()].over(&mut p, t, 1.);
                    shown.over(&mut p, t, 1.);
                    hands(&p, RULES.eyes_away, true)
                };
                let hit = shown.mark("hit").unwrap();
                let h = at(hit);
                let mut last = at(0.);
                for i in 1..=240 {
                    let t = shown.length * i as f32 / 240.;
                    let next = at(t);
                    if class.name == "axe" {
                        // Плоская головка торцом к камере пропадает в движении.
                        // Проверяем её видимую ширину там, где пройдёт лезвие.
                        let head = next.item.apply([0., 0., -11.]);
                        let normal = next.item.dir([1., 0., 0.]);
                        let width = dot(head, normal).abs() / len(head);
                        assert!(width > 0.18, "{name} {t}: топор встал ребром, доля {width}");
                    }
                    for (a, b) in [(next.item, last.item), (next.fists[0], last.fists[0]), (next.fists[1], last.fists[1])] {
                        assert!(turn_between(a, b) < 6., "{} {name} {t}: рывок кисти или оружия, {}°", class.name, turn_between(a, b));
                    }
                    last = next;
                }
                if class.name == "fist" {
                    let mut p = [0.; N];
                    body.over(&mut p, body.mark("hit").unwrap(), 1.);
                    let fists = solve(&p, [0.; 2], 0.).hands;
                    assert_eq!(h.fists[0].t[2] < h.fists[1].t[2], fists[0].t[2] < fists[1].t[2], "{name}: разная рука");
                } else {
                    // Ближайшая к лучу взгляда точка на рабочей части клинка.
                    let [x, y, _] = h.item.t;
                    let [a, b, _] = h.item.dir([0., 0., -1.]);
                    let reach = (-(a * x + b * y) / (a * a + b * b).max(1e-6)).clamp(class.blade[0], class.blade[1]);
                    let miss = (x + a * reach).hypot(y + b * reach);
                    assert!(miss < 1., "{} {name}: промах мимо прицела на {miss}", class.name);
                }
            }
        }
    }
}

/// Ось рукояти не должна прокручиваться в ладони. Измеряем в осях самого кулака,
/// чтобы не считать за прокрутку разворот всего предплечья и сгиб запястья.
#[test]
fn the_forearm_brings_the_sword_round_for_the_return_cut() {
    let sword = RULES.classes.iter().find(|c| c.name == "sword").unwrap();
    let mut bad = Vec::new();
    for style in &sword.styles {
        let series = &style.moves[0][0];
        if series.len() < 2 {
            continue;
        }
        let mut last = None;
        let mut twist = 0.;
        let mut low = 0.;
        let mut lifted = false;
        for (index, name) in series[..2].iter().enumerate() {
            let body = clip(name).unwrap();
            let view = crate::first::action_view(body, &style.first);
            let hit = view.mark("hit").unwrap();
            let at = eye(view, hit).item.t;
            for i in 0..=120 {
                let t = view.length * i as f32 / 120.;
                let mut p = [0.; N];
                FIRST["rest_none"].over(&mut p, 0., 1.);
                view.over(&mut p, t, 1.);
                let h = hands(&p, RULES.eyes_away, true);
                let fist = h.fists[0];
                let axis = |d| [0, 1, 2].map(|j| dot(h.item.dir(d), [fist.m[0][j], fist.m[1][j], fist.m[2][j]]));
                let flat = axis([1., 0., 0.]);
                let edge = axis([0., 1., 0.]);
                if let Some((old_flat, old_edge)) = last {
                    let sin = (dot(flat, old_edge) - dot(edge, old_flat)) * 0.5;
                    twist += sin.clamp(-1., 1.).asin().abs().to_degrees();
                }
                last = Some((flat, edge));
                if index == 0 && t > hit {
                    low = f32::min(low, fist.t[1]);
                } else if index == 1 && t < hit {
                    // Поднять гарду слева на ширину кулака, затем вытянуть руку к цели.
                    lifted |= fist.t[0] < -1. && fist.t[1] - low > 4. && fist.t[2] - at[2] > 4.;
                }
            }
        }
        let back = clip(&series[1]).unwrap();
        let body = |fraction| {
            let mut p = [0.; N];
            back.over(&mut p, back.mark("hit").unwrap() * fraction, 1.);
            p
        };
        let (start, high, hit) = (body(0.), body(0.65), body(1.));
        if !lifted || start[1] > -35. || high[13] < hit[13] + 30. || hit[1] < high[1] + 20. {
            bad.push(format!("{}: плечо и локоть не подготовили обратный удар", series[1]));
        }
        if twist > 65. {
            bad.push(format!("{} и {}: проворот в руке {twist:.1}°", series[0], series[1]));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
