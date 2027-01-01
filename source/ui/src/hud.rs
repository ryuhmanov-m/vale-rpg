//! Экран во время игры: полосы над вещами, название места, творение чар.
use crate::look::*;
use mod_api::serde_json::Value;
use mod_api::{ClientHost, Compound, CrosshairTarget, GameMode, Identifier, ItemStack, LivingRef};
use saga_protocol::locale::tr;
use saga_protocol::{RewardKind, RewardsDto};

pub const STATUS: &str = "saga_ui:status";
pub const PLACE: &str = "saga_ui:place";

/// Название места всплывает при входе и гаснет.
#[derive(Default)]
pub struct Place {
    pub column_bottom: f32,
    name: String,
    since: u64,
    /// Рядом чьё-то имя: надпись уступает ему место и ждёт. `shade` — насколько она видна.
    last: u64,
    near: u64,
    shade: f32,
    /// Когда какое место показывали: при ходьбе вдоль границы надпись не мелькает.
    seen: Vec<(String, u64)>,
}

const PLACE_MS: u64 = 4200;
const PLACE_AGAIN_MS: u64 = 45_000;

impl Place {
    pub fn update(&mut self, name: &str, now: u64) {
        if name == self.name {
            return;
        }
        self.name = name.into();
        self.seen.retain(|(_, at)| now.saturating_sub(*at) < PLACE_AGAIN_MS);
        if !name.is_empty() && !self.seen.iter().any(|(n, _)| n == name) {
            self.since = now;
            self.seen.push((name.into(), now));
        } else {
            self.since = 0;
        }
    }

    pub fn draw(&mut self, p: &mut Pen, host: &dyn ClientHost, now: u64) {
        let step = now.saturating_sub(self.last).min(100);
        self.last = now;
        if person(host).is_some() {
            self.near = now;
        }
        let near = self.near > 0 && now.saturating_sub(self.near) < 500;
        self.shade = (self.shade + step as f32 / if near { -150.0 } else { 300.0 }).clamp(0.0, 1.0);
        if near && self.since > 0 {
            self.since += step;
        }
        let age = now.saturating_sub(self.since);
        if self.name.is_empty() || self.since == 0 || age > PLACE_MS {
            return;
        }
        let k = (age as f32 / 500.0).min((PLACE_MS - age) as f32 / 1100.0).clamp(0.0, 1.0) * self.shade;
        if k < 0.04 {
            return;
        }
        self.label(p, k);
    }

    pub(super) fn label(&self, p: &mut Pen, k: f32) {
        let [w, h] = p.size();
        let y = (h * if w < 400.0 { 0.25 } else { 0.17 }).floor();
        // На маленьком экране у длинного названия и линейки должен остаться свой край.
        let right = if y < self.column_bottom { w - column_width(w) - 24.0 } else { w - 10.0 };
        let name = p.fit(&self.name, right - 10.0);
        let width = p.width(&name);
        let scale = if width * 2.0 > right - 10.0 { 1.0 } else { 2.0 };
        let cx = (w / 2.0).min(right - (width * scale / 2.0).max(60.0));
        p.d.text_scaled(&name, [(cx - width * scale / 2.0).floor(), y], fade(BRIGHT, k), true, scale);
        p.picture("line", [(cx - 60.0).floor(), y + 9.0 * scale + 3.0], [120.0, 5.0], Some(fade(0xFFFF_FFFF, k)));
    }
}

/// Наша накладка поверх обычной панели вещей: отдых чар, значок привязанной левой руки в ячейке
/// и ячейка быстрых чар справа. `hand` — в левой руке выбранной ячейки что-то есть.
pub fn hotbar(p: &mut Pen, host: &dyn ClientHost, v: &Value, offhands: [Option<&ItemStack>; 9], hand: bool, [x, y]: [f32; 2]) {
    for cell in list(&v["panel"]) {
        let at = [x + 3.0 + int(&cell["slot"]).clamp(0, 8) as f32 * 20.0, y + 3.0];
        shade(p, cell, at);
    }
    p.picture("hotbar", [x, y], [182.0, 22.0], None);
    quick(p, host, v, [x, y]);
    let selected = host.local_player().and_then(|player| player.selected_slot(host));
    if let Some(slot) = selected {
        p.picture("hotbar_pick", [x - 1.0 + slot as f32 * 20.0, y - 1.0], [24.0, 24.0], None);
    }
    // Значки поверх рамки выбора: выбор ячейки их не закрывает и не двигает.
    for (i, off) in offhands.iter().enumerate() {
        if let Some(stack) = off {
            let r = off_badge(i, [x, y]);
            p.d.fill(r, BADGE_EDGE);
            p.d.fill([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], BADGE_FILL);
            p.d.item_stack(stack, [r[0] + 1.0, r[1] + 1.0], r[2] - 2.0);
        }
    }
    if hand && selected.is_some() {
        p.picture("hotbar_hand", [x - 29.0, y], [22.0, 22.0], None);
    }
}

const BADGE_EDGE: u32 = 0xFF7E_6440;
const BADGE_FILL: u32 = 0xE80D_0906;

/// Мини-ячейка левой руки в правом верхнем углу ячейки `i`: рамка 1 px и значок 8×8
/// (ровно половина обычного, без размытых пикселей). Внутри своей ячейки, ниже полосы опыта,
/// не задевает число вещей и полосу прочности внизу.
pub fn off_badge(i: usize, [x, y]: [f32; 2]) -> Rect {
    [x + 11.0 + i.min(8) as f32 * 20.0, y + 2.0, 10.0, 10.0]
}

/// Ячейка быстрых чар справа от панели вещей.
pub fn quick_slot([x, y]: [f32; 2]) -> Rect {
    [x + 188.0, y, 22.0, 22.0]
}

/// Нет маны — затемнение с значком; отдых — тень сходит сверху вниз. `at` — угол значка 16×16.
fn shade(p: &mut Pen, cell: &Value, at: [f32; 2]) {
    if cell["enough"] == false {
        p.d.fill([at[0], at[1], 16.0, 16.0], 0xA00D_0906);
        p.icon("mana", [at[0] + 9.0, at[1] + 9.0]);
    }
    let rest = (num(&cell["rest"]) / num(&cell["rest_of"]).max(0.1)).clamp(0.0, 1.0) as f32;
    let tall = (rest * 16.0).ceil();
    if tall > 0.0 {
        p.d.fill([at[0], at[1] + 16.0 - tall, 16.0, tall], 0xB80D_0906);
    }
}

/// Быстрые чары на R: значок чар (или камень цвета школы с первой буквой), нехватка маны и отдых.
fn quick(p: &mut Pen, host: &dyn ClientHost, v: &Value, at: [f32; 2]) {
    let q = &v["quick"];
    if !q.is_object() {
        return;
    }
    let r = quick_slot(at);
    let icon = [r[0] + 3.0, r[1] + 3.0];
    let tint = color(&q["color"]);
    p.d.fill([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], BADGE_FILL);
    // Значки чар рисует `common`; у чар из другого мода — сияние цвета школы и первая буква.
    let id = text(&q["id"]);
    let model = id.replacen(':', ":item/spell/", 1);
    let blank = Identifier::parse("saga:spell").ok().and_then(|id| host.item_key(&id)).filter(|_| id.starts_with("common:"));
    if !blank.is_some_and(|key| p.d.item_model(key, &model, icon, 16.0)) {
        p.d.fill([icon[0], icon[1], 16.0, 16.0], fade(tint, 0.22));
        p.d.fill([icon[0] + 3.0, icon[1] + 3.0, 10.0, 10.0], fade(tint, 0.3));
        let letter: String = text(&q["name"]).chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        if !letter.is_empty() {
            let lx = (icon[0] + 8.0 - p.width(&letter) / 2.0).floor();
            p.outlined(&letter, [lx, icon[1] + 4.0], tint);
        }
    }
    shade(p, q, icon);
    p.picture("hotbar_hand", [r[0], r[1]], [22.0, 22.0], None);
    p.outlined("R", [r[0] + r[2] - 8.0, r[1] + r[3] - 9.0], if q["enough"] == false { DIM } else { GOLD });
}

/// И в окне, и над панелью показываем одну и ту же шкалу,
/// в том числе когда слабость изменила предел здоровья.
#[derive(Clone, Copy)]
pub struct Health {
    pub now: f32,
    pub max: f32,
}

impl Health {
    pub fn read(host: &dyn ClientHost, living: LivingRef) -> Option<Self> {
        let max = living.max_health(host)?.max(1.0);
        Some(Self { now: living.health(host)?.clamp(0.0, max), max })
    }

    fn draw(self, p: &mut Pen, [x, y]: [f32; 2], width: f32) {
        let fraction = self.now / self.max;
        p.bar([x, y, width, 9.0], fraction, if fraction <= 0.25 { 0xFFDA_3633 } else { 0xFFAA_2030 });
        // После смерти предел дробный. При полном здоровье обе цифры должны совпадать.
        let label = p.fit(&format!("{}/{}", self.now.ceil(), self.max.ceil()), width - 2.0);
        let at = (x + (width - p.width(&label)) / 2.0).floor();
        p.outlined(&label, [at, y], TEXT);
    }

    pub const WIDTH: f32 = 76.0;

    pub fn plate(self, p: &mut Pen, [x, y]: [f32; 2]) {
        self.draw(p, [x, y + 4.0], Self::WIDTH);
    }
}

pub fn status(p: &mut Pen, host: &dyn ClientHost, v: &Value, rewards: &mut Rewards) -> f32 {
    let Some(player) = host.local_player() else { return 0.0 };
    if v.is_null() || matches!(player.game_mode(host), Some(GameMode::Spectator)) {
        return 0.0;
    }
    let [w, h] = p.size();
    let left = (w / 2.0).floor() - 91.0;
    let living = host.living(player.entity());

    // Опыт: тонкая полоса прямо над вещами.
    let next = num(&v["xp_next"]).max(1.0);
    p.bar([left, h - 28.0, 182.0, 4.0], (num(&v["xp"]) / next) as f32, BRONZE);

    let magic = v["max"].is_number();
    let long = if magic { 89.0 } else { 182.0 };
    if let Some(health) = living.and_then(|l| Health::read(host, l)) {
        health.draw(p, [left, h - 38.0], long);
    }

    if magic {
        let (mana, max, cost) = (num(&v["mana"]), num(&v["max"]).max(1.0), num(&v["cost"]));
        let r = [left + 93.0, h - 38.0, 89.0, 9.0];
        let strained = v["strain"].as_bool() == Some(true) || num(&v["strain"]) > 0.0;
        p.bar(r, (mana / max) as f32, if strained { 0xFF86_4A78 } else { 0xFF24_68CC });
        let inner = r[2] - 2.0;
        if cost > 0.0 && cost <= mana {
            // Светлая доля — сколько съест выбранное заклинание.
            let (from, to) = ((mana - cost) / max, mana / max);
            let x = r[0] + 1.0 + (from as f32 * inner).round();
            p.d.fill([x, r[1] + 1.0, ((to - from) as f32 * inner).round(), r[3] - 2.0], 0x48FF_FFFF);
        }
        let label = format!("{}/{}", int(&v["mana"]), int(&v["max"]));
        let at = (r[0] + (r[2] - p.width(&label)) / 2.0).floor();
        p.outlined(&label, [at, r[1]], if cost > mana || strained { 0xFFFF_B4A4 } else { TEXT });
    }

    // Внизу оставляем чистую сцену: только полосы здоровья, маны и опыта (уровень, доспех и золото — в окне героя на E).
    // Голод появляется только при включённой песочнице.
    if let Some(food) = player.food(host).filter(|_| v["sandbox"] == true) {
        let (x, y) = (left + 188.0, h - 38.0);
        p.icon("food", [x, y]);
        p.bar([x + 9.0, y + 1.0, 26.0, 5.0], food.level as f32 / 20.0, if food.level <= 6 { 0xFFD2_4A36 } else { 0xFFB9_7D3E });
    }
    let air = player.entity().air_supply(host).unwrap_or(0);
    let most = player.entity().max_air_supply(host).unwrap_or(300).max(1);
    if air < most {
        let (x, y) = (left + 188.0, h - 38.0);
        p.icon("air", [x, y]);
        p.bar([x + 9.0, y + 1.0, 26.0, 5.0], air as f32 / most as f32, 0xFF6F_B4DD);
    }

    // Статусы (слабость, масло и чары на клинке) — аккуратными плашками в правом верхнем углу.
    let top = statuses(p, v);
    let bottom = rewards.draw(p, &v["rewards"], top, host.millis());
    signals(p, v, bottom);
    bottom
}

fn column_width(w: f32) -> f32 {
    (w * 0.42).min(186.0)
}

#[derive(Default)]
pub struct Rewards {
    seq: Option<u64>,
    since: u64,
}

impl Rewards {
    /// Отсчёт с первого видимого кадра. Обновления других полей не повторяют награду.
    pub(super) fn draw(&mut self, p: &mut Pen, rewards: &Value, top: f32, now: u64) -> f32 {
        let Some(dto) = RewardsDto::from_value(rewards) else { return top };
        if dto.items.is_empty() {
            return top;
        }
        if self.seq != Some(dto.seq) {
            self.seq = Some(dto.seq);
            self.since = now;
        }
        let [w, h] = p.size();
        // Размер страницы не меняется, когда гаснут баннеры. Все страницы укладываются
        // в 3,5 секунды показа на сервере, включая затухание последней.
        const SHOW_MS: u64 = 3200;
        let lowest_top = 6.0 + 2.0 * 28.0 + 4.0 * 17.0;
        let rows = ((h - 42.0 - lowest_top) / 17.0).floor().max(1.0) as usize;
        let age = now.saturating_sub(self.since);
        if age >= SHOW_MS {
            return top;
        }
        let elapsed = age * dto.items.len().div_ceil(rows) as u64;
        let page = elapsed / SHOW_MS;
        let age = (elapsed % SHOW_MS) as f32;
        let k = (age / 180.0).min((SHOW_MS as f32 - age) / 650.0).min(1.0);
        let mut y = top;
        if k >= 0.04
            && let Some(batch) = dto.items.chunks(rows).nth(page as usize)
        {
            for item in batch {
                let label = item.text.trim();
                if label.is_empty() {
                    continue;
                }
                let accent = match item.kind {
                    RewardKind::Gold => GOLD,
                    RewardKind::Xp => BRONZE,
                    RewardKind::Item | RewardKind::Other => TEXT,
                };
                // Оставляем середину свободной для прицела и шкалы сотворения чар.
                let max =
                    if y + 14.0 >= h / 2.0 - 6.0 && y <= h / 2.0 + 34.0 { column_width(w).min(w / 2.0 - 92.0) } else { column_width(w) };
                let label = p.fit(label, max);
                let wide = p.width(&label) + 12.0;
                let x = w - wide - 6.0;
                p.d.fill([x, y, wide, 14.0], fade(0xB00D_0906, k));
                p.d.fill([w - 7.0, y, 1.0, 14.0], fade(accent, k));
                p.text(&label, [x + 5.0, y + 3.0], fade(if accent == TEXT { TEXT } else { BRIGHT }, k));
                y += 17.0;
            }
        }
        y
    }
}

/// Плашки статусов в правом верхнем углу, под повышением и ростом навыка.
pub(super) fn statuses(p: &mut Pen, v: &Value) -> f32 {
    let [w, _] = p.size();
    let mut sy = if v["promotion"].is_array() { 34.0 } else { 6.0 };
    if v["skill_up"].is_object() {
        sy += 28.0;
    }
    let wound = num(&v["wound"]);
    if wound > 0.0 {
        let label = local_format!("Слабость −{}%", "Weakness −{}%", (wound * 100.0).round().max(1.0));
        let wide = p.width(&label) + 20.0;
        let x = w - wide - 6.0;
        p.d.fill([x, sy, wide, 14.0], 0x900D_0906);
        p.d.fill([w - 7.0, sy, 1.0, 14.0], RED);
        p.icon("wound", [x + 4.0, sy + 3.0]);
        p.outlined(&label, [x + 14.0, sy + 3.0], RED);
        sy += 17.0;
    }
    if v["oil"].is_object() {
        let name = text(&v["oil"]["name"]);
        let hits = int(&v["oil"]["hits"]);
        if !name.is_empty() && hits > 0 {
            plate(p, w, sy, &format!("{name} · {hits}"), BRONZE, GOLD);
            sy += 17.0;
        }
    }
    // Чары на клинке: жар — на столько ударов, ветер — на столько секунд.
    let fire = num(&v["fire_blade"]);
    if fire > 0.0 {
        plate(p, w, sy, &local_format!("Жар клинка · {}", "Blade Heat · {}", fire.ceil() as i64), 0xFFE0_6A30, 0xFFF2_A66A);
        sy += 17.0;
    }
    let wind = num(&v["wind_edge"]);
    if wind > 0.0 {
        plate(p, w, sy, &local_format!("Остриё ветра · {}с", "Wind's Edge · {}s", wind.ceil() as i64), 0xFF7F_C4D8, 0xFFBF_E6EE);
        sy += 17.0;
    }
    sy
}

/// Плашка статуса у правого края: тёмный фон, цветная черта справа.
fn plate(p: &mut Pen, w: f32, y: f32, label: &str, accent: u32, tint: u32) {
    let label = p.fit(label, column_width(w));
    let wide = p.width(&label) + 12.0;
    let x = w - wide - 6.0;
    p.d.fill([x, y, wide, 14.0], 0x900D_0906);
    p.d.fill([w - 7.0, y, 1.0, 14.0], accent);
    p.outlined(&label, [x + 5.0, y + 3.0], tint);
}

/// Поручения остаются в журнале. Поверх мира видны только текущие события.
pub(super) fn signals(p: &mut Pen, v: &Value, bottom: f32) {
    promotion(p, v);
    skill_up(p, v);
    chant(p, v, bottom);
}

fn skill_up(p: &mut Pen, v: &Value) {
    if !v["skill_up"].is_object() {
        return;
    }
    let name = text(&v["skill_up"]["name"]);
    if name.is_empty() {
        return;
    }
    let lvl = int(&v["skill_up"]["level"]);
    let extra = text(&v["skill_up"]["extra"]);
    let [w, _] = p.size();
    let max = column_width(w);
    let top = if v["promotion"].is_array() { 34.0 } else { 6.0 };
    let title = p.fit(&format!("{name} · {lvl}"), max);
    let sub = p.fit(if extra.is_empty() { tr("Навык вырос", "Skill improved") } else { extra }, max);
    let wide = p.width(&title).max(p.width(&sub));
    p.d.fill([w - wide - 17.0, top, wide + 10.0, 24.0], 0x900D_0906);
    p.d.fill([w - 7.0, top, 1.0, 24.0], GOLD);
    p.right(&title, [w - 12.0, top + 3.0], GOLD);
    p.right(&sub, [w - 12.0, top + 13.0], TEXT);
}

fn promotion(p: &mut Pen, v: &Value) {
    let [title, points] = list(&v["promotion"]) else { return };
    let [w, _] = p.size();
    let max = (w * 0.4).min(180.0);
    let title = p.fit(text(title), max);
    let points = p.fit(text(points), max);
    let wide = p.width(&title).max(p.width(&points));
    p.d.fill([w - wide - 17.0, 6.0, wide + 10.0, 24.0], 0x900D_0906);
    p.d.fill([w - 7.0, 6.0, 1.0, 24.0], BRONZE);
    p.right(&title, [w - 12.0, 9.0], GOLD);
    p.right(&points, [w - 12.0, 19.0], TEXT);
}

// Текст под прицелом помещается между плашками, даже если название чар очень длинное.
fn center_width([w, h]: [f32; 2], bottom: f32) -> f32 {
    if bottom > (h / 2.0).floor() + 14.0 { (w - 2.0 * (column_width(w) + 22.0)).max(140.0) } else { w - 20.0 }
}

fn chant(p: &mut Pen, v: &Value, bottom: f32) {
    let Some(done) = v["chant"].as_f64() else { return };
    let [w, h] = p.size();
    let (x, y) = ((w / 2.0).floor(), (h / 2.0).floor() + 14.0);
    let tint = color(&v["color"]);
    p.bar([x - 46.0, y, 92.0, 7.0], done as f32, tint);
    let name = p.fit(text(&v["spell"]), center_width([w, h], bottom));
    let left = (x - p.width(&name) / 2.0).floor();
    p.outlined(&name, [left, y + 10.0], tint);
}

/// Под прицелом вблизи человек с именем.
fn person(host: &dyn ClientHost) -> Option<u32> {
    let Some(CrosshairTarget::Entity { entity, .. }) = host.crosshair_target() else { return None };
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    let ours = host.entity_type_in_tag(&kind, "common:people")
        || matches!(kind.as_str(), "minecraft:villager" | "minecraft:wandering_trader" | "minecraft:mannequin");
    (ours && matches!(entity.custom_name(host), Ok(Some(_)))).then_some(entity.id())
}

/// Движок не прислал ни одной записи: игра идёт без правил, играть дальше нельзя.
pub fn broken(p: &mut Pen, host: &dyn ClientHost) {
    let line = host.translate("saga_ui.broken").unwrap_or_else(|| {
        tr("Игра загрузилась не полностью. Закройте её и откройте снова.", "The game did not load completely. Close it and open it again.")
            .into()
    });
    let [w, h] = p.size();
    let lines = p.wrap(&line, (w - 60.0).min(260.0));
    let wide = lines.iter().map(|l| p.width(l)).fold(0.0, f32::max) + 28.0;
    let tall = lines.len() as f32 * 11.0 + 19.0;
    let (x, y) = (((w - wide) / 2.0).floor(), ((h - tall) / 2.0).floor());
    p.frame("frame", [x, y, wide, tall]);
    for (i, line) in lines.iter().enumerate() {
        p.center(line, [w / 2.0, y + 11.0 + i as f32 * 11.0], TEXT);
    }
}

/// Сравниваем исходную запись на такте, в кадре нужны только номера.
#[derive(Default)]
pub struct Foes {
    raw: Option<Compound>,
    ids: Vec<u32>,
}

impl Foes {
    pub fn update(&mut self, raw: Option<Compound>) {
        if self.raw == raw {
            return;
        }
        self.ids.clear();
        if let Some(Value::Array(rows)) = raw.as_ref().and_then(|c| crate::unpack(c).ok()) {
            self.ids.extend(rows.iter().filter_map(|v| u32::try_from(v.as_u64()?).ok()));
        }
        self.raw = raw;
    }

    fn can_talk(&self, person: Option<u32>) -> bool {
        person.is_some_and(|id| !self.ids.contains(&id))
    }
}

#[test]
fn talk_prompt_follows_foes() {
    let mut foes = Foes::default();
    assert!(foes.can_talk(Some(12)));
    assert!(!foes.can_talk(None));
    let raw = crate::pack(&mod_api::serde_json::json!([12, 15])).unwrap();
    foes.update(Some(raw.clone()));
    foes.update(Some(raw));
    assert!(!foes.can_talk(Some(12)));
    assert!(!foes.can_talk(Some(15)));
    assert!(foes.can_talk(Some(16)));
    foes.update(Some(crate::pack(&mod_api::serde_json::json!([15])).unwrap()));
    assert!(foes.can_talk(Some(12)));
    foes.update(None);
    assert!(foes.can_talk(Some(15)));
}

/// Подсказка под прицелом: с этим человеком можно говорить, а в приседе — залезть в карман.
pub fn prompt(p: &mut Pen, host: &dyn ClientHost, foes: &Foes, bottom: f32) {
    if !foes.can_talk(person(host)) {
        return;
    }
    let key = host.input_glyph("key.use").map_or_else(|| tr("ПКМ", "RMB").to_string(), |g| g.label().to_string());
    let sneak = host.local_player().and_then(|me| me.entity().is_shift_key_down(host)) == Some(true);
    let [w, h] = p.size();
    let (line, col) = if sneak {
        (local_format!("{key} — залезть в карман", "{key} — Pickpocket"), GOLD)
    } else {
        (local_format!("{key} — поговорить", "{key} — Talk"), TEXT)
    };
    let line = p.fit(&line, center_width([w, h], bottom));
    let x = ((w - p.width(&line)) / 2.0).floor();
    p.outlined(&line, [x, (h / 2.0).floor() + 14.0], col);
}
