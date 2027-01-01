//! Ночной выход из логовищ. Выбираем место до появления сущности:
//! никакого первого кадра посреди тракта перед глазами героя.
use super::*;
use crate::play::look;

pub(super) fn nocturnal(den: &Den, beast: &Beast) -> bool {
    den.night == Some(true)
        && matches!(
            beast.entity.as_str(),
            "minecraft:zombie" | "minecraft:skeleton" | "minecraft:stray" | "minecraft:husk" | "minecraft:drowned"
        )
}

pub(super) fn abroad(clock: f64) -> bool {
    // К первому свету оставляем минуту, чтобы вернуться к укрытию.
    (13000.0..21800.0).contains(&clock.rem_euclid(DAY))
}

fn behind(eye: [f64; 3], rotation: [f32; 2], pos: [f64; 3]) -> bool {
    let dir = look(rotation);
    let dot = (0..3).map(|i| (pos[i] - eye[i]) * dir[i]).sum::<f64>();
    dot < -0.15 * distance(eye, pos)
}

pub(crate) fn hidden(host: &dyn ServerHost, level: LevelRef, players: &Seen, pos: [f64; 3], height: f64) -> bool {
    let [x, y, z] = pos;
    players.iter().all(|&(p, at)| {
        let Some(eye) = p.entity().eye_position(host) else { return false };
        if distance(at, pos) < 10. {
            return false;
        }
        let top = [x, y + height, z];
        let foot = [x, y + 0.1, z];
        p.entity().rotation(host).is_some_and(|rot| behind(eye, rot, top) && behind(eye, rot, foot))
            || [top, [x, y + height * 0.5, z], foot].into_iter().all(|pt| level.line_of_sight(host, eye, pt) == Some(false))
    })
}

#[derive(Default)]
pub(super) enum Dawn {
    #[default]
    Roaming,
    Walking(u64),
    Sinking {
        start: u64,
        ground: [f64; 3],
    },
}

impl Dawn {
    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Roaming)
    }

    /// Прерываем драку до рассвета. За укрытием фигуру уже можно убрать.
    /// На открытом месте видно, как она уходит в землю, даже если герой
    /// не отвёл взгляд. Это не смерть: нет ни добычи, ни отметки об убийстве.
    pub(super) fn retreat(&mut self, host: &mut dyn ServerHost, players: &Seen, e: EntityRef, home: [f64; 3], now: u64) {
        let (Some(level), Some(at), Some(mob)) = (e.level(host), e.position(host), host.mob(e)) else { return };
        if matches!(self, Self::Roaming) {
            mob.set_target(host, None);
            mob.set_no_ai(host, true);
            mob.set_navigation_ticks(host, true);
            mob.stop(host);
            *self = Self::Walking(now);
        }
        e.clear_fire(host);
        if let Self::Walking(start) = *self {
            if hidden(host, level, players, at, 2.) {
                e.discard(host);
                return;
            }
            if now - start < 160 && distance(at, home) > 2.5 {
                if (now - start) % 20 < 4 {
                    mob.move_to(host, home, 1.);
                }
                return;
            }
            mob.stop(host);
            e.set_silent(host, true);
            e.set_invulnerable(host, true);
            e.set_no_physics(host, true);
            e.set_no_gravity(host, true);
            e.set_velocity(host, [0.; 3]);
            *self = Self::Sinking { start: now, ground: at };
        }
        if let Self::Sinking { start, ground: [x, y, z] } = *self {
            let t = (now - start) as f64 / 32.;
            if t >= 1. {
                e.discard(host);
                return;
            }
            e.teleport_to(host, [x, y - 2.3 * t, z], None);
            if (now - start).is_multiple_of(8) {
                let cmd = format!("particle minecraft:mycelium {x} {} {z} 0.26 0.08 0.26 0.012 5 normal", y + 0.12);
                e.run_command_silent(host, &cmd, PermissionLevel::Gamemasters);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_clear_rear_angle_hides_the_entrance() {
        let eye = [0., 72., 0.];
        assert!(behind(eye, [0., 0.], [1., 72., -20.]));
        assert!(!behind(eye, [0., 0.], [1., 72., 20.]));
        assert!(!behind(eye, [0., 0.], [20., 72., -1.]));
        assert!(!behind(eye, [180., 0.], [1., 72., -20.]));
    }

    #[test]
    fn the_patrol_finishes_before_dawn_even_across_a_day_jump() {
        for day in [0., 12.] {
            assert!(abroad(day * DAY + 18000.));
            for t in [12999., 21800., 23000., 24000., 30000.] {
                assert!(!abroad(day * DAY + t));
            }
        }
    }
}
