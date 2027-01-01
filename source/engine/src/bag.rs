//! Вещи: применить, надеть, снять, выбросить, положить на панель. И чары, которые лежат на панели как вещи.
//! Перекладывает только сервер, одной ячейкой за раз и с возвратом, если вторая не приняла.
use crate::play::{Engine, colored};
use crate::state;
use mod_api::serde_json::Value;
use mod_api::*;

pub const SPELL: &str = "saga:spell";
const DATA: &str = "minecraft:custom_data";
const MARK: &str = "saga_spell";
const OFF_HAND: u32 = 40;
/// Нижняя панель и сумка.
const PANEL: std::ops::Range<u32> = 0..9;
const BAG: std::ops::Range<u32> = 9..36;

/// При еде из руки игра сама замедляет шаг. Из сумки рука свободна, и темп задаём на время жевания.
fn meal_pace(host: &mut dyn ServerHost, player: PlayerRef, eating: bool) {
    let Some(body) = host.living(player.entity()) else { return };
    let Ok(id) = Identifier::parse(saga_protocol::MEAL_PACE) else { return };
    let speed = "minecraft:movement_speed";
    if eating {
        player.entity().set_sprinting(host, false);
        let pace = AttributeModifier::new(id, -0.65, AttributeOperation::AddMultipliedTotal);
        body.replace_attribute_modifier(host, speed, pace, ModifierLifetime::Transient);
    } else {
        body.remove_attribute_modifier(host, speed, &id);
    }
}

/// Имя чар, если эта вещь — чары.
pub fn spell_of(host: &dyn Host, stack: &ItemStack) -> Option<String> {
    if stack.item().id(host) != SPELL {
        return None;
    }
    let own = Compound::from(stack.components()?);
    match own.get(&DATA.into())?.get(MARK)? {
        Tag::String(s) => s.to_string().ok(),
        _ => None,
    }
}

pub fn is_spell(host: &dyn Host, stack: Option<&ItemStack>) -> bool {
    stack.is_some_and(|s| s.item().id(host) == SPELL)
}

/// Составная часть вещи: своя или та, что у всех таких вещей.
pub fn part(host: &dyn Host, stack: &ItemStack, name: &str) -> Option<Tag> {
    let own = stack.components().map(Compound::from);
    if let Some(own) = own {
        if own.contains_key(&format!("!{name}").as_str().into()) {
            return None;
        }
        if let Some(t) = own.get(&name.into()) {
            return Some(t.clone());
        }
    }
    host.item_default_component(stack.item(), name)
}

fn number(t: Option<&Tag>) -> f64 {
    match t {
        Some(Tag::Byte(n)) => f64::from(*n),
        Some(Tag::Short(n)) => f64::from(*n),
        Some(Tag::Int(n)) => f64::from(*n),
        Some(Tag::Long(n)) => *n as f64,
        Some(Tag::Float(n)) => f64::from(f32::from_bits(*n)),
        Some(Tag::Double(n)) => f64::from_bits(*n),
        _ => 0.0,
    }
}

fn word(t: Option<&Tag>) -> Option<String> {
    match t {
        Some(Tag::String(s)) => s.to_string().ok(),
        _ => None,
    }
}

/// Куда надевается вещь: номер ячейки по имени места.
fn worn_slot(place: &str) -> Option<u32> {
    Some(match place {
        "feet" => 36,
        "legs" => 37,
        "chest" => 38,
        "head" => 39,
        "offhand" => OFF_HAND,
        _ => return None,
    })
}

/// Что делать с чарами, найденными в сумке: оставить только известные, по одним, на панели.
fn stray(found: &[(u32, Option<String>)], known: &[String]) -> Vec<u32> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (slot, id) in found {
        match id {
            Some(id) if PANEL.contains(slot) && known.contains(id) && !seen.contains(&id) => seen.push(id),
            _ => out.push(*slot),
        }
    }
    out
}

/// Можно ли носить эту вещь как источник света в левой руке.
pub fn is_light_item(id: &str) -> bool {
    held_light_level(id) > 0
}

pub fn held_light_level(id: &str) -> u8 {
    match id {
        "common:lantern" | "minecraft:lantern" => 15,
        "minecraft:torch" => 14,
        "common:staff_light" => 13,
        "minecraft:soul_lantern" | "minecraft:soul_torch" => 11,
        _ => 0,
    }
}

impl Engine {
    pub(crate) fn slot(&self, host: &dyn ServerHost, player: PlayerRef, n: u32) -> Option<ItemStack> {
        player.inventory_slots(host)?.into_iter().find(|(i, _)| *i == n).map(|(_, s)| s)
    }

    /// Вещь сюжета: её не выбрасывают и не продают.
    pub fn keepsake(&self, host: &dyn Host, item: &str) -> bool {
        if item == SPELL {
            return true;
        }
        let Ok(id) = Identifier::parse(item) else { return false };
        let Some(item_key) = host.item_key(&id) else { return false };
        ["saga:quest", "common:quest"].into_iter().any(|name| {
            Identifier::parse(name)
                .ok()
                .and_then(|tag| host.tags().key(&tag))
                .is_some_and(|tag| host.tags().is_in_tag(item_key, tag) == Some(true))
        })
    }

    pub fn refuse(&self, host: &mut dyn ServerHost, player: PlayerRef, why: &str) {
        let _ = player.action_bar(host, colored(self.lib().text(why), "#d04040"));
    }

    /// Меняет местами две ячейки. Не вышло — обе остаются как были.
    fn swap(&self, host: &mut dyn ServerHost, player: PlayerRef, a: u32, b: u32) -> bool {
        let (x, y) = (self.slot(host, player, a), self.slot(host, player, b));
        host.transaction(|host, _| {
            player.set_inventory_slot(host, b, x).map_err(drop)?;
            player.set_inventory_slot(host, a, y).map_err(drop)
        })
        .is_ok()
    }

    fn free(&self, host: &dyn ServerHost, player: PlayerRef, among: impl Iterator<Item = u32>) -> Option<u32> {
        let taken: Vec<u32> = player.inventory_slots(host)?.into_iter().map(|(i, _)| i).collect();
        among.into_iter().find(|n| !taken.contains(n))
    }

    /// Нажатие в окне вещей. Клиент называет ячейку и вещь; если там уже другое, ничего не делаем.
    pub fn item(&self, host: &mut dyn ServerHost, player: PlayerRef, v: &Value) {
        if player.is_spectator(host) != Some(false) {
            return;
        }
        let act = v["act"].as_str().unwrap_or_default();
        // Вещь лежит в ячейке (`slot`) или в записи (`bag` — её ключ): оттуда сперва достаём сколько нужно.
        let slot = match (v["slot"].as_u64(), v["bag"].as_u64(), v["item"].as_str()) {
            (Some(n), _, _) if n < 53 => n as u32,
            (None, Some(key), Some(id)) if u32::try_from(key).is_ok() => {
                let most = if act == "panel" { u32::MAX } else { 1 };
                let Some(n) = self.bring(host, player, key as u32, id, most) else { return };
                n
            }
            _ => return,
        };
        let to = v["to"].as_u64().map_or_else(|| player.selected_slot(host).unwrap_or(0), |n| usize::try_from(n).unwrap_or(9));
        if self.dress(host, player, slot as usize, v["item"].as_str().unwrap_or_default(), act, to) {
            return;
        }
        let Some(stack) = self.slot(host, player, slot) else { return };
        let id = stack.item().id(host);
        if v["item"].as_str() != Some(&id) {
            return;
        }
        let worn = slot >= 36;
        // Проклятую вещь не снять, как и в обычной игре.
        let bound = (36..OFF_HAND).contains(&slot)
            && player.is_creative(host) != Some(true)
            && part(host, &stack, "minecraft:enchantments").is_some_and(|e| e.get("minecraft:binding_curse").is_some());
        match act {
            "panel" => {
                let Some(to) = v["to"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| PANEL.contains(n)) else { return };
                if bound || (id == SPELL && !PANEL.contains(&slot)) {
                    return;
                }
                // Щит всегда носится в левой руке и привязывается к выбранной ячейке панели.
                if id.contains("shield") {
                    if slot < 36 {
                        self.dress(host, player, slot as usize, &id, "left", to as usize);
                    }
                    return;
                }
                if to == slot {
                    // Та же цифра ещё раз — убрать с панели.
                    if id != SPELL {
                        self.choose(host, player, to, "");
                        self.tidy(host, player);
                    }
                    return;
                }
                let there = self.slot(host, player, to);
                if id != SPELL && is_spell(host, there.as_ref()) {
                    // Чары уступают место: они всегда есть на вкладке.
                    if player.set_inventory_slot(host, to, None).is_err() {
                        return;
                    }
                } else if worn && there.is_some() {
                    // В место для брони чужую вещь не кладём: прежняя уходит в сумку.
                    let Some(free) = self.free(host, player, BAG) else { return self.refuse(host, player, "no_room") };
                    if !self.swap(host, player, to, free) {
                        return;
                    }
                }
                if self.swap(host, player, slot, to) {
                    let other = there.filter(|_| PANEL.contains(&slot)).map_or(String::new(), |s| s.item().id(host));
                    self.choose(host, player, slot, &other);
                    self.choose(host, player, to, &id);
                    self.drawn(host, player, None, to);
                }
            }
            _ if id == SPELL => {}
            "use" => {
                if !self.open_book_item(host, player, &id)
                    && !self.open_map_item(host, player, &id)
                    && !self.apply_oil(host, player, Some(slot), &id)
                {
                    self.consume(host, player, slot, stack);
                }
            }
            "equip" if !worn => self.equip(host, player, slot, &stack, &id),
            "unequip" if worn && !bound => {
                let Some(free) = self.free(host, player, BAG) else { return self.refuse(host, player, "no_room") };
                self.swap(host, player, slot, free);
            }
            "drop" if !bound && !self.keepsake(host, &id) && !(self.plain_for(host, player) && crate::windows::is_map_item(&id)) => {
                let mut one = stack.clone();
                if one.set_count(1).is_err() || player.set_inventory_slot(host, slot, stack.clone().shrink(1)).is_err() {
                    return;
                }
                if !matches!(player.drop_stack(host, one, true), Ok(None)) {
                    let _ = player.set_inventory_slot(host, slot, Some(stack));
                }
            }
            _ => {}
        }
    }

    /// Броня и щит — на себя, посох, амулет, фонарь и факел — в другую руку, остальное — в руку.
    fn equip(&self, host: &mut dyn ServerHost, player: PlayerRef, slot: u32, stack: &ItemStack, id: &str) {
        let place = part(host, stack, "minecraft:equippable").and_then(|e| worn_slot(&word(e.get("slot"))?));
        let magic = player.selected_slot(host).is_some_and(|n| is_spell(host, self.slot(host, player, n as u32).as_ref()));
        let focus = (self.lib().focuses.values().any(|f| f.item == id)
            && (magic || !crate::pack::two(host, &self.lib().rules.two_handed, id)))
        .then_some(OFF_HAND);
        let light = is_light_item(id).then_some(OFF_HAND);
        if let Some(to) = place.or(focus).or(light) {
            if to == OFF_HAND {
                let active = player.selected_slot(host).unwrap_or(0);
                self.dress(host, player, slot as usize, id, "left", active);
                return;
            }
            let old = self.slot(host, player, to);
            let cursed = old
                .as_ref()
                .and_then(|o| part(host, o, "minecraft:enchantments"))
                .is_some_and(|e| e.get("minecraft:binding_curse").is_some());
            if !cursed {
                self.swap(host, player, slot, to);
            }
            return;
        }
        if PANEL.contains(&slot) {
            player.set_selected_slot(host, slot as usize);
            return;
        }
        // В руку: туда, куда прошлую вещь взяли таким же щелчком, иначе в пустую ячейку. То, что игрок
        // положил на панель сам, не трогаем.
        let was = state::load(host, player.uuid()).drawn;
        let now = player.selected_slot(host).unwrap_or(0) as u32;
        let empty = |n: &u32| self.slot(host, player, *n).is_none();
        let to =
            was.filter(|n| !is_spell(host, self.slot(host, player, *n).as_ref())).or_else(|| std::iter::once(now).chain(PANEL).find(empty));
        let Some(to) = to else { return self.refuse(host, player, "panel_full") };
        if self.swap(host, player, slot, to) {
            self.choose(host, player, to, id);
            self.drawn(host, player, Some(to), to);
            player.set_selected_slot(host, to as usize);
        }
    }

    /// Запоминает ячейку, занятую щелчком «взять в руку», или забывает её: `at` теперь выбрана цифрой.
    fn drawn(&self, host: &mut dyn ServerHost, player: PlayerRef, now: Option<u32>, at: u32) {
        state::change(host, player.uuid(), |s| {
            if now.is_some() || s.drawn == Some(at) {
                s.drawn = now;
            }
        });
    }

    /// Съесть, выпить, перевязаться: не мгновенно, а с естественной задержкой (как из руки).
    fn consume(&self, host: &mut dyn ServerHost, player: PlayerRef, slot: u32, stack: ItemStack) {
        let id = stack.item().id(host);
        // Ванильный флакон держит состав в себе: его берут в руку и пьют как обычно.
        if part(host, &stack, "minecraft:potion_contents").is_some() {
            return self.equip(host, player, slot, &stack, &id);
        }
        let had = self.count_item(host, player, &id);
        if self.use_event(host, player, &id) {
            return;
        }
        let Some(how) = part(host, &stack, "minecraft:consumable") else { return };
        // Событие истории могло само забрать вещь.
        if self.count_item(host, player, &id) < had || self.slot(host, player, slot).as_ref() != Some(&stack) {
            return;
        }
        let now = self.now();
        if self.live(player.uuid(), |l| l.chew.is_some()) {
            return;
        }
        let sound = word(how.get("sound")).unwrap_or_else(|| "minecraft:entity.generic.eat".into());
        let ticks = if id.contains("potion") || id.contains("bandage") { 20 } else { 30 };
        let mut one = stack.clone();
        let _ = one.set_count(1);
        let nbt = one.to_nbt(host);
        if player.is_creative(host) != Some(true) && player.set_inventory_slot(host, slot, stack.clone().shrink(1)).is_err() {
            return;
        }
        let meal = !crate::gear::is_alchemy_drink(&id) && part(host, &stack, "minecraft:food").is_some();
        self.live(player.uuid(), |l| {
            l.chew = Some(crate::play::Chew { item: id.clone(), nbt, sound: sound.clone(), meal, until: now + ticks, next_sound: now + 9 });
        });
        if meal {
            meal_pace(host, player, true);
        }
        if self.plain_for(host, player) {
            self.close(host, player);
        }
        self.temper(host, player);
        if self.has_moves(host) {
            let clip = if id.contains("potion") { "drink" } else { "eat" };
            player.entity().run_command_silent(host, &format!("saga_moves meal @s {clip} {id} {ticks}"), PermissionLevel::Gamemasters);
        }
        player.play_sound(host, &sound, SoundSource::Players, 0.7, 0.95);
    }

    pub(crate) fn cancel_chew(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        if self.live(player.uuid(), |l| l.chew.take()).is_some_and(|c| c.meal) {
            meal_pace(host, player, false);
        }
    }

    pub fn tick_chew(&self, host: &mut dyn ServerHost, now: u64) {
        let mut ready = Vec::new();
        let mut sounds = Vec::new();
        {
            let mut all = self.live.lock().unwrap();
            for (&me, live) in all.iter_mut() {
                let Some(c) = live.chew.as_mut() else { continue };
                if now >= c.until {
                    if let Some(done) = live.chew.take() {
                        ready.push((me, done));
                    }
                } else if now >= c.next_sound {
                    c.next_sound = now + 9;
                    sounds.push((me, c.sound.clone()));
                }
            }
        }
        for (me, sound) in sounds {
            if let Some(player) = host.player(me) {
                player.play_sound(host, &sound, SoundSource::Players, 0.65, 1.02);
            }
        }
        for (me, chew) in ready {
            let Some(player) = host.player(me) else { continue };
            if chew.meal {
                meal_pace(host, player, false);
            }
            self.temper(host, player);
            if self.has_moves(host) {
                player.entity().run_command_silent(host, "saga_moves meal @s stop", PermissionLevel::Gamemasters);
            }
            if player.entity().is_alive(host) != Some(true) {
                continue;
            }
            let stack = chew.nbt.as_ref().and_then(|c| ItemStack::from_nbt(host, c)).or_else(|| {
                let nbt: Compound = [("id".into(), Tag::String(chew.item.as_str().into())), ("count".into(), Tag::Int(1))].into();
                ItemStack::from_nbt(host, &nbt)
            });
            let Some(stack) = stack else { continue };
            let Some(how) = part(host, &stack, "minecraft:consumable") else { continue };
            if player.is_creative(host) != Some(true) {
                let rest = part(host, &stack, "minecraft:use_remainder").and_then(|t| Compound::try_from(t).ok());
                if let Some(rest) = rest.and_then(|c| ItemStack::from_nbt(host, &c)) {
                    let _ = player.give_stack(host, rest);
                }
            }
            player.play_sound(host, &chew.sound, SoundSource::Players, 0.85, 1.05);
            if let Some(me_live) = host.living(player.entity())
                && let Some(Tag::List(effects)) = how.get("on_consume_effects")
            {
                for n in 0..effects.len() {
                    let _ = me_live.apply_consume_effect(host, &stack, n);
                }
            }
            self.eaten(host, player, &stack);
        }
    }

    /// Еда лечит на свою питательность: вне схватки сразу, в бою — мягче, чтобы зелья и бинты имели вес.
    /// Зелья, настойки и бинты всегда качают «Травничество и варку» и усиливаются им и «Разумом».
    pub fn eaten(&self, host: &mut dyn ServerHost, player: PlayerRef, stack: &ItemStack) {
        if !self.plain() {
            return;
        }
        let id = stack.item().id(host);
        let alch = crate::gear::is_alchemy_drink(&id);
        let heal = part(host, stack, "minecraft:food").map_or(0.0, |f| number(f.get("nutrition")));
        let lib = self.lib();
        let st_now = state::load(host, player.uuid());
        if alch {
            self.practice(host, player, "alchemy", 0.35);
        }
        let mult = if alch { crate::mastery::alchemy_mult(&st_now) * crate::hero::intellect_alchemy_mult(&lib, &st_now) } else { 1.0 };
        let dur_mult = if alch { mult * if crate::mastery::has_milestone(&st_now, "alchemy", 50) { 1.30 } else { 1.0 } } else { 1.0 };
        if heal > 0.0
            && let Some(me) = host.living(player.entity())
        {
            let now = self.now();
            let eff_heal = heal * mult;
            let in_fight = !alch && self.live(player.uuid(), |l| now < l.combat_until);
            if in_fight {
                me.heal(host, (eff_heal * 0.45).max(1.0) as f32);
                let secs = (eff_heal * 0.7).round().max(2.0) as i32;
                let _ = host
                    .commands()
                    .run_command(&format!("effect give {} minecraft:regeneration {secs} 0 true", crate::play::uuid(player.uuid())));
            } else {
                me.heal(host, eff_heal as f32);
            }
        } else if alch {
            // Зелья и бинты без `minecraft:food` (например, `common:potion_heal`, `common:bandage`, `common:potion_strength`).
            if (id.contains("potion_heal") || id.contains("bandage"))
                && mult > 1.01
                && let Some(me) = host.living(player.entity())
            {
                let base = if id.contains("potion_heal") { 8.0 } else { 6.0 };
                me.heal(host, (base * (mult - 1.0)) as f32);
            }
            if dur_mult > 1.02 {
                let target = crate::play::uuid(player.uuid());
                if id.contains("potion_strength") {
                    let secs = (120.0 * dur_mult).round() as u32;
                    let _ = host.commands().run_command(&format!("effect give {target} minecraft:strength {secs} 0 true"));
                } else if id.contains("bandage") {
                    let secs = (20.0 * dur_mult).round() as u32;
                    let _ = host.commands().run_command(&format!("effect give {target} minecraft:regeneration {secs} 0 true"));
                } else if id.contains("potion_heal") {
                    let secs = (5.0 * dur_mult).round() as u32;
                    let _ = host.commands().run_command(&format!("effect give {target} minecraft:regeneration {secs} 1 true"));
                }
            }
        }
    }

    // ---------- Чары на панели ----------

    pub fn held_spell(&self, host: &dyn ServerHost, player: PlayerRef) -> Option<String> {
        spell_of(host, &host.living(player.entity())?.hand_item(host, Hand::Main)?)
    }

    pub fn panel(&self, host: &dyn ServerHost, player: PlayerRef) -> Vec<(u32, String)> {
        let all = player.inventory_slots(host).unwrap_or_default();
        all.iter().filter(|(n, _)| PANEL.contains(n)).filter_map(|(n, s)| Some((*n, spell_of(host, s)?))).collect()
    }

    /// Убирает чары, которых там быть не должно: забытые, вторые такие же, попавшие в сумку.
    pub fn tidy_panel(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(slots) = player.inventory_slots(host) else { return };
        let found: Vec<(u32, Option<String>)> =
            slots.iter().filter(|(_, s)| is_spell(host, Some(s))).map(|(n, s)| (*n, spell_of(host, s))).collect();
        if found.is_empty() {
            return;
        }
        let lib = self.lib();
        if lib.story.is_none() {
            return;
        }
        let mut known = state::load(host, player.uuid()).spells;
        known.retain(|id| lib.spells.contains_key(id));
        let invalid = stray(&found, &known);
        for &slot in &invalid {
            let _ = player.set_inventory_slot(host, slot, None);
        }
        let ru = saga_protocol::locale::is_ru();
        if self.live(player.uuid(), |l| l.panel_russian == Some(ru)) {
            return;
        }
        // Предметы чар сохраняются со старым названием. Меняем только компонент
        // имени, не пересобирая вещь, её чары и привязку к ячейке.
        for (slot, mut stack) in slots {
            if !PANEL.contains(&slot) || invalid.contains(&slot) {
                continue;
            }
            let Some(id) = spell_of(host, &stack) else { continue };
            let Some(spell) = lib.spells.get(&id) else { continue };
            if stack.display_name_plain(host).as_deref() == Some(&spell.name) {
                continue;
            }
            let color = lib.schools.get(&spell.school).map_or("#ffffff", |s| &s.color);
            let mut title = colored(&spell.name, color);
            title.style.italic = Some(false);
            let Ok(value) = host.text_to_nbt(&title) else { return };
            if stack.apply_components(&Compound::from([("minecraft:custom_name".into(), value)])).is_err()
                || player.set_inventory_slot(host, slot, Some(stack)).is_err()
            {
                return;
            }
        }
        self.live(player.uuid(), |l| l.panel_russian = Some(ru));
    }

    fn spell_item(&self, host: &dyn ServerHost, id: &str) -> Option<ItemStack> {
        let lib = self.lib();
        let spell = lib.spells.get(id)?;
        let mut stack = ItemStack::of(host.item_key(&Identifier::parse(SPELL).ok()?)?);
        let (space, name) = id.split_once(':')?;
        let patch = Compound::from([
            (DATA.into(), Tag::compound([(MARK, Tag::String(id.into()))])),
            ("minecraft:item_model".into(), Tag::String(format!("{space}:item/spell/{name}").as_str().into())),
        ]);
        stack.set_components(patch).ok()?;
        let color = lib.schools.get(&spell.school).map_or("#ffffff", |s| &s.color);
        let mut title = colored(&spell.name, color);
        title.style.italic = Some(false);
        stack.set_display(host, Some(&title), &[]).ok()?;
        Some(stack)
    }

    /// Привязывает заклинание к быстрой кнопке `R` (повторно то же или `off: true` — снимает).
    /// Заклинания с удержанием (`hold`) на быструю кнопку не привязываются.
    pub(crate) fn toggle_quick_spell(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, off: bool) -> bool {
        let lib = self.lib();
        let Some(spell) = lib.spells.get(id) else {
            return false;
        };
        let changed = state::change(host, player.uuid(), |s| {
            if !s.spells.iter().any(|known| known == id) {
                return false;
            }
            if off || s.quick_spell == id {
                if s.quick_spell.is_empty() {
                    return false;
                }
                s.quick_spell.clear();
            } else {
                if spell.hold.is_some() {
                    return false;
                }
                s.quick_spell = id.to_string();
            }
            true
        });
        if changed && matches!(self.live(player.uuid(), |l| l.window.clone()), Some((_, crate::windows::Window::Hero))) {
            self.hero(host, player);
        }
        changed
    }

    /// Нажатие на вкладке чар: положить на панель, убрать или привязать к быстрой кнопке `R`.
    pub fn spell(&self, host: &mut dyn ServerHost, player: PlayerRef, v: &Value) {
        if player.is_spectator(host) != Some(false) {
            return;
        }
        let act = v["act"].as_str().unwrap_or_default();
        if act == "quick" {
            let off = v["off"].as_bool() == Some(true);
            self.toggle_quick_spell(host, player, v["spell"].as_str().unwrap_or_default(), off);
            return;
        }
        let Some(to) = v["to"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| PANEL.contains(n)) else { return };
        let there = self.slot(host, player, to);
        let taken = is_spell(host, there.as_ref());
        match act {
            "clear" if taken => drop(player.set_inventory_slot(host, to, None)),
            "panel" => {
                let id = v["spell"].as_str().unwrap_or_default();
                if !state::load(host, player.uuid()).spells.iter().any(|s| s == id) {
                    return;
                }
                let Some(stack) = self.spell_item(host, id) else { return };
                if there.is_some() && !taken {
                    let Some(free) = self.free(host, player, BAG) else { return self.refuse(host, player, "no_room") };
                    if !self.swap(host, player, to, free) {
                        return;
                    }
                    self.choose(host, player, to, "");
                    self.drawn(host, player, None, to);
                }
                for (slot, other) in self.panel(host, player) {
                    if other == id && slot != to {
                        let _ = player.set_inventory_slot(host, slot, None);
                    }
                }
                let _ = player.set_inventory_slot(host, to, Some(stack));
            }
            _ => {}
        }
    }
}

// ---------- Мешки, короба, полки ----------

/// Своё хранилище: тот же ящик, что у бочки, но с собственным видом. Мод перечисляет их в теге `мод:storage`.
pub fn is_storage(host: &dyn Host, level: LevelRef, at: [i32; 3]) -> bool {
    level.block(host, at).is_some_and(|b| {
        let id = b.id(host);
        id.split_once(':').is_some_and(|(space, _)| space != "minecraft" && host.block_in_tag(b, &format!("{space}:storage")) == Some(true))
    })
}

/// Любое хранилище мира, содержимое которого запоминаем и восстанавливаем при «Новой игре».
pub fn is_restorable_storage(host: &dyn Host, level: LevelRef, at: [i32; 3]) -> bool {
    if is_storage(host, level, at) {
        return true;
    }
    level.block(host, at).is_some_and(|b| {
        let id = b.id(host);
        matches!(
            id.as_str(),
            "minecraft:chest"
                | "minecraft:trapped_chest"
                | "minecraft:barrel"
                | "minecraft:shulker_box"
                | "minecraft:hopper"
                | "minecraft:dispenser"
                | "minecraft:dropper"
        ) || id.ends_with("_shulker_box")
    })
}

/// Координаты хранилища, включая вторую половину двойного сундука.
pub fn storage_positions(host: &dyn Host, level: LevelRef, at: [i32; 3]) -> Vec<[i32; 3]> {
    let mut out = vec![at];
    let Some(block_id) = level.block(host, at).map(|b| b.id(host)) else { return out };
    if !matches!(block_id.as_str(), "minecraft:chest" | "minecraft:trapped_chest") || level.block_state(host, at).is_none() {
        return out;
    }
    let Some(chest_type) = level.block_property(host, at, "type") else { return out };
    let Some(facing) = level.block_property(host, at, "facing") else { return out };
    let (delta, opposite) = match (chest_type.as_str(), facing.as_str()) {
        ("left", "north") => ([1, 0, 0], "right"),
        ("left", "east") => ([0, 0, 1], "right"),
        ("left", "south") => ([-1, 0, 0], "right"),
        ("left", "west") => ([0, 0, -1], "right"),
        ("right", "north") => ([-1, 0, 0], "left"),
        ("right", "west") => ([0, 0, 1], "left"),
        ("right", "south") => ([1, 0, 0], "left"),
        ("right", "east") => ([0, 0, -1], "left"),
        _ => return out,
    };
    let other = [at[0] + delta[0], at[1], at[2] + delta[2]];
    if level.block(host, other).is_some_and(|b| b.id(host) == block_id)
        && level.block_property(host, other, "facing").as_deref() == Some(facing.as_str())
        && level.block_property(host, other, "type").as_deref() == Some(opposite)
    {
        out.push(other);
    }
    out
}

/// Закрывает крышку/дверцу (`open=false`) у своего хранилища или бочки (без звука, для сброса мира).
pub fn close_storage_lid(host: &mut dyn ServerHost, level: LevelRef, at: [i32; 3]) {
    let is_lid = is_storage(host, level, at) || level.block(host, at).is_some_and(|b| b.id(host) == "minecraft:barrel");
    if !is_lid {
        return;
    }
    let Some(st) = level.block_state(host, at) else { return };
    if let Ok(closed) = st.with(&host.block_states(), "open", "false")
        && closed != st
    {
        let _ = level.set_block(host, at, closed, BlockUpdateFlags::CLIENTS);
    }
}

/// Открыть или закрыть своё хранилище. Horizon показывает его вещи, но вид и голос оставляет нам:
/// у `мод:имя` это состояние `open` и звуки `мод:store.имя.open` и `.close`.
pub fn turn(host: &mut dyn ServerHost, player: PlayerRef, at: [i32; 3], open: bool) {
    let Some(level) = player.level(host).filter(|l| is_storage(host, *l, at)) else { return };
    // Пока внутрь смотрит кто-то ещё, крышку не закрываем.
    let others = |v: Vec<PlayerRef>| v.into_iter().any(|p| p.uuid() != player.uuid());
    if !open && host.block_entity(level, at).and_then(|e| e.viewers(host)).is_some_and(others) {
        return;
    }
    let Some(state) = level.block_state(host, at) else { return };
    let Ok(next) = state.with(&host.block_states(), "open", if open { "true" } else { "false" }) else { return };
    if next == state || level.set_block(host, at, next, BlockUpdateFlags::CLIENTS) != Ok(true) {
        return;
    }
    if let Some((space, name)) = state.block().id(host).split_once(':') {
        let sound = format!("{space}:store.{name}.{}", if open { "open" } else { "close" });
        level.play_sound(host, &sound, at.map(|x| f64::from(x) + 0.5), SoundSource::Blocks, 0.5, 1.0);
    }
    if open && player.entity().position(host).is_some_and(|p| stoops(p[1], at)) {
        player.entity().run_command_silent(host, "saga_moves play gather", PermissionLevel::Gamemasters);
    }
}

/// К тому, что стоит у ног, герой нагибается; к полке, шкафу и дуплу просто тянется.
fn stoops(feet: f64, at: [i32; 3]) -> bool {
    f64::from(at[1]) < feet + 0.6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_live_once_and_only_on_the_panel() {
        let s = |n: &str| Some(n.to_string());
        let known = ["a:x".to_string(), "a:y".to_string()];
        let found = [(0, s("a:x")), (3, s("a:x")), (4, s("a:old")), (5, None), (8, s("a:y")), (12, s("a:y")), (40, s("a:x"))];
        assert_eq!(stray(&found, &known), vec![3, 4, 5, 12, 40]);
    }

    #[test]
    fn the_hero_stoops_only_to_what_stands_at_his_feet() {
        assert!(stoops(70.0, [5, 70, -4]) && stoops(70.5, [5, 70, -4]) && !stoops(70.0, [5, 71, -4]));
    }

    #[test]
    fn armour_knows_its_place() {
        assert_eq!(worn_slot("head"), Some(39));
        assert_eq!(worn_slot("offhand"), Some(40));
        assert_eq!(worn_slot("mainhand"), None);
    }
}
