//! Окна: разговор, торговля, обучение, герой. Сервер решает всё; окну уходит готовая запись,
//! обратно приходит только «нажал то-то», и каждое нажатие проверяется заново.
use crate::data::*;
use crate::hero::{mana_max, stat};
use crate::play::{Ctx, Engine, colored, distance, note};
use crate::state::{self, State};
use mod_api::serde_json::{Value, json};
use mod_api::*;
use saga_domain::character::workmanship::{Make, stock, variant};
use saga_ids::SpellId;
use saga_protocol::locale::{is_ru, tr};
use saga_protocol::{DiceAct, UiCommand};
use std::collections::{BTreeMap, BTreeSet};

/// Дальше этого от собеседника окно закрывается само.
const EARSHOT: f64 = 8.0;

#[derive(Clone, Copy)]
enum Deal {
    Buy { day: u64 },
    Sell { stolen: bool },
}

fn show_finish(row: &mut Value, make: Option<Make>) {
    if let Some(m) = make {
        row["make"] = json!({"name":saga_protocol::locale::finish(m.name), "stat":m.stat, "amount":m.amount});
    }
}

#[derive(Clone, Debug)]
pub enum Window {
    Talk {
        scene: String,
        node: String,
    },
    /// Привязываем покупку к партии, увиденной при открытии, даже на рассвете.
    Trade {
        id: String,
        day: u64,
    },
    Teach(String),
    Hero,
    Fine {
        area: String,
        due: f64,
        arrest: bool,
        offered: bool,
    },
    /// Костёр или котёл: где стоит, что жарить и какие рецепты варить.
    Cook {
        fire: [i32; 3],
        cauldron: bool,
        items: Vec<(String, String)>,
        recipes: Vec<String>,
    },
    /// Взлом замка отмычкой.
    Lockpick {
        area: String,
        pos: [i32; 3],
        level: u8,
        door: bool,
        step: usize,
    },
    /// Карманная кража.
    Pickpocket {
        npc: String,
        entity: u32,
    },
    /// Игра в кости.
    Dice {
        npc: String,
        bets: Vec<f64>,
        bet: f64,
        mine: [u8; 2],
        theirs: [u8; 2],
        phase: u8,
    },
    /// Книга или записка.
    Book {
        id: String,
        page: usize,
    },
    /// Физическая карта местности.
    Map,
}

fn round(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// Что за вопрос в ответе: по нему окно выбирает значок.
fn mark(a: &Answer) -> Option<&'static str> {
    fn find(steps: &[Step]) -> Option<&'static str> {
        steps.iter().find_map(|s| match s {
            Step::Trade(_) => Some("trade"),
            Step::Teach(_) => Some("teach"),
            Step::Quest(_) => Some("quest"),
            Step::Scene(_) => Some(""),
            Step::If { yes, no, .. } => find(yes).or_else(|| find(no)),
            _ => None,
        })
    }
    match find(&a.steps) {
        Some("") => None,
        None if a.to.is_empty() => Some("end"),
        found => found,
    }
}

impl Engine {
    /// Новое окно взамен прежнего; номер у каждого свой.
    pub fn open(&self, host: &mut dyn ServerHost, player: PlayerRef, window: Window) -> i32 {
        let id = self.window_id();
        self.live(player.uuid(), |l| l.window = Some((id, window)));
        if let Some((who, e)) = self.live(player.uuid(), |l| l.partner.clone()) {
            self.face_partner(host, player, &who, e);
        }
        id
    }

    pub fn window_now(&self, player: u128) -> Option<i32> {
        self.live(player, |l| l.window.as_ref().map(|w| w.0))
    }

    /// Отдаёт запись окна моду экрана, а если его нет — рисует обычным окном Майнкрафта.
    pub fn publish_window(&self, host: &mut dyn ServerHost, player: PlayerRef, mut v: Value) {
        // Лавка и урок продолжают встречу с тем же человеком. При обновлении
        // цены или ступени камера не должна возвращаться за спину героя.
        if matches!(v["kind"].as_str(), Some("trade" | "teach"))
            && let Some(npc) = self.live(player.uuid(), |l| l.partner.as_ref().map(|p| p.1.id()))
        {
            v["npc"] = npc.into();
        }
        if matches!(v["kind"].as_str(), Some("trade" | "teach"))
            && !v["receipt"].is_object()
            && !v["learned"].is_object()
            && let Some(text) = self.remark(host, player)
        {
            v["remark"] = text.into();
        }
        if !self.has_ui(host) && !player.show_dialog(host, &plain(&v, &self.lib())) {
            note(host, &format!("игра не приняла окно: {v}"));
        }
        state::show_window(host, player, v);
    }

    pub fn close(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let (was, who) = self.live(player.uuid(), |l| (l.window.take(), l.partner.take()));
        if let Some((_, Window::Dice { bet, mine, theirs, phase: 1, .. })) = &was {
            self.settle_abandoned_dice(host, player, *bet, *mine, *theirs);
        }
        if let Some((_, e)) = who {
            self.show_again(e);
        }
        if was.is_some() {
            state::show_window(host, player, Value::Null);
            if !self.has_ui(host) {
                player.clear_dialog(host);
            }
        }
    }

    /// Прерываем занятие, не останавливая бой. Не считаем это ни ответом
    /// в разговоре, ни отказом платить виру. Стражник спросит ещё раз.
    pub fn interrupt_window(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let me = player.uuid();
        let (opened, chest) = self.live(me, |l| {
            l.danger_until = self.now() + 30;
            l.chest = None;
            (l.window.is_some(), l.chest_id.is_some())
        });
        if opened {
            self.close(host, player);
        }
        if chest
            && self.plain_for(host, player)
            && let Some(menu) = player.container_menu(host)
        {
            // Единый путь Horizon возвращает вещи с курсора, опускает крышку,
            // вызывает player_container_close и закрывает окно на клиенте.
            menu.close_container(host);
        }
    }

    /// Собеседник ушёл, погиб или герой отошёл.
    pub fn out_of_earshot(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        let Some((_, who)) = self.live(player.uuid(), |l| l.partner.clone()) else { return false };
        if self.down(who) || who.is_alive(host) != Some(true) || who.level(host) != player.level(host) {
            return true;
        }
        match (who.position(host), player.entity().position(host)) {
            (Some(a), Some(b)) => distance(a, b) > EARSHOT,
            _ => true,
        }
    }

    // ---------- Разговор ----------

    pub fn scene(&self, host: &mut dyn ServerHost, ctx: &Ctx, id: &str) {
        if let Some(scene) = self.lib().scenes.get(id) {
            self.node(host, ctx, id, &scene.start);
        }
    }

    fn node(&self, host: &mut dyn ServerHost, ctx: &Ctx, id: &str, name: &str) {
        let lib = self.lib();
        let Some(scene) = lib.scenes.get(id) else { return };
        let Some(node) = scene.nodes.get(name) else { return };
        let me = ctx.player.uuid();
        let token = self.open(host, ctx.player, Window::Talk { scene: id.into(), node: name.into() });
        if !self.batch(host, ctx, &node.steps, None) {
            return self.close(host, ctx.player);
        }
        // Действия реплики могли открыть другое окно или закрыть разговор.
        if self.window_now(me) != Some(token) {
            return;
        }
        let mut text: Vec<String> = node.text.iter().map(|t| self.fill(host, ctx, t)).collect();
        if name == scene.start
            && let Some(line) = self.remark(host, ctx.player)
        {
            text.insert(0, line);
        }
        let mut answers = Vec::new();
        for (n, a) in node.answers.iter().enumerate() {
            if self.check(host, ctx.player, &a.conds) {
                answers.push(json!({ "n": n, "text": self.fill(host, ctx, &a.text), "mark": mark(a) }));
            }
        }
        if answers.is_empty() {
            answers.push(json!({ "n": -1, "text": lib.text("close"), "mark": "end" }));
        }
        let who = self.live(me, |l| l.partner.as_ref().map(|p| p.1.id()));
        let v = json!({
            "id": token, "kind": "talk", "title": node.speaker, "npc": who,
            "text": text, "answers": answers, "locked": scene.locked,
        });
        self.publish_window(host, ctx.player, v);
    }

    fn answer(&self, host: &mut dyn ServerHost, player: PlayerRef, token: i32, scene: &str, node: &str, n: i64) {
        let lib = self.lib();
        let answers = lib.scenes.get(scene).and_then(|s| s.nodes.get(node)).map(|n| n.answers.as_slice()).unwrap_or_default();
        if let Some(a) = usize::try_from(n).ok().and_then(|n| answers.get(n)) {
            if !self.check(host, player, &a.conds) {
                return;
            }
            let ctx = self.story_ctx(host, player);
            if !self.batch(host, &ctx, &a.steps, None) {
                return;
            }
            if self.window_now(player.uuid()) != Some(token) {
                return;
            }
            if !a.to.is_empty() {
                return self.node(host, &ctx, scene, &a.to);
            }
        } else if n != -1 {
            return;
        } else {
            // «Закрыть» есть только там, где ответить нечем.
            for a in answers {
                if self.check(host, player, &a.conds) {
                    return;
                }
            }
        }
        self.close(host, player);
    }

    // ---------- Торговля и обучение ----------

    /// Чьё это окно: названный персонаж или нынешний собеседник.
    fn partner(&self, host: &dyn ServerHost, player: PlayerRef, id: &str) -> Option<String> {
        let now = self.live(player.uuid(), |l| l.partner.clone());
        if id.is_empty() {
            return now.map(|p| p.0);
        }
        if now.is_none_or(|p| p.0 != id) {
            let who = self.resident(host, id)?;
            self.live(player.uuid(), |l| l.partner = Some((id.to_string(), who)));
        }
        Some(id.to_string())
    }

    pub fn trade(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
        self.shop(host, player, id, None);
    }

    fn skip_owned_map(&self, host: &mut dyn ServerHost, player: PlayerRef, bare: &str) -> bool {
        is_map_item(bare) && self.count_item(host, player, bare) > 0
    }

    fn shop(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, receipt: Option<(f64, Value)>) {
        let lib = self.lib();
        let Some(id) = self.partner(host, player, id) else { return };
        let Some(npc) = lib.npcs.get(&id) else { return };
        if self.refuses(host, player, npc) {
            return;
        }
        let s = state::load(host, player.uuid());
        let gold = s.gold;
        let clock = self.clock(host, player);
        let hot_ticks = self.hot_ticks();
        let pack = self.plain_for(host, player).then(|| self.pack(host, player)).flatten();
        let day = crate::hero::day_index(clock);
        let (mut sell, mut buy) = (Vec::new(), Vec::new());
        for (n, w) in npc.sell.iter().enumerate() {
            let bare = bare_item(&w.item);
            if self.skip_owned_map(host, player, bare) {
                continue;
            }
            if self.check(host, player, &w.conds) {
                let name = self.item_name(host, w);
                let price = crate::mastery::trade_price_for(&lib, &s, w.price, true, bare);
                let mut row = json!({ "n": n, "item": w.item, "name": name, "count": w.count, "price": price, "can": gold >= price });
                let make = if pack.is_some() && w.item == bare { stock(&id, day, bare) } else { None };
                show_finish(&mut row, make);
                if let Some((now, diff)) = self.compare_ware(host, player, bare, make) {
                    row["compare"] = json!({ "now": now, "diff": diff });
                }
                sell.push(row);
            }
        }
        for (n, w) in npc.buy.iter().enumerate() {
            if !self.keepsake(host, bare_item(&w.item)) && self.check(host, player, &w.conds) {
                let bare = bare_item(&w.item);
                let name = self.item_name(host, w);
                let price = crate::mastery::trade_price_for(&lib, &s, w.price, false, bare);
                // Обычная вещь оставляет свой номер. Для разных экземпляров
                // одного оружия строки различимы даже при одинаковом названии.
                for code in 0..=3u8 {
                    let make = variant(bare, code);
                    if code != 0 && (make.is_none() || pack.is_none() || w.item != bare) {
                        continue;
                    }
                    let (clean, hot) = match &pack {
                        Some(p) => {
                            (p.count_filtered(bare, false, code, clock, hot_ticks), p.count_filtered(bare, true, code, clock, hot_ticks))
                        }
                        None => (self.count_item(host, player, bare), 0),
                    };
                    let index = n + usize::from(code) * npc.buy.len();
                    if code == 0 || clean > 0 || (!npc.fence && hot > 0) {
                        let mut row = json!({ "n": index, "item": w.item, "name": name, "count": w.count, "have": clean, "price": price });
                        show_finish(&mut row, make);
                        if !npc.fence && hot > 0 {
                            row["hot"] = hot.into();
                        }
                        buy.push(row);
                    }
                    if npc.fence && hot > 0 {
                        let cut = crate::crime::fence_price(price);
                        let mut row = json!({
                            "n": index, "item": w.item, "name": format!("{name} ({})", tr("чужое","stolen")),
                            "count": w.count, "have": hot, "price": cut, "stolen": true,
                        });
                        show_finish(&mut row, make);
                        buy.push(row);
                    }
                }
            }
        }
        let token = self.open(host, player, Window::Trade { id, day });
        let mut v = json!({ "id": token, "kind": "trade", "title": npc.name, "gold": gold, "sell": sell, "buy": buy });
        if let Some((balance, receipt)) = receipt
            && gold == balance
        {
            v["receipt"] = receipt;
        }
        self.publish_window(host, player, v);
    }

    /// Сколько дадут за одну вещь: лучшая цена среди тех, кто сейчас согласен её купить.
    fn prices(&self, host: &mut dyn ServerHost, player: PlayerRef) -> BTreeMap<String, f64> {
        let mut best = BTreeMap::new();
        for w in self.lib().npcs.values().flat_map(|n| &n.buy) {
            let item = bare_item(&w.item);
            if !self.keepsake(host, item) && self.check(host, player, &w.conds) {
                let price = round(w.price / f64::from(w.count.max(1)));
                best.entry(item.to_string()).and_modify(|p: &mut f64| *p = p.max(price)).or_insert(price);
            }
        }
        best
    }

    fn item_name(&self, host: &dyn ServerHost, w: &Ware) -> String {
        if !w.name.is_empty() {
            return w.name.clone();
        }
        self.translate_item(host, bare_item(&w.item))
    }

    pub(crate) fn translate_item(&self, host: &dyn ServerHost, id: &str) -> String {
        let (space, path) = id.split_once(':').unwrap_or(("minecraft", id));
        // Чего сервер не знает, то назовёт сам экран: в записи останется имя вида `common:map`.
        ["item", "block"].iter().find_map(|kind| host.translate(&format!("{kind}.{space}.{path}"))).unwrap_or_else(|| id.to_string())
    }

    /// Сравнение оружия/брони из лавки с тем, что сейчас в руке или надето на герое (`compare: {now, diff}`).
    fn compare_ware(&self, host: &dyn ServerHost, player: PlayerRef, item_id: &str, make: Option<Make>) -> Option<(String, String)> {
        let key = Identifier::parse(item_id).ok().and_then(|id| host.item_key(&id))?;
        let stack = ItemStack::of(key);
        let stat_sum = |s: &ItemStack, slot: EquipmentSlot, attr: &str| -> f64 {
            host.item_stack_attribute_modifiers(s, slot)
                .unwrap_or_default()
                .into_iter()
                .filter(|m| m.attribute.to_string().trim_start_matches("minecraft:") == attr)
                .map(|m| m.modifier.amount)
                .sum()
        };
        let extra_armor = |id: &str| -> f64 {
            match id {
                "common:work_chest" | "common:robe_chest" | "common:robe_legs" => 1.0,
                "common:cloak_mire" => 3.0,
                _ => 0.0,
            }
        };
        let fmt_delta = |delta: f64, unit: &str| -> String {
            let d = (delta * 10.0).round() / 10.0;
            if d.abs() < 0.05 {
                format!("{} ({unit})", tr("без изменений", "no change"))
            } else {
                let sign = if d > 0.0 { "+" } else { "−" };
                let num = d.abs().to_string();
                let num = if is_ru() { num.replace('.', ",") } else { num };
                format!("{sign}{num} {unit}")
            }
        };
        let living = host.living(player.entity())?;
        // 1. Оружие ближнего боя
        let bonus = |stat| make.filter(|m| m.stat == stat).map_or(0., |m| m.amount);
        let ware_dmg = stat_sum(&stack, EquipmentSlot::MainHand, "attack_damage") + bonus("attack_damage");
        if ware_dmg > 0.0 || crate::gear::is_melee_weapon(item_id) {
            let cur = living.hand_item(host, Hand::Main);
            let cur_id = cur.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
            if cur_id == item_id && make.is_none() && variant(item_id, 1).is_none() {
                return None;
            }
            let cur_dmg = cur.as_ref().map_or(0.0, |s| stat_sum(s, EquipmentSlot::MainHand, "attack_damage"));
            let cur_weapon = !cur_id.is_empty() && (cur_dmg > 0.0 || crate::gear::is_melee_weapon(&cur_id));
            let now = if cur_weapon { self.translate_item(host, &cur_id) } else { tr("Без оружия", "Unarmed").to_string() };
            return Some((now, fmt_delta(ware_dmg - cur_dmg, tr("к урону", "damage"))));
        }
        // 2. Доспех / одежда
        let eq_slot = crate::bag::part(host, &stack, "minecraft:equippable").and_then(|e| match e.get("slot") {
            Some(Tag::String(s)) => s.to_string().ok(),
            _ => None,
        });
        let slot = match eq_slot.as_deref() {
            Some("head") => Some(EquipmentSlot::Head),
            Some("chest") => Some(EquipmentSlot::Chest),
            Some("legs") => Some(EquipmentSlot::Legs),
            Some("feet") => Some(EquipmentSlot::Feet),
            _ if item_id.ends_with("_chest") || item_id == "common:cloak_mire" => Some(EquipmentSlot::Chest),
            _ if item_id.ends_with("_legs") => Some(EquipmentSlot::Legs),
            _ if item_id.ends_with("_boots") => Some(EquipmentSlot::Feet),
            _ => None,
        }?;
        let ware_armor = stat_sum(&stack, slot, "armor") + extra_armor(item_id) + bonus("armor");
        if ware_armor <= 0.0 {
            return None;
        }
        let cur_stack = living.equipment(host, slot);
        let cur_id = cur_stack.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
        if cur_id == item_id && make.is_none() && variant(item_id, 1).is_none() {
            return None;
        }
        let cur_armor = cur_stack.as_ref().map_or(0.0, |s| stat_sum(s, slot, "armor") + extra_armor(&cur_id));
        let now = if cur_id.is_empty() {
            tr("Ничего не надето", "Nothing equipped").to_string()
        } else {
            self.translate_item(host, &cur_id)
        };
        Some((now, fmt_delta(ware_armor - cur_armor, tr("к защите", "armour"))))
    }

    fn deal(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, deal: Deal, row: usize, count: u32) -> Option<(f64, Value)> {
        let lib = self.lib();
        let npc = lib.npcs.get(id)?;
        let me = player.uuid();
        let plain = self.plain_for(host, player);
        let (w, make, sells, stolen) = match deal {
            Deal::Buy { day } => {
                let w = npc.sell.get(row)?;
                let make = if plain { stock(id, day, &w.item) } else { None };
                (w, make, true, false)
            }
            Deal::Sell { stolen } => {
                let index = row.checked_rem(npc.buy.len())?;
                let w = npc.buy.get(index)?;
                let code = u8::try_from(row / npc.buy.len()).ok()?;
                let make = variant(&w.item, code);
                if code > 0 && (!plain || make.is_none()) {
                    return None;
                }
                (w, make, false, stolen)
            }
        };
        if !self.check(host, player, &w.conds) || (stolen && (sells || !npc.fence)) {
            return None;
        }
        let bare = bare_item(&w.item);
        if sells && self.skip_owned_map(host, player, bare) {
            let _ = player
                .action_bar(host, colored(tr("Эта карта уже есть у тебя в сумке", "You already have this map in your bag"), "#edcb90"));
            return None;
        }
        let count = if sells && is_map_item(bare) { 1 } else { count };
        let amount = w.count.checked_mul(count)?;
        let cur_state = state::load(host, me);
        let eff = crate::mastery::trade_price_for(&lib, &cur_state, w.price, sells, bare);
        let unit_price = if stolen { crate::crime::fence_price(eff) } else { eff };
        let pay = unit_price * f64::from(count);
        if !pay.is_finite() || amount == 0 {
            return None;
        }
        let balance = crate::sound::balance(host, player, sells, pay)?;
        let ctx = self.story_ctx(host, player);
        let refuse = |host: &mut dyn ServerHost, why: &str| {
            let _ = player.action_bar(host, colored(lib.text(why), "#d04040"));
            None
        };
        if !w.item.contains('[') && self.plain_for(host, player) {
            let mut pack = self.pack(host, player)?;
            let mut s = state::restore(host, player)?;
            if sells {
                if s.gold < pay {
                    return refuse(host, "no_gold");
                }
                let c = self.goods(host, player, &w.item, amount)?;
                pack.stow(crate::workmanship::finish(host, c, make)?);
                s.gold -= pay;
            } else {
                let clock = self.clock(host, player);
                let hot_ticks = self.hot_ticks();
                if self.keepsake(host, &w.item)
                    || pack.remove_filtered(&w.item, amount, stolen, make.map_or(0, |m| m.id), clock, hot_ticks) != amount
                {
                    return refuse(host, "no_item");
                }
                s.gold += pay;
            }
            if !s.gold.is_finite() {
                return None;
            }
            if host
                .transaction(|host, _| {
                    self.keep(host, player, pack)?;
                    state::save(host, me, s)
                })
                .is_err()
            {
                note(host, "сделка отменена, товар и золото остались у прежних хозяев");
                return None;
            }
            self.tidy(host, player);
        } else if sells {
            let paid = state::change(host, me, |s| {
                let enough = s.gold >= pay;
                if enough {
                    s.gold -= pay;
                }
                enough
            });
            if !paid {
                return refuse(host, "no_gold");
            }
            if !self.give(host, &ctx, &w.item, amount) {
                state::change(host, me, |s| s.gold += pay);
                note(host, &format!("не вышло выдать товар {}", w.item));
                return None;
            }
        } else {
            if self.keepsake(host, bare_item(&w.item)) {
                return None;
            }
            if self.count_item(host, player, bare_item(&w.item)) < amount {
                return refuse(host, "no_item");
            }
            let taken = self.take(host, &ctx, &w.item, Some(amount));
            if taken < amount {
                // С нужными свойствами нашлось меньше, чем с таким именем: взятое возвращаем.
                if taken > 0 {
                    self.give(host, &ctx, &w.item, taken);
                }
                return refuse(host, "no_item");
            }
            state::change(host, me, |s| s.gold += pay);
        }
        crate::sound::deal(host, player, sells, Some(balance));
        self.practice(host, player, "barter", (pay / 40.0).clamp(0.15, 0.9));
        Some((balance, json!({"item": w.item, "name": self.item_name(host, w), "count": amount, "buy": sells, "paid": pay})))
    }

    pub fn teach(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
        self.school(host, player, id, None);
    }

    fn school(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, learned: Option<Value>) {
        let lib = self.lib();
        let Some(id) = self.partner(host, player, id) else { return };
        let Some(npc) = lib.npcs.get(&id) else { return };
        if self.refuses(host, player, npc) {
            return;
        }
        let s = state::load(host, player.uuid());
        let rows = lessons(&lib, &s, &npc.teach, |l| self.check(host, player, &l.conds));
        let token = self.open(host, player, Window::Teach(id));
        let mut v = json!({ "id": token, "kind": "teach", "title": npc.name, "gold": s.gold, "points": s.points, "rows": rows });
        if let Some(result) = learned {
            v["learned"] = result;
        }
        self.publish_window(host, player, v);
    }

    fn learn(&self, host: &mut dyn ServerHost, player: PlayerRef, npc: &Npc, n: usize) -> Option<Value> {
        let lib = self.lib();
        let l = npc.teach.get(n)?;
        if !self.check(host, player, &l.conds) {
            return None;
        }
        let mut s = state::restore(host, player)?;
        if let Some(why) = refusal(&lib, &s, l) {
            let _ = player.action_bar(host, colored(lib.text(why), "#d04040"));
            return None;
        }
        s.points -= l.points;
        s.gold -= l.gold;
        let next = lesson_value(&lib, &s, l).1;
        match &l.what {
            Subject::Stat(id) => drop(s.stats.insert(id.clone(), next)),
            Subject::Mastery(id) => drop(s.mastery.insert(id.clone(), next)),
            Subject::Spell(id) => s.learn(id),
        }
        crate::mastery::unlock_from_lesson(&mut s, &l.what, next);
        let [name, now, _] = lesson_names(&lib, &s, l);
        if state::save(host, player.uuid(), s).is_err() {
            note(host, "не удалось записать урок, плата не взята");
            return None;
        }
        let line = match &l.what {
            Subject::Spell(_) => lib.text("learned").replace("{}", &name),
            _ => lib.text("stat_up").replacen("{}", &name, 1).replacen("{}", &now, 1),
        };
        let _ = player.action_bar(host, colored(&line, "#e8c872"));
        player.play_sound(host, "common:ui.level_up", SoundSource::Players, 0.5, 1.0);
        self.temper(host, player);
        // Новый список уроков может уже не содержать пройденную ступень.
        Some(json!({"name": name, "now": now, "skill": skill(&lib, l)}))
    }

    // ---------- Герой ----------

    pub fn hero(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let s = state::load(host, player.uuid());
        let (_, goal) = self.aim(host, player, &s);
        self.hero_sheet(host, player, &s, &goal, None);
    }

    /// Пока открыта сумка, может кончиться хлеб или наступить рассвет.
    /// При смене цели обновляем открытый журнал, сохраняя номер окна:
    /// нажатие Esc в тот же такт по-прежнему относится к этой сумке.
    pub(super) fn hero_sheet(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State, goal: &str, opened: Option<i32>) {
        let lib = self.lib();
        let Some(story) = &lib.story else { return };
        let quests = Value::Array(self.journal(host, player, s));
        let notes = json!(s.notes.iter().rev().map(|note| crate::locale::saved(note)).collect::<Vec<_>>());
        let heard = json!(self.heard_leads(host, player, s, 3));
        if let Some(id) = opened {
            let Ok(Some(v)) = state::WINDOW.get_existing(host, player.uuid()) else { return };
            if v["id"] != id
                || v["kind"] != "hero"
                || (v["goal"] == goal && v["quests"] == quests && v["notes"] == notes && v["heard"] == heard)
            {
                return;
            }
        }
        let token = opened.unwrap_or_else(|| self.open(host, player, Window::Hero));
        let v = self.build_hero_window(host, player, &lib, story, s, goal, token, quests, notes, heard);
        self.publish_window(host, player, v);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_hero_window(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        lib: &Library,
        story: &Story,
        s: &State,
        goal: &str,
        token: i32,
        quests: Value,
        notes: Value,
        heard: Value,
    ) -> Value {
        let wound = self.wound(host, player, s);
        let row = |skill: bool| -> Vec<Value> {
            lib.stats
                .iter()
                .filter(|(id, x)| x.skill == skill && (!skill || !crate::mastery::is_merged_legacy_skill(id)))
                .map(|(id, x)| {
                    let base = stat(lib, s, id);
                    let value = if skill { base } else { base * (1.0 - wound) };
                    json!({ "name": x.name, "about": x.about, "value": round(value), "base": round(base), "max": x.max })
                })
                .collect()
        };
        let (mut schools, mut spells) = (Vec::new(), Vec::new());
        if story.magic {
            let known: BTreeSet<&String> = s.spells.iter().filter_map(|id| Some(&lib.spells.get(id)?.school)).collect();
            for (id, x) in lib.schools.iter().filter(|(id, _)| known.contains(id) || s.mastery(id) > 0.0) {
                let value = s.mastery(id);
                let practice = (lib.rules.practice > 0. && lib.rules.practice_cap > 0. && value < lib.rules.mastery_max)
                    .then(|| value.fract() / lib.rules.practice_cap);
                schools
                    .push(json!({ "name": x.name, "color": x.color, "rank": lib.rank(value), "value": round(value), "practice":practice }));
            }
            for id in &s.spells {
                let Some(sp) = lib.spells.get(id) else { continue };
                let school = lib.schools.get(&sp.school);
                spells.push(json!({
                    "id": id, "name": sp.name, "about": sp.about, "school": school.map_or("", |x| &x.name),
                    "color": school.map_or("#ffffff", |x| &x.color), "mana": sp.mana, "chosen": *id == s.chosen,
                    "quick": *id == s.quick_spell, "can_quick": sp.hold.is_none(),
                }));
            }
        }
        json!({
            "id": token, "kind": "hero", "title": story.title, "goal": goal,
            "level": s.level, "xp": s.xp.floor(), "xp_next": lib.rules.xp_next(s.level), "points": s.points, "gold": s.gold,
            "wound": round(wound), "mana": s.mana.floor(), "mana_max": mana_max(lib, s, wound),
            "stats": row(false), "skills": row(true), "masteries": crate::mastery::sheet_rows(lib, s), "schools": schools, "spells": spells,
            "quick": s.quick_spell,
            "quests": quests,
            "notes": notes,
            "heard": heard,
            "prices": self.prices(host, player), "two_handed": lib.rules.two_handed,
        })
    }

    // ---------- Нажатия ----------

    /// Что игрок сделал в окне или клавишей. Верить здесь нельзя ничему.
    pub fn ui(&self, host: &mut dyn ServerHost, player: PlayerRef, text: &str) {
        if text.len() > 1024 {
            return;
        }
        let Ok(cmd) = UiCommand::from_json_str(text) else { return };
        let me = player.uuid();
        let lib = self.lib();
        if lib.story.is_none()
            || self.live(me, |l| l.unreadable)
            || player.entity().is_alive(host) != Some(true)
            || player.is_spectator(host) != Some(false)
        {
            return;
        }
        // Сумку могли закрыть во время замаха. Старый щелчок не ест,
        // не бросает вещь и не открывает окно поверх следующего разговора.
        // Команды из прежних историй без номера остаются допустимыми.
        if matches!(cmd, UiCommand::Item { .. } | UiCommand::Spell { .. } | UiCommand::Hero { .. } | UiCommand::Close { .. })
            && let Some(id) = cmd.window_id()
            && !self.live(me, |l| {
                l.window.as_ref().is_some_and(|(token, window)| {
                    id == i64::from(*token)
                        && (matches!(cmd, UiCommand::Hero { .. } | UiCommand::Close { .. }) || matches!(window, Window::Hero))
                })
            })
        {
            return;
        }
        match cmd {
            UiCommand::NewGame => {
                self.new_game(host, player);
                return;
            }
            UiCommand::Stand => return self.get_out_of_bed(host, player),
            UiCommand::Item { .. } => {
                let v = cmd.to_value();
                self.item(host, player, &v);
                return self.tidy(host, player);
            }
            // Пока сервер выполняет команду игрока, его открытое меню модам не видно: перекладываем в конце такта.
            UiCommand::Chest { .. } => {
                let v = cmd.to_value();
                return self.live(me, |l| {
                    if l.chest.is_none() && l.chest_id.is_some() {
                        l.chest = Some(v);
                    }
                });
            }
            UiCommand::Spell { .. } => {
                let v = cmd.to_value();
                return self.spell(host, player, &v);
            }
            UiCommand::Cast => {
                let hand = self.focus(host, player);
                return self.cast(host, player, &hand);
            }
            UiCommand::QuickCast { fwd, strafe } => return self.quick_cast(host, player, [fwd, strafe]),
            UiCommand::Next => return state::change(host, me, |s| s.cycle(1)),
            UiCommand::Back => return state::change(host, me, |s| s.cycle(-1)),
            UiCommand::Hero { .. } => {
                // Из запертого разговора в дневник не сбежать.
                if !self.locked(me) {
                    if let Some((_, e)) = self.live(me, |l| l.partner.take()) {
                        self.show_again(e);
                    }
                    self.hero(host, player);
                }
                return;
            }
            UiCommand::Close { .. } => {
                if !self.locked(me) {
                    self.close(host, player);
                }
                return;
            }
            UiCommand::Choose { spell } => {
                let spell = spell.into_inner();
                state::change(host, me, |s| {
                    if s.spells.contains(&spell) {
                        s.chosen = spell;
                    }
                });
                if matches!(self.live(me, |l| l.window.clone()), Some((_, Window::Hero))) {
                    self.hero(host, player);
                }
                return;
            }
            cmd => {
                // Дальше — кнопки окна. Окно могло смениться, пока нажатие летело.
                let Some((token, window)) = self.live(me, |l| l.window.clone()) else { return };
                if cmd.window_id() != Some(i64::from(token)) {
                    return;
                }
                if self.out_of_earshot(host, player) {
                    return self.close(host, player);
                }
                let valid_count = |count: Option<u32>| match count {
                    None => Some(1),
                    Some(n @ 1..=64) => Some(n),
                    Some(_) => None,
                };
                match (cmd, window) {
                    (UiCommand::Track { quest, .. }, Window::Hero) => {
                        let id = quest.as_str();
                        let Some(q) = lib.quests.get(id) else { return };
                        let selected = state::change(host, me, |s| {
                            if s.quests.get(id).is_none_or(|p| p.step >= q.steps.len()) {
                                return false;
                            }
                            s.tracked = id.into();
                            true
                        });
                        if selected {
                            self.hero(host, player);
                        }
                    }
                    (UiCommand::Pick { dir, .. }, Window::Lockpick { area, pos, level, door, step }) => {
                        self.lockpick_turn(host, player, area, pos, level, door, step, dir);
                    }
                    (cmd @ UiCommand::Dice { .. }, Window::Dice { .. }) => {
                        let v = cmd.to_value();
                        self.dice_action(host, player, &v);
                    }
                    (UiCommand::Book { delta, .. }, Window::Book { .. }) => {
                        self.turn_book(host, player, delta);
                    }
                    (UiCommand::Answer { n, .. }, Window::Talk { scene, node }) if n >= -2 => {
                        self.answer(host, player, token, &scene, &node, n);
                    }
                    (UiCommand::Answer { n, .. }, Window::Fine { area, due, arrest, offered }) if n >= -2 => {
                        self.settle_fine(host, player, &area, due, arrest, offered, n);
                    }
                    (UiCommand::Answer { n, .. } | UiCommand::Cook { n, .. }, Window::Cook { fire, cauldron, items, recipes })
                        if n >= -2 =>
                    {
                        self.put_on_fire(host, player, fire, cauldron, &items, &recipes, n);
                    }
                    (UiCommand::Steal { n, .. }, Window::Pickpocket { npc, entity }) => {
                        if let Ok(row) = usize::try_from(n) {
                            self.steal_pocket(host, player, &npc, entity, row);
                        }
                    }
                    (UiCommand::Buy { n, count, .. }, Window::Trade { id, day }) => {
                        let (Some(npc), Ok(row), Some(count)) = (lib.npcs.get(&id), usize::try_from(n), valid_count(count)) else {
                            return;
                        };
                        if self.refuses(host, player, npc) {
                            return;
                        }
                        let receipt = self.deal(host, player, &id, Deal::Buy { day }, row, count);
                        self.shop(host, player, &id, receipt);
                    }
                    (UiCommand::Sell { n, count, stolen, .. }, Window::Trade { id, .. }) => {
                        let (Some(npc), Ok(row), Some(count)) = (lib.npcs.get(&id), usize::try_from(n), valid_count(count)) else {
                            return;
                        };
                        if self.refuses(host, player, npc) {
                            return;
                        }
                        let receipt = self.deal(host, player, &id, Deal::Sell { stolen }, row, count);
                        self.shop(host, player, &id, receipt);
                    }
                    (UiCommand::SellStolen { n, count, .. }, Window::Trade { id, .. }) => {
                        let (Some(npc), Ok(row), Some(count)) = (lib.npcs.get(&id), usize::try_from(n), valid_count(count)) else {
                            return;
                        };
                        if self.refuses(host, player, npc) {
                            return;
                        }
                        let receipt = self.deal(host, player, &id, Deal::Sell { stolen: true }, row, count);
                        self.shop(host, player, &id, receipt);
                    }
                    (UiCommand::Learn { n, count, .. }, Window::Teach(id)) => {
                        let (Some(npc), Ok(row), Some(_)) = (lib.npcs.get(&id), usize::try_from(n), valid_count(count)) else {
                            return;
                        };
                        if self.refuses(host, player, npc) {
                            return;
                        }
                        let learned = self.learn(host, player, npc, row);
                        self.school(host, player, &id, learned);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn locked(&self, player: u128) -> bool {
        let scene = match self.live(player, |l| l.window.clone()) {
            Some((_, Window::Fine { arrest, .. })) => return arrest,
            Some((_, Window::Talk { scene, .. })) => scene,
            _ => return false,
        };
        self.lib().scenes.get(&scene).is_some_and(|s| s.locked)
    }
}

/// Имя вещи без составных частей в скобках.
pub(crate) fn bare_item(item: &str) -> &str {
    item.split_once('[').map_or(item, |p| p.0)
}

/// Предмет-карта, которую нельзя купить повторно, если она уже есть у героя.
/// Не затрагивает `common:maple_leaf` и прочие похожие по префиксу предметы.
pub fn is_map_item(id: &str) -> bool {
    id == "common:map" || id.starts_with("common:map_")
}

fn skill(lib: &Library, lesson: &Lesson) -> bool {
    matches!(&lesson.what, Subject::Stat(id) if lib.stats.get(id).is_some_and(|x| x.skill))
}

/// Для недоступного предмета показываем только ближайшее требование, если автор его указал.
/// Номера остаются номерами строк учителя: проверка покупки всегда идёт по исходному списку.
fn lessons(lib: &Library, s: &State, all: &[Lesson], mut check: impl FnMut(&Lesson) -> bool) -> Vec<Value> {
    let offered: Vec<_> = all.iter().map(&mut check).collect();
    let mut shown: Vec<_> = all.iter().zip(&offered).filter_map(|(l, &ok)| ok.then_some(&l.what)).collect();
    let mut rows = Vec::new();
    for (n, l) in all.iter().enumerate() {
        let why = refusal(lib, s, l);
        let done = matches!(why, Some("teach_known" | "teach_max"));
        let locked = !offered[n];
        if locked {
            if l.requires.is_empty() || done || shown.contains(&&l.what) {
                continue;
            }
            shown.push(&l.what);
        }
        let [name, now, next] = lesson_names(lib, s, l);
        let about = match &l.what {
            Subject::Stat(id) => lib.stats.get(id).map(|x| &x.about),
            Subject::Spell(id) => lib.spells.get(id).map(|x| &x.about),
            Subject::Mastery(_) => None,
        };
        let hint = if let Subject::Spell(id) = &l.what
            && why == Some("too_hard")
            && let Some(sp) = lib.spells.get(id)
        {
            if is_ru() {
                format!("Нужна ступень «{}»", lib.rank(sp.master as f64))
            } else {
                format!("Requires {}", lib.rank(sp.master as f64))
            }
        } else {
            String::new()
        };
        rows.push(json!({
            "n": n, "name": name, "now": now, "next": if locked { "" } else { &next },
            "points": l.points, "gold": l.gold, "skill": skill(lib, l), "about": about, "done": done, "locked": locked,
            "can": !locked && why.is_none(), "why": if locked { &l.requires } else if !hint.is_empty(){&hint}else { why.map_or("", |w| lib.text(w)) },
        }));
    }
    rows
}

/// Сейчас и после урока.
fn lesson_value(lib: &Library, s: &State, l: &Lesson) -> (f64, f64) {
    let (now, top) = match &l.what {
        Subject::Stat(id) => (stat(lib, s, id), lib.stats.get(id).map_or(0.0, |x| x.max)),
        Subject::Mastery(id) => (s.mastery(id), lib.rules.mastery_max),
        Subject::Spell(id) => (f64::from(u8::from(s.spells.contains(id))), 1.0),
    };
    let next = if lib.rules.practice > 0. && matches!(l.what, Subject::Mastery(_)) { now.floor() + 1. } else { now + l.by };
    (now, next.min(l.max).min(top).max(now))
}

fn lesson_names(lib: &Library, s: &State, l: &Lesson) -> [String; 3] {
    let (now, next) = lesson_value(lib, s, l);
    match &l.what {
        Subject::Stat(id) => [lib.stats.get(id).map_or(String::new(), |x| x.name.clone()), round(now).to_string(), round(next).to_string()],
        Subject::Mastery(id) => [lib.schools.get(id).map_or(String::new(), |x| x.name.clone()), lib.rank(now), lib.rank(next)],
        Subject::Spell(id) => [lib.spells.get(id).map_or(String::new(), |x| x.name.clone()), String::new(), String::new()],
    }
}

/// Почему не научат. None — можно.
fn refusal(lib: &Library, s: &State, l: &Lesson) -> Option<&'static str> {
    let (now, next) = lesson_value(lib, s, l);
    if next <= now {
        Some(if matches!(l.what, Subject::Spell(_)) { "teach_known" } else { "teach_max" })
    } else if let Subject::Spell(id) = &l.what
        && lib.spells.get(id).is_some_and(|sp| {
            // Учитель может дать чары для упражнения перед следующей ступенью.
            sp.master > 0
                && s.mastery(&sp.school) < sp.master as f64
                && !l.conds.iter().any(|c| c.name.strip_prefix("mastery.") == Some(&sp.school))
        })
    {
        Some("too_hard")
    } else if s.points < l.points {
        Some("no_points")
    } else if s.gold < l.gold {
        Some("no_gold")
    } else {
        None
    }
}

fn string(text: &str) -> Tag {
    Tag::String(text.into())
}

/// Запасной вид: обычное окно Майнкрафта с текстом и кнопками из той же записи.
fn plain(v: &Value, lib: &Library) -> Compound {
    let id = v["id"].as_i64();
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let mut text: Vec<String> = Vec::new();
    let mut buttons: Vec<(String, Value)> = Vec::new();
    match v["kind"].as_str().unwrap_or_default() {
        "talk" => {
            text.extend(list("text").iter().map(s));
            buttons.extend(
                list("answers").iter().map(|a| (s(&a["text"]), UiCommand::Answer { id, n: a["n"].as_i64().unwrap_or(0) }.to_value())),
            );
        }
        "trade" => {
            text.push(format!("{}: {}", lib.text("purse"), v["gold"]));
            for w in list("sell") {
                let label = format!("{} ×{} — {}", s(&w["name"]), w["count"], w["price"]);
                buttons.push((
                    lib.text("buy").replace("{}", &label),
                    UiCommand::Buy { id, n: w["n"].as_i64().unwrap_or(0), count: None }.to_value(),
                ));
            }
            for w in list("buy") {
                let label = format!("{} ({}) — {}", s(&w["name"]), w["have"], w["price"]);
                buttons.push((
                    lib.text("sell").replace("{}", &label),
                    UiCommand::Sell { id, n: w["n"].as_i64().unwrap_or(0), count: None, stolen: false }.to_value(),
                ));
            }
        }
        "lockpick" => {
            text.push(format!(
                "{}: {} {} {}   ·   {}: {}",
                tr("Штифты", "Pins"),
                v["step"],
                tr("из", "of"),
                v["total"],
                tr("Отмычек", "Lockpicks"),
                v["picks"]
            ));
            buttons.push((tr("Повернуть влево", "Turn left").into(), UiCommand::Pick { id, dir: 0 }.to_value()));
            buttons.push((tr("Повернуть вправо", "Turn right").into(), UiCommand::Pick { id, dir: 1 }.to_value()));
        }
        "pickpocket" => {
            for r in list("rows") {
                if r["can"] == true {
                    buttons.push((
                        format!("{} ({})", s(&r["name"]), s(&r["risk"])),
                        UiCommand::Steal { id, n: r["n"].as_i64().unwrap_or(0) }.to_value(),
                    ));
                } else {
                    text.push(format!("{} — {}", s(&r["name"]), s(&r["risk"])));
                }
            }
        }
        "dice" => {
            text.push(format!("{}: {}   {}: {}", tr("Кошелёк", "Purse"), v["gold"], tr("Ставка", "Bet"), v["bet"]));
            if v["phase"] == 0 {
                for (i, b) in list("bets").iter().enumerate() {
                    buttons.push((
                        format!("{} {b} {}", tr("Поставить", "Bet"), tr("з.", "gold")),
                        UiCommand::Dice { id, act: DiceAct::Bet, n: Some(i as u64) }.to_value(),
                    ));
                }
            } else if v["phase"] == 1 {
                text.push(format!("{}: {}   {}: {}", tr("Твои", "Yours"), v["mine"], tr("Соперник", "Opponent"), v["theirs"]));
                buttons.push((
                    tr("Перебросить первую", "Reroll the first die").into(),
                    UiCommand::Dice { id, act: DiceAct::Reroll, n: Some(0) }.to_value(),
                ));
                buttons.push((
                    tr("Перебросить вторую", "Reroll the second die").into(),
                    UiCommand::Dice { id, act: DiceAct::Reroll, n: Some(1) }.to_value(),
                ));
                buttons.push((tr("Оставить", "Keep both").into(), UiCommand::Dice { id, act: DiceAct::Keep, n: None }.to_value()));
            } else {
                text.push(format!("{}: {}   {}: {}", tr("Твои", "Yours"), v["mine"], tr("Соперник", "Opponent"), v["theirs"]));
                text.push(s(&v["outcome"]));
                buttons.push((tr("Сыграть ещё", "Play again").into(), UiCommand::Dice { id, act: DiceAct::Again, n: None }.to_value()));
            }
        }
        "book" => {
            if !s(&v["author"]).is_empty() {
                text.push(s(&v["author"]));
            }
            text.push(s(&v["text"]));
            if v["page"].as_u64().unwrap_or(0) > 0 {
                buttons.push((tr("Назад", "Back").into(), UiCommand::Book { id, delta: -1 }.to_value()));
            }
            if v["page"].as_u64().unwrap_or(0) + 1 < v["pages"].as_u64().unwrap_or(1) {
                buttons.push((tr("Дальше", "Next").into(), UiCommand::Book { id, delta: 1 }.to_value()));
            }
        }
        "teach" => {
            text.push(format!("{}: {}   {}: {}", lib.text("points"), v["points"], lib.text("purse"), v["gold"]));
            if let Some(result) = v.get("learned") {
                let name = s(&result["name"]);
                let now = s(&result["now"]);
                text.push(if now.is_empty() { lib.text("learned").replace("{}", &name) } else { format!("{name} — {now}") });
            }
            for r in list("rows") {
                if r["locked"] == true || r["done"] == true {
                    let why = if r["done"] == true { lib.text("teach_known").to_string() } else { s(&r["why"]) };
                    text.push(format!("{} — {why}", s(&r["name"])));
                    continue;
                }
                let steps = if s(&r["now"]).is_empty() { String::new() } else { format!(": {} → {}", s(&r["now"]), s(&r["next"])) };
                let why = if s(&r["why"]).is_empty() { String::new() } else { format!(" [{}]", s(&r["why"])) };
                buttons.push((
                    format!("{}{steps} ({} / {}){why}", s(&r["name"]), r["points"], r["gold"]),
                    UiCommand::Learn { id, n: r["n"].as_i64().unwrap_or(0), count: None }.to_value(),
                ));
            }
        }
        _ => {
            text.push(format!(
                "{} {} ({}/{})   {}: {}   {}: {}",
                lib.text("level"),
                v["level"],
                v["xp"],
                v["xp_next"],
                lib.text("points"),
                v["points"],
                lib.text("purse"),
                v["gold"]
            ));
            if !s(&v["goal"]).is_empty() {
                text.push(format!("{}: {}", lib.text("goal"), s(&v["goal"])));
            }
            let rows = |k: &str| {
                list(k)
                    .iter()
                    .map(|x| format!("{} — {}", s(&x["name"]), if x["rank"].is_string() { s(&x["rank"]) } else { x["value"].to_string() }))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            text.extend(["stats", "skills", "schools"].map(rows).into_iter().filter(|t| !t.is_empty()));
            text.extend(list("notes").iter().take(8).map(s));
            for sp in list("spells") {
                let mark = if sp["chosen"] == true { "» " } else { "" };
                buttons.push((
                    format!("{mark}{} ({})", s(&sp["name"]), sp["mana"]),
                    UiCommand::Choose { spell: SpellId::new(s(&sp["id"])) }.to_value(),
                ));
            }
        }
    }
    let talk = v["kind"] == "talk";
    if !talk {
        buttons.push((lib.text("close").to_string(), UiCommand::Close { id: None }.to_value()));
    }
    let columns = if !talk && buttons.len() > 5 { 2 } else { 1 };
    let map = |entries: Vec<(&str, Tag)>| Tag::compound(entries);
    let body = text
        .iter()
        .map(|t| map(vec![("type", string("minecraft:plain_message")), ("contents", string(t)), ("width", Tag::Int(300))]))
        .collect();
    let actions = buttons
        .into_iter()
        .map(|(label, press)| {
            let payload = map(vec![("ui", string(&press.to_string()))]);
            let action = map(vec![("type", string("minecraft:custom")), ("id", string("saga:ui")), ("payload", payload)]);
            map(vec![("label", string(&label)), ("width", Tag::Int(if columns > 1 { 150 } else { 300 })), ("action", action)])
        })
        .collect();
    let all = map(vec![
        ("type", string("minecraft:multi_action")),
        ("title", string(&s(&v["title"]))),
        ("body", Tag::List(body)),
        ("actions", Tag::List(actions)),
        ("columns", Tag::Int(columns)),
        ("can_close_with_escape", Tag::Byte(i8::from(v["locked"] != true))),
        ("pause", Tag::Byte(0)),
        ("after_action", string("none")),
    ]);
    match all {
        Tag::Compound(c) => c,
        _ => Compound::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shop_localizes_a_saved_finish_without_changing_the_trade() {
        let finish = variant("common:sword_guard", 2);
        let mut row = json!({"item":"common:sword_guard","price":100});
        for (ru, expected) in [(false, "Fine edge"), (true, "Тонкая заточка")] {
            saga_protocol::locale::set_russian(ru);
            show_finish(&mut row, finish);
            assert_eq!(row["make"]["name"], expected);
            assert_eq!(row["make"]["stat"], "attack_damage");
            assert_eq!(row["item"], "common:sword_guard");
            assert_eq!(row["price"], 100);
        }
    }

    #[test]
    fn explicit_training_condition_takes_priority_over_default_grade() {
        let files = [
            ("a:school/fire", r#"{"name":"F"}"#),
            ("a:spell/s", r#"{"name":"S","school":"fire","mana":10,"difficulty":1,"master":2}"#),
            ("a:npc/w", r#"{"name":"W","teach":[{"what":"spell:s"},{"what":"spell:s","if":"mastery.fire>=1"}]}"#),
        ];
        let lib = Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())));
        let mut s = State::default();
        s.mastery.insert("fire".into(), 1.);
        let teach = &lib.npcs["a:w"].teach;
        assert_eq!(refusal(&lib, &s, &teach[0]), Some("too_hard"));
        assert_eq!(refusal(&lib, &s, &teach[1]), None);
    }

    #[test]
    fn teacher_advances_one_whole_grade_after_practice() {
        let mut lib = Library::default();
        lib.rules.practice = 0.05;
        let mut s = State::default();
        s.mastery.insert("fire".into(), 1.8);
        let lesson =
            Lesson { what: Subject::Mastery("fire".into()), by: 1., points: 0., gold: 0., max: 4., conds: vec![], requires: String::new() };
        assert_eq!(lesson_value(&lib, &s, &lesson), (1.8, 2.));
        lib.rules.practice = 0.;
        assert_eq!(lesson_value(&lib, &s, &lesson), (1.8, 2.8));
    }

    #[test]
    fn a_teacher_asks_for_points_then_gold_and_knows_the_limit() {
        let files = [("a:stat/strength", r#"{"name":"Сила","start":10}"#)];
        let lib = Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())));
        let l = Lesson {
            what: Subject::Stat("strength".into()),
            by: 5.0,
            points: 5.0,
            gold: 50.0,
            max: 12.0,
            conds: vec![],
            requires: String::new(),
        };
        let mut s = State::default();
        assert_eq!(refusal(&lib, &s, &l), Some("no_points"));
        s.points = 5.0;
        assert_eq!(refusal(&lib, &s, &l), Some("no_gold"));
        s.gold = 50.0;
        assert_eq!(refusal(&lib, &s, &l), None);
        assert_eq!(lesson_value(&lib, &s, &l), (10.0, 12.0));
        s.stats.insert("strength".into(), 12.0);
        assert_eq!(refusal(&lib, &s, &l), Some("teach_max"));
    }

    #[test]
    fn a_closed_lesson_explains_the_next_step_without_offering_it_for_sale() {
        let files = [
            ("a:stat/hunt", r#"{"name":"Охота","about":"Умение снимать шкуры.","kind":"skill"}"#),
            (
                "a:npc/hunter",
                r#"{"name":"Охотник","teach":[
                {"what":"stat:hunt","if":"stat.hunt>=1","max":2,"requires":"Сначала к леснику."},
                {"what":"stat:hunt","if":"stat.hunt>=2","max":3,"requires":"Сначала за медведем."},
                {"what":"stat:hunt","if":"secret"}
            ]}"#,
            ),
        ];
        let lib = Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())));
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let all = &lib.npcs["a:hunter"].teach;
        let mut s = State::default();
        let show = |s: &State, offered: Option<usize>| lessons(&lib, s, all, |l| offered.is_some_and(|i| *l == all[i]));
        let first = show(&s, None);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["why"], "Сначала к леснику.");
        assert_eq!(first[0]["can"], false);
        assert_eq!(first[0]["locked"], true);
        assert_eq!(first[0]["next"], "");
        s.stats.insert("hunt".into(), 1.);
        let ready = show(&s, Some(0));
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0]["can"], true);
        assert_eq!(ready[0]["skill"], true);
        assert_eq!(ready[0]["about"], "Умение снимать шкуры.");
        s.stats.insert("hunt".into(), 2.);
        let next = show(&s, None);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0]["n"], 1);
        assert_eq!(next[0]["why"], "Сначала за медведем.");
        s.stats.insert("hunt".into(), 3.);
        let done = show(&s, Some(1));
        assert_eq!(done[0]["done"], true);
        assert_eq!(done[0]["can"], false);
    }

    #[test]
    fn answers_are_marked_by_what_they_do() {
        let a = |to: &str, steps: Vec<Step>| Answer { text: String::new(), to: to.into(), conds: vec![], steps: steps.into() };
        assert_eq!(mark(&a("", vec![Step::Trade(String::new())])), Some("trade"));
        assert_eq!(mark(&a("next", vec![Step::Quest("q".into())])), Some("quest"));
        assert_eq!(mark(&a("", vec![])), Some("end"));
        assert_eq!(mark(&a("next", vec![])), None);
        assert_eq!(mark(&a("", vec![Step::Scene("s".into())])), None);
    }

    #[test]
    fn unique_map_filter_blocks_maps_without_touching_maple_leaf() {
        assert!(is_map_item("common:map"));
        assert!(is_map_item("common:map_village"));
        assert!(is_map_item("common:map_wilds"));
        assert!(!is_map_item("common:maple_leaf"));
        assert!(!is_map_item("minecraft:bread"));

        let e = Engine::default();
        let lib = Library::read([
            ("a:story/main".into(), r#"{"title":"T"}"#.as_bytes()),
            (
                "a:npc/berta".into(),
                r#"{"name":"Берта","trade":{"sell":[{"item":"common:map_village","price":8},{"item":"common:maple_leaf","price":3}]}}"#
                    .as_bytes(),
            ),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        e.set_test_lib(lib);
        let mut h = mod_api::testing::FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let player = host.player(1).unwrap();
        state::change(host, 1, |s| s.gold = 50.0);
        e.live(1, |l| l.partner = Some(("a:berta".into(), player.entity())));

        // Без карты в сумке оба товара доступны к показу в лавке.
        assert!(!e.skip_owned_map(host, player, "common:map_village"));
        assert!(!e.skip_owned_map(host, player, "common:maple_leaf"));

        // Кладём карту в запись сумки (шард), как в реальной игре, и проверяем фильтрацию лавки и защиту при покупке.
        let mut pack = crate::pack::Pack::new(std::array::from_fn(|_| Default::default()), 1);
        for slot in 9..36 {
            pack.cells[slot] = Some(crate::pack::Cell {
                id: "minecraft:stone".into(),
                raw: [("id".into(), Tag::String("minecraft:stone".into())), ("count".into(), Tag::Int(1))].into(),
                count: 1,
                most: 64,
            });
        }
        pack.stow(crate::pack::Cell {
            id: "common:map_village".into(),
            raw: [("id".into(), Tag::String("common:map_village".into())), ("count".into(), Tag::Int(1))].into(),
            count: 1,
            most: 1,
        });
        e.keep(host, player, pack).unwrap();
        assert_eq!(e.count_item(host, player, "common:map_village"), 1);

        // Купленная карта скрыта из списка товаров лавки, а `common:maple_leaf` остаётся доступна.
        assert!(e.skip_owned_map(host, player, "common:map_village"));
        assert!(!e.skip_owned_map(host, player, "common:maple_leaf"));

        // Повторная покупка карты на сервере отклоняется, золото не тратится.
        assert!(e.deal(host, player, "a:berta", Deal::Buy { day: 0 }, 0, 1).is_none());
        assert_eq!(state::load(host, 1).gold, 50.0);
    }
}
