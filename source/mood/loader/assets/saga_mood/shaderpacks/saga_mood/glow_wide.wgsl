// Берёт только то, что ярче белого: огонь, фонари, чары. Стены и небо не светятся.
fn hot(uv: vec2<f32>) -> vec3<f32> {
    let c = min(textureSampleLevel(scene_color, linear_sampler, uv, 0.0).rgb, vec3<f32>(4.0));
    let over = max(max(c.r, max(c.g, c.b)) - 1.0, 0.0);
    return c * over / (over + 0.6);
}

fn post(input: PostInput) -> vec4<f32> {
    let s = frame.resolution.y / 720.0 / frame.resolution.x * 3.0;
    var sum = hot(input.uv) * 0.2;
    for (var i = 1; i <= 3; i++) {
        let w = 0.243 - 0.065 * f32(i);
        let o = vec2<f32>(s * (f32(i) * 2.4), 0.0);
        sum += (hot(input.uv + o) + hot(input.uv - o)) * w;
    }
    return vec4<f32>(sum, 1.0);
}
