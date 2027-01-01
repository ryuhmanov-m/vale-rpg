//! Открытое окно: что показано, что выбрано, куда нажали. Сами окна — в talk, trade, hero, bag.
use crate::hud::Health;
use crate::look::*;
use crate::pack::Thing;
use crate::trade::affordable;
use mod_api::serde_json::Value;
use mod_api::{ClientHost, SoundPlay};
use saga_ids::{QuestId, SpellId};
use saga_protocol::{ChestAct, DiceAct, ItemAct, SpellAct, UiCommand};
use std::sync::Arc;

/// Что делает нажатие.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Досказать реплику или перейти к следующей странице.
    Next,
    Answer(i64),
    Buy(i64),
    Sell(i64),
    SellStolen(i64),
    Learn(i64),
    PickDir(i64),
    Steal(i64),
    DiceBet(i64),
    DiceReroll(i64),
    DiceKeep,
    DiceAgain,
    BookPage(i64),
    Track(String),
    /// Открыть карточку умения или чар.
    Pick(usize),
    /// Положить чары в ячейку панели и убрать их оттуда.
    Put(String, usize),
    Clear(usize),
    /// Привязать чары к клавише R (`false`) или снять с неё (`true`).
    Quick(String, bool),
    Tab(usize),
    /// Вид вещей в сумке.
    Kind(usize),
    Search,
    ClearSearch,
    /// Обычное действие с вещью: номер в `goods`.
    Item(usize),
    Hand(bool),
    /// Взять стопку из этой ячейки сундука.
    Move(usize),
    /// Положить вещь в сундук: номер в `goods`.
    Stow(usize),
    /// Полоса прокрутки списка.
    Scroll(usize),
    /// Взять из сундука всё.
    Whole,
    Close,
    /// Строка есть, но сейчас недоступна.
    Refused,
}

/// Список, который листается колесом и стрелками.
#[derive(Default, Clone)]
pub struct List {
    pub sel: usize,
    top: usize,
    acts: Vec<Act>,
    area: Rect,
    /// Выбор сдвинули клавишами: показать выбранную строку.
    follow: bool,
    /// Сколько строк видно и самая нижняя первая строка.
    seen: usize,
    thumb: f32,
    grab: f32,
    last: usize,
}

#[derive(Default)]
pub struct Screen {
    pub window: Value,
    pub health: Option<Health>,
    description_id: String,
    pub(crate) atlas: crate::atlas::MapView,
    pub lists: [List; 2],
    pub focus: usize,
    pub tab: usize,
    /// Разговор: страница реплики, когда она началась и показана ли целиком.
    pub page: usize,
    pub pages: usize,
    pub since: u64,
    pub full: bool,
    /// Высота нижней панели разговора.
    pub tall: f32,
    /// Сумка: выбранный вид, всё имущество и показанное из него в порядке строк.
    pub sort: usize,
    pub query: String,
    pub searching: bool,
    /// Первое нажатие / открывает поле, его символ пропускаем.
    opening_search: bool,
    pub goods: Arc<Vec<Thing>>,
    pub things: Vec<usize>,
    /// Сундук: занятые ячейки.
    pub whole: Vec<usize>,
    /// Подсказка у указателя, рисуется последней.
    pub tips: Vec<(String, u32)>,
    hits: Vec<(Rect, Act)>,
    mouse: [f32; 2],
    moved: bool,
    /// Какой список тянут за полосу прокрутки.
    dragged: Option<usize>,
    /// Ждём ответа сервера на нажатие: с какого окна и до какого времени.
    waiting: Option<(i64, u64)>,
}

impl Screen {
    pub fn new(window: Value, now: u64) -> Self {
        Screen { window, since: now, mouse: [-1.0; 2], ..Default::default() }
    }

    pub fn kind(&self) -> &str {
        text(&self.window["kind"])
    }

    /// Сервер прислал новое состояние окна.
    pub fn update(&mut self, window: Value, now: u64) {
        let same = |k: &str| self.window[k] == window[k];
        let talk = text(&window["kind"]) == "talk";
        if !same("kind")
            || (self.kind() == "map" && (!same("id") || !same("tier") || !same("explored") || !same("marks")))
            || (talk && !(same("text") && same("title") && same("npc")))
        {
            let (tab, sort) = (self.tab, self.sort);
            let tall = if talk && same("kind") { self.tall } else { 0.0 };
            *self = Screen { tab, sort, tall, mouse: self.mouse, ..Screen::new(window, now) };
            return;
        }
        if talk && !same("answers") {
            self.lists[0] = List::default();
        }
        if self.tab == 3 && self.window["quests"][0]["id"] != window["quests"][0]["id"] {
            // Выбранное дело окажется первым, прежняя прокрутка его скрыла бы.
            self.lists[0] = List::default();
        }
        // До первого кадра нового окна старые кнопки ещё видны, но к нему не относятся.
        self.hits.clear();
        for list in &mut self.lists {
            list.acts.clear()
        }
        self.window = window;
        self.waiting = None;
    }

    pub fn draw(&mut self, p: &mut Pen, host: &dyn ClientHost, now: u64) {
        self.hits.clear();
        self.tips.clear();
        // При потере фокуса Horizon сбрасывает кнопки без события отпускания.
        let focused = host.window_focused();
        if !focused {
            self.dragged = None;
            self.atlas.release();
        }
        self.moved = focused && p.mouse != self.mouse && self.mouse[0] >= 0.0;
        self.mouse = p.mouse;
        for list in &mut self.lists {
            list.acts.clear();
            list.area = [0.0; 4];
        }
        match self.kind() {
            "talk" => self.talk(p, now),
            "trade" => self.trade(p, host),
            "teach" => self.teach(p),
            "hero" => self.hero(p, host),
            "chest" => self.chest(p, host),
            "lockpick" => self.lockpick(p, host),
            "pickpocket" => self.pickpocket(p, host),
            "dice" => self.dice(p),
            "book" => self.book(p),
            "map" => self.map(p),
            _ => {}
        }
        if !self.tips.is_empty() {
            p.tip(&self.tips);
        }
    }

    /// Личный кошелёк в шапке сумки и сундука. Возвращает левый край суммы.
    pub(super) fn header_gold(&self, p: &mut Pen, r: Rect) -> f32 {
        let end = r[0] + r[2] - 18.;
        let purse = p.fit(&money(int(&self.window["gold"])), r[2] - 210.);
        p.icon("coin", [end - 7., r[1] - 16.]);
        p.right(&purse, [end - 10., r[1] - 16.], GOLD)
    }

    /// В шапке героя место заголовка занимают вкладки, здоровье уходит к подсказкам.
    pub fn panel(&mut self, p: &mut Pen, [most_w, most_h]: [f32; 2], title: &str, hint: &str) -> Rect {
        let [w, h] = p.size();
        p.d.fill_gradient([0.0, 0.0, w, h], 0x6011_100E, 0xB011_100E);
        let (wide, tall) = ((w - 10.0).min(most_w).floor(), (h - 8.0).min(most_h + 10.0).floor());
        let (x, y) = (((w - wide) / 2.0).floor(), ((h - tall) / 2.0).floor());
        p.frame("frame", [x, y, wide, tall]);
        let hero = self.kind() == "hero";
        let left = x + 9.0;
        let mut footer = left;
        let mut start = left;
        if let Some(hp) = self.health {
            hp.plate(p, [left, if hero { y + tall - 18.0 } else { y + 2.0 }]);
            if hero {
                footer += Health::WIDTH + 8.0;
            } else {
                start += Health::WIDTH + 8.0;
            }
        }
        let right = x + wide - 9.0;
        let body = [left, y + 22.0, wide - 18.0, tall - 39.0];
        p.d.fill([left, y + 18., right - left, 1.], RULE);
        if !hero {
            let purse = (self.kind() == "chest").then(|| self.header_gold(p, body) - 8.0);
            let label = p.fit(title, purse.unwrap_or(right - 16.0) - start);
            let width = p.width(&label);
            let at = ((w - width) / 2.0).floor().max(start);
            let at = purse.map_or(at, |end| at.min(end - width));
            p.text(&label, [at, y + 6.0], GOLD);
            if label != title && inside([at, y + 4.0, width, 12.0], p.mouse) {
                self.tips.push((title.to_owned(), GOLD));
            }
        }
        let close = [right - 9.0, y + 6.0, 9.0, 9.0];
        let over = inside(close, p.mouse);
        p.text("×", [close[0] + 2.0, close[1]], if over { BRIGHT } else { FAINT });
        self.hit(p, close, Act::Close);
        // В узком окне подсказка сжимается, потом теряет последнее (Esc и так знают).
        let mut parts: Vec<&str> = hint.split("   ·   ").collect();
        let mut hint = hint.to_string();
        while p.width(&hint) > right - footer && !parts.is_empty() {
            let tight = parts.join(" · ");
            if tight == hint {
                parts.pop();
            }
            hint = parts.join(" · ");
        }
        p.center(&hint, [(footer + right) / 2.0, y + tall - 13.0], DIM);
        body
    }

    /// Доступная кнопка светлеет при наведении.
    pub fn button(&mut self, p: &mut Pen, r: Rect, label: &str, color: u32, act: Act) {
        let enabled = !matches!(act, Act::Refused);
        let over = enabled && inside(r, p.mouse);
        p.frame(
            if !enabled {
                "button_off"
            } else if over {
                "button_on"
            } else {
                "button"
            },
            r,
        );
        p.center(label, [r[0] + r[2] / 2., r[1] + ((r[3] - 8.) / 2.).ceil()], if over { BRIGHT } else { color });
        self.hit(p, r, act);
    }

    pub fn hit(&mut self, p: &mut Pen, r: Rect, act: Act) {
        if !matches!(act, Act::Refused) && inside(r, p.mouse) {
            p.hand();
        }
        self.hits.push((r, act));
    }

    /// Раскладывает строки списка: что видно, где и какая выбрана. Рисует подложку и ползунок.
    /// Список строк, где у первых пунктов разделов сверху есть невыделяемый заголовок (`heads[i]`).
    pub fn rows_headed(
        &mut self,
        p: &mut Pen,
        which: usize,
        area: Rect,
        heights: &[f32],
        heads: &[f32],
        acts: Vec<Act>,
    ) -> Vec<(usize, Rect, bool)> {
        let n = heights.len();
        let fits = |top: usize| {
            let mut used = 0.0;
            heights[top..]
                .iter()
                .take_while(|h| {
                    used += **h;
                    used <= area[3] + 0.5
                })
                .count()
                .max(1)
        };
        let mut last = n;
        let mut used = 0.0;
        while last > 0 && used + heights[last - 1] <= area[3] + 0.5 {
            last -= 1;
            used += heights[last];
        }
        last = last.min(n.saturating_sub(1));
        self.lists[which].area = area;
        self.lists[which].last = last;
        if self.dragged == Some(which) {
            self.pull(which, p.mouse[1]);
        }
        let list = &mut self.lists[which];
        list.sel = list.sel.min(n.saturating_sub(1));
        list.top = list.top.min(last);
        if list.follow && n > 0 {
            list.top = list.top.min(list.sel);
            while list.sel >= list.top + fits(list.top) {
                list.top += 1;
            }
        }
        if !acts.is_empty() {
            list.sel = list.sel.clamp(list.top, (list.top + fits(list.top)).min(n) - 1);
        }
        list.follow = false;
        let choice = !acts.is_empty();
        list.acts = acts;
        let (top, scroll) = (list.top, last > 0);
        let wide = area[2] - if scroll { 6.0 } else { 0.0 };
        let mut out = Vec::new();
        let mut y = area[1];
        if n > 0 {
            for i in top..(top + fits(top)).min(n) {
                let r = [area[0], y, wide, heights[i]];
                let head = heads.get(i).copied().unwrap_or(0.0);
                let body = [r[0], r[1] + head, r[2], (r[3] - head).max(1.0)];
                y += heights[i];
                if choice {
                    let pinned = matches!(self.lists[which].acts[i], Act::Pick(_));
                    if inside(body, p.mouse) && self.moved && !pinned && self.dragged.is_none() {
                        self.lists[which].sel = i;
                        self.focus = which;
                    }
                    let act = self.lists[which].acts[i].clone();
                    self.hit(p, body, act);
                }
                out.push((i, r, false));
            }
        }
        for (i, r, on) in &mut out {
            *on = choice && self.focus == which && self.lists[which].sel == *i;
            if *on {
                let head = heads.get(*i).copied().unwrap_or(0.0);
                p.frame("row", [r[0], r[1] + head, r[2], (r[3] - head).max(1.0)]);
            }
        }
        self.lists[which].seen = out.len();
        if scroll {
            self.hit(p, [area[0] + area[2] - 6.0, area[1], 8.0, area[3]], Act::Scroll(which));
            let (x, long) = (area[0] + area[2] - 4.0, area[3]);
            let size = (long * out.len() as f32 / n as f32).max(8.0).round();
            self.lists[which].thumb = size;
            let at = ((long - size) * top as f32 / last as f32).round();
            if heads.is_empty() {
                p.d.fill([x + 1., area[1], 1.0, long], RULE);
                p.d.fill([x, area[1] + at, 2.0, size], BRONZE);
            } else {
                // Между списком героя и карточкой — бронзовая ручка с освещённым краем.
                p.d.fill([x, area[1], 3., long], RULE);
                p.d.fill([x, area[1] + at, 3., size], BRONZE);
                p.d.fill([x, area[1] + at, 1., size], GOLD);
            }
        }
        out
    }

    pub fn rows(&mut self, p: &mut Pen, which: usize, area: Rect, heights: &[f32], acts: Vec<Act>) -> Vec<(usize, Rect, bool)> {
        self.rows_headed(p, which, area, heights, &[], acts)
    }

    pub fn selected(&self, which: usize) -> usize {
        self.lists[which].sel
    }

    pub fn description(&mut self, p: &mut Pen, id: &str, area: Rect, lines: &[(String, u32)]) {
        if self.description_id != id {
            self.description_id = id.to_owned();
            self.lists[1] = List::default();
        }
        let heights = vec![if self.kind() == "book" { 12. } else { 10. }; lines.len()];
        for (i, r, _) in self.rows(p, 1, area, &heights, Vec::new()) {
            p.text(&lines[i].0, [r[0], r[1]], lines[i].1);
        }
    }

    pub fn wheel(&mut self, at: [f32; 2], steps: f64) {
        if self.kind() == "map" {
            self.atlas.zoom(steps as f32, Some(at));
            return;
        }
        for list in &mut self.lists {
            if inside(list.area, at) || (list.area[3] > 0.0 && self.window["kind"] == "talk") {
                // Длинный список листается быстрее.
                let by = (list.acts.len() / 40).clamp(1, 4);
                if steps == 0.0 {
                    return;
                }
                list.top = if steps > 0.0 { list.top.saturating_sub(by) } else { (list.top + by).min(list.last) };
                if !list.acts.is_empty() {
                    list.sel = list.sel.clamp(list.top, list.top + list.seen.saturating_sub(1));
                }
            }
        }
    }

    pub fn press(&mut self, host: &dyn ClientHost, at: [f32; 2], count: i64, now: u64) -> Option<Value> {
        if self.kind() == "map" && self.atlas.grab(at) {
            return None;
        }
        let act = self.hits.iter().rev().find(|(r, _)| inside(*r, at)).map(|(_, a)| a.clone());
        self.searching = act == Some(Act::Search);
        self.opening_search = false;
        if matches!(act, Some(Act::Scroll(_))) {
            self.mouse = at;
        }
        let act = act.or((self.kind() == "talk").then_some(Act::Next))?;
        self.act(host, act, count, now)
    }

    fn clear_search(&mut self) {
        self.searching = false;
        if !self.query.is_empty() {
            self.query.clear();
            self.reset_rows();
        }
    }

    /// Обрабатываем до E, выбрасывания и цифр: во время ввода это обычные буквы и цифры.
    pub fn search_key(&mut self, key: &str, repeat: bool) -> bool {
        if self.kind() != "hero" || self.tab != 0 {
            return false;
        }
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        self.opening_search = false;
        match key {
            "slash" | "/" if !self.searching => {
                self.searching = true;
                self.opening_search = true;
            }
            "escape" if self.searching || !self.query.is_empty() => {
                if !repeat {
                    self.clear_search();
                }
            }
            _ if !self.searching => return false,
            "backspace" => {
                if self.query.pop().is_some() {
                    self.reset_rows();
                }
            }
            "enter" | "keypad.enter" => self.searching = false,
            _ => {}
        }
        true
    }

    pub fn search_char(&mut self, c: char) -> bool {
        if !self.searching {
            return false;
        }
        if std::mem::take(&mut self.opening_search) && matches!(c, '/' | '.' | ',' | '?') {
            return true;
        }
        if !c.is_control() && self.query.chars().count() < 64 {
            self.query.push(c);
            self.reset_rows();
        }
        true
    }

    pub fn exit_key(&self, _inventory: bool) -> Option<Value> {
        let locked = self.window["locked"].as_bool() == Some(true) && self.can_answer();
        (!locked).then(|| UiCommand::Close { id: self.window["id"].as_i64() }.to_value())
    }

    /// E и Escape разобраны до выбора ответа.
    pub fn key(&mut self, host: &dyn ClientHost, key: &str, count: i64, now: u64) -> Option<Value> {
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        if self.kind() == "map" {
            match key {
                "equal" | "plus" | "keypad.add" | "+" => self.atlas.zoom(1., None),
                "minus" | "keypad.subtract" | "-" => self.atlas.zoom(-1., None),
                _ => {}
            }
            return None;
        }
        let talk = self.kind() == "talk";
        let done = !talk || self.choosing();
        match key {
            "up" | "w" if done => self.step(-1),
            "down" | "s" if done => self.step(1),
            "page.up" => self.step(-self.page_size()),
            "page.down" => self.step(self.page_size()),
            "home" | "end" => self.edge(key == "end"),
            "left" | "a" if self.kind() == "lockpick" => return self.act(host, Act::PickDir(0), 1, now),
            "right" | "d" if self.kind() == "lockpick" => return self.act(host, Act::PickDir(1), 1, now),
            "left" | "a" if self.kind() == "book" => return self.act(host, Act::BookPage(-1), 1, now),
            "right" | "d" if self.kind() == "book" => return self.act(host, Act::BookPage(1), 1, now),
            "enter" | "keypad.enter" | "space" if self.kind() == "dice" && int(&self.window["phase"]) == 2 => {
                return self.act(host, Act::DiceAgain, 1, now);
            }
            "left" | "a" if talk => {
                if self.page > 0 {
                    self.page -= 1;
                    self.reset_rows();
                    self.full = true;
                }
            }
            "left" | "a" => self.side(host, -1, now),
            "right" | "d" if talk => {
                if !done {
                    return self.act(host, Act::Next, count, now);
                }
            }
            "right" | "d" => self.side(host, 1, now),
            "tab" if self.kind() == "hero" => return self.act(host, Act::Tab((self.tab + 1) % 4), 1, now),
            "tab" => self.side(host, 1, now),
            "r" if self.kind() == "chest" => return self.act(host, Act::Whole, 1, now),
            "enter" | "keypad.enter" | "space" => {
                let list = &self.lists[self.focus];
                let act = list.acts.get(list.sel).cloned().filter(|_| done);
                return self.act(host, act.or(talk.then_some(Act::Next))?, count, now);
            }
            _ => {
                let digit = key.strip_prefix("keypad.").unwrap_or(key).parse::<usize>().ok().filter(|n| (1..=9).contains(n))?;
                if self.kind() == "hero" && self.tab == 2 {
                    let spells = list(&self.window["spells"]);
                    let spell = text(&spells.get(self.lists[0].sel)?["id"]).to_string();
                    return self.act(host, Act::Put(spell, digit - 1), 1, now);
                }
                if self.kind() == "hero" {
                    let t = self.thing().filter(|t| !t.worn())?;
                    let target = digit - 1;
                    let pair = t.offhand_item()
                        && t.slot != Some(target)
                        && self.goods.iter().any(|other| other.slot == Some(target) && other.handheld());
                    let act = if pair { ItemAct::Left } else { ItemAct::Panel };
                    let cmd = t.item_command(act, Some(target as u32));
                    return self.send(host, cmd, 250, now);
                }
                if !done {
                    return self.act(host, Act::Next, 1, now);
                }
                if talk {
                    let answer = list(&self.window["answers"]).get(digit - 1)?;
                    return self.act(host, Act::Answer(answer["n"].as_i64()?), 1, now);
                }
                // За золото и очки — только явным нажатием, цифра лишь выбирает строку.
                self.lists[self.focus].acts.get(digit - 1)?;
                self.lists[self.focus].sel = digit - 1;
                self.lists[self.focus].follow = true;
            }
        }
        None
    }

    fn page_size(&self) -> i64 {
        self.lists[self.focus].seen.max(2) as i64 - 1
    }

    /// Под указателем остаётся та точка ползунка, за которую взялись.
    fn pull(&mut self, which: usize, y: f32) {
        let list = &mut self.lists[which];
        let [_, top, _, long] = list.area;
        if long > list.thumb {
            let k = ((y - top - list.grab) / (long - list.thumb)).clamp(0.0, 1.0);
            list.top = (k * list.last as f32).round() as usize;
        }
    }

    pub fn release(&mut self, at: [f32; 2]) {
        self.atlas.pan(at);
        self.atlas.release();
        if let Some(which) = self.dragged.take() {
            self.pull(which, at[1]);
        }
    }

    /// Выбранная в сумке вещь.
    fn thing(&self) -> Option<&Thing> {
        self.goods.get(*self.things.get(self.lists[0].sel).filter(|_| self.kind() == "hero" && self.tab == 0)?)
    }

    fn edge(&mut self, end: bool) {
        let list = &mut self.lists[self.focus];
        if list.acts.is_empty() {
            for list in &mut self.lists {
                list.top = if end { list.last } else { 0 };
            }
        } else {
            list.sel = if end { list.acts.len() - 1 } else { 0 };
            list.follow = true;
        }
    }

    fn step(&mut self, by: i64) {
        let list = &mut self.lists[self.focus];
        if list.acts.is_empty() {
            // Просто текст: листаем обе колонки.
            for list in &mut self.lists {
                list.top = (list.top as i64 + by).max(0) as usize;
            }
            return;
        }
        let n = list.acts.len() as i64;
        let next = list.sel as i64 + by;
        list.sel = if by.abs() == 1 { next.rem_euclid(n) } else { next.clamp(0, n - 1) } as usize;
        list.follow = true;
    }

    fn side(&mut self, host: &dyn ClientHost, by: i64, now: u64) {
        match self.kind() {
            "hero" => {
                let tab = (self.tab as i64 + by).rem_euclid(4) as usize;
                self.act(host, Act::Tab(tab), 1, now);
            }
            "trade" | "chest" if !self.lists[1 - self.focus].acts.is_empty() => {
                self.focus = 1 - self.focus;
                self.lists[self.focus].follow = true;
            }
            _ => {}
        }
    }

    // Между сменой вкладки и новым кадром нельзя нажать на прежнюю вещь.
    fn reset_rows(&mut self) {
        self.lists = Default::default();
        self.focus = 0;
        self.hits.clear();
        self.things.clear();
        self.dragged = None;
    }

    /// Выполняет нажатие. Возвращает то, что нужно сказать серверу.
    fn act(&mut self, host: &dyn ClientHost, act: Act, count: i64, now: u64) -> Option<Value> {
        let id = int(&self.window["id"]);
        let count = match act {
            Act::Buy(n) => affordable(&self.window, true, n, false, count),
            Act::Sell(n) => affordable(&self.window, false, n, false, count),
            Act::SellStolen(n) => affordable(&self.window, false, n, true, count),
            _ => 1,
        };
        let qty = u32::try_from(count).unwrap_or(0);
        let out = match act {
            Act::Next => {
                if !self.full {
                    self.full = true;
                } else if self.page + 1 < self.pages {
                    self.page += 1;
                    self.full = false;
                    self.since = now;
                    sound(host, PAGE, 0.5, 1.1);
                } else if self.lists[0].acts.is_empty() {
                    return Some(UiCommand::Close { id: Some(id) }.to_value());
                }
                return None;
            }
            Act::Tab(n) => {
                if n != self.tab {
                    self.tab = n;
                    self.query.clear();
                    self.searching = false;
                    self.reset_rows();
                    sound(host, PAGE, 0.6, 1.0);
                }
                return None;
            }
            Act::Pick(n) => {
                self.lists[0].sel = n;
                sound(host, CLICK, 0.25, 1.2);
                return None;
            }
            Act::Put(spell, to) => {
                return self.send(
                    host,
                    UiCommand::Spell { id: None, act: SpellAct::Panel, spell: Some(SpellId::new(spell)), to: Some(to as u32), off: false },
                    250,
                    now,
                );
            }
            Act::Clear(to) => {
                return self.send(
                    host,
                    UiCommand::Spell { id: None, act: SpellAct::Clear, spell: None, to: Some(to as u32), off: false },
                    250,
                    now,
                );
            }
            Act::Quick(spell, off) => {
                return self.send(
                    host,
                    UiCommand::Spell { id: None, act: SpellAct::Quick, spell: Some(SpellId::new(spell)), to: None, off },
                    250,
                    now,
                );
            }
            Act::Search => return None,
            Act::ClearSearch => {
                self.clear_search();
                return None;
            }
            Act::Kind(n) => {
                self.sort = n;
                self.reset_rows();
                sound(host, CLICK, 0.25, 1.2);
                return None;
            }
            Act::Hand(left) => {
                let t = self.thing()?;
                let to = host.local_player()?.selected_slot(host)?;
                let cmd = t.item_command(if left { ItemAct::Left } else { ItemAct::Panel }, Some(to as u32));
                return self.send(host, cmd, 250, now);
            }
            Act::Item(n) => {
                let t = self.goods.get(n)?;
                let act = ItemAct::from_wire_str(t.act())?;
                return self.send(host, t.item_command(act, None), 250, now);
            }
            Act::Stow(n) => {
                let cmd = self.goods.get(n)?.chest_put_command();
                return self.send(host, cmd, 80, now);
            }
            Act::Move(slot) => {
                return self.send(
                    host,
                    UiCommand::Chest {
                        id: None,
                        state: None,
                        act: ChestAct::Take,
                        slots: Some(vec![slot]),
                        slot: None,
                        bag: None,
                        item: None,
                    },
                    80,
                    now,
                );
            }
            Act::Whole if self.whole.is_empty() => return None,
            Act::Whole => {
                return self.send(
                    host,
                    UiCommand::Chest {
                        id: None,
                        state: None,
                        act: ChestAct::Take,
                        slots: Some(self.whole.clone()),
                        slot: None,
                        bag: None,
                        item: None,
                    },
                    250,
                    now,
                );
            }
            Act::Scroll(which) => {
                let l = &mut self.lists[which];
                let pos = ((l.area[3] - l.thumb) * l.top as f32 / l.last.max(1) as f32).round();
                let offset = self.mouse[1] - l.area[1] - pos;
                l.grab = if (0.0..=l.thumb).contains(&offset) { offset } else { l.thumb / 2.0 };
                self.dragged = Some(which);
                self.pull(which, self.mouse[1]);
                return None;
            }
            Act::Refused if self.kind() == "hero" => return None,
            Act::Refused => {
                sound(host, CLICK_OFF, 0.5, 0.7);
                return None;
            }
            Act::Close => return Some(UiCommand::Close { id: Some(id) }.to_value()),
            Act::Answer(n) => UiCommand::Answer { id: Some(id), n },
            Act::Track(quest) => UiCommand::Track { id: Some(id), quest: QuestId::new(quest) },
            Act::Buy(n) => UiCommand::Buy { id: Some(id), n, count: Some(qty) },
            Act::Sell(n) => UiCommand::Sell { id: Some(id), n, count: Some(qty), stolen: false },
            Act::SellStolen(n) => UiCommand::Sell { id: Some(id), n, count: Some(qty), stolen: true },
            Act::Learn(n) => UiCommand::Learn { id: Some(id), n, count: Some(qty) },
            Act::PickDir(dir) => return self.send(host, UiCommand::Pick { id: Some(id), dir }, 150, now),
            Act::Steal(n) => return self.send(host, UiCommand::Steal { id: Some(id), n }, 400, now),
            Act::DiceBet(n) => {
                return self.send(host, UiCommand::Dice { id: Some(id), act: DiceAct::Bet, n: u64::try_from(n).ok() }, 300, now);
            }
            Act::DiceReroll(n) => {
                return self.send(host, UiCommand::Dice { id: Some(id), act: DiceAct::Reroll, n: u64::try_from(n).ok() }, 300, now);
            }
            Act::DiceKeep => return self.send(host, UiCommand::Dice { id: Some(id), act: DiceAct::Keep, n: None }, 300, now),
            Act::DiceAgain => return self.send(host, UiCommand::Dice { id: Some(id), act: DiceAct::Again, n: None }, 300, now),
            Act::BookPage(delta) => return self.send(host, UiCommand::Book { id: Some(id), delta }, 200, now),
        };
        self.send(host, out, 1500, now)
    }

    /// Выбросить одну выбранную вещь. Нужное для поручения остаётся при герое.
    pub fn throw(&mut self, host: &dyn ClientHost, now: u64) -> Option<Value> {
        let thing = self.thing()?;
        if thing.kept() {
            return self.act(host, Act::Refused, 1, now);
        }
        let cmd = thing.item_command(ItemAct::Drop, None);
        self.send(host, cmd, 250, now)
    }

    /// Пока сервер не ответил или не вышло время, второе нажатие не отправляем.
    fn send(&mut self, host: &dyn ClientHost, mut cmd: UiCommand, wait: u64, now: u64) -> Option<Value> {
        let id = int(&self.window["id"]);
        if self.waiting.is_some_and(|(w, until)| w == id && now < until) {
            return None;
        }
        if matches!(cmd, UiCommand::Item { .. } | UiCommand::Spell { .. } | UiCommand::Chest { .. }) {
            cmd.set_window_id(Some(self.window["id"].as_i64()?));
        }
        if let UiCommand::Chest { state, .. } = &mut cmd {
            *state = Some(self.window["state"].as_i64()?);
        }
        self.waiting = Some((id, now + wait));
        if !matches!(cmd, UiCommand::Buy { .. } | UiCommand::Sell { .. } | UiCommand::SellStolen { .. } | UiCommand::Pick { .. }) {
            sound(host, CLICK, 0.35, 1.0);
        }
        Some(cmd.to_value())
    }
}

/// Звуки окон: свои, из `common/sounds.json`.
pub const CLICK: &str = "common:ui.click";
pub const CLICK_OFF: &str = "common:ui.click_off";
pub const PAGE: &str = "common:ui.page";

pub fn sound(host: &dyn ClientHost, id: &str, volume: f32, pitch: f32) {
    host.play_local_sound(&SoundPlay::ui(id).with_volume(volume).with_pitch(pitch), 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    #[test]
    fn a_new_wording_keeps_the_scroll_but_a_new_selection_starts_at_the_top() {
        let book = |id, goal| json!({"kind":"hero", "id":9, "quests":[{"id":id,"goal":goal}]});
        let mut s = Screen::new(book("a:bread", "К Марте"), 0);
        s.tab = 3;
        s.lists[0].top = 4;
        s.update(book("a:bread", "К пекарю"), 1);
        assert_eq!(s.lists[0].top, 4);
        s.update(book("a:letter", "В город"), 2);
        assert_eq!(s.lists[0].top, 0);
    }

    #[test]
    fn inventory_key_never_answers_or_buys() {
        for kind in ["talk", "trade", "hero", "teach", "chest"] {
            let s = Screen::new(json!({"kind":kind,"id":5,"answers":[{"n":1}]}), 0);
            assert_eq!(s.exit_key(false), Some(json!({"do":"close","id":5})));
            assert_eq!(s.exit_key(true), Some(json!({"do":"close","id":5})));
        }
        let s = Screen::new(json!({"kind":"talk","locked":true,"answers":[{"n":1}]}), 0);
        assert_eq!(s.exit_key(false), None);
        assert_eq!(s.exit_key(true), None);
    }

    #[test]
    fn old_buttons_cannot_use_the_new_window_number() {
        let mut s = Screen::new(json!({"kind":"trade","id":9}), 0);
        s.hits.push(([0.0; 4], Act::Buy(3)));
        s.lists[0].acts.push(Act::Buy(3));
        s.update(json!({"kind":"trade","id":10}), 1);
        assert!(s.hits.is_empty() && s.lists[0].acts.is_empty());
    }

    #[test]
    fn wheel_keeps_the_purchase_in_view() {
        let mut s = Screen::default();
        let l = &mut s.lists[0];
        l.area = [0.0, 0.0, 80.0, 40.0];
        l.acts = (0..6).map(Act::Buy).collect();
        l.last = 4;
        l.seen = 2;
        s.wheel([1.0, 1.0], -1.0);
        assert_eq!(s.selected(0), 1);
        s.edge(true);
        assert_eq!(s.selected(0), 5);
        s.edge(false);
        assert_eq!(s.selected(0), 0);
    }
}
