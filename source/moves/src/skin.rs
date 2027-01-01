//! Свой облик выбирает движок. У другого игрока resolve_player_skin не вызывается.
//! Подменяем кожу (и гнущиеся конечности локального игрока), оставляя игре доспехи, плащ и предметы.
use crate::draw::put;
use crate::rig::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static OTHERS: LazyLock<Mutex<HashMap<u32, String>>> = LazyLock::new(Mutex::default);
static LOCAL: Mutex<String> = Mutex::new(String::new());

/// Микросмещения сегментов конечности в точках модели: убирают z-fighting
/// между плечом, предплечьем и заглушкой сустава при сгибе.
const SHOULDER_X_NUDGE: f32 = 0.02;
const UPPER_Z_INSET: f32 = 0.015;
const FORE_INSET: f32 = 0.025;
const CAP_X_INSET: f32 = 0.05;

#[derive(Clone, Copy, Debug)]
struct LimbBoxes {
    upper: ([f32; 3], [f32; 3]),
    lower: ([f32; 3], [f32; 3]),
    bridge: ([f32; 3], [f32; 3]),
}

fn limb_boxes([x, y, z]: [f32; 3], [w, h, d]: [f32; 3], grow: f32, bend: f32, x_nudge: f32) -> LimbBoxes {
    let joint = y + 6.0;
    let x0 = x + x_nudge - grow;
    let x1 = x + x_nudge + w + grow;
    let z0 = z - grow + UPPER_Z_INSET;
    let z1 = z + d + grow - UPPER_Z_INSET;
    let upper = ([x0, y - grow, z0], [x1, joint, z1]);
    let lower = ([x0 + FORE_INSET, joint, z0 + FORE_INSET], [x1 - FORE_INSET, y + h + grow, z1 - FORE_INSET]);
    let half_angle = (bend * 0.5).abs();
    let r_z = (z1 - z0) * 0.5;
    let z_center = (z0 + z1) * 0.5;
    // Заглушка соединяет внешние кромки плеча и предплечья по хорде биссектрисы без щели и без выступов.
    let y_half = r_z * half_angle.sin() + 0.03;
    let z_half = (r_z - 0.01) * half_angle.cos();
    let bridge = ([x0 + CAP_X_INSET, joint - y_half, z_center - z_half], [x1 - CAP_X_INSET, joint + y_half, z_center + z_half]);
    LimbBoxes { upper, lower, bridge }
}

pub fn set(entity: u32, image: &str) {
    let mut skins = OTHERS.lock().unwrap();
    // Здесь развёртка широкорукого героя истории. Облик учётной записи остаётся игре.
    if image.starts_with("common:textures/entity/hero/") && image.ends_with(".png") {
        skins.insert(entity, image.replacen("textures/", "", 1).trim_end_matches(".png").into());
    } else {
        skins.remove(&entity);
    }
}

pub fn set_local(image: &str) {
    let name = image.replacen("textures/", "", 1);
    *LOCAL.lock().unwrap() = name.trim_end_matches(".png").trim_start_matches("minecraft:").to_string();
}

pub fn forget() {
    OTHERS.lock().unwrap().clear();
    LOCAL.lock().unwrap().clear();
}

#[allow(clippy::too_many_arguments)]
fn draw_part<'a>(
    draw: &mut dyn BlockEntityDrawContext,
    sprite: &'a str,
    i: usize,
    base: [f32; 2],
    outer: [f32; 2],
    [x, y, z]: [f32; 3],
    [w, h, d]: [f32; 3],
    body: &Body,
    tint: u32,
) -> bool {
    draw.push();
    put(draw, &body.parts[i]);
    let mut shown = true;
    let x_nudge = match i {
        RIGHT_ARM => -SHOULDER_X_NUDGE,
        LEFT_ARM => SHOULDER_X_NUDGE,
        _ => 0.0,
    };
    let bend = if i >= RIGHT_ARM { body.bends[i - RIGHT_ARM] } else { 0.0 };
    for ([u, v], grow) in [(base, 0.0), (outer, if i == HEAD { 0.5 } else { 0.25 })] {
        let face = |left: f32, top: f32, width: f32, height: f32| {
            Some(CubeFace::new(sprite).with_uv([u + left, v + top, u + left + width, v + top + height].map(|n| n * 0.25)))
        };
        let box_faces = |a: f32, b: f32, top: Option<CubeFace<'a>>, bottom: Option<CubeFace<'a>>| -> [Option<CubeFace<'a>>; 6] {
            let side = |s, width| face(s, d + a, width, b - a);
            [top, bottom, side(d, w), side(2. * d + w, w), side(0., d), side(d + w, d)]
        };
        if bend.abs() < 0.01 {
            let z_in = if i >= RIGHT_ARM { UPPER_Z_INSET } else { 0.0 };
            shown &= draw.cube(
                [x + x_nudge - grow, y - grow, z - grow + z_in],
                [x + x_nudge + w + grow, y + h + grow, z + d + grow - z_in],
                box_faces(0.0, h, face(d, 0.0, w, d), face(d + w, 0.0, w, d)),
                tint,
            );
        } else {
            let joint = y + 6.0;
            let b = limb_boxes([x, y, z], [w, h, d], grow, bend, x_nudge);
            // Закрываем внутренние торцы стыка полосой текстуры сустава, чтобы сквозь сгиб не просвечивала пустота.
            let seam = face(d, d + 5.5, w, 1.0);
            shown &= draw.cube(b.upper.0, b.upper.1, box_faces(0.0, 6.0, face(d, 0.0, w, d), seam.clone()), tint);
            draw.push();
            draw.rotate_about([1.0, 0.0, 0.0], bend.to_degrees(), [0.0, joint / 16.0, 0.0]);
            shown &= draw.cube(b.lower.0, b.lower.1, box_faces(6.0, h, seam, face(d + w, 0.0, w, d)), tint);
            draw.pop();
            draw.push();
            draw.rotate_about([1.0, 0.0, 0.0], bend.to_degrees() * 0.5, [0.0, joint / 16.0, 0.0]);
            shown &= draw.cube(b.bridge.0, b.bridge.1, box_faces(5.0, 7.0, None, None), tint);
            draw.pop();
        }
    }
    draw.pop();
    shown
}

pub fn draw(host: &dyn ClientHost, event: &mut RenderPlayerPreEvent<'_>, body: &Body) {
    let skins = OTHERS.lock().unwrap();
    let Some(sprite) = skins.get(&event.player.id) else { return };
    if host.entity(event.player.id).is_none_or(|e| e.is_invisible(host) != Some(false)) {
        return;
    }
    let draw = &mut *event.draw;
    draw.push();
    draw.rotate_about([1., 0., 0.], 180., [0.; 3]);
    draw.scale([0.9375; 3]);
    draw.translate([0., -1.501, 0.]);
    put(draw, &body.root());
    let tint = if event.player.hurt_time > 0 { 0xff8888 } else { 0xffffff };
    let parts = [
        (HumanoidPart::Head, [0., 0.], [32., 0.], [-4., -8., -4.], [8., 8., 8.]),
        (HumanoidPart::Body, [16., 16.], [16., 32.], [-4., 0., -2.], [8., 12., 4.]),
        (HumanoidPart::RightArm, [40., 16.], [40., 32.], [-3., -2., -2.], [4., 12., 4.]),
        (HumanoidPart::LeftArm, [32., 48.], [48., 48.], [-1., -2., -2.], [4., 12., 4.]),
        (HumanoidPart::RightLeg, [0., 16.], [0., 32.], [-2., 0., -2.], [4., 12., 4.]),
        (HumanoidPart::LeftLeg, [16., 48.], [0., 48.], [-2., 0., -2.], [4., 12., 4.]),
    ];
    for (i, (part, base, outer, pos, size)) in parts.into_iter().enumerate() {
        if draw_part(draw, sprite, i, base, outer, pos, size, body, tint) {
            event.hidden.hide(part);
        }
    }
    draw.pop();
}

/// Локальный игрок от 3-го лица: рисуем гнущиеся руки и ноги сами, чтобы убрать дыры на локтях и z-fighting.
pub fn draw_local_limbs(host: &dyn ClientHost, event: &mut RenderPlayerPreEvent<'_>, body: &Body) {
    if host.entity(event.player.id).is_none_or(|e| e.is_invisible(host) != Some(false)) {
        return;
    }
    let local_story = LOCAL.lock().unwrap().clone();
    let arm_skin = host.local_player_arm_skin().map(|(s, slim)| (s.to_string(), slim));
    let mut candidates: Vec<(&str, bool)> = Vec::new();
    if !local_story.is_empty() {
        candidates.push((local_story.as_str(), false));
    }
    if let Some((s, slim)) = &arm_skin
        && !s.is_empty()
        && candidates.iter().all(|(c, _)| *c != s.as_str())
    {
        candidates.push((s.as_str(), *slim));
    }
    if candidates.is_empty() {
        return;
    }
    let draw = &mut *event.draw;
    draw.push();
    draw.rotate_about([1., 0., 0.], 180., [0.; 3]);
    draw.scale([0.9375; 3]);
    draw.translate([0., -1.501, 0.]);
    put(draw, &body.root());
    let tint = if event.player.hurt_time > 0 { 0xff8888 } else { 0xffffff };
    for (sprite, slim) in candidates {
        let (rw, rx) = if slim { (3.0, -2.0) } else { (4.0, -3.0) };
        let lw = if slim { 3.0 } else { 4.0 };
        let limbs = [
            (RIGHT_ARM, HumanoidPart::RightArm, [40., 16.], [40., 32.], [rx, -2., -2.], [rw, 12., 4.]),
            (LEFT_ARM, HumanoidPart::LeftArm, [32., 48.], [48., 48.], [-1., -2., -2.], [lw, 12., 4.]),
            (RIGHT_LEG, HumanoidPart::RightLeg, [0., 16.], [0., 32.], [-2., 0., -2.], [4., 12., 4.]),
            (LEFT_LEG, HumanoidPart::LeftLeg, [16., 48.], [0., 48.], [-2., 0., -2.], [4., 12., 4.]),
        ];
        let mut all_ok = true;
        for (i, part, base, outer, pos, size) in limbs {
            if draw_part(draw, sprite, i, base, outer, pos, size, body, tint) {
                event.hidden.hide(part);
            } else {
                all_ok = false;
            }
        }
        if all_ok {
            break;
        }
    }
    draw.pop();
}

pub fn forget_one(id: u32) {
    OTHERS.lock().unwrap().remove(&id);
}
#[cfg(test)]
pub fn has(id: u32) -> bool {
    OTHERS.lock().unwrap().contains_key(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elbow_segments_have_no_coplanar_side_faces_and_seal_outer_gap() {
        for deg in [10.0_f32, 35.0, 60.0, 90.0, 120.0] {
            let bend = -deg.to_radians();
            let mut x_planes = Vec::new();
            for grow in [0.0, 0.25] {
                let b = limb_boxes([-3.0, -2.0, -2.0], [4.0, 12.0, 4.0], grow, bend, -SHOULDER_X_NUDGE);
                // Все три боковые грани (верх, предплечье, заглушка) строго разделены по X.
                assert!(b.upper.0[0] < b.lower.0[0] && b.lower.0[0] < b.bridge.0[0]);
                assert!(b.upper.1[0] > b.lower.1[0] && b.lower.1[0] > b.bridge.1[0]);
                // Внутренняя сторона плеча не лежит в одной плоскости с торсом (x = +1 в осях правой руки).
                if grow == 0.0 {
                    assert!(b.upper.1[0] < 1.0 - 0.01);
                }
                x_planes.extend([b.upper.0[0], b.lower.0[0], b.bridge.0[0]]);
                // Заглушка перекрывает обе внешние кромки сгиба без зазора.
                let half = (bend * 0.5).abs();
                let r_z = (b.upper.1[2] - b.upper.0[2]) * 0.5;
                let need_y = r_z * half.sin();
                let got_y = (b.bridge.1[1] - b.bridge.0[1]) * 0.5;
                let got_z = (b.bridge.1[2] - b.bridge.0[2]) * 0.5;
                assert!(got_y > need_y, "deg={deg}, grow={grow}: got_y={got_y} <= {need_y}");
                assert!(got_z > 0.5 * r_z * half.cos(), "deg={deg}, grow={grow}: got_z={got_z}");
            }
            // Между внутренним и внешним слоем скина тоже нет совпадающих плоскостей.
            for (i, a) in x_planes.iter().enumerate() {
                for b in x_planes.iter().skip(i + 1) {
                    assert!((a - b).abs() > 0.01, "coplanar X planes at deg={deg}: {a} vs {b}");
                }
            }
        }
    }
}
