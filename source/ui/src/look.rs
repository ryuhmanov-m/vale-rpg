//! Единый облик: палитра, рамки, текст. Всё рисование окон и панели идёт через `Pen`.
use mod_api::serde_json::Value;
use mod_api::{CursorShape, DrawContext};
use std::collections::HashMap;

/// Оба шаблона проверяет компилятор. Форматируется только выбранный язык.
macro_rules! local_format {
    ($ru:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if saga_protocol::locale::is_ru() {
            format!($ru $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}
pub(crate) use local_format;

pub const TEXT: u32 = 0xFFF2_EAD9;
pub const DIM: u32 = 0xFFB9_B5AA;
pub const FAINT: u32 = 0xFF99_968E;
pub const GOLD: u32 = 0xFFE6_BE72;
pub const BRONZE: u32 = 0xFFC4_9C5C;
pub const RULE: u32 = 0xFF3D_3224;
pub const GRAPHITE: u32 = 0xFF11_100E;
pub const BRIGHT: u32 = 0xFFF7_E2A8;
pub const RED: u32 = 0xFFE0_735C;
pub const GREEN: u32 = 0xFF9F_C46A;
const SHADE: u32 = 0xFF0D_0906;

/// Прямоугольник: слева, сверху, ширина, высота.
pub type Rect = [f32; 4];

pub fn inside(r: Rect, [x, y]: [f32; 2]) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// Размер картинки рамки и её края: слева, сверху, справа, снизу. То же, что в `.png.mcmeta`.
fn borders(name: &str) -> ([f32; 2], Rect) {
    match name {
        "frame" => ([48.0, 48.0], [8.0; 4]),
        "tip" => ([24.0, 24.0], [4.0; 4]),
        "plate" => ([24.0, 16.0], [4.0; 4]),
        "tab" | "tab_on" => ([20.0, 18.0], [4.0, 4.0, 4.0, 2.0]),
        "row" => ([16.0, 16.0], [3.0; 4]),
        "well" => ([16.0, 16.0], [2.0; 4]),
        "bar" => ([16.0, 9.0], [2.0; 4]),
        _ => ([20.0, 16.0], [4.0; 4]),
    }
}

/// Куски рамки: откуда из картинки и куда на экран.
fn slices(name: &str, [x, y, w, h]: Rect) -> Vec<(Rect, Rect)> {
    let ([sw, sh], [l, t, r, b]) = borders(name);
    let columns = cuts(sw, l, r, w);
    let rows = cuts(sh, t, b, h);
    rows.iter()
        .flat_map(|&[v, dy, high]| columns.iter().map(move |&[u, dx, wide]| ([u, v, wide, high], [x + dx, y + dy, wide, high])))
        .collect()
}

/// Отрезки вдоль одной стороны: откуда, куда, длина.
fn cuts(size: f32, first: f32, last: f32, long: f32) -> Vec<[f32; 3]> {
    let (first, last) = (first.min((long / 2.0).floor()), last.min((long / 2.0).floor()));
    let (step, end) = (size - first - last, long - last);
    let mut out = vec![[0.0, 0.0, first]];
    let mut at = first;
    while at < end {
        out.push([first, at, step.min(end - at)]);
        at += step;
    }
    out.push([size - last, end, last]);
    out
}

pub struct Pen<'a> {
    pub d: &'a mut dyn DrawContext,
    pub mouse: [f32; 2],
    widths: &'a mut HashMap<char, f32>,
}

impl<'a> Pen<'a> {
    pub fn new(d: &'a mut dyn DrawContext, mouse: [f32; 2], widths: &'a mut HashMap<char, f32>) -> Self {
        Pen { d, mouse, widths }
    }

    pub fn size(&self) -> [f32; 2] {
        self.d.size()
    }

    pub fn width(&mut self, text: &str) -> f32 {
        text.chars().map(|c| *self.widths.entry(c).or_insert_with(|| self.d.text_width(c.encode_utf8(&mut [0; 4])))).sum()
    }

    pub fn text(&mut self, text: &str, at: [f32; 2], color: u32) {
        self.d.text(text, at, color, true);
    }

    pub fn right(&mut self, text: &str, [x, y]: [f32; 2], color: u32) -> f32 {
        let at = x - self.width(text);
        self.text(text, [at, y], color);
        at
    }

    pub fn center(&mut self, text: &str, [x, y]: [f32; 2], color: u32) {
        let at = (x - self.width(text) / 2.0).floor();
        self.text(text, [at, y], color);
    }

    /// Обрезает строку многоточием, если она не помещается.
    pub fn fit(&mut self, text: &str, most: f32) -> String {
        if self.width(text) <= most {
            return text.into();
        }
        let (mut out, mut used) = (String::new(), self.width("…"));
        for c in text.chars() {
            used += self.width(c.encode_utf8(&mut [0; 4]));
            if used > most {
                break;
            }
            out.push(c);
        }
        out.trim_end().to_string() + "…"
    }

    pub fn wrap(&mut self, text: &str, most: f32) -> Vec<String> {
        wrap(text, |t| self.width(t), most)
    }

    /// Рамка, строка или кнопка: углы целы, края и середина повторяются. Режем сами, а не через
    /// `gui_nine_slice`: движок при загрузке порой теряет `.mcmeta` и мостит окно целой картинкой.
    pub fn frame(&mut self, name: &str, r: Rect) {
        let sprite = format!("saga_ui:gui/sprites/{name}");
        for (src, dst) in slices(name, r) {
            self.d.sprite(&sprite, src, dst, None);
        }
    }

    pub fn picture(&mut self, name: &str, [x, y]: [f32; 2], [w, h]: [f32; 2], tint: Option<u32>) {
        self.d.sprite(&format!("saga_ui:{name}"), [0.0, 0.0, w, h], [x, y, w, h], tint);
    }

    pub fn icon(&mut self, name: &str, at: [f32; 2]) {
        self.picture(&format!("icon/{name}"), at, [7.0, 7.0], None);
    }

    pub fn gem(&mut self, at: [f32; 2], color: u32) {
        self.picture("icon/gem", at, [7.0, 7.0], Some(color));
    }

    /// Тонкий блик только на достаточно высоких полосах. `part` — от 0 до 1.
    pub fn bar(&mut self, r: Rect, part: f32, color: u32) {
        self.frame("bar", r);
        let [x, y, w, h] = [r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0];
        let long = (w * part.clamp(0.0, 1.0)).round();
        if long > 0.0 {
            self.d.fill([x, y, long, h], color);
            if h >= 4.0 {
                self.d.fill([x, y, long, 1.0], mix(color, 0xFFFF_FFFF, 0.16));
            }
        }
    }

    /// Мелкая надпись в тёмной обводке: читается и на ярком, и на тёмном.
    pub fn outlined(&mut self, text: &str, [x, y]: [f32; 2], color: u32) {
        for [dx, dy] in [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]] {
            self.d.text(text, [x + dx, y + dy], fade(SHADE, (color >> 24) as f32 / 255.0), false);
        }
        self.d.text(text, [x, y], color, false);
    }

    pub fn hand(&mut self) {
        self.d.request_cursor(CursorShape::PointingHand);
    }

    /// Если продолжение не помещается, обозначаем его в последней видимой строке.
    pub fn limit_lines(&mut self, lines: &mut Vec<(String, u32)>, width: f32, height: f32) {
        let n = (height / 10.0).floor().max(1.0) as usize;
        if lines.len() > n {
            lines.truncate(n);
            let line = &mut lines[n - 1].0;
            let dots = self.width("…");
            while self.width(line) + dots > width && !line.is_empty() {
                line.pop();
            }
            line.push('…');
        }
    }

    /// Подсказка у указателя, не вылезает за край.
    pub fn tip(&mut self, lines: &[(String, u32)]) {
        let [w, h] = self.size();
        let most = 190f32.min(w - 24.0);
        let mut all = Vec::new();
        for (text, color) in lines.iter().filter(|(t, _)| !t.is_empty()) {
            all.extend(self.wrap(text, most).into_iter().map(|l| (l, *color)));
        }
        self.limit_lines(&mut all, most, h - 14.0);
        let wide = all.iter().map(|(l, _)| self.width(l)).fold(0.0, f32::max) + 12.0;
        let tall = all.len() as f32 * 10.0 + 10.0;
        let x = if self.mouse[0] + 10.0 + wide > w { self.mouse[0] - wide - 6.0 } else { self.mouse[0] + 10.0 };
        let x = x.clamp(2.0, (w - wide - 2.0).max(2.0)).floor();
        let y = (self.mouse[1] - 4.0).clamp(2.0, (h - tall - 2.0).max(2.0)).floor();
        self.frame("tip", [x, y, wide, tall]);
        for (i, (line, color)) in all.iter().enumerate() {
            self.text(line, [x + 6.0, y + 6.0 + i as f32 * 10.0], *color);
        }
    }
}

pub fn wrap(text: &str, mut width: impl FnMut(&str) -> f32, most: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().unwrap();
        let next = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
        if width(&next) <= most {
            *last = next;
            continue;
        }
        if !last.is_empty() {
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().unwrap();
            line.push(c);
            if line.len() > c.len_utf8() && width(line) > most {
                line.pop();
                lines.push(c.to_string());
            }
        }
    }
    lines
}

/// Цвет `#rrggbb` из данных. Слишком тёмный осветляется, чтобы читался на тёмном фоне.
pub fn color(v: &Value) -> u32 {
    let Some(hex) = v.as_str() else { return DIM };
    let mut c = 0xFF00_0000 | u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(DIM);
    let light = |c: u32| [(16, 0.3), (8, 0.59), (0, 0.11)].iter().map(|(s, k)| f64::from(c >> s & 0xFF) * k).sum::<f64>();
    for _ in 0..8 {
        if light(c) >= 125.0 {
            break;
        }
        c = mix(c, 0xFFFF_FFFF, 0.14);
    }
    c
}

pub fn mix(a: u32, b: u32, k: f32) -> u32 {
    let one = |s: u32| ((a >> s & 0xFF) as f32 * (1.0 - k) + (b >> s & 0xFF) as f32 * k).round() as u32;
    one(24) << 24 | one(16) << 16 | one(8) << 8 | one(0)
}

pub fn fade(c: u32, k: f32) -> u32 {
    (((c >> 24) as f32 * k.clamp(0.0, 1.0)) as u32) << 24 | c & 0x00FF_FFFF
}

pub fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

pub fn int(v: &Value) -> i64 {
    num(v).floor() as i64
}

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// Разделитель тысяч: «12 480» или «12,480».
pub fn money(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let separator = if saga_protocol::locale::is_ru() { ' ' } else { ',' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(separator);
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_wrap_by_words() {
        let lines = wrap("раз два три четыре", |t| t.chars().count() as f32, 8.0);
        assert_eq!(lines, ["раз два", "три", "четыре"]);
    }

    /// Куски покрывают рамку ровно один раз и не выходят за картинку.
    #[test]
    fn frames_are_cut_without_gaps() {
        for name in ["frame", "tip", "plate", "tab", "row", "well", "bar", "button"] {
            let ([sw, sh], _) = borders(name);
            for r in [[5.0, 7.0, 383.0, 97.0], [0.0, 0.0, 33.0, 6.0], [0.0, 0.0, sw, sh]] {
                let parts = slices(name, r);
                assert_eq!(parts.iter().map(|(_, d)| d[2] * d[3]).sum::<f32>(), r[2] * r[3], "{name}");
                assert!(
                    parts
                        .iter()
                        .all(|(s, d)| s[0] + s[2] <= sw && s[1] + s[3] <= sh && d[0] + d[2] <= r[0] + r[2] && d[1] + d[3] <= r[1] + r[3]),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn money_is_grouped() {
        assert_eq!([money(5), money(1200), money(-1234567)], ["5", "1 200", "-1 234 567"]);
    }
}

#[test]
fn long_word_fits_a_narrow_window() {
    let word = "Достопримечательность";
    let lines = wrap(word, |s| s.chars().count() as f32, 5.0);
    assert_eq!(lines.concat(), word);
    assert!(lines.iter().all(|l| l.chars().count() <= 5));
}
