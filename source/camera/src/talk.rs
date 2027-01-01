//! Во время разговора меняется только картинка. Серверный прицел остаётся на месте.
use super::{State, rig::*, tune::*};
use mod_api::*;

const SEAT_DROP: f64 = 0.32;

#[derive(Default)]
pub struct View {
    pub k: f64,
    first: Option<V3>,
    back: V3,
    min_fov: f64,
    direction: [f64; 2],
    lost: bool,
    seated: bool,
}

impl View {
    pub fn fov(&self, degrees: f32) -> f32 {
        degrees + (self.min_fov as f32 - degrees).max(0.) * smooth(0., 1., self.k) as f32
    }

    fn frame(&mut self, open: bool, eye: V3, face: Option<V3>, dt: f64, pose: (V3, f64, f64), route: (&[Box6], V3)) -> (V3, f64, f64) {
        let (walls, shoulder) = route;
        // Выбираем место один раз: шаг собеседника не должен толкать камеру.
        if open
            && self.first.is_none()
            && let Some(face) = face.filter(|f| len(sub(*f, eye)) <= 5.)
        {
            let [x, _, z] = sub(eye, face);
            let dist = x.hypot(z);
            if dist > 1e-6 && dist < TALK_DISTANCE {
                self.back = mul([x, 0., z], (TALK_DISTANCE - dist) / dist);
            }
        }
        let back = len(self.back);
        let mut target = eye;
        if back > 1e-6 {
            let dir = mul(self.back, 1. / back);
            target = add(eye, mul(dir, sweep(walls, eye, dir, back, WALL_GAP)));
        }
        if open {
            self.follow(target, face, dt);
            if self.first.is_none() {
                self.direction = [pose.1, pose.2];
            }
            self.k = (self.k + dt / TALK_TIME).min(1.);
        } else {
            self.k -= dt / TALK_RETURN;
            if self.k <= 0. {
                *self = View::default();
                return pose;
            }
        }
        let k = smooth(0., 1., self.k);
        let [yaw, pitch] = self.direction;
        // При закрытой прямой сначала обходим прилавок через плечо и только от глаз отступаем назад.
        let path = sub(target, pose.0);
        let far = len(path);
        let at = if far < 1e-6 || sweep(walls, pose.0, mul(path, 1. / far), far, WALL_GAP) >= far - 1e-6 {
            mix(pose.0, target, k)
        } else {
            let a = len(sub(shoulder, pose.0)) + len(sub(eye, shoulder));
            let b = len(sub(target, eye));
            let along = (a + b) * k;
            if along < a { clear_path(walls, shoulder, pose.0, eye, along / a) } else { mix(eye, target, (along - a) / b.max(1e-6)) }
        };
        (at, pose.1 + turn(pose.1, yaw) * k, pose.2 + (pitch - pose.2) * k)
    }

    fn follow(&mut self, eye: V3, face: Option<V3>, dt: f64) {
        if self.lost {
            return;
        }
        let Some(face) = face else {
            self.lost = self.first.is_some();
            return;
        };
        let d = sub(face, eye);
        if len(d) > 5. || self.first.is_some_and(|start| len(sub(face, start)) > 1.5) {
            self.lost = true;
            return;
        }
        let [yaw, pitch] = angles(d);
        // Над глазами оставляем макушку, имя и запас на мелкие движения. На скамье
        // глаза ниже, а табличка остаётся на прежней высоте. У стены сначала
        // поднимаем взгляд, затем при необходимости расширяем поле зрения.
        let name = angles(add(d, [0., 0.85 + if self.seated { SEAT_DROP } else { 0. }, 0.]))[1];
        let span = pitch - name;
        let lift = TALK_LIFT.min((30. - span).max(2.)).min(50. - span);
        let pitch = (pitch + lift).clamp(-89., 89.);
        self.min_fov = (2. * (pitch - name + 5.)).min(110.);
        if self.first.is_none() {
            self.first = Some(face);
            self.direction = [yaw, pitch];
            return;
        }
        let [y, p] = self.direction;
        let (dy, dp) = (turn(y, yaw), pitch - p);
        let angle = dy.hypot(dp);
        if angle <= TALK_ZONE {
            return;
        }
        // Вдали от цели поворот равномерный, у границы допуска — экспоненциальный.
        // Если за кадр пересекли границу, сглаживаем только остаток времени.
        let error = angle - TALK_ZONE;
        let fast = ((error / TALK_SPEED - TALK_FOLLOW).max(0.)).min(dt);
        let step = fast * TALK_SPEED;
        let k = (step + (error - step) * ease(dt - fast, TALK_FOLLOW)) / angle;
        self.direction = [y + dy * k, p + dp * k];
    }
}

impl State {
    pub(super) fn talk(&mut self, host: &dyn ClientHost, partial: f32, dt: f64, pose: (V3, f64, f64)) -> (V3, f64, f64) {
        if self.talk.is_none() && self.dialog.k == 0. {
            return pose;
        }
        let Some(me) = host.local_player().map(PlayerRef::entity) else { return pose };
        let (Some(feet), Some(high)) = (me.position_at(host, partial), me.eye_height(host)) else { return pose };
        let eye = add(feet, [0., high, 0.]);
        let face = self.talk.and_then(|id| {
            let npc = host.entity(id)?;
            let at = npc.position_at(host, partial)?;
            // На скамье ноги согнуты, но высота глаз самого существа
            // остаётся прежней. Ступень сиденья определяем один раз.
            if self.dialog.first.is_none() {
                let seat = add(at, [0., 0.3, 0.]).map(|v| v.floor() as i32);
                self.dialog.seated = host.level(host.dimension())?.block(host, seat).is_some_and(|b| b.id(host).ends_with("_stairs"));
            }
            let height = npc.eye_height(host)? - if self.dialog.seated { SEAT_DROP } else { 0. };
            Some(add(at, [0., height, 0.]))
        });
        let shoulder = if self.on {
            self.rig.shoulder(pose.1, pose.2)
        } else {
            // В первом лице обычная камера не собирает стены вокруг героя.
            let Some(level) = host.level(host.dimension()) else { return pose };
            let span = [TALK_DISTANCE + WALL_GAP, WALL_GAP, TALK_DISTANCE + WALL_GAP];
            self.scene.boxes(host, level, sub(eye, span), add(eye, span), &mut self.boxes);
            eye
        };
        let route = (self.boxes.solid.as_slice(), shoulder);
        self.dialog.frame(self.talk.is_some(), eye, face, dt, pose, route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_legs_of_the_conversation_clear_the_pillar() {
        let mut view = View::default();
        let pose = ([-0.8, 1.7, -3.2], 0., 0.);
        let eye = [0., 1.62, 0.];
        let shoulder = [-0.8, 1.7, 0.];
        let pillar = [[-0.55, 0., -1.95, 0.1, 3., -1.05]];
        let mut last = pose.0;
        for open in [true, false] {
            for _ in 0..=30 {
                let dt = if open { TALK_TIME } else { TALK_RETURN } / 30.;
                let (at, _, _) = view.frame(open, eye, None, dt, pose, (&pillar, shoulder));
                let step = sub(at, last);
                let d = len(step);
                assert!(d < 0.21, "скачок {last:?} → {at:?}");
                if d > 1e-8 {
                    assert!(sweep(&pillar, last, mul(step, 1. / d), d, WALL_GAP) >= d - 1e-8);
                }
                last = at;
            }
            assert!(len(sub(last, if open { eye } else { pose.0 })) < 1e-8);
        }
    }

    #[test]
    fn both_views_reach_the_same_distance_in_a_quarter_second() {
        let eye = [0., 1.62, 0.];
        for from in [eye, [-0.68, 1.8, -3.2]] {
            let mut view = View::default();
            let pose = (from, 14., 8.);
            for frame in 1..=16 {
                let (at, yaw, pitch) = view.frame(true, eye, Some([0., 1., 2.]), 1. / 60., pose, (&[], eye));
                if frame == 14 && from != eye {
                    assert!(at[2] < 0.);
                }
                if frame >= 15 {
                    assert!((at[2] + TALK_DISTANCE - 2.).abs() < 1e-8 && yaw.abs() < 1e-8);
                    assert!(pitch > TALK_LIFT);
                }
            }
            assert_eq!(view.frame(false, eye, None, TALK_RETURN, pose, (&[], eye)), pose);
        }
    }

    #[test]
    fn close_conversations_leave_room_for_the_name_even_against_a_wall() {
        let eye = [0., 1.62, 0.];
        let wall = [[-2., 0., -1., 2., 3., -0.31]];
        for walls in [&[][..], wall.as_slice()] {
            for seated in [false, true] {
                for distance in [0.6, 1., 1.5, 2.8] {
                    let mut view = View { seated, ..Default::default() };
                    let face = [0., if seated { 1.3 } else { 1.62 }, distance];
                    let pose = (eye, 0., 0.);
                    let (at, _, pitch) = view.frame(true, eye, Some(face), TALK_TIME, pose, (walls, eye));
                    assert!(walls.is_empty() || at[2] >= -0.31 + WALL_GAP - 1e-8);
                    assert!(!walls.is_empty() || (distance - at[2] - distance.max(TALK_DISTANCE)).abs() < 1e-8);
                    let half = f64::from(view.fov(70.)) / 2.;
                    let name = [0., 2.47, distance];
                    assert!(pitch - angles(sub(name, at))[1] <= half - 4.9);
                    assert!((pitch - angles(sub(face, at))[1]).abs() < half);
                    assert_eq!(view.frame(false, eye, None, TALK_RETURN, pose, (walls, eye)), pose);
                    assert_eq!(view.fov(70.), 70.);
                }
            }
        }
    }

    #[test]
    fn small_steps_and_departure_leave_the_view_alone() {
        let mut v = View::default();
        v.follow([0.; 3], Some([0., 0., 2.]), 0.5);
        let initial = v.direction;
        for x in [0.04, -0.05, 2., 0.6] {
            v.follow([0.; 3], Some([x, 0., 2.]), 0.5);
            assert_eq!(v.direction, initial);
        }
        assert!(v.lost);
        let mut v = View::default();
        v.follow([0.; 3], Some([0., 0., 2.]), 0.);
        v.follow([0.; 3], None, 0.1);
        assert!(v.lost);
    }
    #[test]
    fn follows_across_north_at_the_same_speed_at_any_frame_rate() {
        for fps in [20, 30, 60, 144] {
            let mut v = View::default();
            v.follow([0.; 3], Some(forward(165., 0.)), 0.);
            let dt = 1. / f64::from(fps);
            for _ in 0..fps {
                let [y, p] = v.direction;
                v.follow([0.; 3], Some(forward(-155., -20.)), dt);
                assert!((y - v.direction[0]).hypot(p - v.direction[1]) <= TALK_SPEED * dt + 1e-8);
            }
            let mut once = View::default();
            once.follow([0.; 3], Some(forward(165., 0.)), 0.);
            once.follow([0.; 3], Some(forward(-155., -20.)), 1.);
            assert!(v.direction[0] > 198.);
            assert!((v.direction[0] - once.direction[0]).abs() < 1e-8);
        }
    }
}
