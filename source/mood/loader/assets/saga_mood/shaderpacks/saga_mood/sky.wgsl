fn sky(input: SkyInput) -> vec4<f32> {
    return vec4<f32>(sky_details(input.direction, air_color(input.direction)), 1.0);
}
