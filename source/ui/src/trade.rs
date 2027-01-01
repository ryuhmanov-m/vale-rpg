//! Торговля и обучение у учителя.
use crate::bag;
use crate::look::*;
use crate::pack::Thing;
use crate::screen::{Act, Screen};
use mod_api::serde_json::Value;
use mod_api::{ClientHost, Identifier, ItemResource, ItemStack};
use saga_protocol::locale::tr;

const ROW: f32 = 23.0;

pub fn item(p: &mut Pen, host: &dyn ClientHost, id: &str, [x, y]: [f32; 2]) {
    p.picture("slot", [x, y], [18.0, 18.0], None);
    let drawn = Identifier::parse(id.split('[').next().unwrap_or(id))
        .ok()
        .and_then(|id| host.item_key(&id))
        .is_some_and(|key| p.d.item(key, [x + 1.0, y + 1.0], 16.0));
    if !drawn {
        p.center("?", [x + 9.0, y + 5.0], FAINT);
    }
}

/// Имя вещи. Сервер без языка присылает её код — тогда имя знает сама игра.
fn named(host: &dyn ClientHost, g: &Value) -> String {
    let name = text(&g["name"]);
    let item = text(&g["item"]);
    let id = item.split('[').next().unwrap_or_default();
    if !name.is_empty() && name != id && name != item {
        return name.into();
    }
    let key = Identifier::parse(id).ok().and_then(|id| host.item_key(&id));
    key.map_or_else(|| name.into(), |k| host.hover_name(&ItemStack::of(k)))
}

/// Описание товара: одна или две строки.
fn about(host: &dyn ClientHost, g: &Value) -> String {
    if let Some(line) = finish(&g["make"]) {
        return line;
    }
    stack_of(host, g).map_or_else(String::new, |s| bag::describe(host, &s))
}

/// В лавке ещё нет готовой вещи. Поправку мастерской присылает сервер вместе с ценой.
fn finish(make: &Value) -> Option<String> {
    let name = saga_protocol::locale::finish(make["name"].as_str()?);
    let amount = make["amount"].as_f64()?;
    let (value, purpose) = match make["stat"].as_str()? {
        "attack_damage" => (amount, tr(" к урону", " damage")),
        "armor" => (amount, tr(" к защите", " armor")),
        "attack_speed" => (amount, tr(" к темпу удара", " attack speed")),
        "movement_speed" => (amount * 100., tr("% к скорости бега", "% run speed")),
        _ => return None,
    };
    let value = ((value * 100.).round() / 100.).to_string().replace('.', tr(",", "."));
    let sign = if amount > 0. { "+" } else { "" };
    Some(format!("{name} · {sign}{value}{purpose}"))
}

fn item_id(g: &Value) -> &str {
    text(&g["item"]).split('[').next().unwrap_or_default()
}

fn stack_of(host: &dyn ClientHost, g: &Value) -> Option<ItemStack> {
    let key = Identifier::parse(item_id(g)).ok().and_then(|id| host.item_key(&id))?;
    Some(ItemStack::of(key))
}

/// Числа товара и чем он лучше того, что у героя сейчас в руке или на том же месте.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Gauge {
    /// «Урон 7», «Защита 3».
    pub stats: Vec<String>,
    /// «Сейчас: Железный меч».
    pub now: Option<String>,
    /// «+2 к урону» и его цвет.
    pub diff: Option<(String, u32)>,
}

impl Gauge {
    fn is_empty(&self) -> bool {
        self.stats.is_empty() && self.now.is_none() && self.diff.is_none()
    }
}

/// Сначала оружие в правой руке, затем сильнейшее на панели (включая левые руки), затем в сумке.
fn weapon<T>(active: Option<usize>, items: impl Iterator<Item = (Option<usize>, f64, T)>) -> Option<T> {
    let priority = |slot: Option<usize>| match slot {
        Some(n) if Some(n) == active => 2,
        Some(0..=8 | 40 | 44..=52) => 1,
        _ => 0,
    };
    items
        .filter(|(_, damage, _)| *damage > 0.)
        .max_by(|a, b| priority(a.0).cmp(&priority(b.0)).then_with(|| a.1.total_cmp(&b.1)))
        .map(|(_, _, item)| item)
}

/// Урон и защиту берём из товара (`damage`, `armor`), иначе с самой вещи.
pub(crate) fn gauge(host: &dyn ClientHost, goods: &[Thing], g: &Value, compare: bool) -> Gauge {
    let stack = stack_of(host, g);
    let local = |stat: &str| stack.as_ref().map_or(0.0, |s| bag::bonus(host, s, stat));
    // Урон как в сумке: вместе с ударом кулака.
    let stat = |key| if g["make"]["stat"] == key { num(&g["make"]["amount"]) } else { 0. };
    let hit = g["damage"].as_f64().unwrap_or_else(|| {
        let d = local("attack_damage") + stat("attack_damage");
        if d > 0.0 { d + 1.0 } else { 0.0 }
    });
    let armor = g["armor"].as_f64().unwrap_or_else(|| local("armor") + stat("armor"));
    let clothing = bag::clothing_slot(item_id(g));
    let named = text(&g["slot"]);
    let hand = matches!(named, "mainhand" | "hand") || (named.is_empty() && hit > 0.0);
    let slot = clothing
        .or_else(|| bag::slot_named(named))
        .or_else(|| if hand { None } else { stack.as_ref().and_then(|s| bag::slot_of(host, item_id(g), &ItemResource::of(s))) });
    let mut out = Gauge::default();
    if hit > 0.0 {
        out.stats.push(local_format!("Урон {}", "Damage {}", bag::short(hit)));
        let speed = local("attack_speed") + stat("attack_speed");
        if speed != 0. {
            out.stats.push(local_format!("Темп {}", "Speed {}", bag::pace(speed)));
        }
    }
    if armor > 0.0 || matches!(slot, Some(36..=39 | 41..=43)) {
        out.stats.push(local_format!("Защита {}", "Armor {}", bag::short(armor)));
    }
    if !compare {
        return out;
    }
    let c = &g["compare"];
    let active = if hand { host.local_player().and_then(|p| p.selected_slot(host)) } else { None };
    let old = if hand {
        weapon(active, goods.iter().map(|t| (t.slot, t.look.damage, t)))
    } else {
        slot.and_then(|n| goods.iter().find(|t| t.slot == Some(n)))
    };
    // Движок сравнивает только с активной рукой и верхним слоем брони.
    // Вещи в запасе и одежду под доспехом сравниваем по их собственным ячейкам.
    let reserve = hand && hit > 0. && old.is_some_and(|t| t.slot.is_none() || t.slot != active);
    if c.is_object() && clothing.is_none() && !reserve {
        let now = text(&c["now"]);
        if !now.is_empty() {
            out.now = Some(local_format!("Сейчас: {now}", "Equipped: {now}"));
        }
        out.diff = match &c["diff"] {
            Value::Number(n) => n.as_f64().map(|d| delta(d, hand)),
            Value::String(s) if !s.is_empty() => Some((s.clone(), tone(s))),
            _ => None,
        };
        return out;
    }
    if out.stats.is_empty() || (!hand && slot.is_none()) {
        return out;
    }
    if let Some(old) = old
        && !reserve
        && stack.as_ref().is_some_and(|s| old.look.what == ItemResource::of(s))
        && g["make"].is_null()
    {
        out.now = Some(
            if hand {
                tr("Такой же уже в руке", "Already in hand")
            } else {
                tr("Такой же уже надет", "Already equipped")
            }
            .into(),
        );
        return out;
    }
    let (mine, was) = if hand {
        (hit, old.map_or(1., |t| t.look.damage + 1.))
    } else {
        (armor, old.map_or(0., |t| bag::bonus(host, t.stack(), "armor")))
    };
    let where_ = if reserve { tr("В запасе", "In reserve") } else { tr("Сейчас", "Equipped") };
    out.now = Some(format!("{where_}: {}", old.map_or(tr("ничего", "nothing"), |t| t.look.name.as_str())));
    if mine > 0. || was > 0. {
        out.diff = Some(delta(mine - was, hand));
    }
    out
}

fn delta(d: f64, hand: bool) -> (String, u32) {
    let what = if hand { tr("к урону", "damage") } else { tr("к защите", "armor") };
    if d.abs() < 0.05 {
        ((if hand { tr("тот же урон", "same damage") } else { tr("та же защита", "same armor") }).into(), DIM)
    } else if d > 0.0 {
        (format!("+{} {what}", bag::short(d)), GREEN)
    } else {
        (format!("−{} {what}", bag::short(-d)), RED)
    }
}

/// Цвет готовой строки сравнения по её знаку.
fn tone(s: &str) -> u32 {
    match s.trim_start().chars().next() {
        Some('+') => GREEN,
        Some('-' | '−') => RED,
        _ => DIM,
    }
}

/// Строка чисел по центру. Не помещается — сначала уходит имя надетого, потом числа.
fn draw_gauge(p: &mut Pen, g: &Gauge, [cx, y]: [f32; 2], room: f32) {
    const SEP: &str = " · ";
    let stats = (!g.stats.is_empty()).then(|| (g.stats.join(SEP), TEXT));
    let now = g.now.clone().map(|n| (n, GOLD));
    let diff = g.diff.clone();
    let choices: [Vec<(String, u32)>; 4] = [
        [stats.clone(), now.clone(), diff.clone()].into_iter().flatten().collect(),
        [stats.clone(), diff.clone()].into_iter().flatten().collect(),
        [now, diff.clone()].into_iter().flatten().collect(),
        [diff.or(stats)].into_iter().flatten().collect(),
    ];
    let sep = p.width(SEP);
    let width = |p: &mut Pen, parts: &[(String, u32)]| {
        parts.iter().map(|(t, _)| p.width(t)).sum::<f32>() + sep * parts.len().saturating_sub(1) as f32
    };
    let mut parts = choices.iter().find(|c| !c.is_empty() && width(p, c) <= room).cloned();
    if parts.is_none()
        && let Some(last) = choices.iter().rev().find(|c| !c.is_empty())
    {
        parts = Some(last.iter().take(1).map(|(t, c)| (p.fit(t, room), *c)).collect());
    }
    let Some(parts) = parts else { return };
    let mut x = (cx - width(p, &parts) / 2.0).floor();
    for (i, (t, color)) in parts.iter().enumerate() {
        if i > 0 {
            p.text(SEP, [x, y], FAINT);
            x += sep;
        }
        p.text(t, [x, y], *color);
        x += p.width(t);
    }
}

/// Возвращает левый край кошелька: слева от него помещается итог последней сделки или урока.
fn purse(p: &mut Pen, r: Rect, gold: i64, points: Option<i64>) -> f32 {
    let mut x = r[0] + r[2] - 14.0;
    let y = r[1] - 1.0;
    x = p.right(&money(gold), [x, y], TEXT) - 9.0;
    p.icon("coin", [x, y]);
    if let Some(points) = points {
        x = p.right(&points.to_string(), [x - 8.0, y], TEXT) - 9.0;
        p.icon("point", [x, y]);
    }
    x
}

fn result(p: &mut Pen, r: Rect, end: f32, line: &str, color: u32) {
    let line = p.fit(line, end - r[0] - 9.);
    p.text(&line, [r[0] + 2., r[1] - 1.], color);
}

/// Первые слова собеседника до сделки. В узком окне оставляем место и для списка.
fn remark(p: &mut Pen, r: &mut Rect, end: f32, window: &Value) {
    let Some(line) = window["remark"].as_str() else { return };
    let width = end - r[0] - 9.;
    let lines = p.wrap(line, width);
    let count = lines.len().min(3);
    for (i, word) in lines.iter().take(count).enumerate() {
        let text = if i + 1 == count && lines.len() > count { p.fit(&lines[i..].join(" "), width) } else { word.clone() };
        p.text(&text, [r[0] + 2., r[1] - 1. + 10. * i as f32], GOLD);
    }
    let more = count.saturating_sub(1) as f32 * 10.;
    r[1] += more;
    r[3] -= more;
}

/// В окне учителя и в окне героя у ступени одно имя.
fn grade(row: &Value, key: &str) -> String {
    let raw = value(&row[key]);
    if row["skill"] == true
        && let Ok(n @ 0..=3) = raw.parse::<i64>()
    {
        return crate::hero::degree(n).into();
    }
    raw
}

fn learned(row: &Value) -> String {
    let name = text(&row["name"]);
    let now = grade(row, "now");
    if now.is_empty() {
        local_format!("Изучено · {name}", "Learned · {name}")
    } else {
        local_format!("Урок пройден · {name} — {now}", "Lesson complete · {name} — {now}")
    }
}

fn receipt(row: &Value, name: &str) -> String {
    let verb = if row["buy"] == true { tr("Куплено", "Bought") } else { tr("Продано", "Sold") };
    let n = int(&row["count"]);
    let count = if n > 1 { format!(" ×{n}") } else { String::new() };
    local_format!("{verb} · {name}{count} за {}", "{verb} · {name}{count} for {} gold", money(int(&row["paid"])))
}

impl Screen {
    pub fn trade(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        let window = self.window.clone();
        let [sell, buy] = [list(&window["sell"]), list(&window["buy"])];
        let rows = sell.len().max(buy.len()).clamp(4, 8) as f32;
        let mut r = self.panel(
            p,
            [420.0, rows * ROW + 112.0],
            text(&window["title"]),
            tr("Щелчок — одна вещь   ·   Shift — сразу пять   ·   Esc — уйти", "Click for one   ·   Shift for five   ·   Esc to leave"),
        );
        let gold = int(&window["gold"]);
        let end = purse(p, r, gold, None);
        let last = &window["receipt"];
        if last.is_object() {
            result(p, r, end, &receipt(last, &named(host, last)), GREEN);
        } else {
            remark(p, &mut r, end, &window);
        }
        if self.lists[self.focus].sel == 0 && sell.is_empty() && !buy.is_empty() {
            self.focus = 1;
        }

        let half = ((r[2] - 6.0) / 2.0).floor();
        let top = r[1] + 20.0;
        let tall = r[3] - 20.0 - 49.0;
        for (side, goods) in [sell, buy].into_iter().enumerate() {
            let x = r[0] + side as f32 * (half + 6.0);
            p.text(if side == 0 { tr("Купить", "Buy") } else { tr("Продать", "Sell") }, [x + 2.0, top - 8.0], GOLD);
            let well = [x, top + 2.0, half, tall - 2.0];
            p.frame("well", well);
            if goods.is_empty() {
                let line = if side == 0 {
                    tr("Товаров нет", "Nothing for sale")
                } else {
                    tr("Здесь у тебя ничего не купят", "Nothing here you can sell")
                };
                for (i, l) in p.wrap(line, half - 16.0).iter().enumerate() {
                    p.center(l, [x + half / 2.0, well[1] + 14.0 + i as f32 * 10.0], FAINT);
                }
                continue;
            }
            let acts = goods.iter().map(|g| {
                let n = int(&g["n"]);
                match (side, able(g)) {
                    (_, false) => Act::Refused,
                    (0, _) => Act::Buy(n),
                    _ if g["stolen"] == true => Act::SellStolen(n),
                    _ => Act::Sell(n),
                }
            });
            let area = [x + 2.0, well[1] + 2.0, half - 4.0, ((well[3] - 4.0) / ROW).floor() * ROW];
            for (i, r, on) in self.rows(p, side, area, &vec![ROW; goods.len()], acts.collect()) {
                let g = &goods[i];
                let y = r[1] + ((ROW - 20.) / 2.).round();
                let slot = [r[0] + 2.0, y + 1.0];
                item(p, host, text(&g["item"]), slot);
                let count = if side == 0 { int(&g["count"]) } else { int(&g["have"]) };
                let extra = bag::quantity(p, count, slot);
                let price = money(int(&g["price"]));
                let end = r[0] + r[2] - 4.0;
                p.icon("coin", [end - 7.0, y + 6.0]);
                let able = able(g);
                let start = p.right(
                    &price,
                    [end - 9.0, y + 6.0],
                    if able {
                        GOLD
                    } else if side == 0 {
                        RED
                    } else {
                        FAINT
                    },
                );
                // Имя в одну строку, длинное — в две.
                let room = start - r[0] - 27.0 - extra;
                let color = if !able {
                    FAINT
                } else if g["stolen"] == true {
                    if on { BRIGHT } else { 0xFFED_8140 }
                } else if on {
                    BRIGHT
                } else {
                    TEXT
                };
                let x = r[0] + 24.0 + extra;
                let name = named(host, g);
                let make = saga_protocol::locale::finish(text(&g["make"]["name"]));
                if make.is_empty() {
                    bag::label(p, &name, [x, y], room, color);
                } else {
                    // Видно, к какой вещи относится работа мастера, и в узком окне.
                    let name = p.fit(&name, room);
                    let make = p.fit(make, room);
                    p.text(&name, [x, y + 1.], color);
                    p.text(&make, [x, y + 11.], if able { DIM } else { FAINT });
                }
            }
        }

        // Что выбрано и что случится по нажатию.
        let goods = [sell, buy][self.focus];
        let chosen = goods.get(self.selected(self.focus));
        let gauge = chosen.map(|g| gauge(host, &self.goods, g, self.focus == 0)).unwrap_or_default();
        // Строка чисел занимает место второй строки описания.
        let most = if gauge.is_empty() { 2 } else { 1 };
        let about = chosen.map(|g| about(host, g)).unwrap_or_default();
        let mut about = p.wrap(&about, r[2] - 16.0);
        if about.len() > most {
            about[most - 1] = about[most - 1..].join(" ");
            about.truncate(most);
            about[most - 1] = p.fit(&about[most - 1], r[2] - 16.0);
        }
        let y = r[1] + r[3] - 24.0;
        if let Some(g) = goods.get(self.selected(self.focus)) {
            let price = int(&g["price"]);
            let lot = int(&g["count"]).max(1);
            let count = if lot > 1 { format!(" ×{lot}") } else { String::new() };
            let room = r[2] - 8.0 - p.width(&count);
            let name = p.fit(&named(host, g), room) + &count;
            p.center(&name, [r[0] + r[2] / 2.0, y], BRIGHT);
            let (line, color) = match (self.focus, able(g)) {
                (0, true) => (
                    local_format!(
                        "Купить за {}. Останется {}.",
                        "Buy for {} gold. You'll have {} left.",
                        money(price),
                        money(gold - price)
                    ),
                    DIM,
                ),
                (0, false) if price > gold => (local_format!("Не хватает золота: {}.", "You need {} more gold.", money(price - gold)), RED),
                (0, false) => (tr("Сейчас не продаётся.", "Not for sale right now.").into(), RED),
                (_, true) if g["stolen"] == true => (
                    local_format!("Сбыть чужое за {}. У тебя: {}.", "Fence for {} gold. You have {}.", money(price), int(&g["have"])),
                    0xFFED_8140,
                ),
                (_, true) => {
                    (local_format!("Продать за {}. У тебя: {}.", "Sell for {} gold. You have {}.", money(price), int(&g["have"])), DIM)
                }
                _ if int(&g["have"]) > 0 => {
                    (local_format!("Столько не наберётся. У тебя: {}.", "Not enough. You have {}.", int(&g["have"])), RED)
                }
                _ if int(&g["hot"]) > 0 => {
                    (local_format!("Чужое ({} шт.) — здесь не возьмут.", "Stolen goods ({}). They won't buy these.", int(&g["hot"])), RED)
                }
                _ => (tr("В сумке нет.", "Not in your inventory.").into(), DIM),
            };
            p.center(&line, [r[0] + r[2] / 2.0, y + 11.0], color);
            for (i, line) in about.iter().enumerate() {
                p.center(line, [r[0] + r[2] / 2.0, y - 22.0 + i as f32 * 10.0], DIM);
            }
            if !gauge.is_empty() {
                draw_gauge(p, &gauge, [r[0] + r[2] / 2.0, y - 12.0], r[2] - 16.0);
            }
        }
    }

    pub fn teach(&mut self, p: &mut Pen) {
        let window = self.window.clone();
        // Номер урока для сервера остаётся исходным, даже если предыдущий круг скрыт.
        let rows: Vec<_> = list(&window["rows"]).iter().filter(|g| g["locked"] != true).collect();
        const TALL: f32 = 24.0;
        let tall = rows.len().clamp(3, 7) as f32 * TALL + 86.0;
        let hint = if rows.iter().any(|g| able(g)) {
            tr("Щелчок или Enter — учиться   ·   Esc — уйти", "Click or Enter to learn   ·   Esc to leave")
        } else {
            tr("Esc — уйти", "Esc to leave")
        };
        let mut r = self.panel(p, [350.0, tall], text(&window["title"]), hint);
        let end = purse(p, r, int(&window["gold"]), Some(int(&window["points"])));
        if window["learned"].is_object() {
            result(p, r, end, &learned(&window["learned"]), GREEN);
        } else if window["remark"].is_string() {
            remark(p, &mut r, end, &window);
        } else {
            result(p, r, end, tr("Чему научит", "Lessons"), GOLD);
        }
        let well = [r[0], r[1] + 9.0, r[2], r[3] - 9.0 - 36.0];
        p.frame("well", well);
        if rows.iter().all(|g| g["done"] == true) {
            p.center(tr("Пока учиться нечему", "No lessons available"), [r[0] + r[2] / 2.0, well[1] + 16.0], FAINT);
            return;
        }
        let acts = rows.iter().map(|g| if able(g) { Act::Learn(int(&g["n"])) } else { Act::Refused }).collect();
        let area = [well[0] + 2.0, well[1] + 2.0, well[2] - 4.0, ((well[3] - 4.0) / TALL).floor() * TALL];
        for (i, r, on) in self.rows(p, 0, area, &vec![TALL; rows.len()], acts) {
            let g = rows[i];
            let able = able(g);
            let end = r[0] + r[2] - 5.0;
            let start = if g["done"] == true {
                p.right(tr("Освоено", "Learned"), [end, r[1] + 9.0], GREEN)
            } else {
                p.icon("coin", [end - 7.0, r[1] + 9.0]);
                let color = if able { TEXT } else { FAINT };
                let gold_start = p.right(&money(int(&g["gold"])), [end - 9.0, r[1] + 9.0], color);
                let point = (end - 51.0).min(gold_start - 10.0);
                p.icon("point", [point, r[1] + 9.0]);
                p.right(&int(&g["points"]).to_string(), [point - 2.0, r[1] + 9.0], color)
            };
            let room = start - r[0] - 14.0;
            let name = p.fit(text(&g["name"]), room);
            p.text(
                &name,
                [r[0] + 8.0, r[1] + 3.0],
                if !able {
                    DIM
                } else if on {
                    BRIGHT
                } else {
                    GOLD
                },
            );
            let (now, next) = (grade(g, "now"), grade(g, "next"));
            let mut x = r[0] + 8.0;
            if !now.is_empty() {
                let now = p.fit(&now, if !next.is_empty() && next != now { room * 0.55 } else { room });
                p.text(&now, [x, r[1] + 13.0], DIM);
                x += p.width(&now) + 5.0;
            }
            if !next.is_empty() && next != now {
                if !now.is_empty() {
                    p.icon("arrow", [x, r[1] + 13.0]);
                    x += 10.0;
                }
                let next = p.fit(&next, room - (x - r[0] - 8.0));
                p.text(&next, [x, r[1] + 13.0], if able { GREEN } else { FAINT });
            }
        }
        if let Some(g) = rows.get(self.selected(0)) {
            let (line, color) = lesson_note(g);
            let mut lines: Vec<_> = p.wrap(&line, r[2]).into_iter().map(|l| (l, color)).collect();
            let about = text(&g["about"]);
            if !about.is_empty() && g["done"] != true {
                lines.extend(p.wrap(about, r[2]).into_iter().map(|l| (l, DIM)));
            }
            p.limit_lines(&mut lines, r[2], 30.);
            let mut y = well[1] + well[3] + 3.;
            for (line, color) in lines {
                p.center(&line, [r[0] + r[2] / 2., y], color);
                y += 10.;
            }
        }
    }
}

fn lesson_note(g: &Value) -> (String, u32) {
    if g["done"] == true {
        (text(&g["about"]).into(), TEXT)
    } else if g["locked"] == true {
        (text(&g["why"]).into(), GOLD)
    } else if able(g) {
        let gold = money(int(&g["gold"]));
        let points = int(&g["points"]);
        let unit = match (points % 100, points % 10) {
            (11..=14, _) => "очков",
            (_, 1) => "очко",
            (_, 2..=4) => "очка",
            _ => "очков",
        };
        let cost = if saga_protocol::locale::is_ru() {
            format!("Плата за урок — {gold} золота и {points} {unit} обучения.")
        } else {
            let noun = if points == 1 { "point" } else { "points" };
            format!("Cost: {gold} gold and {points} learning {noun}.")
        };
        (cost, TEXT)
    } else if text(&g["why"]).is_empty() {
        (tr("Сейчас учить не станет.", "No lessons right now.").into(), RED)
    } else {
        (text(&g["why"]).into(), RED)
    }
}

fn able(v: &Value) -> bool {
    v["can"].as_bool().unwrap_or_else(|| int(&v["have"]) >= int(&v["count"]).max(1))
}

/// Сколько из желаемого действительно можно купить или продать разом.
pub fn affordable(window: &Value, buy: bool, n: i64, stolen: bool, count: i64) -> i64 {
    let find = |k: &str| {
        list(&window[k]).iter().find(|g| int(&g["n"]) == n && (buy || (g["stolen"] == true) == stolen)).cloned().unwrap_or_default()
    };
    let most = if buy {
        let price = num(&find("sell")["price"]);
        if price > 0.0 { (num(&window["gold"]) / price).floor() as i64 } else { count }
    } else {
        let g = find("buy");
        int(&g["have"]) / int(&g["count"]).max(1)
    };
    count.min(most).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    #[test]
    fn lesson_costs_and_item_finishes_follow_the_selected_language() {
        use saga_protocol::locale::set_russian;

        let lesson = |n: i64| lesson_note(&json!({"can":true,"gold":1340,"points":n})).0;
        let make = json!({"name":"Точный баланс", "stat":"attack_speed", "amount":0.2});
        set_russian(false);
        assert_eq!(lesson(1), "Cost: 1,340 gold and 1 learning point.");
        assert_eq!(lesson(11), "Cost: 1,340 gold and 11 learning points.");
        assert_eq!(finish(&make).as_deref(), Some("Well balanced · +0.2 attack speed"));
        assert_eq!(receipt(&json!({"count":2,"paid":6,"buy":true}), "Arrow"), "Bought · Arrow ×2 for 6 gold");
        set_russian(true);
        assert_eq!(finish(&make).as_deref(), Some("Точный баланс · +0,2 к темпу удара"));
        for (n, word) in [(1, "очко"), (3, "очка"), (5, "очков"), (11, "очков"), (24, "очка")] {
            assert_eq!(lesson(n), format!("Плата за урок — 1 340 золота и {n} {word} обучения."));
        }
    }

    #[test]
    fn weapons_prefer_active_then_best_on_panel_then_best_in_bag() {
        let items = [
            (Some(0), 0., "Хлеб"),
            (Some(1), 2., "Кинжал"),
            (Some(8), 3., "Ржавый меч"),
            (Some(13), 4., "Топор"),
            (None, 6., "Железный меч"),
        ];
        assert_eq!(weapon(Some(1), items.into_iter()), Some("Кинжал"));
        assert_eq!(weapon(Some(0), items.into_iter()), Some("Ржавый меч"));
        assert_eq!(weapon(Some(3), items.into_iter()), Some("Ржавый меч"));
        assert_eq!(weapon(Some(3), items.into_iter().skip(3)), Some("Железный меч"));
        assert_eq!(weapon(None, items.into_iter().take(1)), None);
    }

    #[test]
    fn the_price_applies_to_the_shown_variant() {
        assert_eq!(
            finish(&json!({"name":"Лёгкая", "stat":"movement_speed","amount":0.04})).as_deref(),
            Some("Лёгкая · +4% к скорости бега")
        );
        assert_eq!(finish(&json!({"name":"Точная", "stat":"attack_speed","amount":0.15})).as_deref(), Some("Точная · +0,15 к темпу удара"));
        assert!(finish(&Value::Null).is_none());
    }

    #[test]
    fn completed_locked_and_unaffordable_are_different() {
        let lesson = json!({"skill":true, "name":"Владение мечом", "now":"1", "done":true, "can":false, "why":"Большему здесь не научат","about":"Два удара подряд."});
        assert_eq!(learned(&lesson), "Урок пройден · Владение мечом — Ученик");
        assert_eq!(lesson_note(&lesson), ("Два удара подряд.".into(), TEXT));
        let locked = json!({"locked":true, "can":false, "why":"Сначала к охотнику."});
        assert_eq!(lesson_note(&locked), ("Сначала к охотнику.".into(), GOLD));
        assert_eq!(lesson_note(&json!({"can":false,"why":"Не хватает золота"})).1, RED);
        assert_eq!(learned(&json!({"name":"Искра","now":""})), "Изучено · Искра");
        assert_eq!(grade(&json!({"now":"1"}), "now"), "1");
    }

    #[test]
    fn a_receipt_uses_the_number_of_items_and_the_total_paid() {
        let bought = json!({"count":16, "buy":true, "paid":6});
        assert_eq!(receipt(&bought, "Стрела"), "Куплено · Стрела ×16 за 6");
        let sold = json!({"count":2, "buy":false, "paid":2});
        assert_eq!(receipt(&sold, "Яйцо"), "Продано · Яйцо ×2 за 2");
    }

    #[test]
    fn five_at_once_never_asks_for_more_than_possible() {
        let w = json!({"gold": 25, "sell": [{"n": 3, "price": 10}, {"n": 4, "price": 0}], "buy": [{"n": 1, "have": 7, "count": 2, "price": 1}, {"n": 1, "have": 3, "count": 1, "price": 1, "stolen": true}]});
        assert_eq!(
            [
                affordable(&w, true, 3, false, 5),
                affordable(&w, true, 3, false, 1),
                affordable(&w, true, 4, false, 5),
                affordable(&w, false, 1, false, 5),
                affordable(&w, false, 1, true, 5),
            ],
            [2, 1, 5, 3, 3]
        );
    }
}

/// Сейчас и после: числом или словом, как прислал сервер.
fn value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(_) => int(v).to_string(),
        _ => String::new(),
    }
}
