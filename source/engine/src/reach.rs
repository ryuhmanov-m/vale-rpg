//! С кем герой хочет заговорить. Попасть точно в тело не нужно: прилавок, стол и наковальня не мешают,
//! если герой видит голову или грудь. Стена и закрытая дверь мешают.
use crate::people;
use crate::play::{along, distance};
use mod_api::*;

type V3 = [f64; 3];

/// Докуда от глаз героя до тела жителя можно дотянуться разговором.
const REACH: f64 = 3.6;
/// Сервер видит героя с опозданием, поэтому прощает чуть больше.
const SERVER_REACH: f64 = REACH + 1.4;
/// Запас вокруг тела: в стороны, вниз, вверх.
const WIDE: f64 = 0.5;
const BELOW: f64 = 0.5;
const ABOVE: f64 = 0.35;
/// Докуда рука достаёт до блока.
const HAND: f64 = 4.5;

pub fn is_person(host: &dyn Host, e: EntityRef) -> bool {
    e.kind(host).is_some_and(|k| people::is_person(host, &k.id(host)))
}

/// Эти блоки сами отвечают на щелчок, и герой, глядя прямо на них, хочет именно их.
fn answers(block: &str, plain: bool) -> bool {
    let name = block.split_once(':').map_or(block, |n| n.1);
    ["door", "fence_gate", "_bed", "chest", "shulker_box", "_button"].iter().any(|end| name.ends_with(end))
        || matches!(name, "barrel" | "lever" | "bell" | "lectern" | "hopper" | "dispenser" | "dropper")
        || !plain
            && (name.ends_with("anvil")
                || name.ends_with("_table")
                || matches!(name, "furnace" | "blast_furnace" | "smoker" | "grindstone" | "loom" | "stonecutter" | "brewing_stand"))
}

/// Где луч входит в рамку.
fn enters(b: [V3; 2], from: V3, dir: V3) -> Option<f64> {
    span(b, from, dir).map(|s| s.0)
}

/// Где луч из рамки выходит.
fn leaves(b: [V3; 2], from: V3, dir: V3) -> Option<f64> {
    span(b, from, dir).map(|s| s.1)
}

fn span(b: [V3; 2], from: V3, dir: V3) -> Option<(f64, f64)> {
    let (mut near, mut far) = (0.0f64, f64::MAX);
    for i in 0..3 {
        if dir[i].abs() < 1e-9 {
            if from[i] < b[0][i] || from[i] > b[1][i] {
                return None;
            }
            continue;
        }
        let (a, z) = ((b[0][i] - from[i]) / dir[i], (b[1][i] - from[i]) / dir[i]);
        (near, far) = (near.max(a.min(z)), far.min(a.max(z)));
    }
    (near <= far).then_some((near, far))
}

fn wider(b: [V3; 2]) -> [V3; 2] {
    [[b[0][0] - WIDE, b[0][1] - BELOW, b[0][2] - WIDE], [b[1][0] + WIDE, b[1][1] + ABOVE, b[1][2] + WIDE]]
}

fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn to(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| b[i] - a[i])
}

/// Насколько близко друг к другу проходят два взгляда впереди.
fn apart(a: V3, u: V3, b: V3, v: V3) -> f64 {
    let (w, c) = (to(b, a), dot(u, v));
    let d = 1.0 - c * c;
    if d < 1e-9 {
        return f64::MAX;
    }
    let s = ((c * dot(v, w) - dot(u, w)) / d).max(0.0);
    let p = along(a, u, s);
    distance(p, along(b, v, dot(to(b, p), v).max(0.0)))
}

fn forward(yaw: f32, pitch: f32) -> V3 {
    let (y, p) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

/// Голова, её края и грудь.
fn marks(eye: V3, b: [V3; 2]) -> [V3; 4] {
    let (x, z) = ((b[0][0] + b[1][0]) / 2.0, (b[0][2] + b[1][2]) / 2.0);
    let high = b[1][1] - b[0][1];
    let (head, chest) = (b[0][1] + high * 0.87, b[0][1] + high * 0.66);
    let (dx, dz) = (x - eye[0], z - eye[2]);
    let far = dx.hypot(dz).max(0.01);
    let (sx, sz) = (-dz / far * 0.22, dx / far * 0.22);
    [[x, head, z], [x, chest, z], [x + sx, head, z + sz], [x - sx, head, z - sz]]
}

/// Горшок на прилавке, фонарь или забор закрывают прицел, но не человека за ними.
fn slim(block: &str) -> bool {
    let name = block.split_once(':').map_or(block, |n| n.1);
    ["_fence", "lantern", "chain", "candle", "_bars"].iter().any(|end| name.ends_with(end))
        || name.starts_with("potted_")
        || matches!(name, "decorated_pot" | "flower_pot")
}

fn sees(host: &dyn Host, level: LevelRef, eye: V3, body: [V3; 2]) -> bool {
    marks(eye, body).into_iter().any(|m| {
        let far = distance(eye, m);
        let dir = to(eye, m).map(|x| x / far.max(0.01));
        let mut from = eye;
        for _ in 0..4 {
            let Some(hit) = level.clip(host, from, m, ClipBlock::Collider, ClipFluid::None) else { return false };
            if hit.miss {
                return true;
            }
            if !level.block(host, hit.block).is_some_and(|b| slim(&b.id(host))) {
                return false;
            }
            // Дальше — с той стороны этого блока.
            let block = hit.block.map(f64::from);
            let Some(out) = leaves([block, block.map(|x| x + 1.0)], from, dir) else { return false };
            from = along(from, dir, out + 0.001);
            if distance(eye, from) >= far {
                return true;
            }
        }
        false
    })
}

fn gap(eye: V3, b: [V3; 2]) -> f64 {
    distance(eye, std::array::from_fn(|i| eye[i].clamp(b[0][i], b[1][i])))
}

/// Житель, к которому обращён герой, и блок под прицелом, если он ближе жителя.
pub fn aimed(host: &dyn ClientHost) -> Option<(EntityRef, Option<[i32; 3]>)> {
    if !host.playing() {
        return None;
    }
    let player = host.local_player()?;
    let me = player.entity();
    if me.is_alive(host) == Some(false) || player.is_spectator(host) == Some(true) {
        return None;
    }
    let level = host.level(host.dimension())?;
    let eye = me.eye_position(host)?;
    let [yaw, pitch] = host.local_rotation()?;
    let mut rays = vec![(eye, forward(yaw, pitch))];
    // От третьего лица перекрестие стоит на луче камеры, а герой смотрит в точку на нём.
    if !host.camera_type().is_first_person()
        && let Some(cam) = host.camera()
    {
        let dir = forward(cam.yaw, cam.pitch);
        if apart(eye, rays[0].1, cam.position, dir) < 0.3 {
            rays.push((cam.position, dir));
        }
    }
    let (from, dir) = rays[0];
    let block = level.clip(host, from, along(from, dir, HAND), ClipBlock::Outline, ClipFluid::None).filter(|h| !h.miss);
    let wall = block.map_or(f64::MAX, |h| distance(from, h.location));
    let near = level.entities_in(host, eye.map(|x| x - HAND), eye.map(|x| x + HAND)).unwrap_or_default();
    let mut best: Option<(f64, EntityRef, bool)> = None;
    // Кто-то другой прямо под прицелом (конь, волк) важнее жителя рядом.
    let mut other = f64::MAX;
    for e in near {
        if e.id() == me.id() || e.is_alive(host) == Some(false) {
            continue;
        }
        let Some(body) = e.bounding_box(host) else { continue };
        let hit = enters(body, from, dir).filter(|t| *t < wall);
        if !is_person(host, e) {
            if host.living(e).is_some() {
                other = other.min(hit.filter(|t| *t < REACH).unwrap_or(f64::MAX));
            }
            continue;
        }
        if gap(eye, body) > REACH || !rays.iter().any(|(p, d)| enters(wider(body), *p, *d).is_some()) || !sees(host, level, eye, body) {
            continue;
        }
        // Меньше — ближе к прицелу.
        let off = rays.iter().flat_map(|(p, d)| {
            marks(eye, body).map(|m| {
                let v = to(*p, m);
                1.0 - dot(v, *d) / dot(v, v).sqrt().max(0.01)
            })
        });
        let score = hit.map_or_else(|| off.fold(f64::MAX, f64::min), |t| t - 100.0);
        if best.is_none_or(|b| score < b.0) {
            best = Some((score, e, hit.is_some()));
        }
    }
    let (score, person, direct) = best?;
    if direct {
        return (score + 100.0 <= other).then_some((person, None));
    }
    if other < f64::MAX {
        return None;
    }
    let block = block.map(|h| h.block);
    let plain = crate::plain_client();
    if block.and_then(|b| level.block(host, b)).is_some_and(|b| answers(&b.id(host), plain))
        || block.is_some_and(|b| crate::bag::is_storage(host, level, b))
    {
        return None;
    }
    Some((person, block))
}

/// Проверка на сервере: рядом, видно, и названный блок под рукой.
pub fn allows(host: &dyn Host, player: PlayerRef, person: EntityRef, block: Option<[i32; 3]>) -> bool {
    let Some(level) = player.entity().level(host) else { return false };
    let (Some(eye), Some(body)) = (player.entity().eye_position(host), person.bounding_box(host)) else { return false };
    let here = level.entities_in(host, body[0], body[1]).unwrap_or_default().contains(&person);
    let hand = block.is_none_or(|b| {
        let center = b.map(|x| f64::from(x) + 0.5);
        distance(eye, center) <= HAND + 0.87
            && level.clip(host, eye, center, ClipBlock::Outline, ClipFluid::None).is_some_and(|hit| hit.miss || hit.block == b)
    });
    here && is_person(host, person) && hand && gap(eye, body) <= SERVER_REACH && sees(host, level, eye, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: [V3; 2] = [[-0.3, 0.0, 1.7], [0.3, 1.9, 2.3]];

    #[test]
    fn an_anvil_in_front_does_not_hide_the_smith() {
        // Глаза на 1,62; герой смотрит в наковальню на полпути — и всё равно выбирает кузнеца.
        let eye = [0.0, 1.62, 0.0];
        let look = |x: f64, y: f64, z: f64| {
            let v = to(eye, [x, y, z]);
            let n = dot(v, v).sqrt();
            v.map(|c| c / n)
        };
        assert!(enters(wider(BODY), eye, look(0.0, 0.7, 1.0)).is_some());
        assert!(enters(BODY, eye, look(0.6, 1.5, 2.0)).is_none() && enters(wider(BODY), eye, look(0.6, 1.5, 2.0)).is_some());
        assert!(enters(wider(BODY), eye, look(2.0, 1.5, 2.0)).is_none() && enters(wider(BODY), eye, [0.0, 0.0, -1.0]).is_none());
        assert!((gap(eye, BODY) - 1.7).abs() < 1e-9);
        assert!((leaves(BODY, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]).unwrap() - 2.3).abs() < 1e-9);
        assert!(slim("minecraft:decorated_pot") && !slim("minecraft:stone") && !slim("minecraft:oak_fence_gate"));
    }

    #[test]
    fn the_camera_is_trusted_only_when_the_hero_looks_where_it_does() {
        let (eye, cam) = ([0.0, 1.6, 0.0], [0.6, 2.0, -3.0]);
        let v = to(eye, along(cam, [0.0, 0.0, 1.0], 6.0));
        let n = dot(v, v).sqrt();
        assert!(apart(eye, v.map(|c| c / n), cam, [0.0, 0.0, 1.0]) < 1e-6);
        assert!(apart(eye, [1.0, 0.0, 0.0], cam, [0.0, 0.0, 1.0]) > 0.3);
    }

    #[test]
    fn doors_and_chests_come_first_and_workshops_only_in_a_sandbox() {
        assert!(answers("minecraft:oak_door", true) && answers("minecraft:chest", true) && answers("minecraft:red_bed", true));
        assert!(!answers("minecraft:anvil", true) && answers("minecraft:anvil", false) && !answers("minecraft:oak_stairs", false));
    }
}
