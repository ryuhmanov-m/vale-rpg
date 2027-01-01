//! Довести шаг до середины узкого проёма, не меняя прицел и положение героя.
use crate::rig::{Box6, V3, angles, forward, smooth, turn};

/// Ищем настоящее сужение: с обеих сторон есть столкновение, между ними
/// остаётся место для игрока. Открытая дверь занимает часть ширины проёма.
pub fn guide(feet: V3, yaw: f64, mut shapes: impl FnMut([i32; 3]) -> Vec<Box6>) -> Option<f64> {
    let dir = forward(yaw, 0.0);
    let floor = (feet[1] + 0.02).floor() as i32;
    for axis in [2, 0] {
        let side = 2 - axis;
        let speed = dir[axis].abs();
        if speed < 0.69 {
            continue;
        }
        let sign = dir[axis].signum();
        let start = feet[axis].floor() as i32;
        for row in [start - sign as i32, start, start + sign as i32, start + 2 * sign as i32] {
            let dist = (f64::from(row) + 0.5 - feet[axis]) * sign - 0.5;
            if !(-1.3..=1.65).contains(&dist) {
                continue;
            }
            let projected = feet[side] + dir[side] * dist.max(0.0) / speed;
            let col = projected.floor() as i32;
            let at = |i, y| if axis == 2 { [i, y, row] } else { [row, y, i] };
            let jamb = |b: &Box6| b[4] > 0.5 && b[axis + 3] - b[axis] >= 0.25;
            if !shapes(at(col - 1, floor)).iter().any(jamb) || !shapes(at(col + 1, floor)).iter().any(jamb) {
                continue;
            }
            let (mut lo, mut hi): (f64, f64) = (0.0, 1.0);
            for y in [floor, floor + 1] {
                for b in shapes(at(col, y)) {
                    if b[side] < 0.5 {
                        lo = lo.max(b[side + 3]);
                    } else {
                        hi = hi.min(b[side]);
                    }
                }
            }
            if hi - lo < 0.64 {
                continue;
            }
            let center = f64::from(col) + (lo + hi) * 0.5;
            let offset = center - feet[side];
            if (projected - center).abs() > 0.52 || offset.abs() > dist.max(0.0) * 1.15 + 0.4 {
                continue;
            }
            // До косяка сводим поперечную ошибку, на выходе возвращаем направление.
            let mut aim = [0.0; 3];
            aim[axis] = sign * (dist - 0.42).max(0.24);
            aim[side] = offset;
            let delta = turn(yaw, angles(aim)[0]);
            let k = 1.0 - smooth(1.0, 1.65, dist);
            return Some(yaw + delta.clamp(-55.0, 55.0) * k);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stone() -> Vec<Box6> {
        vec![[0., 0., 0., 1., 1., 1.]]
    }

    #[test]
    fn walk_along_a_wall_and_closed_doors_are_untouched() {
        for yaw in [60., 80., 90., 110.] {
            assert_eq!(guide([0.5, 0., -0.4], yaw, |[_, _, z]| if z == 0 { stone() } else { vec![] }), None);
        }
        assert_eq!(guide([0.5, 0., -0.4], 0., |[_, _, z]| if z == 0 { stone() } else { vec![] }), None);
        assert_eq!(guide([0.5, 0., -0.4], 0., |[x, _, z]| if z == 0 && x < 0 { stone() } else { vec![] }), None);
    }

    #[test]
    fn both_sides_both_axes_and_a_door_leaf() {
        for yaw in [0., 90., 180., 270.] {
            for angle in [-45., -25., -10., 10., 25., 45.] {
                let along = forward(yaw, 0.);
                let axis = if along[2].abs() > 0.5 { 2 } else { 0 };
                let side = 2 - axis;
                let ray = forward(yaw + angle, 0.);
                let mut feet = [0.5, 0., 0.5];
                feet[axis] -= along[axis] * 1.7;
                feet[side] -= ray[side] * 1.2 / ray[axis].abs();
                for _ in 0..22 {
                    let step = guide(feet, yaw + angle, |p| {
                        if p[axis] != 0 {
                            vec![]
                        } else if p[side] != 0 {
                            stone()
                        } else {
                            let mut b = stone();
                            b[0][side + 3] = 0.1875;
                            b
                        }
                    })
                    .unwrap_or(yaw + angle);
                    let d = forward(step, 0.);
                    for i in [0, 2] {
                        feet[i] += 0.15 * d[i];
                    }
                    if (-0.3..=1.3).contains(&feet[axis]) {
                        assert!((0.487..0.701).contains(&feet[side]), "{yaw} {angle}: {feet:?}");
                    }
                }
            }
        }
    }
}
