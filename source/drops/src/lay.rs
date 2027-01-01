//! Где и как вещь ложится: щупает землю под серединой и краями и выбирает поворот, при котором
//! вещь не висит, не проваливается и не торчит из стены.
use crate::turn::*;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

/// Земля вокруг вещи; высоты от её места, блоки.
pub trait Ground {
    /// Верх земли под точкой. Ничего — точка внутри стены.
    fn top(&self, x: f32, z: f32) -> Option<f32>;
    /// Сколько свободно от `from` в сторону `by` на небольшой высоте: доля пути до 1.
    fn free(&self, from: [f32; 2], by: [f32; 2]) -> f32;
}

/// Ступень выше этой — уже стена.
pub const STEP: f32 = 0.6;
/// Ниже этого земля не ищется.
pub const DEEP: f32 = 1.3;
const STEEP: f32 = 1.2;

/// Форма: оси вещи (длинная, поперечная, вверх) и полуразмеры по ним.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub axes: [V3; 3],
    pub half: V3,
}

/// Опора вдоль одной линии: высота посередине и наклон. Точки — (место, высота), среди мест есть 0.
fn prop(points: &[(f32, f32)]) -> (f32, f32) {
    let mut mid = f32::MIN;
    for a in points.iter().filter(|p| p.0 <= 0.0) {
        for b in points.iter().filter(|p| p.0 >= 0.0) {
            let k = if b.0 - a.0 > 1e-6 { -a.0 / (b.0 - a.0) } else { 0.0 };
            mid = mid.max(a.1 + (b.1 - a.1) * k);
        }
    }
    let low = points.iter().filter(|p| p.0 > 0.0).map(|p| (p.1 - mid) / p.0).fold(f32::MIN, f32::max);
    let high = points.iter().filter(|p| p.0 < 0.0).map(|p| (p.1 - mid) / p.0).fold(f32::MAX, f32::min);
    (mid, 0f32.max(low).min(high))
}

/// Место середины вещи и её поворот. `yaw` — любимый угол, радианы; к нему прибавляются запасные.
pub fn lay(g: &impl Ground, shape: &Shape, yaw: f32, spares: bool) -> (V3, Quat) {
    // Вещь держится за край блока углом: середину сдвигаем туда, где под ней земля.
    let firm = |x: f32, z: f32| g.top(x, z).is_some_and(|h| h.abs() < 0.12);
    let mut base = [0.0; 2];
    if !firm(0.0, 0.0) {
        let around = (0..8).map(|i| (i as f32 * FRAC_PI_4).sin_cos()).map(|(s, c)| [c * 0.15, s * 0.15]);
        base = around.into_iter().find(|p| firm(p[0], p[1])).unwrap_or(base);
    }
    let [l, w, t] = shape.half;
    let mut best: Option<(f32, V3, Quat)> = None;
    for (i, more) in [0.0, FRAC_PI_4, -FRAC_PI_4, FRAC_PI_2].into_iter().enumerate() {
        let (s, c) = (yaw + more).sin_cos();
        let (d, e) = ([c, s], [-s, c]);
        let mut at = base;
        let mut cost = i as f32 * 0.03;
        for (dir, half) in [(d, l), (e, w)] {
            // До стены с каждой стороны; низкую ступень вещь накрывает.
            let room = |sign: f32| {
                let by = [dir[0] * half * sign, dir[1] * half * sign];
                if g.top(at[0] + by[0], at[1] + by[1]).is_some() && g.free(at, by) >= 1.0 { half } else { half * g.free(at, by) }
            };
            let (ahead, behind) = (half - room(1.0), half - room(-1.0));
            at = [at[0] - dir[0] * (ahead - behind), at[1] - dir[1] * (ahead - behind)];
            cost += (ahead - behind).abs() * 2.0 + ahead.min(behind) * 12.0;
        }
        let line = |dir: [f32; 2], half: f32| {
            let mut points = [(0.0, 0.0); 13];
            for (n, p) in points.iter_mut().enumerate() {
                let s = (n as f32 - 6.0) / 6.0 * half;
                *p = (s, g.top(at[0] + dir[0] * s, at[1] + dir[1] * s).unwrap_or(0.0));
            }
            prop(&points)
        };
        let ((h, a), (k, b)) = (line(d, l), line(e, w));
        let (a, b) = (a.clamp(-STEEP, STEEP), b.clamp(-STEEP, STEEP));
        cost += a.abs() + b.abs();
        if best.as_ref().is_none_or(|x| cost < x.0) {
            let long = unit([d[0], a, d[1]]);
            let up = unit(cross([e[0], b, e[1]], long));
            let up = if up[1] < 0.0 { mul(up, -1.0) } else { up };
            let q = Quat::between(shape.axes, [long, cross(up, long), up]);
            best = Some((cost, add([at[0], h.max(k) + 0.002, at[1]], mul(up, t)), q));
        }
        if !spares || cost < 0.05 + i as f32 * 0.03 {
            break;
        }
    }
    best.map_or(([0.0, t, 0.0], Quat::ONE), |b| (b.1, b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWORD: Shape = Shape { axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], half: [0.6, 0.1, 0.02] };

    struct Hills<F: Fn(f32, f32) -> f32>(F);

    impl<F: Fn(f32, f32) -> f32> Ground for Hills<F> {
        fn top(&self, x: f32, z: f32) -> Option<f32> {
            Some((self.0)(x, z)).filter(|h| *h < STEP)
        }
        fn free(&self, from: [f32; 2], by: [f32; 2]) -> f32 {
            (0..=100).map(|i| i as f32 / 100.0).find(|k| (self.0)(from[0] + by[0] * k, from[1] + by[1] * k) >= STEP).unwrap_or(1.0)
        }
    }

    /// Насколько вещь висит (больше нуля) или проваливается в самом низком месте.
    fn gap(g: &impl Ground, at: V3, q: Quat) -> f32 {
        (-10..=10)
            .map(|i| add(at, q.turn([i as f32 * 0.06, 0.0, -0.02])))
            .map(|p| p[1] - g.top(p[0], p[2]).unwrap_or(9.0))
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn flat_ground_keeps_the_own_angle() {
        let (at, q) = lay(&Hills(|_, _| 0.0), &SWORD, 1.0, true);
        assert!((at[1] - 0.022).abs() < 1e-4 && (q.turn([0.0, 0.0, 1.0])[1] - 1.0).abs() < 1e-4);
        let long = q.turn([1.0, 0.0, 0.0]);
        assert!((long[2].atan2(long[0]) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn stairs_hold_it_without_gaps() {
        // Ступени по полблока поперёк x, вещь лежит на средней.
        for (shift, yaw) in [(0.0, 0.0), (0.2, 0.3), (-0.2, 0.0), (0.1, 1.5), (0.0, 0.8)] {
            let g = Hills(move |x, _| ((x + shift + 0.25) / 0.5).floor() * 0.5);
            let (at, q) = lay(&g, &SWORD, yaw, true);
            let gap = gap(&g, at, q);
            assert!(gap > -0.04 && gap < 0.04, "{shift} {yaw}: {gap}");
        }
    }

    #[test]
    fn a_wall_pushes_it_out_and_an_edge_holds_the_middle() {
        let wall = Hills(|x, _| if x > 0.2 { 1.0 } else { 0.0 });
        let (at, q) = lay(&wall, &SWORD, 0.0, false);
        assert!(at[0] + q.turn([0.6, 0.0, 0.0])[0] < 0.23, "{at:?}");
        let edge = Hills(|x, _| if x > -0.1 { -1.3 } else { 0.0 });
        let (at, q) = lay(&edge, &SWORD, 0.0, true);
        assert!(at[0] < -0.1 && at[1].abs() < 0.05 && q.turn([0.0, 0.0, 1.0])[1] > 0.95, "{at:?}");
    }
}
