fn post(input: PostInput) -> vec4<f32> {
    let s = 3.0 / 720.0;
    var sum = textureSampleLevel(glow_a, linear_sampler, input.uv, 0.0).rgb * 0.2;
    for (var i = 1; i <= 4; i++) {
        let w = 0.17 - 0.034 * f32(i);
        let o = vec2<f32>(0.0, s * (f32(i) * 1.8));
        sum += (textureSampleLevel(glow_a, linear_sampler, input.uv + o, 0.0).rgb + textureSampleLevel(glow_a, linear_sampler, input.uv - o, 0.0).rgb) * w;
    }
    return vec4<f32>(sum, 1.0);
}
