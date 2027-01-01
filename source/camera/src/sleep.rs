//! Один ракурс на всю ночь. Обычная камера остаётся в выбранном режиме,
//! поэтому на рассвете нет ни переключения лица, ни взгляда в потолок.
use crate::rig::*;
use crate::tune::WALL_GAP;
use mod_api::CameraPoseEvent;

#[derive(Clone, Copy)]
struct Shot {
    at: V3,
    yaw: f64,
    pitch: f64,
}

impl Shot {
    fn read(e: &CameraPoseEvent<'_>) -> Self {
        Self { at: *e.position, yaw: e.yaw.into(), pitch: e.pitch.into() }
    }

    fn between(self, to: Self, k: f64, solid: &[Box6], pivot: V3) -> Self {
        Self {
            at: clear_path(solid, pivot, self.at, to.at, k),
            yaw: self.yaw + turn(self.yaw, to.yaw) * k,
            pitch: self.pitch + (to.pitch - self.pitch) * k,
        }
    }
}

/// Сбоку и чуть от ног, со свободной стороны постели. Под самой крышей
/// или между стенами подбираем более низкий или крутой угол.
fn choose(focus: V3, facing: f64, was: f64, solid: &[Box6]) -> Shot {
    let mut shot = Shot { at: focus, yaw: was, pitch: 45. };
    let mut best = f64::NEG_INFINITY;
    for offset in [62., -62., 40., -40., 85., -85., 16., -16., 0.] {
        let yaw = facing + offset;
        for pitch in [38., 51., 27., 69., 84.] {
            let away = mul(forward(yaw, pitch), -1.);
            let far = sweep(solid, focus, away, 2.45, WALL_GAP);
            let score = far - (offset.abs() - 62.).abs() * 0.008 - turn(was, yaw).abs() * 0.006 - (pitch - 38.).abs() * 0.01;
            if score > best {
                shot = Shot { at: add(focus, mul(away, far)), yaw, pitch };
                best = score;
            }
        }
    }
    shot
}

#[derive(Default)]
pub struct View {
    last: Option<Shot>,
    bed: Option<Shot>,
    from: Option<Shot>,
    focus: V3,
    time: f64,
    seated: f64,
    wait: f64,
    pub arriving: bool,
}

impl View {
    /// Перенос к подушке и поза приходят разными пакетами. Не даём
    /// камере за это время оказаться у стены за изголовьем.
    pub fn expect_bed(&mut self) {
        self.wait = 0.3;
    }

    pub fn lying(&self) -> bool {
        self.bed.is_some()
    }

    pub fn follow(&mut self, chest: f32) {
        if self.lying() {
            self.seated = (f64::from(chest).to_degrees() / 69.).clamp(0., 1.);
        }
    }

    pub fn lie(&mut self, head: [i32; 3], facing: &str, solid: &[Box6]) {
        let yaw = match facing {
            "north" => 180.,
            "west" => 90.,
            "east" => -90.,
            _ => 0.,
        };
        self.wait = 0.;
        self.seated = 0.;
        self.focus = add(add(head.map(f64::from), [0.5, 0.85, 0.5]), mul(forward(yaw, 0.), -0.5));
        self.bed = Some(choose(self.focus, yaw, self.last.map_or(yaw, |s| s.yaw), solid));
        self.from = self.last;
        self.time = 0.;
    }

    pub fn rise(&mut self) {
        self.bed = None;
        self.from = self.last;
        self.time = 0.;
    }

    /// Рука появляется лишь в конце возврата к глазам.
    pub fn hand(&self) -> f64 {
        if self.arriving || self.lying() {
            0.
        } else if self.from.is_some() {
            smooth(0.42, 0.62, self.time)
        } else {
            1.
        }
    }

    pub fn place(&mut self, event: &mut CameraPoseEvent<'_>, dt: f64, solid: &[Box6]) {
        let mut to = self.bed.unwrap_or_else(|| Shot::read(event));
        let duration = if self.lying() { 0.65 } else { 0.42 };
        self.time += dt;
        if self.lying() && self.time > duration + 0.2 && self.seated > 0. {
            // Поднимаем взгляд вместе с героем. К тому времени, как он
            // сойдёт с кровати, камера уже смотрит поверх неё.
            let k = self.seated;
            let toward = forward(to.yaw, 0.);
            let distance = len(sub(to.at, self.focus)) * to.pitch.to_radians().cos();
            let travel = sweep(solid, to.at, toward, (distance - 0.42).max(0.) * k, WALL_GAP);
            to.at = add(to.at, mul(toward, travel));
            to.pitch *= 1. - k;
        }
        // Телепортация и смена места не должны вести камеру сквозь стены.
        self.wait = (self.wait - dt).max(0.);
        self.arriving = false;
        let current = if self.wait > 0.
            && let Some(last) = self.last
            && len(sub(last.at, to.at)) > 0.35
        {
            self.arriving = true;
            last
        } else if let Some(from) = self.from
            && self.time < duration + 0.2
            && len(sub(from.at, to.at)) < 8.
        {
            from.between(to, smooth(0., duration, self.time), solid, self.focus)
        } else {
            self.from = None;
            to
        };
        self.last = Some(current);
        *event.position = current.at;
        event.yaw = current.yaw as f32;
        event.pitch = current.pitch as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_sides_of_the_bed_and_a_low_ceiling() {
        for side in [-1., 1.] {
            let wall = if side > 0. { [0.6, -1., -4., 1.6, 3., 4.] } else { [-1.6, -1., -4., -0.6, 3., 4.] };
            let solid = [wall, [-5., 1.2, -5., 5., 2.2, 5.]];
            let shot = choose([0.; 3], 0., 0., &solid);
            assert!(shot.at[0] * side < -1. && shot.at[1] < 1.2 && len(shot.at) > 1.9);
            assert!(len(add(shot.at, mul(forward(shot.yaw, shot.pitch), len(shot.at)))) < 1e-6);
        }
    }
    #[test]
    fn waits_for_the_pose_then_keeps_the_same_view_until_rise() {
        let mut view = View::default();
        let eyes = [0.5, 1.62, -2.];
        let mut position = eyes;
        let mut frame = CameraPoseEvent { partial: 0., position: &mut position, yaw: 0., pitch: 30. };
        view.place(&mut frame, 0.02, &[]);
        view.expect_bed();
        *frame.position = [0.5, 0.86, 0.5];
        frame.yaw = 180.;
        view.place(&mut frame, 0.05, &[]);
        assert_eq!((*frame.position, frame.yaw), (eyes, 0.));
        assert_eq!(view.hand(), 0.);
        view.lie([0; 3], "south", &[]);
        view.place(&mut frame, 1., &[]);
        let bed = *frame.position;
        *frame.position = eyes;
        view.place(&mut frame, 10., &[]);
        assert_eq!(*frame.position, bed);
        assert_eq!(view.hand(), 0.);
        view.follow(69f32.to_radians());
        view.place(&mut frame, 0.4, &[]);
        assert!(frame.pitch < 1.);
        assert!(len(sub(*frame.position, bed)) > 1.);
        view.rise();
        *frame.position = eyes;
        view.place(&mut frame, 0.3, &[]);
        assert_eq!(view.hand(), 0.);
        *frame.position = eyes;
        view.place(&mut frame, 0.2, &[]);
        assert!((0.01..0.99).contains(&view.hand()));
        view.place(&mut frame, 0.3, &[]);
        assert_eq!((*frame.position, view.hand()), (eyes, 1.));
    }

    #[test]
    fn crosses_the_seam_without_a_spin() {
        let a = Shot { at: [0.; 3], yaw: 179., pitch: 40. };
        let b = Shot { at: [1.; 3], yaw: -179., pitch: 10. };
        let s = a.between(b, 0.5, &[], [0.; 3]);
        assert_eq!((s.at, s.yaw, s.pitch), ([0.5; 3], 180., 25.));
    }
}
