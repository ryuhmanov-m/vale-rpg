//! Окно героя: вещи (рисует bag), статы и умения, чары, поручения и записи.
use crate::bag;
use crate::look::*;
use crate::screen::{Act, Screen};
use mod_api::serde_json::Value;
use mod_api::{ClientHost, GuiEntity, GuiEntityLook, GuiEntityView, Identifier};
use saga_protocol::locale::tr;

const LINE: f32 = 10.0;

impl Screen {
    pub fn hero(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        let hint = match self.tab {
            0 if self.searching => tr("Enter — к списку   ·   Esc — сбросить поиск", "Enter for results   ·   Esc to clear search"),
            0 if !self.query.is_empty() => {
                tr("1–9 — на панель / убрать   ·   Esc — сбросить поиск", "1–9 to toggle slots   ·   Esc to clear search")
            }
            0 => tr(
                "1–9 — на панель / убрать   ·   / — поиск   ·   Esc — закрыть",
                "1–9 to toggle slots   ·   / to search   ·   Esc to close",
            ),
            2 => tr("1–9 — на панель   ·   ← → — вкладки   ·   Esc — закрыть", "1–9 to assign   ·   ← → tabs   ·   Esc to close"),
            3 => tr("↑ ↓ — выбрать   ·   ← → — вкладки   ·   Esc — закрыть", "↑ ↓ select   ·   ← → tabs   ·   Esc to close"),
            _ => tr("← → — вкладки   ·   Esc — закрыть", "← → tabs   ·   Esc to close"),
        };
        let window = self.window.clone();
        let r = self.panel(p, [440.0, 252.0], "", hint);
        let start = self.header_gold(p, r);
        let width = ((start - r[0] - 8.) / 4.).floor().min(72.);
        let tabs = [tr("ВЕЩИ", "INVENTORY"), tr("ГЕРОЙ", "HERO"), tr("ЧАРЫ", "SPELLS"), tr("ДЕЛА", "JOURNAL")];
        let longest = tabs.iter().map(|name| p.width(name)).fold(1., f32::max);
        let scale = ((width - 6.) / longest).min(1.5);
        for (i, name) in tabs.iter().enumerate() {
            let x = r[0] + width * i as f32;
            let tab = [x, r[1] - 20., width, 17.];
            let on = i == self.tab;
            let color = if on {
                GOLD
            } else if inside(tab, p.mouse) {
                TEXT
            } else {
                DIM
            };
            let at = (x + (width - p.width(name) * scale) / 2.).floor();
            p.d.text_scaled(name, [at, (r[1] - 12. - 4. * scale).floor()], color, true, scale);
            if on {
                p.d.fill([x + 3., r[1] - 4., width - 6., 1.], GOLD);
            }
            self.hit(p, tab, Act::Tab(i));
        }
        let body = [r[0] + 2., r[1] + 4., r[2] - 4., r[3] - 8.];
        match self.tab {
            0 => self.bag(p, host, &window, body),
            1 => self.person(p, host, &window, body),
            2 => self.spells(p, host, &window, body),
            _ => self.quests(p, &window, body),
        }
    }

    fn person(&mut self, p: &mut Pen, host: &dyn ClientHost, v: &Value, r: Rect) {
        let mut tips: Vec<(Rect, Vec<(String, u32)>)> = Vec::new();
        let mut r = r;
        if r[2] > 330.0 {
            // На широком окне рядом стоит сам герой и следит за указателем.
            let box_ = [r[0], r[1], 74.0, r[3]];
            p.frame("well", box_);
            if let Some(player) = host.local_player() {
                let size = (box_[3] / 2.5).min(56.0);
                let view = GuiEntityView::new(
                    [box_[0] + 2.0, box_[1] + 2.0, box_[0] + 72.0, box_[1] + box_[3] - 2.0],
                    size,
                    0.0625,
                    GuiEntityLook::At(p.mouse),
                );
                let _ = p.d.entity(&GuiEntity::existing(player.entity()), view);
            }
            r = [r[0] + 82.0, r[1], r[2] - 82.0, r[3]];
        }

        // Уровень, опыт и очки обучения.
        let (xp, next) = (int(&v["xp"]), int(&v["xp_next"]).max(1));
        p.text(&local_format!("Уровень {}", "Level {}", int(&v["level"])), [r[0], r[1]], GOLD);
        let end = r[0] + r[2];
        let points = local_format!("Очки обучения: {}", "Learning points: {}", int(&v["points"]));
        let x = p.right(&points, [end, r[1]], TEXT) - 10.0;
        p.icon("point", [x, r[1]]);
        tips.push((
            [x, r[1] - 1.0, end - x, 10.0],
            vec![
                (tr("Очки обучения", "Learning points").into(), GOLD),
                (
                    tr("За каждый уровень. Тратятся на уроки у учителей.", "Earned each level. Spend them on lessons with teachers.")
                        .into(),
                    TEXT,
                ),
            ],
        ));
        let bar = [r[0], r[1] + 11.0, r[2], 9.0];
        p.bar(bar, xp as f32 / next as f32, BRONZE);
        let label = format!("{} / {}", money(xp), money(next));
        let at = (bar[0] + (bar[2] - p.width(&label)) / 2.0).floor();
        p.outlined(&label, [at, bar[1]], TEXT);
        tips.push((
            bar,
            vec![
                (tr("Опыт", "XP").into(), GOLD),
                (local_format!("До следующего уровня: {}", "XP to next level: {}", money((next - xp).max(0))), TEXT),
            ],
        ));
        let mut y = r[1] + 24.0;
        let wound = num(&v["wound"]);
        if wound > 0.0 {
            p.icon("wound", [r[0], y]);
            let line = p.fit(
                &local_format!(
                    "Слабость снижает характеристики на {}%",
                    "Weakness reduces attributes by {}%",
                    (wound * 100.0).round().max(1.0)
                ),
                r[2] - 10.0,
            );
            p.text(&line, [r[0] + 10.0, y], RED);
            tips.push((
                [r[0], y - 1.0, r[2], 10.0],
                vec![
                    (tr("Слабость", "Weakness").into(), RED),
                    (
                        tr(
                            "После смерти силы возвращаются понемногу за двое суток. Выученные приёмы остаются с тобой.",
                            "After death, you regain your strength over two days. You keep all the techniques you learned.",
                        )
                        .into(),
                        TEXT,
                    ),
                ],
            ));
            y += 12.0;
        }

        let half = ((r[2] - 14.) * 0.49).floor();
        let (right, floor) = (r[0] + half + 14., r[1] + r[3]);
        p.d.fill([right - 7., y, 1., floor - y], RULE);
        let mut entries = Vec::new();
        let masteries = list(&v["masteries"]);
        // Берём итоговый шаг с самой сущности. Так видно и обувь, и
        // ранение, даже когда здоровье меняется при открытом окне.
        let pace = host.local_player().and_then(|me| host.living(me.entity())).and_then(|body| {
            let id = "minecraft:movement_speed";
            let normal = body.attribute_base(host, id)?;
            let actual = body.attribute_value(host, id)?;
            (normal > 0.).then(|| {
                mod_api::serde_json::json!({
                    "name":tr("Скорость шага", "Walking speed"), "value":100. * actual / normal, "base":100, "percent":true,
                    "about":tr("Ловкость и лёгкая обувь ускоряют шаг. При тяжёлом ранении ты идёшь медленнее. Лечение возвращает скорость.", "Dexterity and light shoes quicken your step. Serious wounds slow you down until you heal.")
                })
            })
        });
        // Умения, которые уже есть среди навыков, второй раз не показываем.
        let skills: Vec<&Value> = list(&v["skills"]).iter().filter(|s| !masteries.iter().any(|m| same_skill(s, m))).collect();
        let sections: [(&str, &str, Vec<&Value>); 4] = [
            ("stats", tr("Характеристики", "Attributes"), list(&v["stats"]).iter().chain(pace.iter()).collect()),
            ("masteries", tr("Навыки", "Skills"), masteries.iter().collect()),
            ("skills", tr("Ступени выучки", "Training ranks"), skills),
            ("schools", tr("Школы магии", "Schools of magic"), list(&v["schools"]).iter().collect()),
        ];
        for (key, heading, rows) in sections {
            for (i, entry) in rows.into_iter().enumerate() {
                entries.push((key, heading, i == 0, entry));
            }
        }
        let heads: Vec<f32> = entries.iter().map(|(_, _, first, _)| if *first { 13.0 } else { 0.0 }).collect();
        let heights: Vec<f32> = entries
            .iter()
            .map(|(key, _, first, _)| (if *first { 13.0 } else { 0.0 }) + if *key == "masteries" { 18.0 } else { 15.0 })
            .collect();
        let acts = (0..entries.len()).map(Act::Pick).collect();
        let area = [r[0], y, half, floor - y];
        for (i, row, on) in self.rows_headed(p, 0, area, &heights, &heads, acts) {
            let (key, heading, first, s) = entries[i];
            if first {
                p.text(heading, [row[0] + 4., row[1] + 2.], GOLD);
            }
            let head = heads[i];
            let at = row[1] + head + 3.0;
            let x = row[0] + 4.;
            let end = row[0] + row[2] - 4.;
            let value = num(&s["value"]).round() as i64;
            let base = num(&s["base"]).round() as i64;
            let left = match key {
                "masteries" => {
                    let slowed = s["slowed"] == true;
                    let col = if slowed {
                        0xFFED_8140
                    } else if value > 0 {
                        GOLD
                    } else {
                        DIM
                    };
                    let cap = int(&s["cap"]);
                    let tag = if slowed { format!("{value}/{cap}") } else { value.to_string() };
                    let l = p.right(&tag, [end, at], col);
                    let prog = num(&s["progress"]).clamp(0.0, 1.0) as f32;
                    let bar_w = (end - x).max(10.0);
                    p.d.fill([x, at + 11.0, bar_w, 2.0], 0xFF29_2218);
                    if prog > 0.01 {
                        p.d.fill([x, at + 11.0, (bar_w * prog).round().max(1.0), 2.0], if slowed { 0xFFED_8140 } else { BRONZE });
                    }
                    l
                }
                "skills" => {
                    pips(p, end, at + 1., value);
                    end - 20.
                }
                "schools" => {
                    let tint = color(&s["color"]);
                    p.gem([end - 7., at], tint);
                    if let Some(part) = s["practice"].as_f64() {
                        p.d.fill([x, at + 9., ((end - x) * part.clamp(0., 1.) as f32).floor(), 1.], tint);
                    }
                    end - 9.
                }
                _ if s["percent"] == true => p.right(
                    &format!("{}%", bag::short(num(&s["value"]))),
                    [end, at],
                    if value < base {
                        RED
                    } else if value > base {
                        GREEN
                    } else {
                        TEXT
                    },
                ),
                _ => p.right(
                    &value.to_string(),
                    [end, at],
                    if value < base {
                        RED
                    } else if value > base {
                        GREEN
                    } else {
                        TEXT
                    },
                ),
            };
            let name = p.fit(text(&s["name"]), left - x - 4.);
            p.text(&name, [x, at], if on { BRIGHT } else { TEXT });
        }
        if let Some(&(key, _, _, s)) = entries.get(self.selected(0)) {
            let mut lines = Vec::new();
            let width = r[0] + r[2] - right;
            let mut desc_y = y + 2.0;
            let value = num(&s["value"]).round() as i64;
            let base = num(&s["base"]).round() as i64;
            if key == "masteries" {
                let slowed = s["slowed"] == true;
                let prog = num(&s["progress"]).clamp(0.0, 1.0) as f32;
                let pct = (prog * 100.0).round() as i64;
                let head_name = p.fit(text(&s["name"]), width - 38.0);
                p.text(&head_name, [right, desc_y], GOLD);
                p.right(
                    &local_format!("Ур. {value}", "Lv. {value}"),
                    [right + width - 4.0, desc_y],
                    if slowed { 0xFFED_8140 } else { BRIGHT },
                );
                desc_y += 12.0;
                let bar = [right, desc_y, (width - 4.0).max(20.0), 9.0];
                p.bar(bar, prog, if slowed { 0xFFCC_6C28 } else { BRONZE });
                let lbl = local_format!("{pct}% до {}", "{pct}% to {}", value + 1);
                let lx = (bar[0] + (bar[2] - p.width(&lbl)) / 2.0).floor();
                p.outlined(&lbl, [lx, bar[1]], TEXT);
                desc_y += 13.0;
            }
            let mut add = |line: &str, tint| lines.extend(p.wrap(line, width - 7.).into_iter().map(|l| (l, tint)));
            if key == "masteries" {
                if !text(&s["about"]).is_empty() {
                    add(text(&s["about"]), TEXT);
                    add("", DIM);
                }
                if !text(&s["effect"]).is_empty() {
                    add(text(&s["effect"]), GREEN);
                }
                let mut opened = list(&s["milestones"])
                    .iter()
                    .filter(|m| {
                        let at = int(&m["at"]);
                        at > 0 && value >= at && m["unlocked"] != false
                    })
                    .peekable();
                if opened.peek().is_some() {
                    add("", DIM);
                    add(tr("Вехи", "Milestones"), GOLD);
                    for m in opened {
                        add(&format!("{} — {}", int(&m["at"]), text(&m["text"])), BRIGHT);
                    }
                }
            } else {
                add(text(&s["name"]), GOLD);
                match key {
                    "skills" => add(degree(value), DIM),
                    _ if s["percent"] == true => {
                        add(&local_format!("{}% от обычного шага", "{}% of normal walking speed", bag::short(num(&s["value"]))), BRIGHT)
                    }
                    "schools" => {
                        add(text(&s["rank"]), color(&s["color"]));
                        add(&local_format!("Мастерство: {value}", "Mastery: {value}"), TEXT);
                        if let Some(part) = s["practice"].as_f64() {
                            add(&local_format!("Практика: {:.0}%", "Practice: {:.0}%", part.clamp(0., 1.) * 100.), DIM);
                        }
                    }
                    _ => {
                        if value < base {
                            add(
                                &local_format!("Сейчас {value} из {base}: сказывается слабость.", "{value} of {base} due to weakness."),
                                RED,
                            );
                        } else if value > base {
                            add(&local_format!("Своих {base}, прибавлено {}.", "Base: {base}, bonus: +{}.", value - base), GREEN);
                        } else {
                            add(&local_format!("Значение: {value}", "Value: {value}"), TEXT);
                        }
                        if s["max"].is_number() {
                            add(&local_format!("Предел: {}", "Limit: {}", int(&s["max"])), DIM);
                        }
                    }
                }
            }
            if key != "masteries" && !text(&s["about"]).is_empty() {
                add("", DIM);
                add(text(&s["about"]), TEXT);
            }
            self.description(p, text(&s["name"]), [right, desc_y, width, (floor - desc_y).max(16.0)], &lines);
        }
        if let Some((_, tip)) = tips.iter().find(|(r, _)| inside(*r, p.mouse)) {
            p.tip(tip);
        }
    }

    /// Выученные чары и место для них на нижней панели.
    fn spells(&mut self, p: &mut Pen, host: &dyn ClientHost, v: &Value, r: Rect) {
        let spells = list(&v["spells"]);
        if spells.is_empty() {
            p.center(
                tr("Ты пока не знаешь ни одного заклинания.", "You haven't learned any spells yet."),
                [r[0] + r[2] / 2.0, r[1] + 20.0],
                FAINT,
            );
            return;
        }
        const TALL: f32 = 22.0;
        let blank = Identifier::parse("saga:spell").ok().and_then(|id| host.item_key(&id));
        let panel = bag::panel(host);
        let on_panel: Vec<Option<String>> = panel.iter().map(|s| s.as_ref().and_then(|s| bag::spell(host, s))).collect();
        let half = (r[2] * 0.47).floor();
        let deep = r[3] - 38.0;
        let quick = quick_id(&v["quick"]);
        let acts = (0..spells.len()).map(Act::Pick).collect();
        let area = [r[0] - 2.0, r[1] - 1.0, half, (deep / TALL).floor() * TALL];
        for (i, r, on) in self.rows(p, 0, area, &vec![TALL; spells.len()], acts) {
            let s = &spells[i];
            // Значки чар рисует `common`; у чар из другого мода стоит камень цвета школы.
            let model = text(&s["id"]).replacen(':', ":item/spell/", 1);
            let known = blank.filter(|_| text(&s["id"]).starts_with("common:"));
            if !known.is_some_and(|key| p.d.item_model(key, &model, [r[0] + 3.0, r[1] + 2.0], 16.0)) {
                p.gem([r[0] + 7.0, r[1] + 6.0], color(&s["color"]));
            }
            let end = r[0] + r[2] - 4.0;
            let mut edge = end;
            if let Some(n) = on_panel.iter().position(|x| x.as_deref() == Some(text(&s["id"]))) {
                edge = p.right(&(n + 1).to_string(), [edge, r[1] + 6.0], GOLD) - 4.0;
            }
            if !quick.is_empty() && quick == text(&s["id"]) {
                edge = p.right("[R]", [edge, r[1] + 6.0], GOLD) - 4.0;
            }
            let name = p.fit(text(&s["name"]), (r[2] - 40.0).min(edge - r[0] - 26.0));
            p.text(&name, [r[0] + 24.0, r[1] + 6.0], if on { BRIGHT } else { TEXT });
        }
        let (x, wide) = (r[0] + half + 8.0, r[2] - half - 8.0);
        p.d.fill([x - 5.0, r[1], 1.0, deep - 2.0], RULE);
        let s = &spells[self.selected(0)];
        let mut y = r[1];
        let lines = p.wrap(text(&s["name"]), wide);
        let limit = ((deep - 46.0) / LINE).floor().max(1.0) as usize;
        for (i, line) in lines.iter().take(limit).enumerate() {
            let line = if i + 1 == limit && lines.len() > limit { p.fit(&lines[i..].join(" "), wide) } else { line.clone() };
            p.text(&line, [x, y], GOLD);
            y += LINE;
        }
        let cost = int(&s["mana"]);
        let max = v["mana_max"].as_f64().map(|n| n as i64);
        let mana = max.map_or_else(|| cost.to_string(), |m| format!("{cost} / {m}"));
        let at = p.right(&mana, [x + wide, y], TEXT);
        p.icon("mana", [at - 9., y]);
        let school = p.fit(text(&s["school"]), at - x - 12.);
        p.text(&school, [x, y], color(&s["color"]));
        y += LINE + 4.;
        let lines: Vec<_> = p.wrap(text(&s["about"]), wide - 7.).into_iter().map(|l| (l, TEXT)).collect();
        let bottom = r[1] + deep;
        let action = if let Some(n) = on_panel.iter().position(|id| id.as_deref() == Some(text(&s["id"]))) {
            Some((tr("Убрать с панели", "Clear slot").to_owned(), Act::Clear(n)))
        } else {
            panel
                .iter()
                .position(Option::is_none)
                .map(|n| (local_format!("В ячейку {}", "Use slot {}", n + 1), Act::Put(text(&s["id"]).into(), n)))
        };
        let mut room = bottom - y;
        let mut low = bottom - 16.;
        if let Some((label, act)) = action.filter(|_| room >= 31.) {
            self.button(p, [x, low, wide, 16.], &label, GOLD, act);
            room -= 20.;
            low -= 20.;
        }
        // Быстрые чары: одни на клавише R, без места на панели.
        let id = text(&s["id"]);
        let bound = !id.is_empty() && quick == id;
        if !id.is_empty() && (bound || s["can_quick"] != false) && room >= 31. {
            let label = if bound { tr("Убрать с R", "Unbind R") } else { tr("На клавишу R", "Bind to R") };
            self.button(p, [x, low, wide, 16.], label, GOLD, Act::Quick(id.into(), bound));
            room -= 20.;
        }
        self.description(p, text(&s["id"]), [x, y, wide, room], &lines);

        // Нижняя панель: щелчок по ячейке кладёт выбранные чары, по ним же — убирает.
        let (left, top) = ((r[0] + r[2] / 2.0).floor() - 91.0, r[1] + r[3] - 22.0);
        p.d.fill([left, top, 182.0, 22.0], GRAPHITE);
        for (n, stack) in panel.iter().enumerate() {
            let cell = [left + 1.0 + n as f32 * 20.0, top + 1.0, 20.0, 20.0];
            if let Some(stack) = stack {
                p.d.item_stack(stack, [cell[0] + 2.0, cell[1] + 2.0], 16.0);
            } else {
                p.center(&(n + 1).to_string(), [cell[0] + 10.0, cell[1] + 6.0], FAINT);
            }
            let same = on_panel[n].as_deref() == Some(text(&s["id"]));
            if inside(cell, p.mouse) {
                p.d.fill([cell[0] + 1.0, cell[1] + 1.0, 18.0, 18.0], 0x30F7_E2A8);
                let line = if same {
                    tr("Убрать с панели", "Clear slot").to_string()
                } else {
                    local_format!("Положить сюда: {}", "Assign here: {}", text(&s["name"]))
                };
                self.tips.push((line, GOLD));
                if let Some(stack) = stack.as_ref().filter(|_| !same && on_panel[n].is_none()) {
                    self.tips.push((local_format!("{} уйдёт в сумку", "{} goes back into your inventory", host.hover_name(stack)), DIM));
                }
            }
            self.hit(p, cell, if same { Act::Clear(n) } else { Act::Put(text(&s["id"]).into(), n) });
        }
        p.picture("hotbar", [left, top], [182.0, 22.0], None);
        let line = p.fit(tr("Щёлкни чары, затем место на панели", "Click a spell, then choose a slot"), r[2]);
        p.center(&line, [r[0] + r[2] / 2.0, top - 11.0], DIM);
    }

    fn quests(&mut self, p: &mut Pen, v: &Value, r: Rect) {
        let half = ((r[2] - 14.) * 0.48).floor();
        let right = r[0] + half + 14.;
        let wide = r[2] - half - 14.;
        let mut entries = Vec::new();
        for done in [false, true] {
            for q in list(&v["quests"]).iter().filter(|q| (q["done"] == true) == done) {
                entries.push(Entry::Quest(q));
            }
        }
        if entries.is_empty() && !text(&v["goal"]).is_empty() {
            entries.push(Entry::Quest(v));
        }
        let count = entries.len();
        for (field, kind) in [("notes", tr("Запись", "Note")), ("heard", tr("Слух", "Rumor"))] {
            for item in list(&v[field]) {
                let body = item.as_str().unwrap_or_else(|| text(&item["text"])).trim();
                if !body.is_empty() {
                    entries.push(Entry::Note { kind, item, body });
                }
            }
        }
        p.d.fill([right - 7., r[1], 1., r[3]], RULE);
        if entries.is_empty() {
            p.text(tr("Поручения", "Quests"), [r[0], r[1]], GOLD);
            p.text(tr("Поручений нет.", "No quests."), [r[0], r[1] + 15.], FAINT);
            return;
        }

        // Заголовки листаются вместе с первой строкой раздела, выбор закреплён до щелчка.
        let heads: Vec<_> = (0..entries.len()).map(|i| if i == 0 || i == count { 15. } else { 0. }).collect();
        let heights: Vec<_> = heads.iter().map(|h| h + 16.).collect();
        let acts = (0..entries.len()).map(Act::Pick).collect();
        let area = [r[0], r[1], half, r[3]];
        for (i, row, on) in self.rows_headed(p, 0, area, &heights, &heads, acts) {
            if heads[i] > 0. {
                p.text(
                    if i < count { tr("Поручения", "Quests") } else { tr("Записи и слухи", "Notes and rumors") },
                    [row[0] + 4., row[1] + 3.],
                    GOLD,
                );
            }
            let y = row[1] + heads[i] + 4.;
            let (label, tint) = match entries[i] {
                Entry::Quest(q) => {
                    let done = q["done"] == true;
                    p.icon(if done { "done" } else { "quest" }, [row[0] + 4., y]);
                    let title = text(&q["title"]);
                    (if title.is_empty() { tr("Цель", "Objective") } else { title }, if done { FAINT } else { TEXT })
                }
                Entry::Note { body, .. } => {
                    p.d.fill([row[0] + 6., y + 3., 2., 2.], BRONZE);
                    (body.lines().next().unwrap_or_default(), DIM)
                }
            };
            let name = p.fit(label, row[2] - 19.);
            p.text(&name, [row[0] + 15., y], if on { BRIGHT } else { tint });
        }

        let mut details = Vec::new();
        let mut height = r[3];
        let mut add = |line: &str, tint| details.extend(p.wrap(line, wide - 7.).into_iter().map(|l| (l, tint)));
        let selected = self.selected(0);
        let entry = &entries[selected];
        let (title, item) = match entry {
            Entry::Quest(q) => (text(&q["title"]), *q),
            Entry::Note { kind, item, .. } => (*kind, *item),
        };
        if !title.is_empty() {
            add(title, GOLD);
        }
        if let Entry::Quest(q) = entry {
            let from = text(&q["from"]).trim();
            if !from.is_empty() {
                add(&local_format!("От: {from}", "From: {from}"), BRONZE);
            }
        }
        if !text(&item["when"]).is_empty() {
            add(text(&item["when"]), FAINT);
        } else if let Some(day) = item["day"].as_u64() {
            add(&local_format!("День {day}", "Day {day}"), FAINT);
        }
        match entry {
            Entry::Quest(q) => {
                if q["done"] == true {
                    let result = text(&q["result"]);
                    add(if result.is_empty() { tr("Выполнено", "Completed") } else { result }, GREEN);
                } else {
                    add(text(&q["goal"]), TEXT);
                    if !text(&q["journal"]).is_empty() && q["journal"] != q["goal"] {
                        add("", DIM);
                        add(text(&q["journal"]), DIM);
                    }
                    if q["current"] == false
                        && let Some(id) = q["id"].as_str()
                    {
                        self.button(
                            p,
                            [right, r[1] + height - 16., wide, 16.],
                            tr("В начало списка", "Track quest"),
                            GOLD,
                            Act::Track(id.to_owned()),
                        );
                        height -= 21.;
                    }
                }
            }
            Entry::Note { body, .. } => add(body, TEXT),
        }
        let key = format!("journal/{selected}/{title}");
        self.description(p, &key, [right, r[1], wide, height], &details);
    }
}

/// Чары на клавише R: движок присылает их номер строкой или записью с `id`.
fn quick_id(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| text(&v["id"]))
}

/// Умение из `skills` повторяет навык: тот же `id`, ссылка `mastery` или то же имя.
fn same_skill(skill: &Value, mastery: &Value) -> bool {
    let id = text(&mastery["id"]);
    let name = |v: &Value| text(&v["name"]).trim().to_lowercase();
    (!id.is_empty() && (text(&skill["id"]) == id || text(&skill["mastery"]) == id))
        || (!name(skill).is_empty() && name(skill) == name(mastery))
}

enum Entry<'a> {
    Quest(&'a Value),
    Note { kind: &'static str, item: &'a Value, body: &'a str },
}

fn pips(p: &mut Pen, right: f32, y: f32, value: i64) {
    for i in 0..3 {
        p.picture(if i < value { "icon/pip" } else { "icon/pip_off" }, [right - 19.0 + i as f32 * 7.0, y], [5.0, 5.0], None);
    }
}

pub(crate) fn degree(value: i64) -> &'static str {
    match value {
        ..=0 => tr("Не обучен", "Untrained"),
        1 => tr("Ученик", "Apprentice"),
        2 => tr("Умелец", "Adept"),
        _ => tr("Мастер", "Master"),
    }
}
