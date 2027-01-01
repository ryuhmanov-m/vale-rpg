//! Лук стражи. До спуска проверяем коридор, потом полёт и попадание ведёт сама игра.
use super::*;

pub(super) const DRAW: i64 = 14;
pub(super) const RANGE: f64 = 15.;
const SPEED: f64 = 1.6;

pub(crate) fn bow(item: &str) -> bool {
    item.split_once(':').map_or(item, |(_, name)| name).split('_').any(|word| word == "bow")
}

pub(crate) struct Shot {
    from: [f64; 3],
    velocity: [f64; 3],
}

// В воздухе стрела каждый такт теряет 1% скорости и падает на 0,05 быстрее.
// Поднимаем прицел, но не угадываем, куда цель побежит после спуска.
fn aim(from: [f64; 3], mut to: [f64; 3]) -> [f64; 3] {
    let ticks = distance(from, to) / SPEED;
    to[1] += 0.025 * ticks * (ticks - 1.).max(0.);
    let k = SPEED / distance(from, to).max(0.01);
    std::array::from_fn(|i| (to[i] - from[i]) * k)
}

impl Shot {
    fn line(host: &dyn ServerHost, by: EntityRef, target: EntityRef) -> Option<(Self, [f64; 3])> {
        let [lo, hi] = target.bounding_box(host)?;
        let mut to = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
        to[1] += (hi[1] - lo[1]) * 0.1;
        let [lo, hi] = by.bounding_box(host)?;
        Some((Self::toward(by.position(host)?, hi[1] - lo[1], to), to))
    }

    fn toward(at: [f64; 3], height: f64, to: [f64; 3]) -> Self {
        // У людей 1,8 блока высоты соответствуют масштабу 15/16 (tools/look/people.py).
        // В bow_shoot при спуске полка над кулаком на высоте 0,68 от шеи.
        // Наклоняем её от пояса и уточняем угол с учётом падения стрелы уже оттуда.
        let dot = height / 1.8 * (15. / 16.) / 16.;
        // У низкорослого лучника лук держится у пояса, под большой головой.
        // В горизонтальной позе полка в 0,45 над землёй и 0,35 впереди.
        let (pivot, up, out) = if height <= 1.05 {
            let scale = height / 0.95;
            (0.25 * scale, 0.20 * scale, 0.35 * scale)
        } else {
            (dot * 12., dot * 11.32, dot * 11.94)
        };
        let flat = (to[2] - at[2]).hypot(to[0] - at[0]);
        let yaw = facing(at, to).to_radians();
        let (s, c) = yaw.sin_cos();
        let mut from = [at[0], at[1] + pivot + up, at[2]];
        let mut velocity = aim(from, to);
        for _ in 0..4 {
            let [x, y, z] = velocity;
            let (down, forward) = (-y).atan2(x.hypot(z)).sin_cos();
            // Если цель прямо под ногами, не выносим стрелу за неё.
            let reach = (out * forward + up * down).min(flat * 0.99);
            from = [at[0] - s * reach, at[1] + pivot + up * forward - out * down, at[2] + c * reach];
            velocity = aim(from, to);
        }
        Self { from, velocity }
    }

    fn pitch(&self) -> f32 {
        let [x, y, z] = self.velocity;
        -y.atan2(x.hypot(z)).to_degrees() as f32
    }

    pub(crate) fn angles(&self) -> [f32; 2] {
        [facing([0.; 3], self.velocity) as f32, self.pitch()]
    }

    pub(crate) fn track(host: &mut dyn ServerHost, by: EntityRef, target: EntityRef) -> Option<[f32; 2]> {
        let (shot, to) = Self::line(host, by, target)?;
        host.mob(by)?.look_at(host, to);
        let [yaw, pitch] = shot.angles();
        by.set_rotation(host, yaw, pitch);
        by.set_head_yaw(host, yaw);
        let _ = by.set_body_yaw(host, yaw);
        Some([yaw, pitch])
    }

    pub(crate) fn clear(host: &dyn ServerHost, by: EntityRef, target: EntityRef) -> Option<Self> {
        let level = by.level(host)?;
        let eye = by.eye_position(host)?;
        let (shot, to) = Self::line(host, by, target)?;
        let from = shot.from;
        // Проверяем обе половины дуги. Один прямой луч пустит стрелу в низкий потолок.
        let mut mid = std::array::from_fn(|i| (from[i] + to[i]) * 0.5);
        let half = 0.5 * distance(from, to) / SPEED;
        mid[1] += 0.025 * half * half;
        for (start, end) in [(eye, from), (from, mid), (mid, to)] {
            if !level.clip(host, start, end, ClipBlock::Collider, ClipFluid::None)?.miss
                || level
                    .ray_trace_entities(host, start, end, 0.35, Some(by))?
                    .iter()
                    .any(|h| h.entity != target && host.living(h.entity).is_some())
            {
                return None;
            }
        }
        Some(shot)
    }

    pub(crate) fn loose(&self, host: &mut dyn ServerHost, by: EntityRef, damage: f32) -> Option<u32> {
        let dim = by.level(host)?.dimension().id(host)?;
        let motion = Tag::List(self.velocity.map(|v| Tag::Double(v.to_bits())).to_vec());
        let [x, y, z] = self.velocity;
        let rotation = Tag::List([x.atan2(z), y.atan2(x.hypot(z))].map(|v| Tag::Float((v.to_degrees() as f32).to_bits())).to_vec());
        let data = Compound::from([("Motion".into(), motion), ("Rotation".into(), rotation)]);
        let id = host.summon(&dim, "minecraft:arrow", self.from, data)?;
        let arrow = host.entity(id)?;
        // AbstractArrow считает урон как округление вверх скорости, умноженной на base_damage.
        let base = f64::from(damage) / SPEED;
        if !arrow.set_saved(host, false)
            || !host.projectile(arrow).is_some_and(|p| {
                p.set_owner(host, Some(by)) && p.set_pickup(host, ArrowPickup::Disallowed) && p.set_base_damage(host, base)
            })
        {
            arrow.discard(host);
            return None;
        }
        crate::sound::world(host, by, "minecraft:entity.arrow.shoot", 0.9);
        Some(id)
    }
}

#[test]
fn small_archer_releases_at_the_hand_below_the_head() {
    let shot = Shot::toward([0.; 3], 0.95, [0., 0.45, 1.55]);
    assert!(distance(shot.from, [0., 0.45, 0.35]) < 0.002);
    let uphill = Shot::toward([0.; 3], 0.95, [0., 2., 8.]);
    assert!(uphill.from[1] > 0.45 && uphill.from[1] < 0.60 && uphill.pitch() < 0.);
}

#[test]
fn the_arrow_crosses_the_target_at_chest_height() {
    assert!(bow("common:bow_hunter") && bow("minecraft:bow"));
    assert!(!bow("minecraft:crossbow") && !bow("common:elbow"));
    assert!(Shot::toward([0.; 3], 1.8, [0., 3.4, 6.]).pitch() < -15.);
    assert!(Shot::toward([0.; 3], 1.8, [0., -0.6, 6.]).pitch() > 15.);
    for z in [2.7, 4., 8., 12., RANGE] {
        for y in [-1.5, -0.5, 0., 1.5] {
            let mut p = [0.; 3];
            let mut v = aim(p, [0., y, z]);
            for _ in 0..15 {
                if p[2] + v[2] >= z {
                    break;
                }
                p = std::array::from_fn(|i| p[i] + v[i]);
                v = v.map(|a| a * 0.99);
                v[1] -= 0.05;
            }
            let t = (z - p[2]) / v[2];
            assert!((0.0..=1.0).contains(&t));
            assert!((p[1] + t * v[1] - y).abs() < 0.25, "{z} {y}");
        }
    }
}

#[test]
fn the_arrow_leaves_the_shelf_in_the_direction_of_the_target() {
    for height in [1.764, 1.8, 1.91] {
        let dot = height / 1.8 * (15. / 16.) / 16.;
        for to in [[0., 1.08, 8.], [-4., 1.58, 2.], [2., 4., -7.], [5., -2., 1.], [-1., 8., 1.], [2., -7., -1.]] {
            let shot = Shot::toward([0.; 3], height, to);
            let (sin, cos) = f64::from(shot.pitch()).to_radians().sin_cos();
            let forward = dot * (11.94 * cos + 11.32 * sin);
            let (s, c) = facing([0.; 3], to).to_radians().sin_cos();
            let expected = [-s * forward, dot * (12. + 11.32 * cos - 11.94 * sin), c * forward];
            assert!(distance(shot.from, expected) < 0.002, "{to:?}: {:?} {expected:?}", shot.from);
            let [x, _, z] = shot.velocity;
            assert!((x * c + z * s).abs() < 1e-6 && z * c - x * s > 0.);
            let [yaw, pitch] = shot.angles().map(|a| f64::from(a).to_radians());
            let flight = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
            assert!(distance(flight.map(|n| n * SPEED), shot.velocity) < 1e-5);
        }
    }
}
