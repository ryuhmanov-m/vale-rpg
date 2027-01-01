//! Раскладка без окна Horizon. Шесть точек на букву, как в проверках виджетов SDK.
use super::*;
use look::Rect;
use mod_api::prelude::*;

struct Client;
impl Host for Client {}
mod_api::impl_host_areas!(Client, except(items));
impl ItemsHost for Client {
    fn item_key(&self, _: &Identifier) -> Option<ItemKey> {
        None
    }
}
impl ClientHost for Client {}
mod_api::impl_client_host_areas!(Client, except(menus, client_options, effects, config, screens));
impl ScreensClientHost for Client {
    fn window_focused(&self) -> bool {
        false
    }
}
impl MenusClientHost for Client {
    fn local_player(&self) -> Option<PlayerRef> {
        None
    }
}
impl ClientOptionsClientHost for Client {
    fn input_glyph(&self, _: &str) -> Option<InputGlyph> {
        None
    }
}
impl EffectsClientHost for Client {
    fn play_local_sound(&self, _: &SoundPlay, _: u32) -> Option<SoundRef> {
        None
    }
}
impl ConfigClientHost for Client {
    fn translate(&self, _: &str) -> Option<String> {
        None
    }
}

#[derive(Default)]
struct Canvas {
    size: [f32; 2],
    counts: Vec<String>,
    coins: Vec<Rect>,
    fills: Vec<(Rect, u32)>,
    map: Option<Rect>,
    map_surface: String,
    trail: Vec<[GuiTexturedVertex; 3]>,
    clip: Option<Rect>,
    lines: Vec<(Rect, String)>,
}
impl DrawContext for Canvas {
    fn request_cursor(&mut self, _: CursorShape) {}
    fn size(&self) -> [f32; 2] {
        self.size
    }
    fn text_width(&self, t: &str) -> f32 {
        t.chars().count() as f32 * 6.0
    }
    fn text(&mut self, t: &str, at: [f32; 2], color: u32, shadow: bool) {
        self.text_scaled(t, at, color, shadow, 1.);
    }
    fn text_scaled(&mut self, t: &str, [x, y]: [f32; 2], _: u32, shadow: bool, scale: f32) {
        if t.is_empty() {
            return;
        }
        if !saga_protocol::locale::is_ru() {
            assert!(!t.chars().any(|c| matches!(c, '\u{0400}'..='\u{052f}')), "untranslated: {t}");
        }
        let width = self.text_width(t) * scale;
        let height = 8. * scale;
        if shadow || self.clip.is_none() || self.map.is_none() {
            assert!(x >= 0.0 && y >= 0.0 && x + width <= self.size[0] && y + height <= self.size[1], "{:?} {x} {y} {t}", self.size);
        }
        if !shadow {
            self.counts.push(t.into())
        }
        if shadow {
            for ([a, b, w, h], other) in &self.lines {
                assert!(x + width <= *a || x >= a + w || y + height <= *b || y >= b + h, "{:?} {other} / {t}", self.size);
            }
            self.lines.push(([x, y, width, height], t.into()));
        }
    }
    fn sprite(&mut self, name: &str, _: Rect, dst: Rect, _: Option<u32>) -> bool {
        if name == "saga_ui:icon/coin" {
            self.coins.push(dst);
        }
        if matches!(name, "saga_ui:vale_map" | "saga_ui:vale_home") {
            self.map = Some(dst);
            self.map_surface = name.into();
        }
        true
    }
    fn sprite_triangles(&mut self, name: &str, triangles: &[[GuiTexturedVertex; 3]]) -> bool {
        assert_eq!(name, "saga_ui:vale_map");
        self.trail.extend_from_slice(triangles);
        true
    }
    fn fill(&mut self, rect: Rect, color: u32) {
        self.fills.push((rect, color));
    }
    fn fill_gradient(&mut self, _: Rect, _: u32, _: u32) {}
    fn push_clip(&mut self, r: Rect) -> Result<(), GuiClipRefusal> {
        self.clip = Some(r);
        Ok(())
    }
    fn pop_clip(&mut self) -> Result<(), GuiClipRefusal> {
        self.clip = None;
        Ok(())
    }
}
fn sizes() -> impl Iterator<Item = [f32; 2]> {
    [(1280, 720), (1366, 768), (1440, 960), (1920, 1080), (2560, 1440), (3440, 1440), (320, 240)].into_iter().flat_map(|(w, h)| {
        (1..=4).map(move |scale| {
            let k = scale.min(w / 320).min(h / 240) as f32;
            [(w as f32 / k).ceil(), (h as f32 / k).ceil()]
        })
    })
}
#[test]
fn windows_fit() {
    for size in sizes() {
        for (kind, tab) in [
            ("talk", 0),
            ("trade", 0),
            ("teach", 0),
            ("lockpick", 0),
            ("pickpocket", 0),
            ("dice", 0),
            ("book", 0),
            ("map", 0),
            ("hero", 0),
            ("wound", 1),
            ("hero", 2),
            ("hero", 3),
        ] {
            let mut s = Screen::new(demo::window(kind, 1), 0);
            s.tab = tab;
            s.full = true;
            s.page = 999;
            for k in ["gold", "level", "points", "xp", "xp_next"] {
                s.window[k] = json!(12345)
            }
            for k in ["rows", "sell", "buy", "spells", "quests", "answers"] {
                if let Some(rows) = s.window[k].as_array_mut() {
                    let g = &mut rows[0];
                    for field in ["gold", "price", "points", "mana", "have", "count"] {
                        g[field] = json!(12345)
                    }
                    for field in ["name", "school", "now", "goal", "text"] {
                        g[field] = json!(saga_protocol::locale::tr("Очень длинное название ", "An unusually long name ").repeat(20))
                    }
                    if k == "sell" || k == "buy" {
                        rows.resize(300, rows[1].clone());
                    }
                }
            }
            for empty in [false, true] {
                if empty {
                    s = Screen::new(json!({"kind":s.kind()}), 0);
                    s.tab = tab;
                }
                s.health = Some(hud::Health { now: 7., max: 23. });
                let mut canvas = Canvas { size, ..Default::default() };
                s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 10000);
                assert!(canvas.counts.iter().any(|t| t == "7/23"), "{kind} {tab}");
            }
        }
    }
}
#[test]
fn legacy_regions_work_and_a_local_sheet_hides_faraway_marks() {
    for size in sizes() {
        for (tier, charted, visible) in [
            ("vale", json!(["west"]), [true, false, false, false]),
            ("vale", json!(["east", "north"]), [false, true, true, false]),
            ("vale", json!(["south"]), [false, false, false, true]),
            ("vale", json!([]), [true; 4]),
            ("vale", Value::Null, [true; 4]),
            ("wilds", json!(["west"]), [true; 4]),
            ("village", json!(["east"]), [true, false, false, false]),
        ] {
            let mut v = demo::window("map", 1);
            v["marks"].as_array_mut().unwrap().push(json!({"name":"Мост","x":66,"z":-7}));
            v["tier"] = json!(tier);
            v["charted"] = charted;
            let mut canvas = Canvas { size, ..Default::default() };
            Screen::new(v, 0).draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
            let marks = ["Подлужье", "Город", "Чёрный лес", "Рыбаки"].map(|name| canvas.counts.iter().any(|t| t == name));
            assert_eq!(marks, visible, "{tier} {size:?}");
            assert_eq!(canvas.counts.iter().any(|t| t == "Высокий Брод →"), tier == "village");
            let veils = canvas.counts.iter().filter(|t| *t == "Неизведано").count();
            assert_eq!(veils, if tier == "vale" { visible.iter().filter(|&&v| !v).count() } else { 0 });
        }
    }
}

#[test]
fn a_route_reveals_just_the_walked_ground_at_every_zoom() {
    let mut v = demo::window("map", 1);
    v["extent"] = json!(436);
    v["charted"] = json!([]);
    v["explored"] = json!([]);
    v["marks"].as_array_mut().unwrap().push(json!({"name":"Мост","x":66,"z":-7}));
    let mut s = Screen::new(v.clone(), 0);
    let draw = |s: &mut Screen| {
        let mut c = Canvas { size: [800., 600.], ..Default::default() };
        s.draw(&mut Pen::new(&mut c, [-1.; 2], &mut HashMap::new()), &Client, 0);
        c
    };
    let base = draw(&mut s);
    assert_eq!(base.map_surface, "saga_ui:vale_home");
    assert!(base.trail.is_empty());
    assert!(base.counts.iter().any(|t| t == "Мост"));
    assert!(!base.counts.iter().any(|t| t == "Чёрный лес" || t == "Город"));
    v["explored"] = json!([[-399, 249], [-392, 140], [-175, -195], [432, 432]]);
    s.update(v.clone(), 100);
    for step in [0., 1., 3., 7.] {
        s.atlas.zoom(step, Some([303., 193.]));
        let c = draw(&mut s);
        let [x, y, side, _] = c.map.unwrap();
        assert!(!c.trail.is_empty());
        assert!(c.counts.iter().any(|t| t == "Чёрный лес"));
        assert!(!c.counts.iter().any(|t| t == "Город"));
        for vertex in c.trail.iter().flatten() {
            for i in 0..2 {
                assert!((0.0..=512.0).contains(&vertex.uv[i]));
                assert!((vertex.pos[i] - [x, y][i] - vertex.uv[i] * side / 512.).abs() < 0.001);
            }
        }
    }
    v["charted"] = json!(["west", "east", "north", "south"]);
    v["id"] = json!(555);
    s.update(v, 120);
    let full = draw(&mut s);
    assert_eq!(full.map_surface, "saga_ui:vale_map");
    assert!(full.trail.is_empty() && full.counts.iter().any(|t| t == "Город"));
}

#[test]
fn map_has_no_player_or_direction_even_outside_the_sheet() {
    for tier in ["vale", "village", "wilds"] {
        let mut v = demo::window("map", 1);
        v["tier"] = json!(tier);
        let draw = |v| {
            let mut canvas = Canvas { size: [800., 600.], ..Default::default() };
            Screen::new(v, 0).draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 0);
            canvas
        };
        let here = draw(v.clone());
        assert!(!here.lines.iter().any(|(_, t)| t.contains("метка") || t.contains("взгляд")));
        assert!(!here.fills.iter().any(|(_, c)| matches!(*c, 0xFFF2_B949 | 0xFFD4_3B2C)));
        v["x"] = json!(900);
        v["yaw"] = json!(180);
        let away = draw(v);
        assert_eq!(here.lines, away.lines);
        assert_eq!(here.counts, away.counts);
        assert_eq!(here.fills, away.fills);
    }
}

#[test]
fn map_zooms_at_cursor_pans_within_frame_and_releases_on_focus_loss() {
    let host = OptionsClient::default();
    for size in sizes() {
        let mut v = demo::window("map", 1);
        v["tier"] = json!("village");
        let mut s = Screen::new(v, 0);
        let draw = |s: &mut Screen, mouse, host: &dyn ClientHost| {
            let mut c = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut c, mouse, &mut HashMap::new()), host, 1000);
            assert!(c.clip.is_none());
            c
        };
        let first = draw(&mut s, [-1.; 2], &host);
        let [x, y, side, _] = first.map.unwrap();
        assert!((0.75..=0.82).contains(&(side / size[1])));
        assert!(!first.counts.iter().any(|t| t == "Кузница"));
        let at = [x + side * 0.4, y + side * 0.45];
        s.wheel([0., 0.], 2.);
        s.wheel(at, 2.);
        let near = draw(&mut s, at, &host);
        let [u, v, long, _] = near.map.unwrap();
        assert_eq!(long, side * 1.5);
        assert!((u + long * 0.4 - at[0]).abs() < 0.01 && (v + long * 0.45 - at[1]).abs() < 0.01);
        for label in ["Лечебница", "Староста", "Лавка", "Кузница", "Корчма"] {
            assert!(near.counts.iter().any(|name| name == label));
        }
        s.press(&host, at, 1, 0);
        let moved = draw(&mut s, [at[0] + 8., at[1] - 4.], &host).map.unwrap();
        assert!((moved[0] - u - 8.).abs() < 0.01 && (moved[1] - v + 4.).abs() < 0.01);
        assert_eq!(draw(&mut s, [0.; 2], &Client).map.unwrap(), moved);
        assert_eq!(draw(&mut s, at, &host).map.unwrap(), moved);
        s.press(&host, at, 1, 0);
        s.release(size);
        assert_eq!(draw(&mut s, at, &host).map.unwrap(), [x, y, long, long]);
        s.key(&host, "key.keyboard.equal", 1, 0);
        assert_eq!(draw(&mut s, at, &host).map.unwrap()[2], side * 1.75);
        s.wheel(at, 100.);
        assert_eq!(draw(&mut s, at, &host).map.unwrap()[2], side * 2.8);
        s.wheel(at, -100.);
        s.key(&host, "key.keyboard.minus", 1, 0);
        assert_eq!(draw(&mut s, at, &host).map, first.map);
    }
}

#[test]
fn talk_leaves_the_top_clear_and_only_numbers_choose_directly() {
    for size in sizes() {
        let mut v = demo::window("talk", 1);
        v["answers"] = json!((1..=9).map(|i| json!({"n":i+10,"text":"Длинный ответ ".repeat(24)})).collect::<Vec<_>>());
        for digit in 1..=9 {
            let mut s = Screen::new(v.clone(), 0);
            s.page = 999;
            s.full = true;
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
            assert!(s.choosing());
            assert!(canvas.lines.iter().all(|(r, _)| r[1] >= size[1] * 0.5));
            assert_eq!(s.key(&Client, "d", 1, 1010), None);
            assert_eq!(s.key(&Client, "right", 1, 1020), None);
            let reply = s.key(&Client, &digit.to_string(), 1, 1030).unwrap();
            assert_eq!(reply["do"], "answer");
            assert_eq!(reply["n"], digit + 10);
        }
    }
}

#[test]
fn hero_header_and_spell_button_follow_the_selection() {
    for size in sizes() {
        let mut v = demo::window("hero", 1);
        v["gold"] = json!(187);
        let mut s = Screen::new(v, 0);
        s.tab = 2;
        let mut canvas = Canvas { size, ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
        s.key(&Client, "down", 1, 1010);
        canvas.lines.clear();
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1020);
        for title in ["ВЕЩИ", "ГЕРОЙ", "ЧАРЫ", "ДЕЛА", "187"] {
            assert!(canvas.lines.iter().any(|(_, t)| t == title));
        }
        let ([x, y, ..], _) = canvas.lines.iter().find(|(_, t)| t == "В ячейку 1").unwrap();
        let reply = s.press(&Client, [x + 1., y + 1.], 1, 1030).unwrap();
        assert_eq!(reply["spell"], "common:stream");
        assert_eq!(reply["to"], 0);
    }
}

#[test]
fn books_keep_line_breaks_and_page_numbers() {
    for size in sizes() {
        let mut book = demo::window("book", 1);
        book["author"] = json!("Длинное имя автора ".repeat(10));
        book["title"] = json!("Собрание писем и донесений старшего дозорного");
        book["page"] = json!(101);
        book["pages"] = json!(102);
        book["gained"] = json!("Заметка сохранена в памяти");
        book["text"] = json!("Утро\n\nВечер\n".to_string() + &"Много текста ".repeat(100) + "Конец");
        let mut s = Screen::new(book, 0);
        s.health = Some(hud::Health { now: 7., max: 23. });
        let mut canvas = Canvas { size, ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
        let y = |name| canvas.lines.iter().find(|(_, line)| line == name).unwrap().0[1];
        assert_eq!(y("Вечер") - y("Утро"), 24.);
        assert!(canvas.lines.iter().any(|(_, t)| t == "Стр. 102 / 102"));
        assert!(canvas.lines.iter().any(|(_, t)| t == "Заметка сохранена в памяти"));
        s.key(&Client, "end", 1, 1001);
        canvas.lines.clear();
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1002);
        assert!(canvas.lines.iter().any(|(_, t)| t.ends_with("Конец")));
    }
}

#[test]
fn dice_stakes_pairs_and_results_fit() {
    for size in sizes() {
        for phase in 0..=2 {
            let mut window = demo::window("dice", 1);
            window["phase"] = json!(phase);
            window["mine"] = json!([6, 6]);
            window["bets"] = json!([5, 15, 15000]);
            window["outcome"] = json!("Выигрыш · 15 золота");
            let mut s = Screen::new(window, 0);
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
            let has = |name| canvas.lines.iter().any(|(_, t)| t == name);
            assert_eq!(has("Дубль · 12"), phase > 0);
            assert_eq!(has("15 000 з."), phase == 0);
            assert_eq!(has("Выигрыш · 15 золота"), phase == 2);
        }
    }
}

#[test]
fn temper_is_legible_in_a_narrow_item_card() {
    for width in [97., 123., 153.] {
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        let mut screen = Screen::default();
        screen.item_details(
            &mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()),
            "меч",
            [10., 10., width, 80.],
            vec![("Клинок".into(), look::TEXT)],
            vec![("Урон", "12".into()), ("Ковка", "Посеребрённый".into()), ("Прочность", "1041 / 1200".into())],
        );
        assert!(canvas.lines.iter().any(|(_, t)| t.contains("Посеребрённый")));
        assert!(canvas.lines.iter().all(|([x, _, w, _], _)| *x >= 10. && x + w <= 10. + width));
    }
}

#[test]
fn trade_keeps_the_craft_with_its_item_and_leaves_space_before_the_next() {
    let mut s = Screen::new(demo::window("trade", 1), 0);
    s.window["gold"] = json!(100);
    s.window["sell"] = json!([
        {"can":true, "n":17, "item":"a:sword", "name":"Короткий меч", "price":38, "make":{"name":"Тонкая заточка", "stat":"attack_damage", "amount":0.5}},
        {"can":true, "n":23, "item":"a:axe", "name":"Топор лесоруба", "price":14, "make":{"name":"Удобный хват", "stat":"attack_speed", "amount":0.1}}
    ]);
    s.window["buy"] = json!([]);
    for size in [[320., 240.], [640., 360.]] {
        let mut canvas = Canvas { size, ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 10000);
        let y = |label| canvas.lines.iter().find(|(_, t)| t == label).unwrap_or_else(|| panic!("{label}: {:?}", canvas.lines)).0[1];
        assert_eq!(y("Тонкая заточка") - y("Короткий меч"), 10.);
        assert!(y("Топор лесоруба") - y("Тонкая заточка") >= 13.);
        assert_eq!(y("Удобный хват") - y("Топор лесоруба"), 10.);
        // Граница слота между соседними строками должна выбрать исходный номер товара.
        let x = canvas.lines.iter().find(|(_, t)| t == "Короткий меч").unwrap().0[0];
        let edge = y("Топор лесоруба") - 3.;
        for (at, n) in [(edge - 0.5, 17), (edge, 23)] {
            let mut shop = Screen::new(s.window.clone(), 0);
            let mut frame = Canvas { size, ..Default::default() };
            shop.draw(&mut Pen::new(&mut frame, [x, at], &mut HashMap::new()), &Client, 10000);
            let cmd = shop.press(&Client, [x, at], 1, 10001).unwrap();
            assert_eq!(cmd["do"], "buy");
            assert_eq!(cmd["n"], n);
        }
    }
}

#[test]
fn trade_count_is_real() {
    let mut s = Screen::new(demo::window("trade", 1), 0);
    s.window["buy"][0]["have"] = json!(12345);
    let mut canvas = Canvas { size: [320.0, 240.0], ..Default::default() };
    s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 10000);
    assert!(canvas.counts.iter().any(|t| t == "12345"), "{:?}", canvas.counts);
}

#[test]
fn tab_switch_discards_previous_clicks() {
    let mut s = Screen::new(demo::window("hero", 1), 0);
    s.tab = 2;
    let mut canvas = Canvas { size: [320.0, 240.0], ..Default::default() };
    s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 10000);
    s.key(&Client, "tab", 1, 10001);
    assert_eq!(s.tab, 3);
    assert_eq!(s.press(&Client, [75.0, 199.0], 1, 10002), None);
}

#[test]
fn tooltip_stays_on_screen() {
    let mut canvas = Canvas { size: [320.0, 240.0], ..Default::default() };
    Pen::new(&mut canvas, [314.0, 239.0], &mut HashMap::new()).tip(&[("длинная строка ".repeat(120), look::TEXT)]);
}

#[test]
fn selecting_a_quest_only_reads_it_and_the_button_tracks_it() {
    let window = json!({
        "kind":"hero","id":9,
        "quests":[{"title":"Хлеб","goal":"Вернуться","current":true,"id":"a:bread"},
                  {"title":"Опись","goal":"В город","journal":"Показать печать","current":false,"id":"a:letter"},
                  {"title":"Ульи","done":true}]
    });
    for size in sizes() {
        let mut s = Screen::new(window.clone(), 0);
        s.tab = 3;
        let mut canvas = Canvas { size, ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
        let at = |canvas: &Canvas, name: &str| {
            let ([x, y, ..], _) = canvas.lines.iter().find(|(_, line)| line == name).unwrap();
            [x + 1., y + 1.]
        };
        assert!(!canvas.lines.iter().any(|(_, t)| t == "В начало списка" || t == "Показать печать"));
        assert_eq!(s.press(&Client, at(&canvas, "Опись"), 1, 1010), None);
        canvas.lines.clear();
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1011);
        assert!(canvas.lines.iter().any(|(_, t)| t == "Показать печать"));
        assert_eq!(s.press(&Client, at(&canvas, "В начало списка"), 1, 1012), Some(json!({"do":"track","id":9,"quest":"a:letter"})));
        assert_eq!(s.press(&Client, at(&canvas, "Ульи"), 1, 1013), None);
        canvas.lines.clear();
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1014);
        assert!(!canvas.lines.iter().any(|(_, t)| t == "В начало списка" || t == "Показать печать"));
    }
}

#[test]
fn journal_names_only_the_selected_quest_giver_under_the_title() {
    let mut s = Screen::new(
        json!({"kind":"hero", "quests":[
            {"title":"Хлеб","from":" Грета ","goal":"Взять муку"},
            {"title":"Письмо","from":"  ","goal":"Вернуться"},
            {"title":"Ульи","done":true}
        ]}),
        0,
    );
    s.tab = 3;
    for selected in 0..3 {
        s.lists[0].sel = selected;
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 0);
        let card: Vec<_> = canvas.lines.iter().filter(|(r, _)| r[0] > 160.).map(|(_, t)| t.as_str()).collect();
        if selected == 0 {
            assert!(card.windows(3).any(|lines| lines == ["Хлеб", "От: Грета", "Взять муку"]));
        } else {
            assert!(!card.iter().any(|t| t.starts_with("От:")));
        }
    }
}

#[test]
fn hidden_lessons_leave_the_original_numbers_and_no_locked_details() {
    let mut s = Screen::new(
        json!({"kind":"teach","title":"Агна","id":9,"rows":[
            {"n":0,"name":"Светоч","locked":true,"why":"Нужен круг"},
            {"n":3,"name":"Повязка","can":true},
            {"n":6,"name":"Ловкость","can":false,"why":"Не хватает золота"},
            {"n":7,"name":"Исцеление","locked":true}
        ]}),
        0,
    );
    let draw = |s: &mut Screen| {
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 0);
        let lines: Vec<_> = canvas.lines.into_iter().map(|(_, t)| t).collect();
        assert!(!lines.iter().any(|t| matches!(t.as_str(), "Светоч" | "Исцеление" | "Пока рано" | "Нужен круг")));
        lines
    };
    let lines = draw(&mut s);
    assert!(lines.iter().any(|t| t == "Повязка"));
    assert!(lines.iter().any(|t| t == "Ловкость"));
    assert_eq!(s.key(&Client, "enter", 1, 0).unwrap()["n"], 3);
    s.update(json!({"kind":"teach","id":10,"rows":[{"name":"Исцеление","locked":true}]}), 10);
    assert!(draw(&mut s).iter().any(|t| t == "Пока учиться нечему"));
    assert_eq!(s.key(&Client, "enter", 1, 20), None);
}

#[test]
fn bag_search_takes_keys_only_while_typing_and_escape_clears_first() {
    let mut s = Screen::new(json!({"kind":"hero","id":5}), 0);
    let shortcuts = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "e", "q", "up", "down", "left", "right", "escape"];
    for key in shortcuts {
        assert!(!s.search_key(key, false));
    }
    assert!(!s.search_char('ф'));
    assert!(s.search_key("key.keyboard.slash", false));
    assert!(s.search_char('/'));
    assert!(s.query.is_empty());
    for key in &shortcuts[..11] {
        assert!(s.search_key(key, false));
    }
    s.things = vec![3, 4];
    s.lists[0].sel = 1;
    for c in "Ёж9".chars() {
        assert!(s.search_char(c));
    }
    assert!(s.things.is_empty() && s.selected(0) == 0);
    assert!(s.search_key("key.keyboard.backspace", false));
    assert_eq!(s.query, "Ёж");
    assert!(s.search_key("backspace", true));
    assert_eq!(s.query, "Ё");
    assert!(s.search_key("key.keyboard.escape", false));
    assert!(!s.searching && s.query.is_empty());
    assert!(!s.search_key("key.keyboard.escape", false));
    assert_eq!(s.exit_key(false), Some(json!({"do":"close","id":5})));
    s.tab = 2;
    assert!(!s.search_key("slash", false));
}

#[test]
fn bag_search_click_clear_and_long_text_fit_even_beside_the_longest_category() {
    for size in sizes() {
        let mut s = Screen::new(demo::window("hero", 1), 0);
        s.sort = 7;
        let at = |s: &mut Screen, label: &str| {
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 0);
            let ([x, y, ..], _) = canvas.lines.iter().rev().find(|(_, t)| t == label).unwrap();
            [x + 1., y + 1.]
        };
        let field = at(&mut s, "Поиск…");
        s.press(&Client, field, 1, 0);
        assert!(s.searching);
        for c in "Медвежья шкура ".repeat(5).chars() {
            s.search_char(c);
        }
        let clear = at(&mut s, "×");
        s.press(&Client, clear, 1, 0);
        assert!(s.query.is_empty() && !s.searching);
        assert!(!s.search_key("1", false));
    }
}

#[test]
fn repeated_trade_needs_a_reply() {
    let mut s = Screen::new(demo::window("trade", 1), 0);
    let mut canvas = Canvas { size: [320.0, 240.0], ..Default::default() };
    s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 10000);
    assert_eq!(s.key(&Client, "enter", 1, 10001).unwrap()["do"], "buy");
    assert_eq!(s.key(&Client, "enter", 1, 10002), None);
    s.key(&Client, "end", 1, 10003);
    assert_eq!(s.selected(0), 8);
}

#[test]
fn sleep_darkens_gradually_and_clears_at_dawn_or_on_early_exit() {
    let mut shade = SleepShade::default();
    let alpha = |shade: &SleepShade, now| {
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        shade.draw(&mut canvas, now);
        canvas.fills.first().map_or(0, |(r, color)| {
            assert_eq!(*r, [0., 0., 320., 240.]);
            color >> 24
        })
    };
    shade.update(true, false, 100);
    shade.update(true, false, 500);
    let dusk = [100, 550, 1000, 1450, 1900].map(|t| alpha(&shade, t));
    assert!(dusk.windows(2).all(|a| a[0] < a[1]));
    assert_eq!([dusk[0], dusk[2], dusk[4]], [0, 84, 168]);
    shade.update(true, true, 3000);
    assert_eq!([3000, 3600, 4200].map(|t| alpha(&shade, t)), [168, 84, 0]);
    shade.update(true, false, 5000);
    shade.update(false, false, 5900);
    assert_eq!([5900, 6500, 7100].map(|t| alpha(&shade, t)), [84, 42, 0]);
}

#[test]
fn bed_button_waits_for_morning_and_does_not_trap_the_player() {
    let mut state = State { in_bed: true, ..State::default() };
    assert!(matches!(state.stand(0), Flow::Continue));
    state.view = json!({"rested":true});
    state.writing = true;
    assert!(matches!(state.stand(100), Flow::Continue));
    state.writing = false;
    assert!(matches!(state.stand(200), Flow::Cancel));
    assert!(matches!(state.stand(250), Flow::Cancel));
    assert_eq!(state.say, [json!({"do":"stand"})]);
    assert!(matches!(state.stand(1250), Flow::Continue));
}

#[test]
fn escape_leaves_bed_chat_without_waking_or_repeating() {
    assert!(chat_screen("chat") && chat_screen("in_bed_chat"));
    for rested in [false, true] {
        let mut state = State { in_bed: true, view: json!({"rested":rested}), ..State::default() };
        assert!(matches!(state.bed_key("key.keyboard.t", false, 1), Flow::Continue));
        assert!(state.writing);
        assert!(matches!(state.bed_key("key.keyboard.escape", false, 2), Flow::Cancel));
        assert!(!state.writing);
        assert!(matches!(state.bed_key("key.keyboard.escape", true, 3), Flow::Cancel));
        assert!(state.say.is_empty() && state.standing.is_none());
        assert_eq!(matches!(state.bed_key("key.keyboard.escape", false, 4), Flow::Cancel), rested);
        assert_eq!(state.say.len(), usize::from(rested));
    }
    assert!(matches!(State::default().bed_key("key.keyboard.escape", false, 1), Flow::Continue));
}

#[test]
fn stealth_does_not_draw_casual_hud_eye() {
    for size in sizes() {
        for level in [Value::Null, json!(0), json!(1), json!(2), json!(3)] {
            let mut c = Canvas { size, ..Default::default() };
            hud::signals(&mut Pen::new(&mut c, [-1.; 2], &mut HashMap::new()), &json!({"stealth":level}), 0.);
            assert!(c.lines.is_empty() && c.counts.is_empty() && c.fills.is_empty());
        }
    }
}

#[test]
fn rewards_stack_with_banners_statuses_and_area() {
    for size @ [w, h] in sizes() {
        for busy in [false, true] {
            let mut view = json!({"rewards":{"seq":42,"items":[
                {"kind":"gold","text":"+12 з."},
                {"kind":"xp","text":"+35 опыта"},
                {"kind":"item","text":format!("+1 {}", "Длинное имя ".repeat(20))}
            ]}});
            if busy {
                view["promotion"] = json!(["Уровень 4", "Очки обучения: +10"]);
                view["skill_up"] = json!({"name":"Обращение с клинком","level":4});
                view["wound"] = json!(0.1);
                view["oil"] = json!({"name":"Масло огня","hits":5});
                view["fire_blade"] = json!(4);
                view["wind_edge"] = json!(7.2);
            }
            let mut canvas = Canvas { size, ..Default::default() };
            let mut rewards = hud::Rewards::default();
            let mut widths = HashMap::new();
            let mut p = Pen::new(&mut canvas, [-1.; 2], &mut widths);
            let mut place = hud::Place::default();
            place.update("Застава у Высокого Брода на дальнем берегу", 1);
            let top = hud::statuses(&mut p, &view);
            assert_eq!(top, if busy { 130. } else { 6. });
            rewards.draw(&mut p, &view["rewards"], top, 1);
            place.column_bottom = rewards.draw(&mut p, &view["rewards"], top, 501);
            hud::signals(&mut p, &view, place.column_bottom);
            place.label(&mut p, 1.);
            assert!(place.column_bottom <= h - 42.);
            for (i, accent) in [look::GOLD, look::BRONZE, look::TEXT].into_iter().enumerate() {
                let y = top + 17. * i as f32;
                assert!(canvas.fills.contains(&([w - 7., y, 1., 14.], accent)));
                let (rect, label) = canvas.lines.iter().find(|(r, _)| r[1] == y + 3.).unwrap();
                assert!(rect[0] + rect[2] < w - 7.);
                assert!(label.starts_with(["+12 з.", "+35 опыта", "+1 "][i]));
            }
            assert!(canvas.lines.iter().any(|(_, t)| t.starts_with("+1 ") && t.ends_with('…')));
        }
    }
}

#[test]
fn rewards_fade_once_per_sequence_and_page() {
    let mut rewards = hud::Rewards::default();
    let mut v = json!({"seq":42,"items":vec![json!({"kind":"gold","text":"+12 з."});5]});
    let mut draw = |now, v: &Value| {
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        rewards.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), v, 130., now);
        (canvas.lines.len(), canvas.fills.last().map_or(0, |(_, c)| c >> 24))
    };
    assert_eq!(draw(0, &v), (0, 0));
    assert!((1..255).contains(&draw(45, &v).1));
    assert_eq!(draw(300, &v), (4, 255));
    assert!((1..255).contains(&draw(1480, &v).1));
    assert_eq!(draw(2300, &v), (1, 255));
    assert_eq!(draw(3300, &v), (0, 0));
    v["seq"] = json!(43);
    assert_eq!(draw(6100, &v), (0, 0));
    assert_eq!(draw(6500, &v), (4, 255));
    v["items"] = json!([]);
    assert_eq!(draw(6600, &v), (0, 0));
}

#[test]
fn goals_stay_in_the_journal() {
    for mode in ["plain", "wound"] {
        let mut view = demo::view(mode);
        view["goal_word"] = json!("На заметку");
        let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
        hud::signals(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &view, 0.);
        assert!(canvas.lines.is_empty() && canvas.counts.is_empty());
        let mut hero = Screen::new(json!({"kind":"hero","goal":view["goal"]}), 0);
        hero.tab = 3;
        hero.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
        assert!(canvas.lines.iter().any(|(_, line)| line.starts_with(if mode == "plain" { "Поговорить" } else { "Убить" })));
    }
}

#[test]
fn game_and_death() {
    for size in sizes() {
        let mut canvas = Canvas { size, ..Default::default() };
        let mut widths = HashMap::new();
        let mut p = Pen::new(&mut canvas, [-1.0; 2], &mut widths);
        let mut v = demo::view("chant");
        v["spell"] = json!("длинное название ".repeat(120));
        hud::hotbar(&mut p, &Client, &v, [None; 9], false, [size[0] / 2.0 - 91.0, size[1] - 22.0]);
        v["promotion"] = json!(["Уровень 4", "Очки обучения: +10"]);
        hud::signals(&mut p, &v, 0.);
        let mut f = fall::Fall::default();
        for t in 1..=28 {
            f.step(true, false, t * 100)
        }
        f.draw(p.d);
    }
}

#[test]
fn chest_shows_current_purse_between_title_and_close() {
    for size in sizes() {
        let mut s = Screen::new(json!({"kind":"chest","title":"Сундук"}), 0);
        s.health = Some(hud::Health { now: 20., max: 25. });
        for (gold, label) in [(0, "0"), (23, "23"), (35, "35"), (1234567, "1 234 567")] {
            if gold > 1000 {
                s.window["title"] = json!("Сундук ".repeat(100));
            }
            s.window["gold"] = json!(gold);
            let mut canvas = Canvas { size, ..Default::default() };
            s.chest_rows(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, &[]);
            let [coin] = canvas.coins.as_slice() else { panic!("Монета в шапке сундука: {:?}", canvas.coins) };
            let line = |name| canvas.lines.iter().find(|(_, t)| t == name).unwrap().0;
            let amount = line(label);
            let close = line("×");
            let title = canvas.lines.iter().find(|(_, t)| t.starts_with("Сундук")).unwrap().0;
            assert_eq!(amount[1], coin[1]);
            assert_eq!(title[1], amount[1]);
            assert!(title[0] + title[2] < amount[0] && amount[0] + amount[2] < coin[0] && coin[0] + coin[2] < close[0]);
        }
    }
}

#[test]
fn empty_chest_and_last_of_three_hundred() {
    for size in sizes() {
        let mut canvas = Canvas { size, ..Default::default() };
        let mut widths = HashMap::new();
        let mut p = Pen::new(&mut canvas, [-1.0; 2], &mut widths);
        let mut s = Screen::new(json!({"kind":"chest","title":"Сундук ".repeat(100)}), 0);
        s.chest_rows(&mut p, &Client, &[]);
        assert!(s.whole.is_empty());
        let area = [10.0, 40.0, 110.0, 120.0];
        let rows = |s: &mut Screen, p: &mut Pen| s.rows(p, 0, area, &[20.0; 300], (0..300).map(screen::Act::Move).collect());
        rows(&mut s, &mut p);
        s.key(&Client, "end", 1, 1000);
        let last = rows(&mut s, &mut p);
        assert_eq!(last.last().map(|(i, _, on)| (*i, *on)), Some((299, true)));
    }
}

#[test]
fn lost_focus_releases_scrollbar() {
    let mut s = Screen::new(demo::window("trade", 1), 0);
    let draw = |s: &mut Screen, mouse| {
        let mut canvas = Canvas { size: [320.0, 240.0], ..Default::default() };
        s.draw(&mut Pen::new(&mut canvas, mouse, &mut HashMap::new()), &Client, 10000);
    };
    draw(&mut s, [151.0, 42.0]);
    s.press(&Client, [151.0, 42.0], 1, 10001);
    draw(&mut s, [151.0, 159.0]);
    assert_eq!(s.selected(0), 0);
}

#[test]
fn mana_budget_and_scroll() {
    let mut v = demo::window("hero", 1);
    v["mana_max"] = json!(10);
    v["spells"][0]["about"] = json!("строка ".repeat(110) + "Хвост");
    let mut s = Screen::new(v, 0);
    s.tab = 2;
    let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
    for _ in 0..100 {
        canvas.lines.clear();
        s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
        s.wheel([240., 120.], -1.);
    }
    assert!(canvas.lines.iter().any(|(_, t)| t.contains("Хвост")));
    assert!(canvas.lines.iter().any(|(_, t)| t == "18 / 10"));
}

#[test]
fn grab_keeps_thumb_position() {
    let mut s = Screen::new(demo::window("trade", 1), 0);
    let mut c = Canvas { size: [320., 240.], ..Default::default() };
    s.draw(&mut Pen::new(&mut c, [-1.; 2], &mut HashMap::new()), &Client, 1000);
    // Нижняя часть самой ручки, а не произвольное место на полосе прокрутки.
    let &([x, y, _, h], _) = c.fills.iter().find(|([x, _, w, _], color)| *x < 160. && *w == 2. && *color == look::BRONZE).unwrap();
    let at = [x + 1., y + h - 1.];
    c.lines.clear();
    s.draw(&mut Pen::new(&mut c, at, &mut HashMap::new()), &Client, 1001);
    assert!(s.press(&Client, at, 1, 1002).is_none());
    s.release(at);
    c.lines.clear();
    s.draw(&mut Pen::new(&mut c, [-1.; 2], &mut HashMap::new()), &Client, 1003);
    assert_eq!(s.selected(0), 0);
}

struct OptionsClient {
    requests: Vec<TitleRequest>,
    closed: usize,
    snap: menu::Snapshot,
}

impl Default for OptionsClient {
    fn default() -> Self {
        Self {
            requests: vec![],
            closed: 0,
            snap: menu::Snapshot {
                master_volume: 0.8,
                fov: 70.0,
                render_distance: 12,
                brightness: 0.5,
                sensitivity: 0.5,
                gui_scale: 0,
                vsync: true,
            },
        }
    }
}

impl Host for OptionsClient {}
mod_api::impl_host_areas!(OptionsClient, except(items));
impl ItemsHost for OptionsClient {
    fn item_key(&self, _: &Identifier) -> Option<ItemKey> {
        None
    }
}
impl ClientHost for OptionsClient {}
mod_api::impl_client_host_areas!(OptionsClient, except(menus, client_options, effects, config, screens, title_request));
impl TitleRequestClientHost for OptionsClient {
    fn request_title(&mut self, request: TitleRequest) -> NativeTitleResult {
        self.requests.push(request);
        NativeTitleResult::Queued
    }
}
impl ScreensClientHost for OptionsClient {
    fn close_screen(&mut self) -> bool {
        self.closed += 1;
        true
    }
    fn window_focused(&self) -> bool {
        true
    }
}
impl MenusClientHost for OptionsClient {
    fn local_player(&self) -> Option<PlayerRef> {
        None
    }
}
impl ClientOptionsClientHost for OptionsClient {
    fn input_glyph(&self, _: &str) -> Option<InputGlyph> {
        None
    }
    fn audio_options(&self) -> ClientAudioOptions {
        ClientAudioOptions { master_volume: self.snap.master_volume }
    }
    fn graphics_options(&self) -> ClientGraphicsOptions {
        ClientGraphicsOptions {
            fov: self.snap.fov,
            render_distance: self.snap.render_distance,
            simulation_distance: 12,
            brightness: self.snap.brightness,
            max_fps: 120,
            vsync: self.snap.vsync,
            fullscreen: false,
            view_bobbing: true,
            smooth_lighting: true,
            particles: 0,
            entity_distance: 1.0,
            biome_blend: 2,
        }
    }
    fn gui_options(&self) -> ClientGuiOptions {
        ClientGuiOptions {
            gui_scale: self.snap.gui_scale,
            attack_indicator: 1,
            main_hand_left: false,
            reduced_debug_info: false,
            advanced_item_tooltips: false,
            high_contrast: false,
            show_subtitles: false,
            notification_display_time: 1.0,
            text_background_opacity: 0.5,
            background_for_chat_only: false,
            menu_blur: 4,
        }
    }
    fn input_options(&self) -> ClientInputOptions {
        ClientInputOptions {
            sensitivity: self.snap.sensitivity,
            invert_x: false,
            invert_y: false,
            mouse_wheel_sensitivity: 1.0,
            discrete_scroll: false,
            toggle_crouch: false,
            toggle_sprint: false,
            auto_jump: false,
        }
    }
}
impl EffectsClientHost for OptionsClient {
    fn play_local_sound(&self, _: &SoundPlay, _: u32) -> Option<SoundRef> {
        None
    }
}
impl ConfigClientHost for OptionsClient {
    fn translate(&self, _: &str) -> Option<String> {
        None
    }
}

#[test]
fn title_pause_settings_and_reload_fit_every_size() {
    let mut host = OptionsClient::default();
    for size in sizes() {
        let mut m = menu::Menu::default();

        // Главный экран
        let mut canvas = Canvas { size, ..Default::default() };
        m.draw_title(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()));
        for label in ["Осенний край", "Продолжить", "Новая игра", "Настройки Долины", "Все настройки", "Выход"]
        {
            assert!(canvas.lines.iter().any(|(_, t)| t == label), "title missing {label} at {size:?}");
        }

        // Экран паузы
        canvas = Canvas { size, ..Default::default() };
        m.draw_pause(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()));
        for label in ["Пауза", "Вернуться в игру", "Начать заново", "Настройки Долины", "Все настройки", "Выйти в меню"]
        {
            assert!(canvas.lines.iter().any(|(_, t)| t == label), "pause missing {label} at {size:?}");
        }

        // Настройки Долины (с «Авто» и с числовым масштабом)
        for gui_scale in [0, 3] {
            host.snap.gui_scale = gui_scale;
            canvas = Canvas { size, ..Default::default() };
            m.draw_settings(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &host);
            assert!(canvas.lines.iter().any(|(_, t)| t == "Настройки Долины"), "settings title at {size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == "Назад"), "settings back at {size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == if gui_scale == 0 { "Авто" } else { "3" }), "gui_scale label at {size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == "80%"), "volume at {size:?}");
            for label in ["Общая громкость", "Музыка", "Окружение", "Люди и звери", "Вертикальная синхронизация"]
            {
                assert!(canvas.lines.iter().any(|(_, t)| t == label), "settings {label} at {size:?}");
            }
            assert_eq!(canvas.lines.iter().filter(|(_, t)| t == "100%").count(), 3, "three channel volumes at {size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == "70°"), "fov at {size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == "Вкл"), "vsync at {size:?}");
            assert!(!canvas.lines.iter().any(|(_, t)| t == "Полный экран"), "fullscreen hidden at {size:?}");
        }

        // Оверлей перезагрузки
        canvas = Canvas { size, ..Default::default() };
        menu::draw_reload_overlay(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), 0.42);
        assert!(canvas.lines.iter().any(|(_, t)| t == "Загрузка…"), "reload label at {size:?}");
    }
}

fn menu_view(id: &'static str, [w, h]: [f32; 2]) -> ScreenView<'static> {
    mod_api::__private::built::ScreenView { id, menu: None, title: None, rect: [0., 0., w, h], slots: 0, mouse: [-1.; 2], partial_tick: 0. }
        .into()
}

#[test]
fn world_select_keeps_play_back_list_and_search() {
    let ui = Mod::default();
    for size @ [w, h] in sizes() {
        let screen = menu_view("world_select", size);
        let x = (w / 2.).floor();
        let mut children = vec![
            ScreenChild::new("play-selected-world", "Играть", [x - 154., h - 52., 150., 20.], false),
            ScreenChild::new("create-new-world", "selectWorld.create", [x + 4., h - 52., 150., 20.], true),
            ScreenChild::new("edit", "Настроить", [x - 154., h - 28., 71., 20.], false),
            ScreenChild::new("delete", "Удалить", [x - 75., h - 28., 71., 20.], true),
            ScreenChild::new("re-create", "Re-Create", [x + 4., h - 28., 71., 20.], true),
            ScreenChild::new("back", "Назад", [x + 83., h - 28., 71., 20.], true),
            // В этой версии рисуются отдельно. Не удалять и при появлении в children.
            ScreenChild::new("search", "Поиск", [x - 100., 21., 200., 20.], true),
            ScreenChild::new("world-list", "Долина", [0., 49., w, h - 109.], true),
        ];
        let keep = [0, 5, 6, 7].map(|i| children[i].clone());
        ui.screen_init_post_v2(&Client, &mut ScreenInitPostV2Event { screen: &screen, children: &mut children });
        assert_eq!(children, keep);
        let mut canvas = Canvas { size, ..Default::default() };
        ui.state.lock().unwrap().pending_new_game = true;
        ui.screen_render_post(&Client, &mut ScreenRenderPostEvent { screen: &screen, draw: &mut canvas });
        let [left, _, width, _] = canvas.lines[0].0;
        assert!(left >= x - 154. && left + width < keep[1].bounds[0]);
        for current in [&screen, &menu_view("title", size)] {
            let new = menu_view("world_create", size);
            assert_eq!(ui.screen_opening(&Client, &mut ScreenOpeningEvent { current, new: &new }), Some(ScreenOpening::Cancel));
        }
        let state = ui.state.lock().unwrap();
        assert!(!state.pending_new_game && state.menu.missing_save);
    }
}

#[test]
fn confirmation_mouse_keys_and_cancel_on_both_menus() {
    for size in sizes() {
        for (page, label, action) in [
            ("title", "Новая игра", menu::MenuAction::WorldList { new_game: true }),
            ("paused", "Начать заново", menu::MenuAction::Restart),
        ] {
            let ui = Mod::default();
            let screen = menu_view(page, size);
            let draw = || {
                let mut canvas = Canvas { size, ..Default::default() };
                ui.screen_render_post(&Client, &mut ScreenRenderPostEvent { screen: &screen, draw: &mut canvas });
                canvas
            };
            let click = |canvas: &Canvas, label: &str| {
                let ([x, y, ..], _) = canvas.lines.iter().find(|(_, t)| t == label).unwrap();
                let mut screen = screen;
                screen.mouse = [x + 2., y + 2.];
                ui.screen_mouse_moved_pre(
                    &Client,
                    &mut ScreenMouseMovedPreEvent { screen: &screen, delta: [1.; 2], modifiers: 0, cancelled: false },
                );
                let mut e = ScreenMouseButtonPressedPreEvent { screen: &screen, button: 0, modifiers: 0, cancelled: false };
                assert_eq!(ui.screen_mouse_button_pressed_pre(&Client, &mut e), Flow::Cancel);
            };
            let key = |key, repeat| {
                let mut e = ScreenKeyPressedPreEvent { screen: &screen, key, repeat, modifiers: 0, cancelled: false };
                ui.screen_key_pressed_pre(&Client, &mut e)
            };
            let main = draw();
            click(&main, label);
            let dialog = draw();
            let words = dialog.lines.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" ");
            assert_eq!(
                words,
                "Новая игра Начать Долину с самого начала? Текущий герой, вещи, золото и дела будут сброшены. Начать заново Отмена"
            );
            click(&main, if page == "title" { "Продолжить" } else { "Вернуться в игру" }); // Подложка не принимает нажатия.
            click(&dialog, "Отмена");
            assert_eq!(draw().lines, main.lines);
            assert_eq!(key("key.keyboard.enter", false), Flow::Cancel);
            assert_eq!(key("key.keyboard.escape", false), Flow::Cancel);
            assert_eq!(draw().lines, main.lines);
            assert_eq!(key("key.keyboard.escape", false), Flow::Continue);
            key("enter", false);
            key("enter", false); // По умолчанию «Отмена».
            assert_eq!(draw().lines, main.lines);
            key("enter", false);
            key("left", false);
            key("right", false);
            key("enter", false);
            assert_eq!(draw().lines, main.lines);
            key("enter", false);
            key("left", false);
            key("enter", true);
            assert!(ui.state.lock().unwrap().menu.pending.is_empty());
            key("enter", false);
            assert_eq!(ui.state.lock().unwrap().menu.pending.pop(), Some(action.clone()));
            click(&draw(), label);
            click(&draw(), "Начать заново");
            assert_eq!(ui.state.lock().unwrap().menu.pending, [action]);
        }
    }
}

#[test]
fn new_game_waits_for_the_valley_once_and_back_or_continue_disarms_it() {
    let ui = Mod::default();
    let mut host = OptionsClient::default();
    let open = |host: &mut OptionsClient, new_game| {
        ui.state.lock().unwrap().menu.pending.push(menu::MenuAction::WorldList { new_game });
        ui.run_menu_actions(host);
        assert_eq!(host.requests.pop(), Some(TitleRequest::WorldList));
        assert_eq!(ui.state.lock().unwrap().pending_new_game, new_game);
    };
    open(&mut host, true);
    let list = menu_view("world_select", [320., 240.]);
    let title = menu_view("title", [320., 240.]);
    ui.screen_opening(&host, &mut ScreenOpeningEvent { current: &list, new: &title });
    assert!(!ui.state.lock().unwrap().pending_new_game);
    open(&mut host, true);
    open(&mut host, false);
    open(&mut host, true);
    {
        let mut state = ui.state.lock().unwrap();
        state.wait_for_player();
        for view in [Value::Null, json!({}), json!({"sandbox":true})] {
            state.view = view;
            state.start_if_ready();
            assert!(state.pending_new_game && state.say.is_empty());
        }
        state.view = json!({"area":"Долина"});
        state.start_if_ready();
        state.start_if_ready();
        assert!(!state.pending_new_game);
        assert_eq!(state.say.pop(), Some(json!({"do":"new_game"})));
        assert!(state.say.is_empty());
        state.menu.pending.push(menu::MenuAction::Restart);
    }
    ui.run_menu_actions(&mut host);
    assert_eq!(host.closed, 1);
    assert!(host.requests.is_empty());
    assert_eq!(ui.state.lock().unwrap().say, [json!({"do":"new_game"})]);
}

#[test]
fn title_navigation_with_keys_and_mouse() {
    let host = OptionsClient::default();
    let mut m = menu::Menu::default();
    let mut canvas = Canvas { size: [480.0, 270.0], ..Default::default() };
    m.draw_title(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()));

    // Клавиатура: вверх с 0 → 4 («Выход»), вниз → 0 («Продолжить»), Enter (repeat игнорируется)
    assert!(m.title_key(&host, "key.keyboard.up", false));
    assert_eq!(m.title_sel, 4);
    assert!(m.title_key(&host, "key.keyboard.enter", true));
    assert!(m.pending.is_empty());
    assert!(m.title_key(&host, "key.keyboard.enter", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::Title(TitleRequest::Quit)));

    assert!(m.title_key(&host, "key.keyboard.s", false));
    assert_eq!(m.title_sel, 0);
    assert!(m.title_key(&host, "key.keyboard.space", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::WorldList { new_game: false }));

    // Мышь: клик по каждой кнопке по координатам текста
    let click_label = |m: &mut menu::Menu, label: &str| {
        let ([x, y, ..], _) = canvas.lines.iter().find(|(_, t)| t == label).unwrap();
        m.title_hover([x + 2.0, y + 2.0]);
        assert!(m.title_click(&host, [x + 2.0, y + 2.0]));
    };
    click_label(&mut m, "Настройки Долины");
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::OpenSettings(menu::ReturnTo::Title)));
    click_label(&mut m, "Все настройки");
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::Title(TitleRequest::Options)));
}

#[test]
fn pause_navigation_with_keys_and_mouse() {
    let host = OptionsClient::default();
    let mut m = menu::Menu::default();
    let mut canvas = Canvas { size: [480.0, 270.0], ..Default::default() };
    m.draw_pause(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()));

    assert!(m.pause_key(&host, "key.keyboard.down", false));
    assert!(m.pause_key(&host, "key.keyboard.down", false));
    assert_eq!(m.pause_sel, 2);
    assert!(m.pause_key(&host, "key.keyboard.enter", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::OpenSettings(menu::ReturnTo::Pause)));

    let click_label = |m: &mut menu::Menu, label: &str| {
        let ([x, y, ..], _) = canvas.lines.iter().find(|(_, t)| t == label).unwrap();
        m.pause_hover([x + 2.0, y + 2.0]);
        assert!(m.pause_click(&host, [x + 2.0, y + 2.0]));
    };
    click_label(&mut m, "Вернуться в игру");
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::CloseScreen));
    click_label(&mut m, "Все настройки");
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::OpenOptionsFromPause));
    click_label(&mut m, "Выйти в меню");
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::Disconnect));
}

#[test]
fn settings_controls_step_clamp_and_toggle() {
    let mut host = OptionsClient::default();
    let mut m = menu::Menu::default();
    let mut canvas = Canvas { size: [480.0, 270.0], ..Default::default() };
    m.draw_settings(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &host);

    // Строка 0: Общая громкость 0.8 → +10% → 0.9
    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::MasterVolume, ClientOptionValue::Float(0.9))));

    // Строки 1–3: Музыка, Окружение, Люди и звери. Со 100% вправо некуда, влево — 90%.
    for channel in menu::Channel::ALL {
        assert!(m.settings_key(&host, "key.keyboard.down", false));
        assert!(m.settings_key(&host, "key.keyboard.right", false));
        assert_eq!(m.pending.pop(), None);
        assert!(m.settings_key(&host, "key.keyboard.left", false));
        assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetVolume(channel, 0.9)));
        assert_eq!(m.mix.get(channel), 0.9);
    }

    // Строка 4: Поле зрения 70 → +5 → 75, и граница 100 не пробивается
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::Fov, ClientOptionValue::Float(75.0))));
    host.snap.fov = 100.0;
    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert_eq!(m.pending.pop(), None);

    // Строка 5: Дальность обзора 12 → -2 → 10, граница 6 не пробивается
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.left", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::RenderDistance, ClientOptionValue::Int(10))));
    host.snap.render_distance = 6;
    assert!(m.settings_key(&host, "key.keyboard.left", false));
    assert_eq!(m.pending.pop(), None);

    // Строка 6: Яркость 0.5 → +10% → 0.6
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::Brightness, ClientOptionValue::Float(0.6))));

    // Строка 7: Чувствительность 0.5 → -5% → 0.45
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.left", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::Sensitivity, ClientOptionValue::Float(0.45))));

    // Строка 8: Масштаб интерфейса 0 («Авто») → влево ничего, вправо → 1
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.left", false));
    assert_eq!(m.pending.pop(), None);
    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::GuiScale, ClientOptionValue::Int(1))));

    // Строка 9: Вертикальная синхронизация (true → false)
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.space", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::SetOption(ClientOption::Vsync, ClientOptionValue::Bool(false))));

    // Строка 10 (подвал): 0 = «Настройки камеры», 1 = «Назад»
    assert!(m.settings_key(&host, "key.keyboard.down", false));
    assert!(m.settings_key(&host, "key.keyboard.enter", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::OpenCameraSettings));

    assert!(m.settings_key(&host, "key.keyboard.right", false));
    assert!(m.settings_key(&host, "key.keyboard.enter", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::CloseSettings));

    // Escape закрывает настройки
    assert!(m.settings_key(&host, "key.keyboard.escape", false));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::CloseSettings));

    // Клик мышью по кнопкам «Настройки камеры» и «Назад»
    let ([cx, cy, ..], _) = canvas.lines.iter().find(|(_, t)| t == "Настройки камеры").unwrap();
    assert!(m.settings_click(&host, [cx + 2.0, cy + 2.0]));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::OpenCameraSettings));

    let ([bx, by, ..], _) = canvas.lines.iter().find(|(_, t)| t == "Назад").unwrap();
    assert!(m.settings_click(&host, [bx + 2.0, by + 2.0]));
    assert_eq!(m.pending.pop(), Some(menu::MenuAction::CloseSettings));
}

#[test]
fn volume_tracks_take_a_click_and_the_mix_survives_a_restart() {
    let host = OptionsClient::default();
    for size in sizes() {
        let mut m = menu::Menu::default();
        let mut canvas = Canvas { size, ..Default::default() };
        m.draw_settings(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &host);
        // Середина дорожки «Музыки» — там же, где её число.
        let (_, [_, ly, ..]) = canvas.lines.iter().map(|(r, t)| (t, *r)).find(|(t, _)| *t == "Музыка").unwrap();
        let ([x, y, w, _], _) = canvas.lines.iter().find(|([_, y, ..], t)| t == "100%" && (y - ly).abs() <= 2.0).unwrap();
        assert!(m.settings_click(&host, [x + w / 2.0, y + 2.0]), "{size:?}");
        let Some(menu::MenuAction::SetVolume(menu::Channel::Music, v)) = m.pending.pop() else { panic!("{size:?}") };
        assert!((0.35..=0.65).contains(&v), "{v} at {size:?}");
        assert_eq!(m.mix.get(menu::Channel::Music), v);
    }
    let mut mix = menu::Mix::default();
    mix.set(menu::Channel::Ambient, 0.25);
    mix.set(menu::Channel::Creatures, 3.0);
    assert_eq!(menu::Mix::parse(&mix.save()), mix);
    assert_eq!(mix.get(menu::Channel::Creatures), 1.0);
    assert_eq!(menu::Mix::parse("music=nan\nmusic=x\nвздор\nambient=0.5"), menu::Mix([1.0, 0.5, 1.0]));
}

#[test]
fn shop_shows_numbers_and_what_the_hero_has_now() {
    for size in sizes() {
        let mut s = Screen::new(demo::window("trade", 1), 0);
        let draw = |s: &mut Screen| {
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 1000);
            canvas
        };
        // Движок прислал готовое сравнение.
        let canvas = draw(&mut s);
        for line in ["Урон 7", "Сейчас: Ржавый меч", "+2 к урону"] {
            assert!(canvas.lines.iter().any(|(_, t)| t == line), "{line} at {size:?}");
        }
        // Сравнения нет: кирасу сравниваем сами с пустым местом на груди.
        for _ in 0..4 {
            s.key(&Client, "down", 1, 1001);
        }
        assert_eq!(s.selected(0), 4);
        let canvas = draw(&mut s);
        for line in ["Защита 6", "Сейчас: ничего", "+6 к защите"] {
            assert!(canvas.lines.iter().any(|(_, t)| t == line), "{line} at {size:?}");
        }
        // Простая вещь без чисел: строки сравнения нет, описание на две строки.
        s.key(&Client, "down", 1, 1002);
        let canvas = draw(&mut s);
        assert!(!canvas.lines.iter().any(|(_, t)| t.starts_with("Сейчас") || t.starts_with("Урон")), "{size:?}");
    }
    let sword = json!({"item":"minecraft:iron_sword","damage":7,"compare":{"now":"Старый","diff":"−1 к урону"}});
    let gauge = trade::gauge(&Client, &[], &sword, true);
    assert_eq!(gauge.diff, Some(("−1 к урону".into(), look::RED)));
    assert_eq!(trade::gauge(&Client, &[], &sword, false).now, None);
    let pants = json!({"item":"common:work_legs"});
    let shirt = json!({"item":"common:work_chest","armor":1,"compare":{"now":"Кираса","diff":-4}});
    let gauge = trade::gauge(&Client, &[], &pants, true);
    assert_eq!(gauge.stats, ["Защита 0"]);
    assert_eq!(gauge.diff, None);
    let gauge = trade::gauge(&Client, &[], &shirt, true);
    assert_eq!(gauge.stats, ["Защита 1"]);
    assert_eq!(gauge.diff, Some(("+1 к защите".into(), look::GREEN)));
}

#[test]
fn mastery_card_shows_only_earned_milestones_without_duplicate_skills() {
    let window = |skills: Value| {
        json!({"kind":"hero","id":3,"tab":1,"points":10,"masteries":[{"id":"archery","name":"Стрельба из лука","value":52,"progress":0.3,"cap":60,
            "about":"Стрельба по цели","rank":"Самоучка: порог 60","effect":"+8% к урону стрел","teacher":"Учителя: Ивар, Фрида.","links":"Ловкость +1",
            "grade_name":"Боец","milestones":[{"at":25,"text":"Твёрдая рука","unlocked":true},{"at":50,"text":"С ходу","unlocked":true},
            {"at":75,"text":"Две стрелы"}]}],"skills":skills})
    };
    for size in sizes() {
        for (skills, unique) in
            [(json!([{"name":"стрельба из лука","value":1}]), false), (json!([{"name":"Охотничье дело","value":2}]), true)]
        {
            let mut s = Screen::new(window(skills), 0);
            s.tab = 1;
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, 1000);
            let has = |line: &str| canvas.lines.iter().any(|(_, t)| t == line);
            for line in ["Очки обучения: 10", "Ур. 52", "Стрельба по цели", "+8% к урону стрел", "Вехи", "25 — Твёрдая рука", "50 — С ходу"]
            {
                assert!(has(line), "{line} at {size:?}");
            }
            for hidden in ["Учител", "Ивар", "Самоучка", "порог", "75 —", "Две стрелы", "Связи:"] {
                assert!(!canvas.lines.iter().any(|(_, t)| t.contains(hidden)));
            }
            assert_eq!(has("Ступени выучки"), unique, "{size:?}");
            assert_eq!(has("Охотничье дело"), unique, "{size:?}");
        }
    }
}

#[test]
fn mastery_thresholds_do_not_preview_future_or_locked_rewards() {
    for level in [0, 24, 25, 49, 50, 74, 75] {
        let mut s = Screen::new(
            json!({"kind":"hero","masteries":[{"name":"Лук","value":level,
            "milestones":[{"at":25,"text":"Раз"},{"at":50,"text":"Два"},{"at":75,"text":"Три","unlocked":true},
                          {"at":1,"text":"Закрыто","unlocked":false}]}]}),
            0,
        );
        s.tab = 1;
        let mut c = Canvas { size: [320., 240.], ..Default::default() };
        s.draw(&mut Pen::new(&mut c, [-1.; 2], &mut HashMap::new()), &Client, 0);
        let has = |line: &str| c.lines.iter().any(|(_, t)| t == line);
        assert_eq!(has("Вехи"), level >= 25);
        assert_eq!(has("25 — Раз"), level >= 25);
        assert_eq!(has("50 — Два"), level >= 50);
        assert_eq!(has("75 — Три"), level >= 75);
        assert!(!has("1 — Закрыто"));
    }
}

#[test]
fn stolen_stacks_keep_a_readable_mark_even_in_narrow_rows() {
    for room in [54., 96., 160.] {
        let mut canvas = Canvas { size: [room, 40.], ..Default::default() };
        let mut widths = HashMap::new();
        let mut pen = Pen::new(&mut canvas, [-1.; 2], &mut widths);
        bag::stack_label(&mut pen, "Картофель", [0., 0.], room, false, false);
        bag::stack_label(&mut pen, "Картофель", [0., 20.], room, true, true);
        assert_eq!(canvas.lines.iter().filter(|(_, s)| s == "Картофель").count(), 2);
        let marks: Vec<_> = canvas.lines.iter().filter(|(_, s)| s == "чужое").collect();
        assert_eq!(marks.len(), 1);
        assert!(marks[0].0[1] >= 20.);
    }
}

#[test]
fn journal_shows_only_the_selected_quest_note_or_rumour() {
    let window = json!({"kind":"hero","id":9,
        "quests":[{"title":"Куриные прятки","goal":"Поймать курицу","when":"День 3, вечер","current":true,"id":"a:hens"},
                  {"title":"Ульи","done":true,"when":"День 2","result":"Пасечник отдал мёд"},
                  {"title":"Опись","done":true}],
        "notes":["Повязка в сундуке",{"text":"У моста есть брод","day":4}],
        "heard":[{"text":"Кузнец ищет уголь","when":"День 5, утро"},"Третий слух"]});
    for size in sizes() {
        let mut s = Screen::new(window.clone(), 0);
        s.tab = 3;
        let draw = |s: &mut Screen| {
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
            canvas
        };
        let canvas = draw(&mut s);
        let at = |line: &str| canvas.lines.iter().find(|(_, t)| t == line).unwrap().0;
        assert!(at("Поручения")[1] < at("Записи и слухи")[1]);
        for (i, expected) in [
            vec!["Куриные прятки", "День 3, вечер", "Поймать курицу"],
            vec!["Ульи", "День 2", "Пасечник отдал мёд"],
            vec!["Опись", "Выполнено"],
            vec!["Запись", "Повязка в сундуке"],
            vec!["Запись", "День 4", "У моста есть брод"],
            vec!["Слух", "День 5, утро", "Кузнец ищет уголь"],
            vec!["Слух", "Третий слух"],
        ]
        .into_iter()
        .enumerate()
        {
            if i == 3 {
                let [x, y, ..] = at("Повязка в сундуке");
                assert_eq!(s.press(&Client, [x + 1., y + 1.], 1, 1001), None);
            } else if i > 0 {
                s.key(&Client, "down", 1, 1002);
            }
            let c = draw(&mut s);
            let right: Vec<_> = c.lines.iter().filter(|(r, _)| r[0] == at("Поймать курицу")[0]).map(|(_, t)| t.as_str()).collect();
            assert_eq!(right, expected, "{size:?}");
        }
    }
}

#[test]
fn offhand_badges_sit_inside_their_cells_and_the_quick_slot_beside_the_bar() {
    for size in sizes() {
        let [w, h] = size;
        let at = [(w / 2.0).floor() - 91.0, h - 22.0];
        // Полоса опыта кончается на h − 24: значки ниже неё, каждый в своей ячейке и без соседей.
        let badges: Vec<Rect> = (0..9).map(|i| hud::off_badge(i, at)).collect();
        for (i, r) in badges.iter().enumerate() {
            let cell = [at[0] + 1.0 + i as f32 * 20.0, at[1] + 1.0, 20.0, 20.0];
            assert!(r[0] >= cell[0] && r[1] >= cell[1] && r[0] + r[2] <= cell[0] + cell[2] && r[1] + r[3] <= cell[1] + cell[3]);
            assert!(r[1] >= h - 24.0 && r[2] - 2.0 == 8.0 && r[3] - 2.0 == 8.0, "{size:?}");
            // Число вещей и полоса прочности — внизу основного значка: туда не заходим.
            assert!(r[1] + r[3] <= at[1] + 3.0 + 10.0);
            if let Some(next) = badges.get(i + 1) {
                assert!(r[0] + r[2] <= next[0]);
            }
        }
        let q = hud::quick_slot(at);
        assert!(q[0] >= at[0] + 182.0 && q[0] + q[2] <= w && q[1] + q[3] <= h && q[1] >= h - 24.0, "{size:?}");
    }
}

#[test]
fn offhand_picture_holds_still_while_the_server_moves_things() {
    use pack::Steady;
    let row = |items: &[(usize, u32)]| -> [Option<(u32, u32)>; 9] {
        std::array::from_fn(|i| items.iter().find(|(at, _)| *at == i).map(|(_, k)| (*k, *k)))
    };
    let shown = |s: &Steady<u32, u32>| (0..9).map(|i| s.get(i).copied()).collect::<Vec<_>>();
    let mut s = Steady::default();
    // Ячейка 1 в руке со щитом 7, у ячейки 2 закреплён кинжал 8.
    s.update(Some(0), row(&[(0, 7), (1, 8)]), 1);
    let before = shown(&s);
    assert!(s.hand());
    // Переключились на 2: сервер ещё не перенёс, рука всё та же — картинка не прыгает.
    s.update(Some(1), row(&[(1, 7)]), 2);
    assert_eq!(shown(&s), before);
    s.update(Some(1), row(&[]), 3);
    assert_eq!(shown(&s), before);
    assert!(s.hand(), "левая рука выбранной ячейки видна всё время");
    // Сервер перенёс: то же самое, только честно.
    s.update(Some(1), row(&[(0, 7), (1, 8)]), 4);
    assert_eq!(shown(&s), before);
    assert!(!s.holding());
    // Без смены ячейки новая вещь видна сразу.
    s.update(Some(1), row(&[(0, 7), (1, 9)]), 5);
    assert_eq!(s.get(1), Some(&9));
    // Сервер отказал: через срок показываем как есть.
    s.update(Some(2), row(&[(2, 9)]), 6);
    s.update(Some(2), row(&[(2, 9)]), 10);
    assert_eq!(s.get(1), Some(&9));
    s.update(Some(2), row(&[(2, 9)]), 18);
    assert_eq!((s.get(1), s.get(2)), (None, Some(&9)));
}

#[test]
fn quick_slot_and_blade_charms_fit_every_size() {
    for size in sizes() {
        let mut canvas = Canvas { size, ..Default::default() };
        let mut widths = HashMap::new();
        let mut p = Pen::new(&mut canvas, [-1.0; 2], &mut widths);
        let mut v = demo::view("plain");
        v["quick"] = json!({"id": "other:stream", "name": "Струя воды", "enough": false, "rest": 2.0, "rest_of": 4.0, "color": "#2f7fd6"});
        hud::hotbar(&mut p, &Client, &v, [None; 9], true, [(size[0] / 2.0).floor() - 91.0, size[1] - 22.0]);
        v["promotion"] = json!(["Уровень 4", "Очки обучения: +10"]);
        v["oil"] = json!({"name": "Масло огня", "hits": 3});
        v["fire_blade"] = json!(4);
        v["wind_edge"] = json!(7.2);
        hud::statuses(&mut p, &v);
        for line in ["R", "С", "Масло огня · 3", "Жар клинка · 4", "Остриё ветра · 8с"] {
            assert!(canvas.counts.iter().any(|t| t == line), "{line} at {size:?}");
        }
    }
    // Без быстрых чар ячейки нет.
    let mut canvas = Canvas { size: [320., 240.], ..Default::default() };
    hud::hotbar(&mut Pen::new(&mut canvas, [-1.0; 2], &mut HashMap::new()), &Client, &json!({}), [None; 9], false, [69., 218.]);
    assert!(canvas.counts.is_empty());
}

#[test]
fn spell_card_binds_and_frees_the_quick_key() {
    for size in sizes() {
        for bound in [false, true] {
            let mut v = demo::window("hero", 1);
            if bound {
                v["quick"] = json!("common:stream");
            }
            let mut s = Screen::new(v, 0);
            s.tab = 2;
            let mut canvas = Canvas { size, ..Default::default() };
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
            s.key(&Client, "down", 1, 1010);
            canvas.lines.clear();
            s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1020);
            let label = if bound { "Убрать с R" } else { "На клавишу R" };
            let ([x, y, ..], _) = canvas.lines.iter().find(|(_, t)| t == label).unwrap_or_else(|| panic!("{label} {size:?}"));
            assert_eq!(canvas.lines.iter().any(|(_, t)| t == "[R]"), bound, "{size:?}");
            assert!(canvas.lines.iter().any(|(_, t)| t == "В ячейку 1"), "{size:?}");
            let reply = s.press(&Client, [x + 1., y + 1.], 1, 1030).unwrap();
            assert_eq!((&reply["do"], &reply["act"], &reply["spell"]), (&json!("spell"), &json!("quick"), &json!("common:stream")));
            assert_eq!(reply["off"] == true, bound);
        }
    }
    // Заклинание с удержанием (`can_quick: false`) не показывает кнопку «На клавишу R».
    let mut v = demo::window("hero", 1);
    v["spells"][1]["can_quick"] = json!(false);
    let mut s = Screen::new(v, 0);
    s.tab = 2;
    let mut canvas = Canvas { size: [480.0, 270.0], ..Default::default() };
    s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1000);
    s.key(&Client, "down", 1, 1010);
    canvas.lines.clear();
    s.draw(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()), &Client, 1020);
    assert!(!canvas.lines.iter().any(|(_, t)| t == "На клавишу R" || t == "Убрать с R"));
    assert!(canvas.lines.iter().any(|(_, t)| t == "В ячейку 1"));
}

#[test]
fn quick_cast_says_where_the_hero_moves() {
    assert_eq!(quick_cast(1, -1), json!({"do": "quick_cast", "fwd": 1, "strafe": -1}));
    assert_eq!(quick_cast(0, 0), json!({"do": "quick_cast", "fwd": 0, "strafe": 0}));
}

#[test]
fn english_menus_and_windows_fit_without_russian_labels() {
    saga_protocol::locale::set_russian(false);
    windows_fit();
    for size in sizes() {
        let mut menu = menu::Menu::default();
        let host = OptionsClient::default();
        let mut canvas = Canvas { size, ..Default::default() };
        menu.draw_title(&mut Pen::new(&mut canvas, [-1.; 2], &mut HashMap::new()));
        for expected in ["Continue", "New Game", "Game Settings", "All Settings", "Quit", "English"] {
            assert!(canvas.lines.iter().any(|(_, t)| t == expected), "{expected} at {size:?}");
        }
        assert!(menu.title_key(&host, "key.keyboard.tab", false));
        assert!(menu.title_key(&host, "key.keyboard.enter", false));
        assert_eq!(menu.pending.pop(), Some(menu::MenuAction::Language));
        for page in 0..3 {
            let mut c = Canvas { size, ..Default::default() };
            let mut widths = HashMap::new();
            let mut p = Pen::new(&mut c, [-1.; 2], &mut widths);
            match page {
                0 => menu.draw_pause(&mut p),
                1 => menu.draw_settings(&mut p, &host),
                _ => menu::draw_reload_overlay(&mut p, 0.36),
            }
        }
    }
    saga_protocol::locale::set_russian(true);
}
