//! Короткие толчки камеры от движка: рывок — вид на миг раздаётся и кренится в сторону рывка,
//! чары — лёгкая отдача. И прицельное приближение с натянутым луком.
use crate::rig::smooth;
use mod_api::serde_json::Value;
use saga_protocol::{CameraFxDto, CameraFxKind};

/// Рывок: на сколько градусов раздаётся вид, крен в градусах, за сколько мс вид раздаётся и сколько длится весь толчок.
pub const DASH_FOV: f32 = 9.0;
pub const DASH_ROLL: f32 = 2.5;
const DASH_RISE: f64 = 45.0;
const DASH_MS: u64 = 240;
/// Отдача чар: длина толчка и его сила в градусах при силе чар 1.
const CAST_MS: u64 = 140;
const CAST_KICK: f32 = 0.8;
/// Натянутый лук: на какую долю сужается вид и за сколько секунд приближение входит и выходит.
pub const AIM_ZOOM: f32 = 0.10;
pub const AIM_TIME: f64 = 0.22;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Dash,
    Cast,
}

#[derive(Clone, Copy, Debug)]
pub struct Fx {
    pub kind: Kind,
    pub at: u64,
    pub strafe: f32,
    pub power: f32,
}

/// Запись движка `{seq, kind, strafe, power}`: номер и сам толчок. Незнакомый вид — только номер.
pub fn read(v: &Value, now: u64) -> Option<(u64, Option<Fx>)> {
    let dto = CameraFxDto::from_value(v)?;
    let kind = match dto.kind {
        CameraFxKind::Dash => Kind::Dash,
        CameraFxKind::Cast | CameraFxKind::Ring => Kind::Cast,
        CameraFxKind::Unknown => return Some((dto.seq, None)),
    };
    Some((dto.seq, Some(Fx { kind, at: now, strafe: dto.strafe.clamp(-1.0, 1.0), power: dto.power.clamp(0.0, 2.0) })))
}

impl Fx {
    /// Быстро нарастает и мягко спадает, к концу срока — ровно ноль.
    fn wave(&self, now: u64) -> f32 {
        let age = now.saturating_sub(self.at);
        if self.kind != Kind::Dash || age >= DASH_MS {
            return 0.0;
        }
        let age = age as f64;
        (smooth(0.0, DASH_RISE, age) * (1.0 - smooth(DASH_RISE, DASH_MS as f64, age))) as f32
    }

    /// Сколько градусов прибавить к полю зрения.
    pub fn fov(&self, now: u64) -> f32 {
        DASH_FOV * self.wave(now)
    }

    /// Крен в сторону рывка: вправо (`strafe` > 0) — горизонт клонится, как при наклоне головы вправо.
    pub fn roll(&self, now: u64) -> f32 {
        DASH_ROLL * self.strafe * self.wave(now)
    }

    /// Отдача чар: камера коротко вскидывается и возвращается.
    pub fn kick(&self, now: u64) -> f32 {
        let age = now.saturating_sub(self.at);
        if self.kind != Kind::Cast || age >= CAST_MS {
            return 0.0;
        }
        let k = age as f32 / CAST_MS as f32;
        CAST_KICK * self.power.max(0.25) * 6.75 * k * (1.0 - k).powi(2)
    }

    pub fn over(&self, now: u64) -> bool {
        now.saturating_sub(self.at) >= DASH_MS.max(CAST_MS)
    }
}

/// Доля прицельного приближения ровным ходом к `target`: вход и выход за `AIM_TIME`.
pub fn approach(k: f64, target: f64, dt: f64) -> f64 {
    let step = (dt / AIM_TIME).max(0.0);
    if target > k { (k + step).min(target) } else { (k - step).max(target) }
}

/// Множитель поля зрения при доле приближения `k`: плавно в начале и в конце.
pub fn aim(k: f64) -> f32 {
    1.0 - AIM_ZOOM * smooth(0.0, 1.0, k) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    #[test]
    fn a_dash_widens_and_tilts_the_view_for_a_moment() {
        let (seq, fx) = read(&json!({"seq": 7, "kind": "dash", "strafe": 1.0, "power": 1.0}), 1000).unwrap();
        let fx = fx.unwrap();
        assert_eq!((seq, fx.kind), (7, Kind::Dash));
        assert_eq!(fx.fov(1000), 0.0);
        assert!((fx.fov(1045) - DASH_FOV).abs() < 1e-4, "вершина ровно +9°");
        assert!((fx.roll(1045) - DASH_ROLL).abs() < 1e-4);
        let mut last = DASH_FOV;
        for t in (1050..1240).step_by(10) {
            let now = fx.fov(t);
            assert!(now <= last && now >= 0.0, "спадает без рывков");
            last = now;
        }
        assert_eq!(fx.fov(1240), 0.0);
        assert_eq!(fx.kick(1060), 0.0, "рывок без отдачи");
        assert!(fx.over(1240));
        let left = read(&json!({"seq": 8, "kind": "dash", "strafe": -1}), 0).unwrap().1.unwrap();
        assert!(left.roll(45) < -2.4);
        let ahead = read(&json!({"seq": 9, "kind": "dash"}), 0).unwrap().1.unwrap();
        assert_eq!(ahead.roll(45), 0.0);
    }

    #[test]
    fn spells_kick_by_their_power_and_strange_records_do_nothing() {
        let weak = read(&json!({"seq": 1, "kind": "cast", "power": 0.5}), 0).unwrap().1.unwrap();
        let strong = read(&json!({"seq": 2, "kind": "ring", "power": 1.5}), 0).unwrap().1.unwrap();
        assert!(strong.kick(45) > weak.kick(45) && weak.kick(45) > 0.0);
        assert_eq!((strong.kick(0), strong.kick(140), strong.fov(45), strong.roll(45)), (0.0, 0.0, 0.0, 0.0));
        assert!(strong.kick(47) <= 1.3, "микро-отдача, не тряска");
        assert!(matches!(read(&json!({"seq": 3, "kind": "boom"}), 0), Some((3, None))));
        assert!(read(&json!({"kind": "dash"}), 0).is_none());
        let wild = read(&json!({"seq": 4, "kind": "dash", "strafe": 40, "power": "x"}), 0).unwrap().1.unwrap();
        assert!(wild.roll(45) <= DASH_ROLL);
    }

    #[test]
    fn the_bow_zoom_comes_and_goes_smoothly() {
        let dt = 1.0 / 60.0;
        let (mut k, mut fov) = (0.0, aim(0.0));
        assert_eq!(fov, 1.0);
        let mut frames = 0;
        while k < 1.0 {
            k = approach(k, 1.0, dt);
            let now = aim(k);
            assert!(now <= fov && fov - now < 0.012, "без скачков: {fov} → {now}");
            fov = now;
            frames += 1;
        }
        assert!((fov - (1.0 - AIM_ZOOM)).abs() < 1e-6 && (12..=15).contains(&frames), "{frames}");
        // Выход такой же ровный, и посреди входа разворачивается без скачка.
        k = approach(approach(k, 0.0, 0.1), 1.0, dt);
        assert!(k > 0.5 && k < 1.0);
        for _ in 0..40 {
            let was = aim(k);
            k = approach(k, 0.0, dt);
            assert!(aim(k) >= was && aim(k) - was < 0.012);
        }
        assert_eq!(aim(k), 1.0);
    }
}
