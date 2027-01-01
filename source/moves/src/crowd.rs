//! Люди и звери: походку ведёт сама модель, а мы добавляем жест, удар, выпад и вздрагивание.
use crate::beast::{self, Bones, Puppet};
use crate::clip::{clip, held};
use crate::draw::Order;
use crate::gear::{Gear, Held};
use crate::rig::{self, *};
use crate::watch::{Battle, Swing};
type Pose = rig::Pose;
use mod_api::*;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

static BODIES: LazyLock<Mutex<HashMap<u32, Mover>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Mover {
    hold: Option<&'static str>,
    battle: Battle,
    snout: Option<Snout>,
    dip: f32,
    dip_to: f32,
    held: Option<Held>,
    item: String,
    equipped: Option<i32>,
    seat_lift: Option<f32>,
    husk: bool,
    resident: bool,
    undead: bool,
    act: Option<&'static str>,
    act_from: f32,
    /// Приказ пришёл, время кадра ещё не известно.
    fresh: bool,
    last: f32,
    k: f32,
    flinch: [f32; 2],
    kick: Option<(f32, f32)>,
    shown: Option<Pose>,
    melt: Melt,
    /// Чары по записи: какое движение уже показано.
    casting: Option<(i64, &'static str)>,
    kind: String,
    bones: Option<Arc<Bones>>,
    puppet: Puppet,
    /// Сколько кадров ждём, пока станет известно, что это за существо.
    unknown: u8,
}

/// Жителю или зверю пришла запись о чарах: дальше время замаха берётся из cast.rs.
pub fn casts(who: u32) {
    BODIES.lock().unwrap().entry(who).or_default();
}

pub fn order(who: u32, what: &Order) {
    let mut all = BODIES.lock().unwrap();
    match what {
        Order::Play { clip, .. } => {
            let b = all.entry(who).or_default();
            if *clip == "beast_strike" && b.battle.ready {
                return;
            }
            if *clip == "stagger" {
                b.battle.swing = None;
                b.equipped = None;
            }
            (b.act, b.fresh) = (Some(*clip), true);
        }
        Order::Hold(name) => {
            if name.is_some() || all.contains_key(&who) {
                let b = all.entry(who).or_default();
                b.equipped = None;
                (b.hold, b.fresh) = (*name, b.fresh || b.act.is_none());
            }
        }
        Order::Flinch { yaw, power } => all.entry(who).or_default().kick = Some((*yaw, *power)),
        Order::Bite(_) => {}
    }
}

pub fn forget() {
    BODIES.lock().unwrap().clear();
}

fn place(p: PartPose) -> Place {
    Place { t: [p.x, p.y, p.z], ..Place::turn([p.x_rot, p.y_rot, p.z_rot].map(f32::to_degrees)) }
}

fn part(old: PartPose, p: &Place, k: f32) -> PartPose {
    let a = p.blend_angles([old.x_rot, old.y_rot, old.z_rot], k);
    let near = |x: f32, y: f32| x + (y - x) * k;
    let mut out = old;
    (out.x, out.y, out.z) = (near(old.x, p.t[0]), near(old.y, p.t[1]), near(old.z, p.t[2]));
    (out.x_rot, out.y_rot, out.z_rot) = (a[0], a[1], a[2]);
    out
}

// Укус и удар без оружия приходят одним сигналом. У мертвеца к щиту
// идёт рука, а голова остаётся позади неё. Человек без оружия бьёт кулаком.
fn motion(undead: bool, man: bool, name: &'static str) -> &'static str {
    match name {
        "beast_strike" if undead => "undead_strike",
        "beast_strike" if man => "fist_2",
        _ => name,
    }
}

/// Ноги нежити должны оставаться связаны и между атаками, когда в BODIES
/// вовсе нет записи. Начала бёдер и коленей оставляем на местах модели.
fn zombie_legs(model: &mut FrameModelPoseEdit, pos: f32, speed: f32) {
    let weight = ease((speed - 0.25) / 0.35);
    for (i, (name, knee)) in [("right_leg", "cem#5"), ("left_leg", "cem#7")].into_iter().enumerate() {
        let Some(mut leg) = model.pose_by_name(name) else { continue };
        let joint = model.pose_by_name(knee);
        let angle = pos * 0.6662 + i as f32 * std::f32::consts::PI;
        let [thigh, bend] = crate::legs::undead_step(angle, speed, joint.is_some());
        leg.x_rot += (thigh - leg.x_rot) * weight;
        model.set_pose_by_name(name, leg);
        if let Some(mut shin) = joint {
            shin.x_rot += (bend - shin.x_rot) * weight;
            model.set_pose_by_name(knee, shin);
        }
    }
}

// У ведьмы руки — дочерние части корпуса. Локти запаздывают за шагом плеча.
fn witch_arms(model: &mut FrameModelPoseEdit, age: f32, phase: f32, speed: f32) {
    let mut p = [0.; N];
    clip("witch_idle").unwrap().over(&mut p, age / 20., 1.);
    for (arm, elbow, i, side) in [("cem#4", "cem#5", 10, -1.), ("cem#6", "cem#7", 14, 1.)] {
        let (Some(mut a), Some(mut e)) = (model.pose_by_name(arm), model.pose_by_name(elbow)) else { continue };
        if (a.x - side * 5.).abs() > 0.1 || (e.y - 4.).abs() > 0.1 {
            continue;
        }
        let walk = speed.clamp(0., 1.) * side;
        a.x_rot = p[i].to_radians() + (phase * 0.6662).cos() * walk * 0.4;
        a.y_rot = p[i + 1].to_radians();
        a.z_rot = p[i + 2].to_radians();
        e.x_rot = -p[i + 3].to_radians() + (phase * 0.6662 - 0.6).cos() * walk * 0.14;
        model.set_pose_by_name(arm, a);
        model.set_pose_by_name(elbow, e);
    }
}

pub fn posed(event: &mut LivingModelPosedEvent<'_>) {
    if event.layer.starts_with("minecraft:witch#")
        && let Some(l) = &event.entity.living
        && l.pose == mod_api::Pose::Standing
        && l.death_time == 0.
    {
        witch_arms(event.model, event.entity.age, l.walk_animation_pos, l.walk_animation_speed);
    }
    if event.entity.living.as_ref().is_some_and(|l| l.pose == mod_api::Pose::Swimming) {
        // Гребок утопленника ведёт модель. Замах на суше не должен вернуть ему стоячую позу.
        return;
    }
    if crate::gear::zombie(event.layer.split('#').next().unwrap_or_default())
        && let Some(l) = &event.entity.living
        && l.pose == mod_api::Pose::Standing
        && l.death_time == 0.
        && l.walk_animation_speed > 0.25
    {
        zombie_legs(event.model, l.walk_animation_pos, l.walk_animation_speed);
    }
    let mut all = BODIES.lock().unwrap();
    let id = event.entity.id;
    let Some(b) = all.get_mut(&id) else { return };
    let Some(living) = event.entity.living.as_ref().filter(|_| !event.layer.starts_with("minecraft:player")) else {
        all.remove(&id);
        return;
    };
    // Сон и смерть позирует игра, после пробуждения прежняя вещь всё ещё в руке.
    if living.death_time > 0. || living.pose == mod_api::Pose::Sleeping {
        return;
    }
    let now = event.entity.age / 20.0;
    let dt = (now - b.last).clamp(0.0, 0.1);
    b.last = now;
    if b.kind.is_empty() && b.unknown < 3 {
        // Вид существа приходит чуть позже первого кадра: без него волк махнул бы как человек.
        b.unknown += 1;
        return;
    }
    let staff = b.tool("staff")
        || matches!(b.held.as_ref().map(|h| h.gear), Some(Gear::Weapon(i)) if crate::fight::RULES.classes[i].name == "staff");
    let cast = crate::cast::moment(id, event.entity.partial, staff);
    let casting = cast.map(|m| (m.start, m.clip));
    if casting != b.casting {
        (b.casting, b.fresh) = (casting, true);
    }
    let changed = std::mem::take(&mut b.fresh);
    if changed {
        b.act_from = now;
    }
    if b.act.and_then(clip).is_none_or(|c| now - b.act_from > c.length) {
        b.act = None;
    }
    if let Some((yaw, power)) = b.kick.take() {
        let (s, c) = (yaw - living.body_rot).to_radians().sin_cos();
        b.flinch = [-c * power, s * power];
    } else {
        // До первого кадра у новой фигуры могло пройти много времени.
        // Угасает только уже показанная реакция.
        for f in &mut b.flinch {
            *f *= (-8.0 * dt).exp();
        }
    }
    let undead = b.undead;
    // Человек из набора картинок: своего звериного скелета у него нет, а рука есть.
    let man = b.husk && !undead && b.bones.is_none() && event.model.index("right_arm").is_some();
    let for_body = |name| motion(undead, man, name);
    let swing = b.battle.swing.as_ref().and_then(|s| {
        let name = for_body(s.name);
        Some((name, s.moment_for(name, b.battle.tick, event.entity.partial)?))
    });
    let name = swing.map(|g| g.0).or(cast.map(|m| m.clip)).or(b.act.map(for_body)).or(b.hold.filter(|_| !b.battle.ready));
    if let Some(bones) = b.bones.clone()
        && b.creature(&bones, event, cast, now, dt)
    {
        if b.idle() {
            all.remove(&id);
        }
        return;
    }
    let carried = b.held.as_ref().map_or(Gear::Empty, |h| h.gear);
    let stowed = if b.resident { carried.on_back(b.battle.ready, name) } else { None };
    // Поза свободных рук: не зеркалим жесты лучника, не решаем хват невидимого клинка.
    let gear = if stowed.is_some() { Gear::Empty } else { carried };
    let unarmed = b.battle.beast && b.battle.ready && !man;
    let beast = unarmed && !b.undead;
    b.dip += (b.dip_to - b.dip) * (1. - (-18. * dt).exp());
    let acting = (b.battle.ready && !beast) || carried != Gear::Empty;
    let want = if name.is_some() || acting { 1.0 } else { 0.0 };
    b.k += (want - b.k) * (1.0 - (-9.0 * dt).exp());
    if want == 0.0 && b.k < 0.01 && b.dip < 0.01 && b.flinch[0].abs() + b.flinch[1].abs() < 0.01 {
        // Если оружие временно скрыто вместе с фигурой, имя вещи надо сохранить.
        if (b.item.is_empty() || (!b.husk && Gear::of(&b.item, None) == Gear::Empty)) && !b.battle.ready {
            all.remove(&id);
        }
        return;
    }
    let human = ["head", "body", "right_arm", "left_arm", "right_leg", "left_leg"].map(|n| event.model.index(n));
    let mut pose = [0.0; N];
    if !beast && let Some(c) = clip("idle") {
        c.over(&mut pose, now, 1.0);
    }
    if unarmed && b.undead {
        // Между ударами руки ещё вытянуты. Весь жест загружается ниже.
        if name.is_none()
            && let Some(c) = clip("undead_strike")
        {
            c.over(&mut pose, 0., 1.);
            let reach = (living.walk_animation_pos * 0.6662).cos() * living.walk_animation_speed.min(1.);
            let breath = (now * 2.4).sin();
            pose[1] -= 5. * reach;
            pose[10] -= 7. * reach + 2. * breath;
            pose[14] += 6. * reach + 3. * breath;
            pose[13] += 4. * breath;
            pose[17] -= 3. * breath;
        }
    } else if acting && let Some(c) = clip(gear.stance(b.battle.ready)) {
        c.over(&mut pose, now, 1.);
    }
    if !b.battle.ready && name.is_none() && !unarmed && living.walk_animation_speed > 0.05 {
        // Идущий стражник или лучник живо покачивает корпусом и свободной рукой, а клинок ведёт в такт шагу.
        let phase = (living.walk_animation_pos * 0.6662 / std::f32::consts::TAU).rem_euclid(1.0);
        let step_k = ease((living.walk_animation_speed - 0.05) / 0.45);
        if let Some(w) = clip("walk") {
            let mut walk_pose = pose;
            w.over(&mut walk_pose, phase, 1.0);
            for i in (0..3).chain(14..18) {
                pose[i] += (walk_pose[i] - pose[i]) * step_k;
            }
            if stowed.is_some() || matches!(gear, Gear::Meal | Gear::Thing) {
                let arm_k = step_k
                    * match gear {
                        Gear::Meal => 0.4,
                        Gear::Thing => 0.75,
                        _ => 1.,
                    };
                for i in 10..14 {
                    pose[i] += (walk_pose[i] - pose[i]) * arm_k;
                }
            }
        }
        if matches!(gear, Gear::Weapon(i) if matches!(crate::fight::RULES.classes[i].name.as_str(), "sword" | "dagger"))
            && let Some(wb) = clip("walk_blade")
        {
            let mut blade_pose = pose;
            wb.over(&mut blade_pose, phase, 1.0);
            for i in [10, 11, 12, 13, 26, 27, 28] {
                pose[i] += (blade_pose[i] - pose[i]) * step_k;
            }
        }
    }
    let played = if swing.is_some() || cast.is_some() || b.act.is_some() { name.and_then(clip) } else { name.and_then(held) };
    if let Some(c) = played {
        let t = swing.map(|g| g.1).or(cast.map(|m| m.t)).unwrap_or(if b.act.is_some() { now - b.act_from } else { now });
        // Еда и питьё в расписании длятся дольше, чем у героя.
        // Один и тот же жест кисти повторяем в ритме местного занятия.
        if gear == Gear::Meal
            && matches!(name, Some("eat" | "drink"))
            && c.looped
            && let Some(meal) = name.and_then(clip)
        {
            meal.over(&mut pose, t.rem_euclid(c.length) * meal.length / c.length, 1.);
        } else {
            c.over(&mut pose, t, 1.);
        }
    }
    if gear == Gear::Lantern {
        crate::gear::carry_lantern(&mut pose);
    } else if gear == Gear::Bow {
        // Отражаем до наведения, иначе вместе с руками отразится и цель.
        pose = mirror(&pose);
    } else if name == Some("sit") && gear == Gear::Meal {
        // Сидящий с миской, кружкой или едой держит правую руку чуть выше колена, на уровне стола.
        pose[10] -= 10.0;
        pose[13] += 18.0;
    }
    if let Some(m) = cast.filter(|_| swing.is_none()) {
        strain(&mut pose, now, m.charge);
    }
    gear.prepare(&mut pose);
    if changed && let Some(shown) = b.shown {
        let blend = b.battle.swing.as_ref().map_or_else(
            || cast.map(|m| m.clip).or(b.act.map(for_body)).and_then(clip).or(b.hold.and_then(held)).map_or(0.2, |c| c.blend),
            |s| {
                let left = ((s.hit - b.battle.tick) as f32 - event.entity.partial).max(0.) / 20.;
                clip(for_body(s.name)).map_or(0., |c| c.blend.min(left))
            },
        );
        b.melt.start(&shown, &pose, blend);
    }
    let mut pose = b.melt.step(&pose, dt);
    b.shown = Some(pose);
    let k = if acting || beast { 1. } else { ease(b.k) };

    if !beast && let [Some(head), Some(torso), Some(right), Some(left), Some(right_leg), Some(left_leg)] = human {
        let parts = [head, torso, right, left, right_leg, left_leg];
        let shooting = name == Some("bow_shoot");
        let rest = 1. - ease((pose[AIM] - 0.3) / 0.27);
        let recoil = if shooting { 1. - crate::gear::draw_weight(&pose) } else { 1. };
        crate::gear::flinch(&mut pose, b.flinch.map(|v| v * recoil));
        let look = event.model.pose(head).map_or([0.0; 2], |h| [h.y_rot.to_degrees(), h.x_rot.to_degrees()]);
        let look = if shooting {
            // Отсчёт у модели идёт от поворота корпуса именно этого кадра, а не от головы.
            let aim = b
                .battle
                .swing
                .as_ref()
                .and_then(|s| s.aim)
                .map_or(look, |[yaw, pitch]| [(yaw - living.body_rot + 180.).rem_euclid(360.) - 180., pitch]);
            crate::gear::aim_bow(&mut pose, aim);
            aim
        } else if gear == Gear::Meal && matches!(name, Some("eat" | "drink")) {
            // Во время глотка голова движется вместе с бутылкой.
            [0.; 2]
        } else {
            look
        };
        let walks = living.walk_animation_speed > 0.05 || name.is_none() && !b.battle.ready;
        let length = gear.length(b.held.as_ref().and_then(|h| h.grip));
        let scale = event.model.pose(if gear == Gear::Bow { left } else { right }).map_or(1.0, |old| {
            old.y_scale * living.scale * living.age_scale * if b.husk || event.layer.starts_with("minecraft:husk") { 17. / 16. } else { 1. }
        });
        let ground = if walks {
            0.0
        } else if name == Some("sit")
            && let Some(lift) = b.seat_lift
        {
            crate::gear::seat_ground(lift, scale)
        } else {
            1.0
        };
        // Локти есть у людей и у нежити из набора картинок. У ванильного тела руки цельные.
        let elbows = b.husk || event.model.pose_by_name("cem#7").is_some();
        let body = if gear == Gear::Bow {
            let mut archer = crate::gear::archer(&pose, look, walks, elbows);
            if elbows && undead && !crate::gear::zombie(&b.kind) {
                crate::gear::bone_arms(&mut archer, 1. - recoil);
            }
            archer
        } else if acting {
            crate::gear::body_at(pose, look, ground, elbows, length)
        } else {
            solve(&pose, look, ground)
        };
        if let Some(h) = &mut b.held
            && (event.layer.ends_with("#main") || h.hand.is_none())
            && event.model.pose(if gear == Gear::Bow { left } else { right }).is_some()
        {
            let mut hand = body.hands[usize::from(gear == Gear::Bow)];
            h.stowed = stowed.is_some();
            if let Some(at) = stowed {
                hand = body.parts[TORSO].then(&at);
            } else if gear == Gear::Lantern {
                hand = crate::gear::hanging(hand);
            } else if gear == Gear::Bow {
                hand = crate::gear::lower_bow(hand, rest);
            } else if (gear == Gear::Meal || gear == Gear::Thing && h.grip.is_some_and(|g| g.upright()))
                && !matches!(name, Some("eat" | "drink"))
            {
                hand = Place { t: hand.t, ..Place::turn([0., -55., 180.]) };
            }
            if !walks && body.lie != Place::ONE {
                hand = body.root().then(&hand);
            } else if !walks {
                hand.t = std::array::from_fn(|i| hand.t[i] + body.shift[i]);
            }
            h.hand = Some((hand, scale));
        }
        // Вздрогнуть можно и без жеста: тогда поза берётся слабее.
        let k = k.max((b.flinch[0].abs() + b.flinch[1].abs()).min(1.0) * 0.6);
        for (i, at) in parts.into_iter().enumerate() {
            let Some(old) = event.model.pose(at) else { continue };
            if walks && i >= RIGHT_LEG {
                continue;
            }
            let mut p = body.parts[i];
            if !walks && body.lie != Place::ONE {
                p = body.root().then(&p);
            } else if !walks {
                p.t = [p.t[0] + body.shift[0], p.t[1] + body.shift[1], p.t[2] + body.shift[2]];
            }
            // Рост задан самой моделью: части уменьшены и опущены к ступням, жест повторяет это.
            let s = old.y_scale;
            p.t = [p.t[0] * s, 24.0 - (24.0 - p.t[1]) * s, p.t[2] * s];
            event.model.set_pose(at, part(old, &p, k));
        }
        // Локти и колени у фигур из набора картинок — дочерние части с такими именами.
        for (joint, (name, bend)) in ["cem#1", "cem#3", "cem#5", "cem#7"].into_iter().zip(body.bends).enumerate() {
            if walks && joint >= 2 {
                continue;
            }
            if elbows && let Some(mut old) = event.model.pose_by_name(name) {
                old.x_rot += (bend - old.x_rot) * k;
                event.model.set_pose_by_name(name, old);
            }
        }
        return;
    }
    if b.dip > 0.01
        && let Some(mut head) = event.model.pose_by_name("cem#3")
    {
        lower_head(&mut head, b.dip);
        event.model.set_pose_by_name("cem#3", head);
    }
    if name == Some("beast_strike")
        && let Some(snout) = b.snout
    {
        snout.bite(event.model, &mut pose);
    }
    // Зверь любого склада: всё тело разом подаётся вперёд, голова — сильнее.
    lunge(event.model, &pose, k, b.flinch, beast);
}

/// Доля людского размаха, которую берёт на себя удар полегче и потяжелее.
const FORCE: [f32; 3] = [0.85, 1., 1.15];

impl Mover {
    fn tool(&self, name: &str) -> bool {
        self.bones.as_ref().is_some_and(|b| b.tool().is_some_and(|i| b.list[i].name == name))
    }

    /// Ни дела, ни вещи, ни следа от прошлого движения: фигуру снова целиком ведёт игра.
    fn idle(&self) -> bool {
        !self.battle.ready
            && self.act.is_none()
            && self.hold.is_none()
            && self.casting.is_none()
            && self.item.is_empty()
            && !self.puppet.busy()
            && self.flinch[0].abs() + self.flinch[1].abs() < 0.01
    }

    /// Зверь со своим скелетом. `false` — своего движения для удара нет, пусть идёт прежний общий выпад.
    fn creature(
        &mut self,
        bones: &Bones,
        event: &mut LivingModelPosedEvent<'_>,
        cast: Option<crate::cast::Moment>,
        now: f32,
        dt: f32,
    ) -> bool {
        let find = |what: &str| beast::find(&self.kind, bones.kin, what);
        let two = bones.kin == "two";
        let strike = |heft: u8| {
            // Без вылепленного оружия, или когда оно спрятано за вещью, бьют голой лапой.
            let bare = (two && (bones.tool().is_none() || self.held.is_some())).then(|| find("bare")).flatten();
            bare.or_else(|| find(&format!("strike_{heft}"))).or_else(|| find("strike"))
        };
        let (tick, partial) = (self.battle.tick, event.entity.partial);
        let walks = event.entity.living.as_ref().is_some_and(|l| l.walk_animation_speed > 0.05);
        let look = {
            let at = bones.find("head").and_then(|i| event.model.pose_by_name(&format!("cem#{i}")));
            let rest = bones.find("head").map_or([0.; 3], |i| bones.list[i].turn);
            at.map_or([0.; 2], |h| [h.y_rot.to_degrees() - rest[1], h.x_rot.to_degrees() - rest[0]])
        };
        let bow = self.held.as_ref().filter(|h| h.gear == Gear::Bow).and_then(|_| {
            let shot = self.battle.swing.as_ref().filter(|s| s.name == "bow_shoot");
            let body_yaw = event.entity.living.as_ref().map_or(0., |l| l.body_rot);
            let aim = shot.and_then(|s| s.aim).map_or(look, |[yaw, pitch]| [(yaw - body_yaw + 180.).rem_euclid(360.) - 180., pitch]);
            crate::gear::ShortBow::new(bones, aim, shot.and_then(|s| s.moment(tick, partial)))
        });
        let human = |c: &crate::clip::Clip, name: &'static str, t: f32, charge: f32| {
            let mut pose = [0.; N];
            if let Some(idle) = clip("idle") {
                idle.over(&mut pose, now, 1.);
            }
            c.over(&mut pose, t, 1.);
            strain(&mut pose, now, charge);
            let body = if let Some(bow) = bow.as_ref().filter(|_| name == "bow_shoot") {
                bow.shooting(pose, walks)
            } else {
                crate::gear::body(pose, look, walks, bones.find("fore_r").is_some(), 0.)
            };
            beast::Act::Human { name, body, walks }
        };
        let mut start = 0;
        let mut act = None;
        if let Some(s) = &self.battle.swing {
            start = s.start;
            let own = match s.name {
                "beast_strike" if self.snout.is_some() => return self.wake(event),
                "beast_strike" => strike(s.heft),
                "throw" => find("throw").or_else(|| (!two).then(|| strike(s.heft)).flatten()),
                _ => None,
            };
            act = if let Some((name, of)) = own {
                beast::moment(&of.clip, s.start, s.hit, (tick - s.start) as f32 + partial).map(|t| beast::Act::Move {
                    name,
                    of,
                    t,
                    force: FORCE[usize::from(s.heft.min(2))],
                })
            } else if two && s.name != "beast_strike" {
                clip(s.name).zip(s.moment(tick, partial)).map(|(c, t)| human(c, s.name, t, 0.))
            } else {
                return self.wake(event);
            };
        } else if let Some(m) = cast {
            start = m.start;
            if two {
                act = clip(m.clip).map(|c| human(c, m.clip, m.t, m.charge));
            } else if let Some((name, of)) = find("cast").or_else(|| strike(1)) {
                // У зверя без рук чары — тот же замах всем телом; время у него то же, что у людей.
                let c = clip(m.clip);
                let k = c.map_or(0., |c| m.t / c.length);
                act = Some(beast::Act::Move { name, of, t: k * of.clip.length, force: 1. });
            }
        } else if let Some(a) = self.act {
            start = (self.act_from * 20.) as i64;
            let t = now - self.act_from;
            let own = if a == "beast_strike" { strike(1).filter(|_| self.snout.is_none()) } else { find(a) };
            act = match own {
                Some((name, of)) => (t < of.clip.length).then_some(beast::Act::Move { name, of, t, force: 1. }),
                None if a == "beast_strike" => return self.wake(event),
                None => clip(a).filter(|_| two).map(|c| human(c, a, t, 0.)),
            };
        } else if let Some(h) = self.hold.filter(|_| !self.battle.ready) {
            act = match find(h) {
                Some((name, of)) => Some(beast::Act::Move { name, of, t: now, force: 1. }),
                None => held(h).filter(|_| two).map(|c| human(c, h, now, 0.)),
            };
        }
        self.fresh = false;
        self.puppet.show(bones, event.model, act, start, dt, self.held.is_some());
        if let Some(h) = &mut self.held {
            let scale = event.entity.living.as_ref().map_or(1., |l| l.scale * l.age_scale);
            h.size = bow.as_ref().map_or_else(|| (bones.size * 1.2).clamp(0.6, 1.2), |b| b.size);
            h.hand = self.puppet.hand(bones).map(|p| (bow.as_ref().map_or_else(|| beast::grip(p), |b| b.grip(p)), scale));
        }
        if self.flinch[0].abs() + self.flinch[1].abs() > 0.01 {
            shove(event.model, self.flinch);
        }
        true
    }

    /// Общий выпад начинается с того, что показывает игра.
    fn wake(&mut self, _: &mut LivingModelPosedEvent<'_>) -> bool {
        self.puppet = Puppet::default();
        false
    }
}

/// Попадание толкает всю фигуру: у наших зверей она висит на второй кости.
fn shove(model: &mut FrameModelPoseEdit, flinch: [f32; 2]) {
    if let Some(mut all) = model.pose_by_name("cem#1") {
        all.x += flinch[1];
        all.z -= flinch[0];
        all.x_rot += (flinch[0] * 9.).to_radians();
        all.z_rot += (flinch[1] * 9.).to_radians();
        model.set_pose_by_name("cem#1", all);
    }
}

#[derive(Clone, Copy)]
enum Snout {
    Wolf,
    Rat,
}

/// На спуске нос вытянутой вперёд морды проходит над головой героя.
/// Подбираем шею и тянемся вниз только вплотную, к реальной цели замаха.
fn downhill(at: [f64; 3], target: [f64; 3]) -> f32 {
    let gap = (at[0] - target[0]).hypot(at[2] - target[2]);
    let drop = (at[1] - target[1] - 0.5).clamp(0., 1.);
    let k = drop * ((2.35 - gap) / 0.85).clamp(0., 1.);
    (k * k * (3. - 2. * k)) as f32
}

fn lower_head(head: &mut PartPose, k: f32) {
    head.y += 2.4 * k;
    head.z += 2.4 * k;
    head.x_rot += (38f32.to_radians() - head.x_rot) * k;
}

impl Snout {
    fn of(kind: &str) -> Option<Self> {
        match kind {
            "common:grey_wolf" | "common:tracker_wolf" => Some(Self::Wolf),
            "common:grey_rat" | "common:fog_rat" => Some(Self::Rat),
            _ => None,
        }
    }

    // Кости в tools/look/beasts.py: корень, вся фигура, туловище, голова.
    // У волка следом челюсть, у крысы на том же месте уже хвост.
    fn bite(self, model: &mut FrameModelPoseEdit, pose: &mut Pose) {
        let Some(mut head) = model.pose_by_name("cem#3") else { return };
        // Морда волка уже на 19–20 точек впереди центра. Для броска он
        // подбирается перед ударом и распрямляется, не ныряя за спину героя.
        let wolf = matches!(self, Self::Wolf);
        pose[0] *= 0.25;
        if pose[8] < 0. {
            pose[8] *= if wolf { 0.12 } else { 0.5 };
        }
        head.x_rot -= (pose[3] * 0.25).to_radians();
        head.z_rot += (pose[5] * 0.4).to_radians();
        model.set_pose_by_name("cem#3", head);
        if wolf && let Some(mut jaw) = model.pose_by_name("cem#4") {
            // Отрицательный наклон головы в beast_strike — подготовка, максимум — укус.
            let open = (-pose[3] / 16.).clamp(0., 1.);
            let close = (pose[3] / 22.).clamp(0., 1.);
            jaw.x_rot = jaw.x_rot * (1. - close) + open * 0.53;
            model.set_pose_by_name("cem#4", jaw);
        }
    }
}

fn lunge(model: &mut FrameModelPoseEdit, pose: &Pose, k: f32, flinch: [f32; 2], beast: bool) {
    let (lean, side) = (pose[0] * k + flinch[0] * 9.0, flinch[1] * 9.0);
    // В осях зверя +z назад. Удар сзади посылает его вперёд, сбоку — в сторону.
    let step = pose[8] * k * if beast && pose[8] > 0. { 2. } else { 1. };
    let whole = Place::at(pose[6] * k + flinch[1], pose[7] * k, step - flinch[0]).then(&Place::about([lean, 0.0, side], [0.0, 24.0, 0.0]));
    for i in 0..model.len() {
        let (Some(name), Some(old)) = (model.name(i), model.pose(i)) else { continue };
        let head = name == "head";
        if !(head || TOP.iter().any(|t| name.starts_with(t))) {
            continue;
        }
        let mut p = whole.then(&place(old));
        if head {
            p = Place { t: p.t, ..Place::turn([pose[3] * k, 0.0, pose[5] * k]).then(&Place { t: [0.0; 3], ..p }) };
        }
        model.set_pose(i, part(old, &p, 1.0));
    }
}

/// Части, которые в моделях зверей висят прямо на корне.
const TOP: &[&str] = &[
    "body",
    "upper_body",
    "tail",
    "mane",
    "segment",
    "layer",
    "right_",
    "left_",
    "neck",
    "abdomen",
    "bone",
    "cube",
    "inside_cube",
    "mouth",
];

#[test]
fn the_elbow_turns_two_degrees_across_the_seam() {
    let old = PartPose::offset_and_rotation(0., 0., 0., 0., 179f32.to_radians(), 0.);
    let p = part(old, &Place::turn([0., -179., 0.]), 0.5);
    assert!(place(p).dir([0., 0., 1.])[2] < -0.999);
}

pub fn forget_one(id: u32) {
    BODIES.lock().unwrap().remove(&id);
}

/// У мелкого зверя имя под прицелом ложится поперёк самого броска.
/// После последнего укуса даём прочитать имя, как и при подходе.
pub fn hide_name(id: u32, kind: &str) -> bool {
    // У поднятого щита важнее видеть глаза зверя ещё до начала замаха.
    if Snout::of(kind).is_some() && crate::client::CLIENT.lock().unwrap().fighting() {
        return true;
    }
    BODIES.lock().unwrap().get(&id).is_some_and(|b| b.battle.ready && b.battle.beast)
}

#[cfg(test)]
pub fn has(id: u32) -> bool {
    BODIES.lock().unwrap().contains_key(&id)
}

/// Одна запись игрока содержит всю наблюдаемую драку, повторных запусков по числу зрителей нет.
pub fn battle(now: i64, rows: Vec<Swing>) {
    let mut list = BODIES.lock().unwrap();
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let id = row.npc;
        if !seen.insert(id) {
            continue;
        }
        let b = list.entry(id).or_default();
        if b.battle.update(now, Some(row)) {
            b.fresh = true;
            b.act = None;
            b.equipped = None;
        }
    }
    for (id, b) in list.iter_mut() {
        if b.battle.ready && !seen.contains(id) && b.battle.update(now, None) {
            b.fresh = true;
            b.equipped = None;
        }
    }
}

pub fn equip(id: u32, item: String) {
    let mut list = BODIES.lock().unwrap();
    // При входе в мир вещь приходит раньше занятия: сохраняем любой непустой предмет.
    if !list.contains_key(&id) && item.is_empty() {
        return;
    }
    let b = list.entry(id).or_default();
    if b.item != item {
        b.item = item;
        b.equipped = None;
    }
}

/// На пустом месте и у мирного жителя без жеста нет ни чтения мира, ни расчёта тела.
pub fn worn(host: &dyn ClientHost, event: &mut RenderWornEquipmentEvent<'_>) {
    let e = event.entity;
    let mut list = BODIES.lock().unwrap();
    let Some(b) = list.get_mut(&e.id) else { return };
    let tick = e.age as i32;
    if b.equipped != Some(tick) {
        b.equipped = Some(tick);
        b.husk = e.kind.starts_with("common:");
        if b.kind != e.kind {
            b.kind = e.kind.to_string();
            b.resident = b.husk && host.entity_type_in_tag(e.kind, "common:people");
            b.bones = beast::of(e.kind);
        }
        b.undead = crate::gear::undead(e.kind);
        b.snout = Snout::of(e.kind);
        b.dip_to = 0.;
        if matches!(b.snout, Some(Snout::Wolf))
            && b.battle.ready
            && let Some(target) = b.battle.target
            && let Some(at) = host.entity(e.id).and_then(|e| e.position(host))
            && let Some(there) = host.entity(target).and_then(|e| e.position(host))
        {
            b.dip_to = downhill(at, there);
        }
        let job = b.hold.filter(|_| !b.battle.ready && b.husk);
        b.seat_lift = (job == Some("sit")).then(|| host.entity(e.id).and_then(|entity| crate::gear::seat_lift(host, entity))).flatten();
        let name = b.battle.swing.as_ref().map_or(b.item.as_str(), |s| s.item.as_str());
        let meal;
        let name = if name.is_empty() && (b.husk || matches!(job, Some("eat" | "drink"))) {
            let stack = host.entity(e.id).and_then(|entity| host.living(entity)).and_then(|living| living.hand_item(host, Hand::Main));
            meal = crate::server::item_id(host, stack);
            &meal
        } else {
            name
        };
        // Брошенная вещь видна в руке до срыва.
        let throws = b.battle.swing.as_ref().is_some_and(|s| s.name == "throw");
        let flown = throws && b.battle.swing.as_ref().is_some_and(|s| b.battle.tick >= s.hit);
        let paw = b.bones.as_ref().is_some_and(|b| b.kin == "two");
        let gear = match Gear::of(name, job) {
            _ if flown => Gear::Empty,
            Gear::Empty if !name.is_empty() && (throws || paw || b.husk) => Gear::Thing,
            gear => gear,
        };
        let old = b.held.as_ref().map_or(Gear::Empty, |h| h.gear);
        b.held = None;
        if gear == Gear::Empty || e.death_time > 0 || e.kind == "minecraft:villager" {
            return;
        }
        let Some(entity) = host.entity(e.id) else { return };
        if entity.is_invisible(host) == Some(true)
            || entity.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping") || p.eq_ignore_ascii_case("swimming"))
        {
            return;
        }
        let stack = if matches!(gear, Gear::Weapon(_) | Gear::Bow | Gear::Lantern | Gear::Meal | Gear::Thing) {
            let Some(key) = Identifier::parse(name).ok().and_then(|i| host.item_key(&i)) else { return };
            let mut item = ItemStack::of(key);
            if gear == Gear::Bow
                && let Some(model) = crate::draw::bow_model(name, &e.kind, b.battle.swing.as_ref().and_then(|s| s.pull(b.battle.tick)))
            {
                crate::gear::set_model(&mut item, &model);
            }
            Some(item)
        } else {
            None
        };
        if old != gear {
            b.fresh = true;
        }
        let mut held = Held::new(gear, name, stack);
        if gear == Gear::Thing
            && !crate::fight::any(&crate::fight::RULES.flat, name)
            && held.stack.as_ref().is_some_and(|s| host.item_block(s.item()).is_some())
            && let Some(grip) = held.grip
        {
            held.grip = Some(grip.with_thickness(1.0));
        }
        b.held = Some(held);
    }
    if b.held.is_some() {
        event.equipment.hide(EquipmentRenderSlot::MainHand, EquipmentRenderPart::Base);
    }
}

pub fn weapon(event: &mut RenderLivingPostEvent<'_>) {
    let list = BODIES.lock().unwrap();
    if let Some(h) = list.get(&event.entity.id).and_then(|b| b.held.as_ref()) {
        h.draw(event.draw);
    }
}

#[test]
fn the_bite_after_damage_never_starts_a_second_swing() {
    for name in ["beast_strike", "sword_1"] {
        let npc = 172234;
        let row = Swing { heft: 1, released: false, aim: None, npc, target: Some(2), start: 100, hit: 108, item: String::new(), name };
        battle(100, vec![row.clone(), row.clone()]);
        battle(106, vec![row]);
        battle(108, vec![]);
        assert_eq!(hide_name(npc, "common:grey_wolf"), name == "beast_strike");
        order(npc, &Order::Play { clip: "beast_strike", speed: 1. });
        {
            let all = BODIES.lock().unwrap();
            let b = &all[&npc];
            assert_eq!(b.battle.swing.as_ref().unwrap().name, name);
            assert!(b.act.is_none());
        }
        battle(125, vec![]);
        assert!(!hide_name(npc, "common:grey_wolf"));
        forget_one(npc);
    }
}

#[test]
fn the_beast_moves_the_root_once_including_a_custom_model() {
    let c = clip("beast_strike").unwrap();
    let swing =
        Swing { heft: 1, released: false, aim: None, npc: 1, target: None, start: 32, hit: 40, name: "beast_strike", item: String::new() };
    for part in ["body", "segment0", "neck", "right_arm", "cube"] {
        let old = PartPose::offset_and_rotation(0., 24., 0., 0., 0., 0.);
        let at = |tick| {
            let mut model = FrameModelPoseEdit::new(vec![(part.into(), old, old), ("cem#1".into(), old, old)]);
            let mut pose = [0.; N];
            c.over(&mut pose, swing.moment(tick, 0.).unwrap(), 1.);
            lunge(&mut model, &pose, 1., [0.; 2], true);
            assert_eq!(model.pose(1).unwrap().z, 0.);
            model.pose(0).unwrap().z
        };
        assert!(at(35) > 3.6 && at(40) < -4.9);
    }
}

#[test]
fn a_beast_recoils_away_from_a_hit_on_each_flank_and_from_behind() {
    let at = |kick| {
        let root = PartPose::offset_and_rotation(0., 24., 0., 0., 0., 0.);
        let mut model = FrameModelPoseEdit::new(vec![("body".into(), root, root)]);
        lunge(&mut model, &[0.; N], 0., kick, false);
        model.pose(0).unwrap()
    };
    assert!(at([-1., 0.]).z > 0.);
    assert!(at([1., 0.]).z < 0.);
    assert!(at([0., 1.]).x > 0.);
    assert!(at([0., -1.]).x < 0.);
}

#[test]
fn an_unarmed_dead_man_reaches_the_shield_with_his_hand_and_keeps_his_face_back() {
    let s = Swing {
        heft: 1,
        released: false,
        aim: None,
        npc: 1,
        target: Some(2),
        start: 32,
        hit: 40,
        name: "beast_strike",
        item: String::new(),
    };
    let name = motion(crate::gear::undead("minecraft:zombie"), false, s.name);
    assert_eq!(name, "undead_strike");
    assert_eq!(motion(crate::gear::undead("common:grey_wolf"), false, s.name), "beast_strike");
    assert_eq!(motion(true, false, "sword_1"), "sword_1");
    // Живой человек без оружия не бросается головой вперёд.
    assert_eq!((motion(false, true, s.name), motion(false, true, "sword_1")), ("fist_2", "sword_1"));
    let c = clip(name).unwrap();
    assert_eq!(s.moment_for(name, s.hit, 0.), c.mark("hit"));
    let hand = |t| {
        let mut pose = [0.; N];
        c.over(&mut pose, t, 1.);
        let body = crate::gear::body(pose, [0.; 2], false, false, 0.);
        let head = body.root().then(&body.parts[HEAD]);
        let arm = body.root().then(&body.parts[RIGHT_ARM]);
        for y in [-8., 0.] {
            assert!(head.apply([0., y, -4.])[2] > -8., "лицо на шаге {t}");
        }
        arm.apply([0., 10., 0.])
    };
    for frame in 0..=48 {
        hand(c.length * frame as f32 / 48.);
    }
    let back = hand(s.moment_for(name, 37, 0.).unwrap());
    let hit = hand(c.mark("hit").unwrap());
    assert!(back[1] + 5. < hit[1] && hit[2] < -12. && hit[2] < back[2] - 4., "{back:?} {hit:?}");
    assert_eq!(hand(0.), hand(c.length));
}

#[test]
fn a_wolf_above_the_target_bends_its_neck_only_in_reach() {
    let hero = [0.; 3];
    assert_eq!(downhill([1.3, 0., 0.], hero), 0.);
    assert_eq!(downhill([0., -1.5, 1.3], hero), 0.);
    assert_eq!(downhill([0., 1.5, 3.], hero), 0.);
    let mut head = PartPose::offset_and_rotation(0., -4., -8., -30f32.to_radians(), 0., 0.);
    let k = downhill([1.3, 1.5, 0.], hero);
    lower_head(&mut head, k);
    // У серого волка от шеи до носа 11,1 точки. На ступени высотой
    // полтора блока нос должен попасть на высоту щита, перед глазами.
    let (sin, cos) = head.x_rot.sin_cos();
    let y = 1.5 + (10. - head.y - 11.1 * sin) / 16.;
    let gap = 1.3 - (11.1 * cos - head.z) / 16.;
    assert!((1.45..1.9).contains(&y) && (0.25..0.65).contains(&gap), "{y} {gap}");
}

#[test]
fn the_wolf_closes_its_jaws_at_impact_and_the_rat_keeps_its_tail() {
    let c = clip("beast_strike").unwrap();
    let pose_at = |kind: Snout, t| {
        let head = PartPose::offset_and_rotation(0., -4., -8., -30f32.to_radians(), 0., 0.);
        let jaw = PartPose::offset_and_rotation(0., 1.8, -6., 0.19, 0., 0.);
        let mut model = FrameModelPoseEdit::new(vec![("cem#3".into(), head, head), ("cem#4".into(), jaw, jaw)]);
        let mut p = [0.; N];
        c.over(&mut p, t, 1.);
        kind.bite(&mut model, &mut p);
        let head = model.pose(0).unwrap().x_rot.to_degrees() + p[0];
        assert!((-35. ..=-25.).contains(&head));
        (p[8], model.pose(1).unwrap().x_rot)
    };
    let hit = c.mark("hit").unwrap();
    let (back, open) = pose_at(Snout::Wolf, 0.06);
    let (forward, closed) = pose_at(Snout::Wolf, hit);
    assert!(back > 1. && (-1. ..0.).contains(&forward));
    assert!(open > 0.6 && closed < 0.01);
    assert_eq!(pose_at(Snout::Rat, hit).1, 0.19);
    assert_eq!(pose_at(Snout::Wolf, c.length).1, 0.19);
}

#[cfg(test)]
fn hopper() -> Bones {
    let bone = |id: &str, y: f32, kids: serde_json::Value| serde_json::json!({"id": id, "translate": [0, y, 0], "boxes": [{"coordinates": [-2, 0, -2, 4, 4, 4]}], "submodels": kids});
    let body = bone("body", -10., serde_json::json!([bone("head", 0., serde_json::json!([]))]));
    let all = bone("all", 0., serde_json::json!([body, bone("leg_fr", -6., serde_json::json!([]))]));
    Bones::read(&serde_json::json!({"texture": "hopper.png", "models": [{"id": "carrier", "submodels": [all]}]}).to_string()).unwrap().1
}

/// Движение вливается в живую позу и отпускает её без рывка, а лишних костей не трогает.
#[test]
fn a_beast_glides_into_a_movement_and_back_to_its_own_life() {
    let bones = hopper();
    let mut puppet = Puppet::default();
    let live = |i: usize| {
        let mut p = bones.rest()[i];
        p.x_rot += if i == 4 { 0.7 } else { 0.3 };
        p
    };
    let mut last: Option<Vec<f32>> = None;
    for frame in 0..180 {
        let mut model = FrameModelPoseEdit::new((0..bones.list.len()).map(|i| (format!("cem#{i}"), live(i), live(i))).collect());
        let t = frame as f32 / 60.;
        let of = &beast::BEAST["four_sniff"];
        let act = (0.5..2.).contains(&t).then_some(beast::Act::Move { name: "four_sniff", of, t, force: 1. });
        puppet.show(&bones, &mut model, act, 0, 1. / 60., false);
        let turn: Vec<f32> = (0..bones.list.len()).map(|i| model.pose(i).unwrap().x_rot).collect();
        if let Some(l) = &last {
            assert!(turn.iter().zip(l).all(|(a, b)| (a - b).abs() < 0.12), "рывок в кадре {frame}");
        }
        if !(30..150).contains(&frame) {
            assert!(turn.iter().enumerate().all(|(i, x)| (x - live(i).x_rot).abs() < 1e-3), "{frame}: поза не отпущена");
            assert!(!puppet.busy(), "{frame}");
        }
        last = Some(turn);
    }
}

/// Модель другого набора может назвать кости иначе: ничего не ломается и не двигается.
#[test]
fn a_foreign_model_is_left_alone() {
    let bones = hopper();
    let old = PartPose::offset_and_rotation(1., 2., 3., 0.4, 0., 0.);
    let mut model = FrameModelPoseEdit::new(vec![("body".into(), old, old)]);
    let of = &beast::BEAST["four_strike"];
    Puppet::default().show(&bones, &mut model, Some(beast::Act::Move { name: "four_strike", of, t: 0.3, force: 1. }), 0, 0.02, true);
    let p = model.pose(0).unwrap();
    assert_eq!((p.x, p.y, p.z, p.x_rot), (1., 2., 3., 0.4));
}

#[test]
fn fast_zombies_keep_both_shins_below_the_knees() {
    let old = PartPose::offset_and_rotation(-1.9, 12., 0., 1.4, 0., 0.);
    let knee = PartPose::offset_and_rotation(0., 6., 0., 0.95, 0., 0.);
    for joint in [false, true] {
        let mut parts = vec![("right_leg".into(), old, old)];
        if joint {
            parts.push(("cem#5".into(), knee, knee));
        }
        let mut model = FrameModelPoseEdit::new(parts);
        for i in 0..100 {
            zombie_legs(&mut model, i as f32 * 0.1, 1.5);
            let thigh = model.pose_by_name("right_leg").unwrap();
            let bend = model.pose_by_name("cem#5").map_or(0., |p| p.x_rot);
            assert_eq!([thigh.x, thigh.y, thigh.z], [-1.9, 12., 0.]);
            assert!(bend >= 0. && (thigh.x_rot + bend).abs() < 1.3);
        }
    }
}

#[test]
fn equip_keeps_non_weapon_props_for_residents() {
    let empty_id = 918273;
    let stick_id = 918274;
    let bowl_id = 918275;
    equip(empty_id, String::new());
    assert!(!has(empty_id));
    equip(stick_id, "minecraft:stick".into());
    equip(bowl_id, "minecraft:bowl".into());
    assert!(has(stick_id) && has(bowl_id));
    {
        let list = BODIES.lock().unwrap();
        assert_eq!(list[&stick_id].item, "minecraft:stick");
        assert_eq!(list[&bowl_id].item, "minecraft:bowl");
    }
    forget_one(stick_id);
    forget_one(bowl_id);
}
