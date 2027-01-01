// Свет на блоках, людях и вещах. За основу взят свет самой игры (lightmap): поэтому погреба, зелье зрения,
// слепота и настройка яркости работают как обычно, а то, что рисуется мимо набора, не выбивается.

// <shadows>
override shadows: bool = true;
// </shadows>

// Затенение граней, которое игра уже вложила в цвет блока.
fn face_shade(n: vec3<f32>) -> f32 {
    let a = abs(n);
    if a.y > 0.99 { return select(0.2176, 1.0, n.y > 0.0); }
    if a.z > 0.99 { return 0.612; }
    if a.x > 0.99 { return 0.325; }
    return 1.0;
}

fn sun_reaches(position: vec3<f32>, normal: vec3<f32>, sky_light: f32) -> f32 {
    let open = smoothstep(0.72, 0.98, sky_light);
    // <shadows>
    if !shadows || frame.has_shadow == 0u || open <= 0.0 { return open; }
    let far = max(length(position.xz), abs(position.y)) / max(frame.shadow_distance, 1.0);
    if far >= 1.0 { return open; }
    let texel = frame.shadow_center_texel;
    let p = shadow_position(position + normal * (0.05 + texel * (1.2 + 5.0 * far)));
    let s = 0.9 / frame.shadow_resolution;
    var lit = 0.0;
    lit += textureSampleCompareLevel(shadow_map, shadow_sampler, p.xy + vec2<f32>(-s, -s * 0.4), p.z - 0.0002);
    lit += textureSampleCompareLevel(shadow_map, shadow_sampler, p.xy + vec2<f32>(s * 0.4, -s), p.z - 0.0002);
    lit += textureSampleCompareLevel(shadow_map, shadow_sampler, p.xy + vec2<f32>(s, s * 0.4), p.z - 0.0002);
    lit += textureSampleCompareLevel(shadow_map, shadow_sampler, p.xy + vec2<f32>(-s * 0.4, s), p.z - 0.0002);
    return mix(lit * 0.25, 1.0, smoothstep(0.8, 1.0, far)) * open;
    // </shadows>
}

// Игра считает свет факела в вершинах. Вблизи уточняем расстояние до него
// на самой поверхности. Если ярче соседний фонарь, его свет не ослабляем.
fn carried_light(position: vec3<f32>, block: f32) -> f32 {
    if frame.dynamic_light_count == 0u || !any(frame.held_item == vec2<u32>(1u)) { return 1.0; }
    let source = frame.dynamic_lights[0];
    let near = 1.0 - smoothstep(0.55, 1.0, length(source.xyz));
    let local = (source.w - distance(source.xyz, position)) / 15.0;
    let weight = near * smoothstep(0.42, 0.75, local) * smoothstep(0.4, 0.7, block);
    return 1.0 + weight * clamp(3.0 * (local - block), 0.0, 0.08);
}

// Во сколько раз изменить свет игры в этой точке. soft: трава и листья светятся насквозь, грани у них нет.
fn relight(position: vec3<f32>, normal: vec3<f32>, light: vec2<f32>, colored: vec3<f32>, soft: bool) -> vec3<f32> {
    let up = day();
    let low = low_sun();
    let yellow = mix(vec3<f32>(1.0), vec3<f32>(1.12, 1.0, 0.74), warmth);
    let sun = mix(vec3<f32>(1.0, 0.98, 0.92) * yellow, mix(hue(1.04, 0.94, 0.80), hue(1.15, 0.80, 0.50), evening()), low);
    let height = smoothstep(0.0, 0.22, abs(frame.light_direction.y));
    let strength = mix(0.22, mix(0.78, 0.50, gloom), up) * height * (1.0 - wet_sky() * 0.9);
    let facing = select(max(dot(normal, frame.light_direction), 0.0), 0.55, soft);

    // Рассеянный свет неба: сверху больше, чуть холоднее солнца.
    let around = select(mix(0.62, 1.0, normal.y * 0.5 + 0.5), 0.86, soft);
    let outdoors = smoothstep(0.55, 1.0, light.y);
    let shade = mix(vec3<f32>(0.92, 0.94, 0.98), mix(vec3<f32>(0.66, 0.69, 0.74), vec3<f32>(0.70, 0.72, 0.75), gloom), outdoors) * around;
    // В темноте приглушаем только свет неба. Зелье ночного зрения сохраняет яркость.
    let moon = mix(vec3<f32>(0.88, 0.94, 1.0) * mix(0.10, 1.0, night * night),
                   vec3<f32>(1.0), frame.night_vision);
    var sky = shade;
    if strength > 0.0 && facing > 0.0 && light.y > 0.7 {
        sky += mix(vec3<f32>(0.95, 1.0, 1.1), sun, up) * strength * facing * sun_reaches(position, normal, light.y);
    }
    sky *= mix(moon, vec3<f32>(1.0), up);

    // Ночью огонь чуть теплее.
    var fire = mix(vec3<f32>(1.24, 1.0, 0.74), vec3<f32>(1.12, 1.0, 0.90), up)
        * mix(0.72, 1.0, select(face_shade(normal), 0.9, soft));
    let from_sky = pow(light.y, 3.0) * mix(0.07, 1.0, up);
    // Свет в руке может быть цветным даже при нулевом блочном свете.
    let from_fire = pow(max(light.x, bright(colored)), 2.5) * 0.9;
    if light.x > 0.0 {
        let warm = smoothstep(0.0, 0.32, light.x) * (1.0 - smoothstep(0.0, 0.15, colored.b - colored.r));
        fire *= 1.0 + warm * fire_pulse(frame.camera_position + position);
        fire *= mix(carried_light(position, light.x), 1.0, up);
    }
    return mix(fire, sky, from_sky / (from_sky + from_fire + 0.002));
}

fn bright(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b));
}
