fn weather(input: WeatherInput) -> vec4<f32> {
    let around = mix(0.10, 0.62, day()) + 0.25 * input.light.x;
    let tone = select(vec3<f32>(0.80, 0.88, 0.95), vec3<f32>(1.0), input.snow);
    return vec4<f32>(tone * around, input.color.a * select(0.42, 0.8, input.snow));
}
