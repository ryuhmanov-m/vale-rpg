// Дымка вдали и туман, который лежит в низинах и у воды.
// <glow>
override glow: f32 = 0.5;
override glow_on: bool = true;
// </glow>

// Первые 14 шагов всегда открыты. При обычной настройке рельеф сливается
// с воздухом к 88 шагам в дождь, к 68 ночью и к 48 в дождливую ночь.
fn weather_veil(far: f32, rain: f32, dark: f32) -> f32 {
    // Смешиваем плотности, чтобы при ясном небе днём не было второго предела.
    let density = mix(rain / 74.0, mix(1.0 / 54.0, 1.0 / 34.0, rain), dark);
    let path = max(far - 14.0, 0.0) * density * mix(0.8, 1.2, mist);
    return smoothstep(0.0, 1.0, path);
}

fn post(input: PostInput) -> vec4<f32> {
    var c = input.color.rgb;
    var edge = 0.0;
    var valley = 0.0;
    let calm = frame.eye_in == 0u && frame.blindness <= 0.0 && frame.darkness <= 0.0 && frame.dimension == 0;
    let outside = smoothstep(0.0, 0.35, frame.eye_light_smooth.y);
    // В пещере, под водой и на небе не нужны даже выборки глубины и маски.
    var fog = calm && outside > 0.0 && input.depth > 0.0;
    // <surface>
    // В лёгком наборе рука рисуется после дымки, маски у неё нет.
    if fog {
        let pixel = vec2<i32>(input.uv * vec2<f32>(textureDimensions(hand_mask)));
        fog = textureLoad(hand_mask, pixel, 0).r <= 0.5;
    }
    // </surface>
    // За прозрачной границей мира бывает небо.
    if fog && textureLoad(opaque_depth, vec2<i32>(input.uv * vec2<f32>(textureDimensions(opaque_depth))), 0) > 0.0 {
        let p = view_position(input.uv, input.depth);
        let far = length(p);
        let d = p / max(far, 0.001);
        let dawn = low_sun() * (1.0 - evening()) * day();

        // Ночное зрение возвращает видимость в темноте, дождь остаётся.
        // Влажная после дождя земля даёт только прежнюю низкую дымку.
        let rain = wet_sky();
        let dark = smoothstep(0.02, 0.20, -frame.sun_direction.y) * (1.0 - frame.night_vision);
        let veil = weather_veil(far, rain, dark) * outside;
        let damp = max(rain, frame.wetness * 0.55);
        let far_edge = min(220.0, max(frame.render_distance, 64.0) * 0.94);
        let edge_start = far_edge * mix(0.62, 0.72, day());
        let horizon = smoothstep(edge_start, far_edge, far) * smoothstep(0.0, 0.06, frame.eye_light_smooth.y);
        let reach = mix(540.0, 240.0, mist) * mix(0.82, 1.0, day()) * (1.0 - 0.14 * damp);
        let haze = (1.0 - exp(-pow(max(far - 24.0, 0.0) / reach, 1.5))) * 0.78;

        // Туман у земли: стелется в низинах и у воды вдалеке, не замыливая ближний план.
        let h = 6.5 + 3.0 * damp;
        let eye = (frame.camera_position.y - LOW_GROUND) / h;
        // Ниже −6 интеграл уже больше предела 40. Не даём exp переполниться.
        let climb = max(p.y / h, -6.0);
        var along = 1.0;
        if abs(climb) >= 0.001 { along = (1.0 - exp(-climb)) / climb; }
        let time = mix(0.45, 1.0, max(max(low_sun(), damp * 0.7), 1.0 - day()));
        let dense = mist * 0.012 * time * mix(1.0, 1.5, dawn);
        let ground = 1.0 - exp(-dense * exp(-max(eye, -1.0)) * clamp(along, 0.0, 40.0) * max(far - 18.0, 0.0));

        // За дальним склоном продолжается то же небо, включая облака и солнце.
        let amount = (1.0 - (1.0 - haze) * (1.0 - min(ground, 0.48))) * outside;
        let air = air_color(d);
        // Оставляем тёплую сердцевину окна видимой до последней полосы дымки.
        // Когда геометрия исчезает, гаснет и свет, чтобы не выдать границу мира.
        valley = ground * outside * (1.0 - 0.8 * day());
        // Без собственной подсветки блоков даже огонь на тёмной грани тусклее.
        let signal = c * select(1.0, 1.7, LIGHT_PACK);
        let lamp = warm_light(signal) * smoothstep(0.24, 0.65, signal.r);
        if LIGHT_PACK && lamp > 0.0 {
            // В лёгком наборе доступен только цвет уже освещённой поверхности.
            c *= 1.0 + lamp * (1.0 - day()) * (0.85 * valley + fire_pulse(frame.camera_position + p));
        }
        let through = lamp * valley;
        c = mix(c, air, amount * (1.0 - 0.35 * through));
        // Тёплые огни проступают сквозь пелену дольше стен. Их ореол
        // тоже гаснет. Облака по-прежнему рисуем только у края мира.
        c = mix(c, air, mix(veil, veil * veil, lamp));
        if horizon > 0.0 { c = mix(c, sky_details(d, air), mix(horizon, horizon * horizon, through)); }
        edge = mix(horizon, 1.0, veil);
    }
    // <glow>
    if glow_on && glow > 0.0 {
        let halo = textureSampleLevel(glow_b, linear_sampler, input.uv, 0.0).rgb;
        let amber = smoothstep(0.0, 0.45, (halo.r - halo.b) / max(halo.r, 0.001));
        let scatter = valley * amber;
        c += halo * glow * 1.3 * (1.0 - edge) * (1.0 + scatter * (0.32 + edge));
    }
    // </glow>
    return vec4<f32>(c, 1.0);
}
