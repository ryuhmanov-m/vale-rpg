fn entity(input: EntityInput) -> Surface {
    let base = input.albedo.rgb * input.tint.rgb;
    let g = vec3<f32>(1.0 / 2.2);
    let flashed = pow(mix(pow(base, g), pow(input.overlay.rgb, g), input.overlay.a), vec3<f32>(2.2));
    let alpha = input.albedo.a * input.tint.a;
    let lit = flashed * min(input.lightmap + input.colored_light, vec3<f32>(1.0));
    // Искры чар светят сами. Ночью их блок не под небом, и игра не считает их полным светом: смотрим на свет самой искры.
    if input.kind == 4u && input.light.x > 0.97 {
        let shine = mix(2.4, 0.9, day()) * smoothstep(0.12, 0.6, bright(base));
        return Surface(vec4<f32>(base * (1.0 + shine), min(alpha * mix(1.25, 1.1, day()), 1.0)));
    }
    if input.full_light {
        // Чары, искры, глаза: свой свет не трогаем, яркое чуть сильнее, чтобы дало ореол.
        return Surface(vec4<f32>(lit * input.shade * (1.0 + 0.9 * smoothstep(0.35, 0.9, bright(base))), alpha));
    }
    if input.kind == 4u {
        return Surface(vec4<f32>(lit * relight(input.position, vec3<f32>(0.0, 1.0, 0.0), input.light, input.colored_light, true), alpha));
    }
    // Лица и руки не проваливаются в тень: часть обычного затенения игры остаётся.
    let soft_shade = mix(0.80, 1.0, input.shade);
    return Surface(vec4<f32>(lit * soft_shade * mix(relight(input.position, input.normal, input.light, input.colored_light, false), vec3<f32>(1.0), 0.15), alpha));
}
