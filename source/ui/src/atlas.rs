//! Пергаментные карты и запись пройденных мест, без указателя игрока.
use crate::look::*;
use crate::screen::Screen;
use mod_api::GuiTexturedVertex;
use mod_api::serde_json::Value;
use saga_protocol::locale::tr;

// Один и тот же масштаб обеих карт в map/cartography.py.
const SIZE: usize = 512;
const EXTENT: f32 = 436.;
const TEXEL: f32 = 2. * EXTENT / SIZE as f32;
const SIGHT: f32 = 32.;

fn pixel(x: f32) -> f32 {
    (x + EXTENT) / TEXEL
}

/// Пятна пути сводятся в полосы при открытии карты. Сколько бы раз герой
/// ни прошёл по дороге, каждый пиксель наносится на пергамент только один раз.
struct Trail {
    strips: Vec<Rect>,
}

impl Trail {
    fn new(points: &[Value], knows_town: bool) -> Self {
        let mut raster = vec![[false; SIZE]; SIZE];
        for at in points {
            let (Some(x), Some(z)) = (at[0].as_f64(), at[1].as_f64()) else { continue };
            let (x, z) = (x as f32, z as f32);
            if x.abs() > EXTENT + SIGHT || z.abs() > EXTENT + SIGHT {
                continue;
            }
            let first = pixel(z - SIGHT) as usize;
            let end = (pixel(z + SIGHT).ceil() as usize).min(SIZE);
            for (row, cells) in raster.iter_mut().enumerate().take(end).skip(first) {
                let dz = (row as f32 + 0.5) * TEXEL - EXTENT - z;
                let dx = (SIGHT * SIGHT - dz * dz).max(0.).sqrt();
                let left = (pixel(x - dx).round() as usize).min(SIZE);
                let right = (pixel(x + dx).round() as usize).min(SIZE);
                cells[left..right].fill(true);
            }
        }
        // С тропы у ворот не видно расположения дворов за городской стеной.
        if !knows_town {
            for row in &mut raster[pixel(-84.) as usize..pixel(62.).ceil() as usize] {
                row[pixel(100.) as usize..pixel(242.).ceil() as usize].fill(false);
            }
        }
        let mut strips = Vec::new();
        let mut y = 0;
        while y < SIZE {
            let mut end = y + 1;
            while end < SIZE && raster[y] == raster[end] {
                end += 1;
            }
            let mut x = 0;
            while x < SIZE {
                if !raster[y][x] {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < SIZE && raster[y][x] {
                    x += 1;
                }
                strips.push([start as f32, y as f32, (x - start) as f32, (end - y) as f32]);
            }
            y = end;
        }
        Self { strips }
    }

    fn contains(&self, x: f32, z: f32) -> bool {
        self.strips.iter().any(|&r| inside(r, [pixel(x), pixel(z)]))
    }

    fn draw(&self, p: &mut Pen, [mx, my, side, _]: Rect, [x, y, span, _]: Rect) {
        let vertex = |u: f32, v: f32| GuiTexturedVertex::new([mx + (u - x) * side / span, my + (v - y) * side / span], [u, v], 0xFFFF_FFFF);
        let mut batch = Vec::with_capacity(self.strips.len().min(128) * 2);
        for chunk in self.strips.chunks(128) {
            batch.clear();
            for &[u, v, w, h] in chunk {
                let (a, b, c, d) = (vertex(u, v), vertex(u + w, v), vertex(u + w, v + h), vertex(u, v + h));
                batch.extend([[a, b, c], [c, d, a]]);
            }
            p.d.sprite_triangles("saga_ui:vale_map", &batch);
        }
    }
}

impl Screen {
    /// У всех карт неподвижная рамка. При увеличении движется весь лист вместе с подписями.
    pub fn map(&mut self, p: &mut Pen) {
        let [w, h] = p.size();
        let side = (0.8 * h).min(w - 30.).min(h - 50.).floor();
        let title = text(&self.window["title"]).to_owned();
        let hint = if self.window["tier"] == "wilds" && self.atlas.zoom == 1. {
            tr(
                "Колесо, +/− — масштаб   ·   Крест — опасность   ·   Esc — свернуть",
                "Wheel, +/− to zoom   ·   Cross marks danger   ·   Esc to close",
            )
        } else if self.atlas.zoom > 1. {
            tr("Колесо, +/− — масштаб   ·   Тяни мышью   ·   Esc — свернуть", "Wheel, +/− to zoom   ·   Drag to pan   ·   Esc to close")
        } else {
            tr("Колесо, +/− — масштаб   ·   Esc — свернуть", "Wheel, +/− to zoom   ·   Esc to close")
        };
        let r = self.panel(p, [(side + 20.).max(278.), side + 31.], &title, hint);
        let x = (r[0] + (r[2] - side) / 2.).floor();
        let y = r[1] + 1.;
        let viewport = [x, y, side, side];
        self.atlas.viewport = viewport;
        self.atlas.pan(p.mouse);
        if self.atlas.zoom > 1. && inside(viewport, p.mouse) {
            p.hand();
        }
        p.d.fill([x - 1., y - 1., side + 2., side + 2.], BRONZE);
        if p.d.push_clip(viewport).is_err() {
            return;
        }
        let window = &self.window;
        let tier = text(&window["tier"]);
        let extent = (window["extent"].as_f64().unwrap_or(EXTENT.into()) as f32).clamp(64., EXTENT);
        let (x0, z0, span) = if tier == "village" { (-254., -144., 372.) } else { (-extent, -extent, 2. * extent) };
        let src = [pixel(x0), pixel(z0), span / TEXEL, span / TEXEL];
        let side = side * self.atlas.zoom;
        let mx = x - self.atlas.offset[0] * side;
        let my = y - self.atlas.offset[1] * side;
        let sheet = [mx, my, side, side];
        let charted = list(&window["charted"]);
        let marks = list(&window["marks"]);
        let full = ["west", "east", "south", "north"].iter().all(|region| charted.iter().any(|v| v == *region));
        let tracing = tier == "vale" && !full && window["explored"].is_array();
        let local = tracing || tier == "village";
        p.d.sprite(if local { "saga_ui:vale_home" } else { "saga_ui:vale_map" }, src, sheet, None);
        if tracing {
            let trail = self.atlas.trail.get_or_insert_with(|| {
                let town = marks.iter().any(|mark| mark["kind"] == "town" && num(&mark["x"]) > 0.);
                Trail::new(list(&window["explored"]), town)
            });
            trail.draw(p, sheet, src);
        }
        let detail = tier == "village" && self.atlas.zoom >= 1.5;

        // Старые окна без explored делили землю на четыре области.
        // Одни и те же целочисленные границы для пелены и проверки меток.
        let split = (side * 0.52).round();
        let top = (side * 0.34).round();
        let bottom = (side * 0.68).round();
        let regions = [
            ("north", [mx, my, side, top]),
            ("south", [mx, my + bottom, side, side - bottom]),
            ("west", [mx, my + top, split, bottom - top]),
            ("east", [mx + split, my + top, side - split, bottom - top]),
        ];
        let hidden = |name: &str| tier == "vale" && !tracing && !charted.is_empty() && !charted.iter().any(|part| part == name);
        let partial = regions.iter().any(|(name, _)| hidden(name));
        for (name, area) in regions {
            if hidden(name) {
                veil(p, area, viewport);
            }
        }
        let project = |wx: f32, wz: f32| -> Option<[f32; 2]> {
            let (u, v) = ((wx - x0) / span, (wz - z0) / span);
            let point = [(mx + u * side).floor(), (my + v * side).floor()];
            inside(viewport, point).then_some(point)
        };

        // При приближении вместо общей надписи показываем отдельные дворы.
        if detail {
            village(p, project, viewport);
        }
        let mut bridge = None;
        let mut visible = Vec::new();
        for mark in marks {
            if detail && village_mark(mark) {
                continue;
            }
            let (Some(wx), Some(wz)) = (mark["x"].as_f64(), mark["z"].as_f64()) else { continue };
            if local
                && !village_mark(mark)
                && !bridge_mark(mark)
                && !self.atlas.trail.as_ref().is_some_and(|path| path.contains(wx as f32, wz as f32))
            {
                continue;
            }
            let Some([sx, sy]) = project(wx as f32, wz as f32) else { continue };
            let bounds = if partial {
                let Some((region, area)) = regions.iter().find(|(_, area)| inside(*area, [sx, sy])) else { continue };
                if hidden(region) {
                    continue;
                }
                *area
            } else {
                [mx, my, side, side]
            };
            visible.push((mark, sx, sy, bounds));
        }
        // Надписи не заходят на соседние подписи и значки. Особенно близко
        // друг к другу лежат метки опасности и самих мест на охотничьем листе.
        let mut occupied: Vec<Rect> = visible.iter().map(|&(_, x, y, _)| [x - 3., y - 3., 6., 6.]).collect();
        for (mark, sx, sy, bounds) in visible {
            let [bx, by, bw, bh] = bounds;
            let left = bx.max(x);
            let right = (bx + bw).min(x + viewport[2]);
            let top = by.max(y);
            let bottom = (by + bh).min(y + viewport[3]);
            let name = p.fit(text(&mark["name"]), bounds[2] - 10.);
            let kind = text(&mark["kind"]);
            let (dot_col, txt_col) = match kind {
                "town" => (0xFF3E_2414, 0xFF28_180C),
                "danger" => (0xFFB0_281E, 0xFF7A_1B14),
                _ => (0xFF5C_4026, 0xFF3E_2B18),
            };
            if kind == "danger" {
                p.d.fill([sx - 2.0, sy - 1.0, 5.0, 2.0], dot_col);
                p.d.fill([sx - 1.0, sy - 2.0, 2.0, 5.0], dot_col);
            } else {
                p.d.fill([sx - 2.0, sy - 2.0, 4.0, 4.0], dot_col);
            }
            let w = p.width(&name);
            if right - left < w + 10. {
                continue;
            }
            let mid = (sx - w / 2.0).clamp(left + 5.0, right - w - 5.0).floor();
            let choices = [(mid, sy + 4.), (mid, sy - 12.), (sx + 5., sy - 4.), (sx - w - 5., sy - 4.), (mid, sy + 15.), (mid, sy - 23.)];
            let Some((tx, ty)) = choices.into_iter().find(|&(x, y)| {
                x >= left + 1.
                    && x + w + 1. <= right
                    && y >= top + 1.
                    && y + 10. <= bottom
                    && occupied
                        .iter()
                        .all(|&[a, b, width, height]| x - 1. >= a + width || x + w + 1. <= a || y - 1. >= b + height || y + 9. <= b)
            }) else {
                continue;
            };
            occupied.push([tx - 2., ty - 2., w + 4., 12.]);
            if bridge_mark(mark) {
                bridge = Some(sy.min(ty));
            }
            p.d.fill([tx - 1., ty - 1., w + 2., 10.], 0xA8EF_DBB3);
            p.d.text(&name, [tx, ty], txt_col, false);
        }

        if tier == "village"
            && let Some(road) = bridge
            && road >= y + 14.
        {
            let label = tr("Высокий Брод →", "High Ford →");
            let w = p.width(label);
            let x = (mx + side).min(x + viewport[2]) - w - 5.;
            let y = road - 13.;
            p.d.fill([x - 1., y - 1., w + 2., 10.], 0xA8EF_DBB3);
            p.d.text(label, [x, y], 0xFF3E_2B18, false);
        }
        let north = if tier != "village" && extent == EXTENT {
            [mx + side * (1. - 35. / SIZE as f32) - 8., my + side * (24. / SIZE as f32) - 4.]
        } else {
            [mx + side - 16., my + 4.]
        };
        if inside(viewport, north) && inside(viewport, [north[0] + 6., north[1] + 8.]) {
            p.d.text(tr("С", "N"), north, 0xFF6B_241A, false);
        }
        let _ = p.d.pop_clip();
    }
}

/// Смещение в долях целого листа сохраняет место при изменении размера окна.
pub(crate) struct MapView {
    viewport: Rect,
    zoom: f32,
    offset: [f32; 2],
    grab: Option<[f32; 2]>,
    trail: Option<Trail>,
}

impl Default for MapView {
    fn default() -> Self {
        Self { viewport: [0.; 4], zoom: 1., offset: [0.; 2], grab: None, trail: None }
    }
}

impl MapView {
    pub fn zoom(&mut self, steps: f32, cursor: Option<[f32; 2]>) {
        let [x, y, side, _] = self.viewport;
        if steps == 0. || !steps.is_finite() || side <= 0. || cursor.is_some_and(|at| !inside(self.viewport, at)) {
            return;
        }
        let at = cursor.unwrap_or([x + side / 2., y + side / 2.]);
        let next = (self.zoom + steps * 0.25).clamp(1., 2.8);
        // Точка под указателем остаётся на месте, пока не дошли до края листа.
        for i in 0..2 {
            let fraction = (at[i] - self.viewport[i]) / side;
            self.offset[i] = (self.offset[i] + fraction * (1. / self.zoom - 1. / next)).clamp(0., 1. - 1. / next);
        }
        self.zoom = next;
        if next == 1. {
            self.release();
        }
    }

    pub fn grab(&mut self, at: [f32; 2]) -> bool {
        if self.zoom <= 1. || !inside(self.viewport, at) {
            return false;
        }
        self.grab = Some(at);
        true
    }

    pub fn pan(&mut self, at: [f32; 2]) {
        let Some(last) = self.grab else { return };
        for i in 0..2 {
            self.offset[i] = (self.offset[i] + (last[i] - at[i]) / (self.viewport[2] * self.zoom)).clamp(0., 1. - 1. / self.zoom);
        }
        self.grab = Some(at);
    }

    pub fn release(&mut self) {
        self.grab = None;
    }
}

fn village(p: &mut Pen, project: impl Fn(f32, f32) -> Option<[f32; 2]>, [left, top, width, height]: Rect) {
    // Входы village/* из spots/map.json. Подписи расходятся от площади наружу.
    for (name, wx, wz, align, dy) in [
        (tr("Лечебница", "Infirmary"), -169.5, 27.5, -1, -3.),
        (tr("Староста", "Elder"), -147.5, 26.5, 0, -16.),
        (tr("Корчма", "Inn"), -121.5, 31.5, 1, -3.),
        (tr("Лавка", "Shop"), -125.5, 59.5, -1, 4.),
        (tr("Кузница", "Forge"), -105.5, 56.5, 1, 4.),
    ] {
        let Some([x, y]) = project(wx, wz) else { continue };
        let w = p.width(name);
        let tx = match align {
            -1 => x - w - 4.,
            1 => x + 4.,
            _ => (x - w / 2.).floor(),
        }
        .clamp(left + 2., left + width - w - 2.);
        let ty = if dy == -3. && x >= tx - 3. && x <= tx + w + 3. { y + 4. } else { y + dy };
        let ty = ty.clamp(top + 2., top + height - 11.);
        p.d.fill([x - 1., y - 1., 3., 3.], 0xFF52_321B);
        p.d.fill([tx - 1., ty - 1., w + 2., 10.], 0xB8EF_DBB3);
        p.d.text(name, [tx, ty], 0xFF3E_2B18, false);
    }
}

fn veil(p: &mut Pen, [x, y, w, h]: Rect, viewport: Rect) {
    p.d.fill_gradient([x, y, w, h], 0xFFD4_C098, 0xFFC9_AE7E);
    let edge = 0x5481_5B32;
    for at in [y, y + h - 1.] {
        p.d.fill([x, at, w, 1.], edge);
    }
    for at in [x, x + w - 1.] {
        p.d.fill([at, y + 1., 1., h - 2.], edge);
    }
    let label = tr("Неизведано", "Unexplored");
    let at = (x + (w - p.width(label)) / 2.).floor();
    let pos = [at, (y + h / 2. - 4.).floor()];
    if inside(viewport, pos) {
        p.d.text(label, pos, 0xB078_5938, false);
    }
}

#[test]
fn explored_spots_join_without_revealing_side_paths_or_the_inside_of_the_walls() {
    use mod_api::serde_json::json;
    let steps = [json!([-399, 249]), json!([-392, 140]), json!([96, -8]), json!([72, -8]), json!([432, 432])];
    let mask = Trail::new(&steps, false);
    assert!(mask.contains(-399., 249.) && mask.contains(-392., 140.) && mask.contains(435., 435.));
    assert!(mask.contains(90., -8.) && !mask.contains(113., -8.));
    assert!(!mask.contains(-399., 195.) && !mask.contains(72., 35.));
    let known = Trail::new(&steps, true);
    assert!(known.contains(113., -8.) && !known.contains(149., -8.));
    let mut doubled = steps.to_vec();
    doubled.extend(steps);
    assert_eq!(Trail::new(&doubled, false).strips, mask.strips);
}

// Старые снимки окна ещё не присылали идентификаторы точек.
fn village_mark(mark: &Value) -> bool {
    match mark["spot"].as_str() {
        Some(spot) => spot == "village/center",
        None => matches!(text(&mark["name"]), "Подлужье" | "Podluzhye"),
    }
}
fn bridge_mark(mark: &Value) -> bool {
    match mark["spot"].as_str() {
        Some(spot) => spot == "town/bridge",
        None => matches!(text(&mark["name"]), "Мост" | "Bridge"),
    }
}

#[test]
fn map_filter_uses_spot_ids_even_when_titles_change() {
    use mod_api::serde_json::json;

    assert!(village_mark(&json!({"spot":"village/center", "name":"Renamed"})));
    assert!(bridge_mark(&json!({"spot":"town/bridge", "name":"High Ford crossing"})));
    assert!(!bridge_mark(&json!({"spot":"other/bridge", "name":"Мост"})));
    assert!(bridge_mark(&json!({"name":"Bridge"})));
}
