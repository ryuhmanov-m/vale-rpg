//! Внутри ли герой. Из глаз во все стороны идём по блокам под крышей: упёрлись в стену — с этой
//! стороны закрыто, крыша кончилась — открыто. Навес, дерево, мост и стена рядом закрыты лишь отчасти.
use crate::tune::*;
use std::collections::HashMap;

const RAYS: usize = 16;

/// `wall` — стена ли блок (листва и ограды — нет), `eye` — блок глаз, `was` — прежний ответ.
pub fn indoors(eye: [i32; 3], was: bool, mut wall: impl FnMut([i32; 3]) -> bool) -> bool {
    let mut roofs = HashMap::new();
    let mut roof = |x: i32, z: i32, wall: &mut dyn FnMut([i32; 3]) -> bool| {
        *roofs.entry((x, z)).or_insert_with(|| (1..=INSIDE_ROOF).find(|up| wall([x, eye[1] + up, z])))
    };
    if roof(eye[0], eye[2], &mut wall).is_none() {
        return false;
    }
    let (mut closed, mut high, mut count) = (0, 0, 0);
    for ray in 0..RAYS {
        let (s, c) = ((ray as f64 + 0.5) / RAYS as f64 * std::f64::consts::TAU).sin_cos();
        let mut open = false;
        for step in 1..=INSIDE_WALLS {
            let at = |v: i32, d: f64| (f64::from(v) + 0.5 + d * f64::from(step)).floor() as i32;
            let (x, z) = (at(eye[0], c), at(eye[2], s));
            if wall([x, eye[1], z]) {
                break;
            }
            let Some(up) = roof(x, z, &mut wall) else {
                open = true;
                break;
            };
            high += up;
            count += 1;
        }
        closed += usize::from(!open);
    }
    let share = closed as f64 / RAYS as f64;
    let height = if count > 0 { f64::from(high) / f64::from(count) } else { 1.0 };
    if was { share >= INSIDE_LEAVE && height < INSIDE_HIGH } else { share >= INSIDE_ENTER && height < INSIDE_LOW }
}

/// Насколько камера въехала в глаза и насколько поднята рука, при доле пути `k`.
pub fn way(k: f64) -> (f64, f64) {
    (crate::rig::smooth(0.0, 1.0 - INSIDE_HAND, k), crate::rig::smooth(1.0 - INSIDE_HAND, 1.0, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Дом: стены по краю `w`×`d` от нуля, дверь в стене z=0 посередине, потолок на `h`.
    fn house(w: i32, d: i32, h: i32) -> impl Fn([i32; 3]) -> bool {
        move |[x, y, z]| {
            let within = (0..w).contains(&x) && (0..d).contains(&z);
            let edge = x == 0 || z == 0 || x == w - 1 || z == d - 1;
            within && (y == h || edge && (0..h).contains(&y) && !(x == w / 2 && z == 0 && y < 2))
        }
    }

    #[test]
    fn a_house_is_inside_and_the_doorway_keeps_what_was() {
        let home = house(9, 8, 4);
        for was in [false, true] {
            assert!(indoors([4, 1, 4], was, &home) && indoors([4, 1, 2], was, &home) && indoors([1, 1, 6], was, &home));
            assert!(indoors([4, 1, 0], was, &home) == was, "в проёме");
            assert!(!indoors([4, 1, -1], was, &home), "за порогом");
        }
        assert!(indoors([15, 1, 6], false, house(30, 12, 5)), "большой зал с обычным потолком");
        assert!(!indoors([10, 1, 10], false, house(20, 20, 16)), "храм");
        assert!(indoors([2, 1, 2], false, house(4, 4, 4)), "каморка");
    }

    #[test]
    fn sheds_trees_bridges_and_walls_are_outside() {
        for was in [false, true] {
            assert!(!indoors([4, 1, 4], was, |[x, y, z]| y == 4 && (0..9).contains(&x) && (0..9).contains(&z)), "навес");
            assert!(
                !indoors([4, 1, 1], was, |[x, y, z]| (0..9).contains(&x) && (y == 4 && (0..3).contains(&z) || z == 3 && y < 4)),
                "навес у стены"
            );
            assert!(!indoors([0, 1, 0], was, |[_, y, z]| z == 1 && y < 9), "у стены");
            assert!(!indoors([0, 1, 0], was, |_| false), "поле и дерево");
        }
        assert!(!indoors([0, 1, 0], false, |[x, y, z]| z.abs() < 3 && (y == 3 || x.abs() == 3 && y < 3)), "под мостом");
        assert!(indoors([0, 1, 0], false, |[x, y, z]| y >= 3 || x * x + z * z > 9 && z < 5), "пещера");
    }

    #[test]
    fn the_hand_waits_for_the_camera() {
        assert!(way(0.0) == (0.0, 0.0) && way(1.0) == (1.0, 1.0));
        assert!(way(1.0 - INSIDE_HAND) == (1.0, 0.0));
    }
}
