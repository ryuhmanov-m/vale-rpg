// Последняя правка цвета. Белое остаётся белым: желтизна живёт в средних тонах, тени чуть холоднее.
fn tonemap(input: TonemapInput) -> vec3<f32> {
    let up = day();
    var c = input.color * mix(1.06, 0.94, gloom * up);
    if LIGHT_PACK && frame.dimension == 0 {
        // Без сведений об источнике света затемняем только слабый свет, оставляя огни яркими.
        let fire = smoothstep(0.035, 0.22, max(c.r, max(c.g, c.b)));
        let moon = mix(vec3<f32>(mix(0.10, 1.0, night * night)), vec3<f32>(1.12, 1.0, 0.84), fire);
        let sun = mix(vec3<f32>(1.08), vec3<f32>(1.14, 1.06, 0.90), warmth);
        c *= mix(moon, sun, max(up, frame.night_vision));
    }
    // Мягкое плечо: яркое не выбивается в плоский белый.
    let top = max(c.r, max(c.g, c.b));
    if top > 0.75 { c *= (0.75 + 0.25 * (1.0 - exp(-(top - 0.75) / 0.25))) / top; }

    var g = pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    let l = dot(g, vec3<f32>(0.3, 0.59, 0.11));
    let spread = max(g.r, max(g.g, g.b)) - min(g.r, min(g.g, g.b));
    // Приглушаем обычные цвета; чары, огонь и ткани школ насыщены — их почти не трогаем.
    let mute = mix(1.04, 0.80, gloom) + 0.22 * gloom * smoothstep(0.30, 0.65, spread);
    g = mix(vec3<f32>(l), g, mute);
    let middle = 4.0 * l * (1.0 - l);
    g += (vec3<f32>(0.030, 0.012, -0.040) * warmth * middle * mix(0.35, 1.0, up)) + vec3<f32>(-0.006, 0.0, 0.010) * (1.0 - smoothstep(0.0, 0.35, l));

    let aspect = frame.resolution.x / frame.resolution.y;
    let away = length((input.uv - 0.5) * vec2<f32>(aspect, 1.0)) / length(vec2<f32>(aspect, 1.0) * 0.5);
    g *= 1.0 - smoothstep(0.6, 1.15, away) * mix(0.10, 0.26, gloom);
    return pow(max(g, vec3<f32>(0.0)), vec3<f32>(2.2));
}
