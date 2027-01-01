fn water(input: MaterialInput) -> Surface {
    let view = normalize(input.position);
    let world = floor((input.position + frame.camera_position).xz * 8.0) / 8.0;
    let t = frame.time * 0.35;
    let a = soft_noise(world * 0.9 + vec2<f32>(t, t * 0.6)) - 0.5;
    let b = soft_noise(world * 1.7 - vec2<f32>(t * 0.7, t)) - 0.5;
    let n = normalize(input.normal + vec3<f32>(a, 0.0, b) * 0.10 * step(0.5, input.normal.y));
    let fresnel = 0.05 + 0.95 * pow(1.0 - clamp(dot(-view, n), 0.0, 1.0), 5.0);
    let bounce = reflect(view, n);
    let seen = air_color(vec3<f32>(bounce.x, abs(bounce.y), bounce.z)) * smoothstep(0.3, 0.95, input.light.y);
    let body = input.albedo.rgb * input.shaded_tint.rgb * input.lightmap * relight(input.position, input.normal, input.light, input.colored_light, true);
    var c = mix(body * 0.9, seen, clamp(fresnel, 0.0, 0.8));
    let glint = pow(max(dot(bounce, frame.sun_direction), 0.0), 180.0) * day() * (1.0 - wet_sky()) * smoothstep(0.9, 1.0, input.light.y);
    c += hue(1.0, 0.85, 0.6) * glint * 0.7;
    return Surface(vec4<f32>(c, mix(0.80, 0.97, fresnel)));
}

fn material(input: MaterialInput) -> Surface {
    if input.fluid == 1u {
        return water(input);
    }
    let base = input.albedo.rgb * input.shaded_tint.rgb;
    let axis = max(abs(input.normal.x), max(abs(input.normal.y), abs(input.normal.z)));
    let soft = axis < 0.95;
    var c = base / select(face_shade(input.normal), 1.0, soft) * min(input.lightmap + input.colored_light, vec3<f32>(1.0));
    c *= relight(input.position, input.normal, input.light, input.colored_light, soft);
    // Мокрое темнее.
    c *= 1.0 - 0.22 * frame.wetness * smoothstep(0.85, 1.0, input.light.y) * max(input.normal.y, 0.25);
    // Огонь и фонари светят сами.
    if input.emission > 0.2 {
        let own = input.albedo.rgb;
        let hot = smoothstep(0.30, 0.75, bright(own));
        let pulse = warm_light(own) * fire_pulse(frame.camera_position + input.position);
        c = mix(c, own * (1.0 + 1.3 * input.emission) * (1.0 + pulse), hot);
    }
    return Surface(vec4<f32>(c, input.albedo.a));
}
