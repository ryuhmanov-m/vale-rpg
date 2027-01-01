//! Дым остаётся после короткой вспышки, даже если герой в это время отлетает назад.
use mod_api::*;
use std::sync::OnceLock;

static CLOUD: OnceLock<[ParticleKey; 3]> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let _ = CLOUD.set(["minecraft:flash", "minecraft:explosion", "minecraft:large_smoke"].map(|id| r.particle_key(id)));
}

// На момент взрыва Horizon уже может убрать крипера из мира.
// Храним последнее место лишь до конца серверного такта.
use crate::lifetime::Stamp;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy)]
struct Seen {
    who: Stamp,
    level: LevelRef,
    at: [f64; 3],
}
static SEEN: LazyLock<Mutex<HashMap<u32, Seen>>> = LazyLock::new(Mutex::default);

pub fn watch(host: &dyn Host, id: u32) -> Option<()> {
    let e = host.entity(id)?;
    let seen = Seen { who: Stamp::of(host, e), level: e.level(host)?, at: e.position(host)? };
    SEEN.lock().unwrap().insert(id, seen);
    Some(())
}

pub fn tick(host: &dyn Host) {
    SEEN.lock().unwrap().retain(|_, s| {
        let Some(at) = s.who.resolve(host).and_then(|e| e.position(host)) else { return false };
        s.at = at;
        true
    });
}
pub fn clear() {
    SEEN.lock().unwrap().clear();
}

fn close(at: [f64; 3], center: [f64; 3]) -> bool {
    at.into_iter().zip(center).all(|(a, b)| (a - b).abs() < 0.45)
}

pub fn creeper(host: &dyn Host, blast: &ExplosionStart<'_>) -> bool {
    if let Some(e) = blast.source.or(blast.owner).and_then(|id| host.entity(id)) {
        return e.kind(host).is_some_and(|k| k.id(host) == "minecraft:creeper");
    }
    let level = host.level(blast.dimension);
    SEEN.lock().unwrap().values().any(|s| Some(s.level) == level && close(s.at, blast.center))
}

#[test]
fn the_blast_must_match_the_last_position() {
    assert!(close([1., 2., 3.], [1., 2.1, 3.2]));
    assert!(!close([1., 2., 3.], [2., 2., 3.]));
}

pub fn burst(host: &mut dyn ServerHost, blast: &ExplosionStart<'_>) -> Option<()> {
    if !creeper(host, blast) {
        return None;
    }
    let level = host.level(blast.dimension)?;
    let [x, y, z] = blast.center;
    let [light, fire, smoke] = *CLOUD.get()?;
    for (key, spread, speed, count) in [(light, 0., 0., 1), (fire, 0.65, 0., 7), (smoke, 0.85, 0.13, 52)] {
        level.send_particles_forced(host, &ParticleOptions::simple(key), None, [x, y + 0.9, z], [spread; 3], speed, count);
    }
    Some(())
}
