// В лёгком наборе игра сама освещает поверхности.
const LIGHT_PACK: bool = false;

// Поздняя осень: общие цвета неба и света. Всё в линейном свете; hue() переводит из привычных чисел экрана.
// Силу желтизны, мрачности и тумана игрок крутит в настройках набора; начальные значения — horizon-shaders.toml.
override warmth: f32 = 0.5;
override gloom: f32 = 0.5;
override mist: f32 = 0.5;
override night: f32 = 0.5;

// Высота воды: туман копится у неё.
const LOW_GROUND: f32 = 63.0;

fn hue(r: f32, g: f32, b: f32) -> vec3<f32> {
    return pow(vec3<f32>(r, g, b), vec3<f32>(2.2));
}

fn day() -> f32 {
    return select(0.0, smoothstep(-0.14, 0.16, frame.sun_direction.y), frame.dimension == 0);
}

// 1, когда солнце у края неба.
fn low_sun() -> f32 {
    return 1.0 - smoothstep(0.03, 0.42, abs(frame.sun_direction.y));
}

// 0 утром, 1 к вечеру.
fn evening() -> f32 {
    return smoothstep(0.17, 0.33, frame.day_time) * (1.0 - smoothstep(0.67, 0.83, frame.day_time));
}

fn wet_sky() -> f32 {
    return clamp(frame.rain + frame.thunder * 0.4, 0.0, 1.0);
}

// Небо без облаков: у края — цвет дымки, поэтому земля вдали сходит в небо без полосы.
fn air_color(direction: vec3<f32>) -> vec3<f32> {
    let up = clamp(direction.y, 0.0, 1.0);
    let rim = pow(1.0 - up, 3.5);
    let toward = max(dot(normalize(direction + vec3<f32>(0.0, 0.0001, 0.0)), frame.sun_direction), 0.0);
    let yellow = mix(vec3<f32>(1.0), vec3<f32>(1.05, 1.0, 0.82), warmth);

    let noon_top = mix(hue(0.43, 0.54, 0.65), hue(0.46, 0.50, 0.55), gloom);
    let noon_rim = mix(hue(0.80, 0.82, 0.80), hue(0.70, 0.69, 0.64), gloom) * yellow;
    let dawn_top = mix(hue(0.42, 0.50, 0.62), hue(0.42, 0.46, 0.52), gloom);
    let dawn_rim = mix(hue(0.76, 0.74, 0.72), hue(0.62, 0.63, 0.63), gloom);
    let dusk_top = mix(hue(0.30, 0.34, 0.46), hue(0.30, 0.31, 0.37), gloom);
    let dusk_rim = mix(hue(0.76, 0.56, 0.42), hue(0.60, 0.48, 0.40), gloom);
    let low = low_sun();
    let top = mix(noon_top, mix(dawn_top, dusk_top, evening()), low);
    let edge = mix(noon_rim, mix(dawn_rim, dusk_rim, evening()), low);
    var light = mix(top, edge, rim);

    // Солнце сквозь облачность: широкое бледное пятно, к закату рыжее.
    let halo = mix(hue(0.80, 0.74, 0.58), mix(hue(0.80, 0.68, 0.52), hue(1.0, 0.52, 0.22), evening()), low);
    light += halo * (pow(toward, 5.0) * 0.16 + pow(toward, 40.0) * 0.35) * mix(1.0, 0.75, gloom);

    let night_level = mix(0.45, 1.55, night);
    let dark = mix(hue(0.025, 0.032, 0.052), hue(0.064, 0.076, 0.093), rim) * night_level;
    var out = mix(dark, light, day());
    let grey = mix(hue(0.045, 0.052, 0.062) * night_level, hue(0.53, 0.55, 0.56), day());
    out = mix(out, grey * mix(0.75, 1.0, rim), wet_sky() * 0.85);
    return out;
}

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn soft_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

// Проекция небесной полусферы без шва и полюса. Звёзды стоят на месте,
// облака движутся перед ними. На четверти разрешения смягчаем мелкие точки.
fn starlight(d: vec3<f32>) -> f32 {
    let p = d.xz * (46.0 / (1.0 + d.y));
    let cell = floor(p);
    let seed = hash(cell + 17.0);
    if seed < 0.91 { return 0.0; }
    let center = 0.18 + 0.64 * vec2<f32>(hash(cell + 41.0), hash(cell - 73.0));
    let offset = (fract(p) - center) * ((1.0 + d.y) / 46.0);
    let width = clamp(4.0 / frame.resolution.y, 0.0020, 0.0055);
    let point = exp(-dot(offset, offset) / (width * width));
    return point * mix(0.010, 0.078, smoothstep(0.91, 1.0, seed)) * (0.002 / width);
}

// Небо с высокой пеленой облаков.
fn sky_details(d: vec3<f32>, air: vec3<f32>) -> vec3<f32> {
    var c = air;
    if d.y > 0.02 {
        let p = d.xz / (d.y + 0.18) * 1.7 + vec2<f32>(frame.time * 0.004, frame.time * 0.0015);
        let shape = soft_noise(p * vec2<f32>(1.0, 1.7)) * 0.52 + soft_noise(p * 2.3 + 7.0) * 0.28 + soft_noise(p * 5.1 + 19.0) * 0.20;
        let cover = mix(0.56, 0.38, max(gloom, wet_sky()));
        let veil = smoothstep(cover, cover + 0.30, shape) * smoothstep(0.02, 0.30, d.y);
        let thick = smoothstep(cover + 0.12, cover + 0.45, shape);
        let toward = max(dot(d, frame.sun_direction), 0.0);
        let lit = air_color(vec3<f32>(d.x, 0.0, d.z)) * mix(1.04, 0.74, thick * mix(0.6, 1.0, gloom));
        let rim = hue(1.0, 0.78, 0.5) * pow(toward, 10.0) * (1.0 - thick) * 0.22 * day() * (1.0 - wet_sky());
        // Над горизонтом сначала пробивается ореол, потом сквозь дымку проступают звёзды.
        let dark = smoothstep(0.01, 0.20, -frame.sun_direction.y);
        if frame.dimension == 0 && dark > 0.0 {
            let clear = dark * (1.0 - wet_sky()) * smoothstep(0.02, 0.19 + 0.13 * mist, d.y);
            let delta = d + frame.sun_direction;
            let r2 = dot(delta, delta);
            let disc = 1.0 - smoothstep(0.00115, 0.00185, r2);
            let halo = 0.040 * exp(-r2 * 90.0) + 0.007 * exp(-r2 * 12.0);
            let stars = starlight(d) * smoothstep(0.10, 0.36, d.y) * smoothstep(0.004, 0.045, r2) * (1.0 - veil) * (1.0 - wet_sky());
            c += vec3<f32>(0.48, 0.68, 1.0) * clear * (stars + halo * (1.0 - veil * 0.72));
            c += vec3<f32>(0.42, 0.51, 0.64) * clear * disc * (1.0 - veil * 0.94);
        }
        c = mix(c, lit + rim, veil * mix(0.65, 0.88, gloom) * mix(0.35, 1.0, day()));
    }
    // Солнце: бледный круг, просвечивает сквозь пелену.
    let near = dot(d, frame.sun_direction);
    let disc = smoothstep(0.99880, 0.99915, near) * smoothstep(-0.03, 0.03, d.y);
    let tone = mix(hue(1.0, 0.95, 0.82), hue(1.0, 0.72, 0.42), low_sun() * evening());
    c = mix(c, tone, disc * mix(0.9, 0.65, gloom) * (1.0 - wet_sky()) * day());
    return c;
}

// На соседних гранях одного огня фаза почти одинакова. У далёких окон ритм свой.
// Целое число оборотов за час, когда часы набора возвращаются к нулю.
fn fire_pulse(world: vec3<f32>) -> f32 {
    let phase = dot(world, vec3<f32>(0.31, 0.13, 0.23));
    let t = frame.time * 6.2831853;
    return 0.030 * sin(t * 0.73 + phase)
         + 0.020 * sin(t * 1.91 - phase * 1.7)
         + 0.012 * sin(t * 3.17 + phase * 0.6);
}

fn warm_light(c: vec3<f32>) -> f32 {
    return smoothstep(0.08, 0.42, c.r - c.b) * smoothstep(0.03, 0.18, c.g);
}
