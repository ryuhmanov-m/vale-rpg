//! В начале удара наземный противник переносит вес на опорную ногу.
//! Пока идёт замах, цель может выйти из дуги. После удара есть время ответить.
use super::*;
use strike::Blow;

const PLANT: &str = "saga:plant";
const SPEED: &str = "minecraft:movement_speed";

#[derive(Clone, Copy)]
pub(super) struct Stance {
    /// Луч от замахнувшегося к герою, в плоскости земли.
    forward: [f64; 2],
    rest: f64,
    /// Тангенс половины дуги удара (у змеи узкий бросок ±30°, у тролля широкий размах ±68°).
    arc_tan: f64,
}

fn on_foot(host: &dyn ServerHost, e: EntityRef) -> bool {
    e.is_passenger(host) == Some(false) && e.is_in_water(host) == Some(false) && e.is_in_lava(host) == Some(false)
}

/// На ступеньке замах может начаться между отрывом лап и приземлением.
/// В этот момент гасим только набег. Вертикальная скорость остаётся у игры.
fn descending(height: f64, vertical: f64, floor: impl FnOnce() -> bool) -> bool {
    height > 0. && vertical <= 0. && floor()
}

// Длина шага за такт, вынос пасти/лапы/оружия за край тела и половина дуги в градусах.
fn lunge(kind: &str) -> (f64, f64, f64) {
    match kind {
        "common:grey_rat" => (0.28, 0.85, 35.0),
        "common:fog_rat" => (0.30, 0.95, 38.0),
        "common:burial_beetle" => (0.22, 0.85, 35.0),
        "common:forest_snake" => (0.36, 1.15, 30.0),
        "common:cave_spider" => (0.33, 1.05, 38.0),
        "common:forest_spider" => (0.32, 1.15, 42.0),
        "common:goblin_runt" => (0.30, 1.10, 40.0),
        "common:goblin" => (0.29, 1.25, 45.0),
        "common:goblin_cook" => (0.26, 1.25, 48.0),
        "common:goblin_chief" => (0.31, 1.55, 50.0),
        "common:goblin_brute" => (0.27, 1.75, 58.0),
        "common:grey_wolf" => (0.36, 1.35, 38.0),
        "common:tracker_wolf" => (0.38, 1.40, 36.0),
        "common:boar" => (0.37, 1.45, 34.0),
        "common:bandit" => (0.30, 1.60, 45.0),
        "common:thug" => (0.28, 1.50, 50.0),
        "minecraft:zombie" | "minecraft:husk" | "minecraft:zombie_villager" => (0.24, 1.40, 45.0),
        "minecraft:wither_skeleton" => (0.29, 1.70, 45.0),
        "minecraft:skeleton" | "minecraft:stray" | "minecraft:bogged" => (0.27, 1.45, 45.0),
        "common:forest_bear" => (0.40, 1.95, 60.0),
        "common:swamp_troll" => (0.30, 2.35, 68.0),
        _ if kind.ends_with("_rat") => (0.28, 0.90, 36.0),
        _ if kind.contains("wolf") => (0.36, 1.35, 38.0),
        _ if kind.contains("goblin") => (0.29, 1.25, 45.0),
        _ if kind.contains("troll") => (0.30, 2.35, 68.0),
        _ if kind.contains("bear") => (0.32, 1.80, 60.0),
        _ => (0.28, 1.45, 45.0),
    }
}

/// Дистанция ближнего удара стражника по его оружию: (шаг, предел попадания).
fn guard_reach(item: &str) -> (f64, f64) {
    if item.is_empty() {
        (1.55, 1.90)
    } else if bow::bow(item) {
        (1.65, 2.15)
    } else if item.contains("dagger") || item.contains("knife") {
        (1.65, 2.05)
    } else if item.contains("sword_guard") || item.contains("sword_warden") {
        (2.05, 2.50)
    } else if item.contains("axe") || item.contains("mace") || item.contains("club") {
        (1.95, 2.35)
    } else {
        (1.90, 2.25)
    }
}

// Замах начинается на расстоянии шага. Пауза включает сам замах.
pub(super) fn approach(kind: &str) -> Option<(f64, u64)> {
    Some(match kind {
        "common:grey_rat" => (1.85, 15),
        "common:fog_rat" => (2.05, 15),
        "common:burial_beetle" => (1.90, 18),
        "common:forest_snake" => (2.30, 17),
        "common:cave_spider" => (2.35, 17),
        "common:forest_spider" => (2.60, 19),
        "common:goblin_runt" => (2.15, 17),
        "common:goblin" => (2.40, 19),
        "common:goblin_cook" => (2.45, 21),
        "common:goblin_chief" => (2.85, 21),
        "common:goblin_brute" => (3.05, 25),
        "common:grey_wolf" => (2.85, 20),
        // Следопыт догоняет и лишь тогда бросается. При раннем замахе
        // путник уходил от каждого укуса обычным шагом по прямой.
        "common:tracker_wolf" => (2.25, 19),
        "common:boar" => (3.20, 25),
        "common:bandit" => (2.75, 20),
        "common:thug" => (2.65, 22),
        "minecraft:zombie" | "minecraft:husk" | "minecraft:zombie_villager" => (2.50, 22),
        "minecraft:wither_skeleton" => (2.85, 22),
        "minecraft:skeleton" | "minecraft:stray" | "minecraft:bogged" => (2.60, 21),
        "common:forest_bear" => (3.25, 26),
        "common:swamp_troll" => (3.85, 32),
        _ => return None,
    })
}

impl Stance {
    // Без доворота за уклонившимся героем. Оставляем поперечное движение
    // и вертикальную скорость, не затягиваем отброшенного противника обратно.
    pub(super) fn advance(self, host: &mut dyn ServerHost, s: &Strike, at: [f64; 3], there: [f64; 3], tick: i64) -> Option<()> {
        let e = s.attacker;
        if !matches!(s.blow, Blow::Mob) || tick <= s.start || e.on_ground(host) != Some(true) || !on_foot(host, e) {
            return None;
        }
        let (speed, _, _) = lunge(&e.kind(host)?.id(host));
        let left = s.hit - tick;
        if left > 8 {
            return None;
        }
        let [vx, vy, vz] = e.velocity(host)?;
        let along = self.along([vx, vz]);
        let spare = self.along([there[0] - at[0], there[2] - at[2]]) - (self.rest - 0.6);
        let step = speed.min(spare * 0.52);
        if along < -0.12 || step <= along.max(0.) {
            return None;
        }
        let [fx, fz] = self.forward;
        let x = vx + (step - along) * fx;
        let z = vz + (step - along) * fz;
        if room(host, e, [x, z]) && room(host, e, [2.3 * x, 2.3 * z]) {
            e.set_velocity(host, [x, vy, z]);
        }
        Some(())
    }

    pub(super) fn reaches(self, at: [f64; 3], there: [f64; 3]) -> bool {
        (there[1] - at[1]).abs() <= 1.15 && (there[0] - at[0]).hypot(there[2] - at[2]) <= self.rest
    }

    pub(super) fn plant(engine: &Engine, host: &mut dyn ServerHost, s: &Strike, at: [f64; 3], there: [f64; 3]) -> Option<Self> {
        let e = s.attacker;
        host.living(s.target)?.player(host)?;
        if !on_foot(host, e) {
            return None;
        }
        let landed = e.on_ground(host)?;
        if !landed
            && !(matches!(s.blow, Blow::Mob)
                && e.no_gravity(host) == Some(false)
                && descending(at[1] - there[1], e.velocity(host)?[1], || {
                    let [x, y, z] = at;
                    let floor = [x - 0.1, y - 1.05, z - 0.1, x + 0.1, y, z + 0.1];
                    e.level(host).and_then(|l| l.has_collisions(host, floor)) == Some(true)
                }))
        {
            return None;
        }
        let (x, z) = (there[0] - at[0], there[2] - at[2]);
        let d = x.hypot(z);
        let forward = if d < 0.01 {
            let (sin, cos) = f64::from(e.rotation(host)?[0]).to_radians().sin_cos();
            [-sin, cos]
        } else {
            [x / d, z / d]
        };
        let (reach, rest, arc_deg) = match s.blow {
            Blow::Mob => {
                let [lo, hi] = e.bounding_box(host)?;
                // Штатный ИИ ведёт путь в клетку героя даже после начала удара.
                // Сохраняем ему и путь, и цель, и отсчёт до следующего удара.
                let id = Identifier::parse(PLANT).ok()?;
                let stop = AttributeModifier::new(id, -1., AttributeOperation::AddMultipliedTotal);
                if !host.living(e)?.replace_attribute_modifier(host, SPEED, stop, ModifierLifetime::Transient) {
                    return None;
                }
                // Два последних такта отдыха остаются на новый шаг вперёд.
                let name = e.kind(host)?.id(host);
                let pause = approach(&name).map_or(20, |(_, n)| n);
                engine.melee.lock().unwrap().planted.insert(e.id(), engine.now() + pause - 2);
                let radius = (hi[0] - lo[0]) * 0.5;
                let (_, extension, deg) = lunge(&name);
                (radius + 0.95, radius + extension, deg)
            }
            Blow::Guard { shoot: false, .. } => {
                let (r, rest) = guard_reach(&s.item);
                (r, rest, 45.0)
            }
            _ => return None,
        };
        let stance = Self { forward, rest, arc_tan: arc_deg.to_radians().tan() };
        if landed {
            stance.step(host, e, d - reach);
            stance.separate(host, s, at);
        } else {
            stance.step(host, e, 0.);
        }
        Some(stance)
    }

    fn along(self, [x, z]: [f64; 2]) -> f64 {
        x * self.forward[0] + z * self.forward[1]
    }

    pub(super) fn in_arc(self, at: [f64; 3], there: [f64; 3]) -> bool {
        let (x, z) = (there[0] - at[0], there[2] - at[2]);
        let ahead = self.along([x, z]);
        ahead >= 0.0 && self.along([-z, x]).abs() <= ahead * self.arc_tan
    }

    pub(super) fn recover(self, host: &mut dyn ServerHost, e: EntityRef, at: [f64; 3], there: [f64; 3]) {
        let d = (there[0] - at[0]).hypot(there[2] - at[2]);
        if d < self.rest && e.on_ground(host) == Some(true) && on_foot(host, e) {
            self.step(host, e, d - self.rest);
        }
    }

    /// Двое могут одновременно выбрать одну свободную клетку. Каждый делает
    /// полшага в свою сторону, не расталкивая ни товарищей, ни героя.
    fn separate(self, host: &mut dyn ServerHost, s: &Strike, [x, y, z]: [f64; 3]) {
        let e = s.attacker;
        let Some(level) = e.level(host) else { return };
        let Some(near) = level.entities_in(host, [x - 0.9, y, z - 0.9], [x + 0.9, y + 0.7, z + 0.9]) else { return };
        let shift = near
            .into_iter()
            .filter_map(|other| {
                if other == e || other == s.target || other.is_alive(host) != Some(true) {
                    return None;
                }
                let [u, _, w] = other.position(host)?;
                let side = self.along([z - w, u - x]);
                let ahead = self.along([u - x, w - z]);
                if !(-0.3..=1.1).contains(&ahead) || side.abs() >= 1.05 {
                    return None;
                }
                let mob = host.mob(other)?;
                let ally = match s.blow {
                    Blow::Guard { .. } => other.tags(host)?.iter().any(|t| t == "saga.guard"),
                    _ => mob.target(host)?.entity() == s.target,
                };
                ally.then(|| make_space(side, e.id() < other.id()))
            })
            .sum::<f64>()
            .clamp(-0.17, 0.17);
        if shift.abs() < 0.01 {
            return;
        }
        let Some([vx, vy, vz]) = e.velocity(host) else { return };
        let along = self.along([vx, vz]);
        let across = self.along([-vz, vx]);
        if along < -0.21 || across.abs() > 0.2 || across * shift >= shift * shift {
            return;
        }
        let [fx, fz] = self.forward;
        let adjusted = [vx + fz * (shift - across), vy, vz - fx * (shift - across)];
        if room(host, e, [adjusted[0] * 2.3, adjusted[2] * 2.3]) {
            e.set_velocity(host, adjusted);
        }
    }

    /// Два коротких шага за весь удар. Не двигаем героя, не гасим отбрасывание и не
    /// ускоряем погоню. На обычной земле суммарный путь с трением ≈ 2,2 скорости.
    fn step(self, host: &mut dyn ServerHost, e: EntityRef, spare: f64) {
        if let Some(v) = e.velocity(host)
            && let Some(next) = self.brake(v, spare, |by| room(host, e, self.forward.map(|a| a * by)))
        {
            e.set_velocity(host, next);
        }
    }

    fn brake(self, [x, y, z]: [f64; 3], spare: f64, room: impl FnOnce(f64) -> bool) -> Option<[f64; 3]> {
        let speed = self.along([x, z]);
        let mut limit = (spare * 0.44).clamp(-0.2, 0.04);
        if speed <= limit {
            return None;
        }
        if limit < 0. && !room(limit * 2.3) {
            limit = 0.;
        }
        let [dx, dz] = self.forward;
        (speed > limit).then_some([x + (limit - speed) * dx, y, z + (limit - speed) * dz])
    }
}

// Если плечи точно на одной линии, пара должна выбрать противоположные стороны.
fn make_space(side: f64, first: bool) -> f64 {
    let sign = if side.abs() < 0.05 { if first { 1. } else { -1. } } else { -side.signum() };
    sign * (1.05 - side.abs()) * 0.4
}

fn room(host: &dyn ServerHost, e: EntityRef, [dx, dz]: [f64; 2]) -> bool {
    let (Some(level), Some([[x, y, z], [u, v, w]])) = (e.level(host), e.bounding_box(host)) else { return false };
    crate::wild::fits(host, level, [x + dx, y, z + dz, u + dx, v, w + dz])
}

impl Engine {
    pub(super) fn release_feet(&self, host: &mut dyn ServerHost, now: u64) {
        let due: Vec<_> = self.melee.lock().unwrap().planted.extract_if(|_, until| *until <= now).map(|(id, _)| id).collect();
        for by in due {
            if let Some(l) = host.entity(by).and_then(|e| host.living(e))
                && let Ok(id) = Identifier::parse(PLANT)
            {
                l.remove_attribute_modifier(host, SPEED, &id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NORTH: Stance = Stance { forward: [0., -1.], rest: 1.55, arc_tan: 1.0 };

    #[test]
    fn reach_stops_at_the_end_of_the_step() {
        assert_eq!(approach("common:guard"), None);
        assert!(approach("common:grey_rat").unwrap().1 < approach("common:swamp_troll").unwrap().1);
        assert!(NORTH.reaches([0.; 3], [0., 0., -1.54]));
        assert!(!NORTH.reaches([0.; 3], [0., 0., -1.56]));
        assert!(!NORTH.reaches([0.; 3], [0., 2., -1.]));
        assert!(lunge("common:grey_wolf").0 > lunge("common:grey_rat").0);
        assert!(lunge("common:swamp_troll").1 > lunge("common:forest_bear").1);
    }

    #[test]
    fn two_guards_arriving_on_the_same_line_choose_opposite_sides() {
        assert!(make_space(0., true) > 0.);
        assert_eq!(make_space(0., true), -make_space(0., false));
        assert!(make_space(0.35, true) < 0.);
        assert_eq!(make_space(0.35, true), -make_space(-0.35, true));
    }

    #[test]
    fn sidestepping_the_windup_beats_an_enemy_who_tracks_the_hero_with_its_head() {
        let here = [0.; 3];
        assert!(NORTH.in_arc(here, [0.65, 0., -1.2]));
        assert!(!NORTH.in_arc(here, [1.15, 0., -0.8]));
        assert!(!NORTH.in_arc(here, [0., 0., 0.4]));
        let diagonal = Stance { forward: [0.6, 0.8], rest: 2.25, arc_tan: 1.0 };
        assert!(diagonal.in_arc(here, [0.6, 0., 0.8]));
        assert!(!diagonal.in_arc(here, [-0.8, 0., 0.6]));
    }

    #[test]
    fn a_step_down_checks_the_landing_and_preserves_vertical_momentum() {
        assert!(descending(1.5, -0.15, || true));
        assert!(!descending(1.5, -0.15, || false));
        assert!(!descending(-0.2, -0.15, || panic!()));
        assert!(!descending(0.7, 0.2, || panic!()));
        let velocity = [0.07, -0.15, -0.23];
        assert_eq!(NORTH.brake(velocity, 0., |_| panic!()), Some([0.07, -0.15, 0.]));
    }

    #[test]
    fn planting_does_not_cancel_knockback_or_step_over_a_ledge() {
        let run = [0.06, -0.078, -0.13];
        let stopped = NORTH.brake(run, -0.3, |_| false);
        assert_eq!(stopped, Some([0.06, -0.078, 0.]));
        let back = NORTH.brake(run, -0.3, |by| (-0.46..0.).contains(&by)).unwrap();
        assert_eq!(back[..2], run[..2]);
        assert!((0.1..0.2).contains(&back[2]));
        assert_eq!(NORTH.brake([0., 0.2, 0.4], -1., |_| panic!()), None);
        assert_eq!(NORTH.brake([0.; 3], 0.2, |_| panic!()), None);
    }
}
