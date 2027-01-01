//! «Вещи» и сундук. Свои вещи показываем видами, перекладывает и применяет их только сервер.
use crate::look::*;
use crate::pack::Thing;
use crate::screen::{Act, Screen};
use mod_api::serde_json::Value;
use mod_api::{ClientHost, ComponentId, Compound, GuiEntity, GuiEntityLook, GuiEntityView, Identifier, ItemResource, ItemStack, Tag};
use saga_protocol::locale::tr;

const ROW: f32 = 20.0;
/// Вид: тег `saga:<имя>`, название, вещь для значка. Порядок — как в сумке.
const KINDS: [(&str, (&str, &str), &str); 9] = [
    ("", ("Всё", "All"), "minecraft:bundle"),
    ("weapon", ("Оружие", "Weapons"), "minecraft:iron_sword"),
    ("armor", ("Доспехи", "Armor"), "minecraft:iron_chestplate"),
    ("food", ("Еда", "Food"), "minecraft:bread"),
    ("potion", ("Зелья", "Potions"), "common:potion_heal"),
    ("herb", ("Травы", "Herbs"), "common:singing_grass"),
    ("trophy", ("Трофеи", "Trophies"), "common:wolf_pelt"),
    ("quest", ("Для поручений", "Quest items"), "minecraft:paper"),
    ("", ("Разное", "Other"), "minecraft:lantern"),
];
const OTHER: usize = KINDS.len() - 1;

/// Какая это вещь: всё, что о ней нужно знать списку.
pub struct Look {
    pub id: String,
    pub name: String,
    /// Одноимённые клинки с разной отделкой различимы до щелчка по строке.
    label: String,
    /// Для поиска без повторной обработки названий всей сумки на каждом кадре.
    search_name: String,
    pub kind: usize,
    /// Еда восстанавливает здоровье по питательности одной порции.
    pub nutrition: u32,
    /// Прибавка к удару. В лавке сравниваем сразу со всей панелью и сумкой.
    pub damage: f64,
    pub what: ItemResource,
    /// Что сделает щелчок: `use`, `equip`, `unequip` или ничего.
    act: &'static str,
}

/// Вещи со светом: их удобно брать в левую руку, не выпуская клинок.
fn is_light(id: &str) -> bool {
    matches!(id, "common:lantern" | "minecraft:lantern" | "minecraft:soul_lantern" | "minecraft:torch" | "minecraft:soul_torch")
}

impl Thing {
    pub fn act(&self) -> &'static str {
        if self.worn() { "unequip" } else { self.look.act }
    }

    pub fn handheld(&self) -> bool {
        KINDS[self.look.kind].0 == "weapon" || self.look.id.contains("shield") || is_light(&self.look.id)
    }

    pub fn offhand_item(&self) -> bool {
        self.look.id.contains("shield") || is_light(&self.look.id)
    }

    fn worn_at(&self, host: &dyn ClientHost) -> Option<usize> {
        slot_of(host, &self.look.id, &self.look.what)
    }

    pub fn kept(&self) -> bool {
        KINDS[self.look.kind].0 == "quest" || self.look.id == "common:map" || self.look.id.starts_with("common:map_")
    }

    pub(crate) fn stack(&self) -> &ItemStack {
        self.look.what.as_stack()
    }
}

/// Куда вещь надевают: номер ячейки, как в `Thing::slot`.
pub(crate) fn slot_of(host: &dyn ClientHost, id: &str, what: &ItemResource) -> Option<usize> {
    clothing_slot(id).or_else(|| if is_light(id) { Some(40) } else { slot_named(&what.equippable_slot(host)?) })
}

pub(crate) fn clothing_slot(id: &str) -> Option<usize> {
    match id {
        "common:work_chest" | "common:robe_chest" => Some(41),
        "common:work_legs" | "common:robe_legs" => Some(42),
        "common:work_boots" | "common:robe_boots" => Some(43),
        _ => None,
    }
}

/// Имя места (`head`, `chest`, `legs`, `feet`, `offhand`) → номер ячейки. Руку знает только игра.
pub(crate) fn slot_named(name: &str) -> Option<usize> {
    match name {
        "head" => Some(39),
        "chest" => Some(38),
        "legs" => Some(37),
        "feet" => Some(36),
        "offhand" => Some(40),
        _ => None,
    }
}

fn kind(host: &dyn ClientHost, stack: &ItemStack) -> usize {
    let tags = host.tags();
    // Нужное для поручения важнее остального: его нельзя ни выбросить, ни продать.
    [7, 1, 2, 3, 4, 5, 6]
        .into_iter()
        .find(|i| {
            // Теги лежат в `common`; имена `saga:` на них ссылаются.
            ["common", "saga"].iter().any(|space| {
                let tag = Identifier::parse(&format!("{space}:{}", KINDS[*i].0)).ok().and_then(|id| tags.key(&id));
                tag.and_then(|t| tags.is_in_tag(stack.item(), t)) == Some(true)
            })
        })
        .unwrap_or_else(|| {
            // Вещь без тега узнаём по её свойствам.
            if damage(host, stack) > 0.0 || matches!(stack.item().id(host).as_str(), "minecraft:bow" | "minecraft:crossbow") {
                1
            } else if wearable(host, &ItemResource::of(stack)) {
                2
            } else if part(host, stack, "minecraft:food").is_some() {
                3
            } else {
                OTHER
            }
        })
}

/// Надевается ли это на человека: ковёр, например, надевают только на ламу.
fn wearable(host: &dyn ClientHost, what: &ItemResource) -> bool {
    is_light(&what.as_stack().item().id(host))
        || what.equippable_slot(host).is_some_and(|s| matches!(s.as_str(), "head" | "chest" | "legs" | "feet" | "offhand"))
}

fn part(host: &dyn ClientHost, stack: &ItemStack, id: &str) -> Option<Tag> {
    ItemResource::of(stack).value(host, &ComponentId::new(id)?)
}

/// Имя чар, если эта вещь — чары с панели.
pub fn spell(host: &dyn ClientHost, stack: &ItemStack) -> Option<String> {
    if stack.item().id(host) != "saga:spell" {
        return None;
    }
    match part(host, stack, "minecraft:custom_data") {
        Some(Tag::Compound(c)) => Some(word(&c, "saga_spell")),
        _ => Some(String::new()),
    }
}

/// Нижняя панель: девять ячеек.
pub fn panel(host: &dyn ClientHost) -> [Option<ItemStack>; 9] {
    let menu = host.local_player().and_then(|p| p.container_menu(host));
    std::array::from_fn(|i| menu.and_then(|m| m.slot(host, 36 + i)).flatten())
}

/// Номер ячейки собственного меню игрока → номер в инвентаре. Сетка создания (0–4) не нужна.
pub fn place(menu: usize) -> Option<usize> {
    match menu {
        5..=8 => Some(44 - menu),
        9..=35 => Some(menu),
        36..=44 => Some(menu - 36),
        45 => Some(40),
        _ => None,
    }
}

pub fn look(host: &dyn ClientHost, what: &ItemResource) -> Look {
    let stack = what.as_stack();
    let kind = kind(host, stack);
    let wearable = wearable(host, what);
    let id = stack.item().id(host);
    let readable =
        id.contains(":book_") || id.contains(":note_") || id.contains(":oil_") || id == "common:map" || id.starts_with("common:map_");
    let act = match KINDS[kind].0 {
        "weapon" | "armor" => "equip",
        "food" | "potion" => "use",
        _ if readable => "use",
        _ if wearable => "equip",
        _ if part(host, stack, "minecraft:consumable").is_some() => "use",
        _ => "",
    };
    let name = host.hover_name(stack);
    let label = match part(host, stack, "minecraft:custom_data") {
        Some(Tag::Compound(data)) => variant_label(&name, saga_protocol::locale::finish(&word(&data, "saga_make"))),
        _ => name.clone(),
    };
    let nutrition = if KINDS[kind].0 == "food" { nutrition(host, stack).unwrap_or(0) } else { 0 };
    Look { id, search_name: label.to_lowercase(), name, label, kind, nutrition, damage: damage(host, stack), what: what.clone(), act }
}

pub(crate) fn variant_label(name: &str, make: &str) -> String {
    if make.is_empty() { name.into() } else { format!("{name} · {make}") }
}

fn nutrition(host: &dyn ClientHost, stack: &ItemStack) -> Option<u32> {
    let Tag::Compound(c) = part(host, stack, "minecraft:food")? else { return None };
    Some(number(c.get(&"nutrition".into())) as u32)
}

fn number(tag: Option<&Tag>) -> f64 {
    match tag {
        Some(Tag::Byte(n)) => f64::from(*n),
        Some(Tag::Short(n)) => f64::from(*n),
        Some(Tag::Int(n)) => f64::from(*n),
        Some(Tag::Long(n)) => *n as f64,
        Some(Tag::Float(n)) => f64::from(f32::from_bits(*n)),
        Some(Tag::Double(n)) => f64::from_bits(*n),
        _ => 0.0,
    }
}

fn word(c: &Compound, key: &str) -> String {
    match c.get(&key.into()) {
        Some(Tag::String(s)) => s.to_string().unwrap_or_default(),
        _ => String::new(),
    }
}

pub(crate) fn short(n: f64) -> String {
    format!("{}", (n * 10.0).round() / 10.0).replace('.', tr(",", "."))
}

pub(crate) fn signed_short(delta: f64) -> Option<String> {
    if delta.abs() < 0.05 {
        return None;
    }
    if delta > 0.0 { Some(format!("+{}", short(delta))) } else { Some(format!("−{}", short(-delta))) }
}

/// Сколько вещь прибавляет к свойству того, кто её держит или носит.
pub(crate) fn bonus(host: &dyn ClientHost, stack: &ItemStack, what: &str) -> f64 {
    let mods = match part(host, stack, "minecraft:attribute_modifiers") {
        Some(Tag::List(l)) => l,
        Some(Tag::Compound(c)) => match c.get(&"modifiers".into()) {
            Some(Tag::List(l)) => l.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mine = mods.iter().filter_map(|m| match m {
        Tag::Compound(c) if word(c, "type").trim_start_matches("minecraft:") == what => Some(number(c.get(&"amount".into()))),
        _ => None,
    });
    // У пустого списка сумма f64 равна −0. В лавке нулевую защиту показываем явно.
    mine.fold(0., |total, amount| total + amount)
}

pub(crate) fn damage(host: &dyn ClientHost, stack: &ItemStack) -> f64 {
    bonus(host, stack, "attack_damage")
}

/// Скорость удара — свойство оружия до учёта навыка, вида удара и подгонки кузнеца.
pub(crate) fn pace(modifier: f64) -> String {
    format!("{}", ((4. + modifier) * 100.).round() / 100.).replace('.', tr(",", "."))
}

/// Числа вещи читаем с конкретного экземпляра, включая работу мастера.
fn numbers(host: &dyn ClientHost, stack: &ItemStack, wears_out: bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let (hit, armor) = (damage(host, stack), bonus(host, stack, "armor"));
    if hit > 0.0 {
        out.push((tr("Урон", "Damage"), short(hit + 1.0)));
    }
    if armor > 0.0 {
        out.push((tr("Защита", "Armor"), short(armor)));
    }
    let speed = bonus(host, stack, "attack_speed");
    if speed != 0. {
        out.push((tr("Темп удара", "Attack speed"), pace(speed)));
    }
    if let Some(diff) = signed_short(bonus(host, stack, "movement_speed") * 100.) {
        out.push((tr("Скорость бега", "Run speed"), format!("{diff}%")));
    }
    if let Some(n) = nutrition(host, stack) {
        out.push((tr("Лечит", "Healing"), n.to_string()));
    }
    if wears_out
        && let most = number(part(host, stack, "minecraft:max_damage").as_ref()) as i64
        && most > 0
    {
        let left = (most - i64::from(stack.damage())).max(0);
        out.push((tr("Прочность", "Durability"), format!("{left} / {most}")));
    }
    if let Some(Tag::Compound(data)) = part(host, stack, "minecraft:custom_data") {
        let make = word(&data, "saga_make");
        if !make.is_empty() {
            out.push((tr("Отделка", "Finish"), saga_protocol::locale::finish(&make).to_owned()));
        }
        if let Some(t) = temper_of(&data) {
            out.push((tr("Ковка", "Forging"), t.into()));
        }
    }
    out
}

fn temper_of(data: &Compound) -> Option<&'static str> {
    let old = word(data, "saga_temper");
    let balance = word(data, "saga_balance");
    let silver = data.get(&"saga_silver".into()).map_or(old == "silver", |t| number(Some(t)) != 0.);
    match (if balance.is_empty() { old.as_str() } else { &balance }, silver) {
        ("light", true) => Some(tr("Облегчённый, серебро", "Light, silvered")),
        ("heavy", true) => Some(tr("Утяжелённый, серебро", "Heavy, silvered")),
        ("light", false) => Some(tr("Облегчённый (+скорость)", "Light (+speed)")),
        ("heavy", false) => Some(tr("Утяжелённый (+урон)", "Heavy (+damage)")),
        (_, true) => Some(tr("Посеребрённый (+нежить)", "Silvered (vs. undead)")),
        _ => None,
    }
}

/// Описание вещи: `item.<мод>.<имя>.about` из перевода, иначе то, что написано на самой вещи.
fn lore(host: &dyn ClientHost, stack: &ItemStack) -> String {
    let id = stack.item().id(host);
    if let Some(about) = host.translate(&format!("item.{}.about", id.replacen(':', ".", 1))) {
        return about;
    }
    let lines = stack.lore(host);
    lines.iter().filter_map(|l| host.text_string(l).ok()).collect::<Vec<_>>().join(" ")
}

/// У обычных вещей описания нет: говорим, на что они годятся.
fn plain(kind: usize) -> &'static str {
    match KINDS[kind].0 {
        "weapon" => tr("Простое оружие, без клейма мастера.", "A plain weapon with no maker's mark."),
        "armor" => tr("Простой доспех. Не красит, зато бережёт.", "Plain armor. Nothing fancy, but it keeps you in one piece."),
        "food" => tr("Еда. Подкрепляет и возвращает силы.", "A bite to eat to get your strength back."),
        "potion" => tr("Зелье. Пить до дна.", "A potion. Drink it all."),
        "herb" => tr("Трава. Пригодится лекарю.", "An herb. A healer might have a use for it."),
        "trophy" => tr("Добыча. Кто-нибудь да купит.", "A trophy. Someone will buy it."),
        "quest" => tr("Нужно для дела. Терять нельзя.", "Needed for a quest. Best keep it safe."),
        _ => tr("Вещь как вещь.", "Nothing unusual about it."),
    }
}

pub fn describe(host: &dyn ClientHost, stack: &ItemStack) -> String {
    let own = lore(host, stack);
    if own.is_empty() { plain(kind(host, stack)).into() } else { own }
}

/// Округ, откуда украдена вещь, если на ней есть пометка `saga_stolen`.
pub fn stolen_from(host: &dyn ClientHost, stack: &ItemStack) -> Option<String> {
    let Some(Tag::Compound(data)) = part(host, stack, "minecraft:custom_data") else { return None };
    let Some(Tag::Compound(s)) = data.get(&"saga_stolen".into()) else { return None };
    // В старых вещах name записано на языке кражи. Если область уже
    // недоступна, показываем лишь метку, без чужой подписи и служебного ID.
    let area = word(s, "area");
    Some(host.translate(&format!("area.{}", area.replacen(':', ".", 1))).unwrap_or_default())
}

/// Ячейка-значок с общим числом. Длинное число выходит за край вправо, к имени.
fn picture(p: &mut Pen, host: &dyn ClientHost, stack: &ItemStack, count: u32, [x, y]: [f32; 2]) -> (f32, bool) {
    p.picture("slot", [x, y], [18.0, 18.0], None);
    p.d.item_stack(stack, [x + 1.0, y + 1.0], 16.0);
    let data = part(host, stack, "minecraft:custom_data");
    let stolen = matches!(&data, Some(Tag::Compound(data)) if matches!(data.get(&"saga_stolen".into()), Some(Tag::Compound(_))));
    if stolen {
        p.d.fill([x + 2.0, y + 2.0, 3.0, 3.0], 0xFFED_8140);
    }
    if let Some(Tag::Compound(data)) = data
        && (data.contains_key(&"saga_make".into()) || temper_of(&data).is_some())
    {
        p.d.fill([x + 13.0, y + 2.0, 3.0, 3.0], 0xFF88_C8F0);
    }
    (quantity(p, i64::from(count), [x, y]), stolen)
}

/// Сколько места за значком заняло число сверх обычной ширины.
pub fn quantity(p: &mut Pen, count: i64, [x, y]: [f32; 2]) -> f32 {
    if count <= 1 {
        return 0.0;
    }
    let n = count.to_string();
    let width = p.width(&n);
    let at = (x + 18.0 - width).max(x - 1.0);
    p.outlined(&n, [at, y + 10.0], TEXT);
    (at + width - x - 18.0).max(0.0)
}

/// Имя в одну или две строки рядом со значком.
pub(super) fn label(p: &mut Pen, name: &str, [x, y]: [f32; 2], room: f32, color: u32) {
    let mut lines: Vec<_> = p.wrap(name, room).into_iter().map(|l| (l, color)).collect();
    p.limit_lines(&mut lines, room, 20.);
    let first = y + if lines.len() > 1 { 1.0 } else { 6.0 };
    for (k, (line, color)) in lines.iter().enumerate() {
        p.text(line, [x, first + k as f32 * 10.0], *color);
    }
}

/// В узкой строке пометка уходит под имя, оставляя справа место для номера ячейки.
pub(super) fn stack_label(p: &mut Pen, name: &str, [x, y]: [f32; 2], room: f32, on: bool, stolen: bool) {
    let color = if on { BRIGHT } else { TEXT };
    if !stolen {
        return label(p, name, [x, y], room, color);
    }
    const COPPER: u32 = 0xFFD9_8C65;
    let mark = tr("чужое", "stolen");
    if p.width(name) + 6. + p.width(mark) <= room {
        p.text(name, [x, y + 6.], color);
        p.right(mark, [x + room, y + 6.], COPPER);
    } else {
        let name = p.fit(name, room);
        p.text(&name, [x, y + 1.], color);
        p.text(mark, [x, y + 11.], COPPER);
    }
}

pub fn is_chest(kind: &str) -> bool {
    kind.starts_with("minecraft:generic_") || kind == "minecraft:shulker_box" || kind == "minecraft:hopper"
}

fn bag_rows<'a>(items: impl Iterator<Item = (usize, &'a str)>, sort: usize, query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    items.enumerate().filter_map(|(i, (kind, name))| ((sort == 0 || kind == sort) && name.contains(&needle)).then_some(i)).collect()
}

impl Screen {
    fn search_field(&mut self, p: &mut Pen, [x, y, w, h]: Rect) {
        let field = [x, y, w, h];
        p.frame("well", field);
        self.hit(p, field, Act::Search);
        let empty = self.query.is_empty();
        if empty && !self.searching {
            p.text(tr("Поиск…", "Search…"), [x + 5., y + 4.], FAINT);
            p.right("/", [x + w - 5., y + 4.], BRONZE);
            return;
        }
        // В длинном запросе виден конец строки с местом ввода.
        let mut tail = self.query.as_str();
        let mut width = p.width(tail);
        while width > w - 22. && !tail.is_empty() {
            let c = tail.chars().next().unwrap();
            width -= p.width(&tail[..c.len_utf8()]);
            tail = &tail[c.len_utf8()..];
        }
        p.text(tail, [x + 5., y + 4.], TEXT);
        if self.searching {
            p.d.fill([x + 2., y + h - 1., w - 4., 1.], BRONZE);
            p.d.fill([x + 6. + width, y + 3., 1., 10.], GOLD);
        }
        let clear = [x + w - 14., y, 14., h];
        p.center("×", [x + w - 7., y + 4.], if inside(clear, p.mouse) { BRIGHT } else { BRONZE });
        self.hit(p, clear, Act::ClearSearch);
    }

    pub fn bag(&mut self, p: &mut Pen, host: &dyn ClientHost, v: &Value, r: Rect) {
        let all = self.goods.clone();
        // Виды: пустые тусклые, выбранный подписан.
        for (i, (_, (ru, en), icon)) in KINDS.iter().enumerate() {
            let cell = [r[0] + i as f32 * 21.0, r[1] - 1.0, 20.0, 20.0];
            let some = i == 0 || all.iter().any(|t| t.look.kind == i);
            p.frame(if i == self.sort { "tab_on" } else { "tab" }, cell);
            if let Some(key) = Identifier::parse(icon).ok().and_then(|id| host.item_key(&id)) {
                p.d.item(key, [cell[0] + 2.0, cell[1] + 2.0], 16.0);
            }
            if !some {
                p.d.fill([cell[0] + 1.0, cell[1] + 1.0, 18.0, 18.0], fade(GRAPHITE, 0.7));
            }
            if inside(cell, p.mouse) && i != self.sort {
                self.tips.push((tr(ru, en).to_string(), GOLD));
            }
            self.hit(p, cell, Act::Kind(i));
        }
        let shown = bag_rows(all.iter().map(|t| (t.look.kind, t.look.search_name.as_str())), self.sort, &self.query);
        let head = r[0] + 21.0 * KINDS.len() as f32 + 5.0;
        let room = r[0] + r[2] - head;
        let (ru, en) = KINDS[self.sort].1;
        let name = tr(ru, en);
        let width = if room >= p.width(name) + 76. {
            p.text(name, [head, r[1] + 5.], GOLD);
            (room - p.width(name) - 8.).min(116.)
        } else {
            room
        };
        self.search_field(p, [r[0] + r[2] - width, r[1] + 1., width, 16.]);

        let (top, tall) = (r[1] + 23.0, r[3] - 23.0);
        let wide = r[2] >= 296.0;
        let mut rest = [r[0], top, r[2], tall];
        if wide {
            let box_ = [r[0] + r[2] - 78.0, top, 78.0, tall];
            self.worn(p, host, &all, box_);
            rest[2] -= 84.0;
        }
        let half = (rest[2] * 0.49).floor().min(rest[2] - 102.0).max(78.0);
        let well = [rest[0] - 2.0, top, half, tall];
        p.frame("well", well);
        let acts = shown.iter().map(|i| if all[*i].act().is_empty() { Act::Refused } else { Act::Item(*i) }).collect();
        let area = [well[0] + 2.0, top + 2.0, half - 4.0, ((tall - 4.0) / ROW).floor() * ROW];
        let hand = host.local_player().and_then(|me| me.selected_slot(host));
        for (i, r, on) in self.rows(p, 0, area, &vec![ROW; shown.len()], acts) {
            let t = &all[shown[i]];
            let (extra, stolen) = picture(p, host, t.stack(), t.count, [r[0] + 2.0, r[1] + 1.0]);
            let end = r[0] + r[2] - 4.0;
            if let Some(n) = t.slot.filter(|n| *n == 40 || *n >= 44) {
                let n = if n == 40 { hand.unwrap_or(0) } else { n - 44 };
                p.right(&local_format!("{}л", "{}L", n + 1), [end, r[1] + 6.0], GOLD);
            } else if t.worn() {
                p.icon("done", [end - 7.0, r[1] + 6.0]);
            } else if let Some(n) = t.slot.filter(|n| *n < 9) {
                p.right(&(n + 1).to_string(), [end, r[1] + 6.0], if hand == Some(n) { GOLD } else { DIM });
            }
            let partner = t.slot.filter(|n| *n < 9).and_then(|n| {
                let left = if hand == Some(n) { 40 } else { 44 + n };
                all.iter().find(|other| other.slot == Some(left))
            });
            if let Some(left) = partner {
                p.d.item_stack(left.stack(), [end - 23.0, r[1] + 3.0], 14.0);
                if inside(r, p.mouse) {
                    self.tips.push((format!("{} + {}", t.look.name, left.look.name), GOLD));
                }
            }
            let room = end - r[0] - if partner.is_some() { 50.0 } else { 36.0 };
            stack_label(p, &t.look.label, [r[0] + 24.0 + extra, r[1]], room - extra, on, stolen);
        }
        if shown.is_empty() {
            let label = if self.query.trim().is_empty() { tr("Пусто", "Empty") } else { tr("Не найдено", "No matches") };
            p.center(label, [well[0] + half / 2.0, top + 14.0], FAINT);
        }
        let x = well[0] + half + 7.0;
        if let Some(&n) = shown.get(self.selected(0)) {
            self.about(p, host, v, n, [x, top, rest[0] + rest[2] - x, tall]);
        }
        self.things = shown;
    }

    /// Выбранная вещь: вид, описание, числа, цена и что сделает щелчок.
    fn about(&mut self, p: &mut Pen, host: &dyn ClientHost, v: &Value, n: usize, r: Rect) {
        let goods = self.goods.clone();
        let t = &goods[n];
        p.frame("well", [r[0], r[1], 36.0, 36.0]);
        p.d.item_stack(t.stack(), [r[0] + 2.0, r[1] + 2.0], 32.0);
        let mut y = r[1] + 2.0;
        let mut title: Vec<_> = p.wrap(&t.look.name, r[2] - 41.).into_iter().map(|l| (l, GOLD)).collect();
        if title.len() > 3 && inside([r[0], r[1], r[2], 36.], p.mouse) {
            self.tips.push((t.look.name.clone(), BRIGHT));
        }
        p.limit_lines(&mut title, r[2] - 41., 30.);
        for (line, color) in title {
            p.text(&line, [r[0] + 41.0, y], color);
            y += 11.0;
        }
        if y < r[1] + 30.0 {
            let (ru, en) = KINDS[t.look.kind].1;
            let line = p.fit(tr(ru, en), r[2] - 41.0);
            p.text(&line, [r[0] + 41.0, y], DIM);
        }
        y = r[1] + 41.0;
        let hands = t.handheld() && !t.worn();
        let floor = r[1] + r[3]
            - if hands {
                44.0
            } else if t.act().is_empty() {
                0.
            } else {
                20.
            };
        // Без песочницы вещи не изнашиваются.
        let mut facts = numbers(host, t.stack(), v["sandbox"] == true);
        let price = &v["prices"][t.look.id.as_str()];
        if price.is_number() {
            facts.push((tr("При продаже", "Sell price"), local_format!("около {} з.", "about {} gold", money(int(price)))));
        }
        let current = t.worn_at(host).or_else(|| if hands { host.local_player()?.selected_slot(host) } else { None });
        if !t.worn()
            && let Some(old) = self.goods.iter().find(|other| current.is_some() && other.slot == current && other.look.what != t.look.what)
        {
            let line = p.fit(&local_format!("Сейчас: {}", "Equipped: {}", old.look.name), r[2]);
            p.text(&line, [r[0], y], GOLD);
            y += 10.0;
            let stat = if hands { "attack_damage" } else { "armor" };
            let delta = bonus(host, t.stack(), stat) - bonus(host, old.stack(), stat);
            if let Some(diff) = signed_short(delta) {
                facts.insert(0, (if hands { tr("К урону", "Damage") } else { tr("К защите", "Armor") }, diff));
            }
        }
        let lore = describe(host, t.stack());
        let mut lines: Vec<_> = p.wrap(&lore, r[2] - 7.).into_iter().filter(|l| !l.is_empty()).map(|l| (l, TEXT)).collect();
        if let Some(area_name) = stolen_from(host, t.stack()) {
            let mark = if area_name.is_empty() {
                tr("Чужое", "Stolen").to_string()
            } else {
                local_format!("Чужое · {area_name}", "Stolen · {area_name}")
            };
            lines.insert(0, (p.fit(&mark, r[2] - 7.), 0xFFED_8140));
        }
        let id = format!("{}:{:?}:{}", t.look.id, t.slot, t.key);
        self.item_details(p, &id, [r[0], y, r[2], floor - y], lines, facts);
        if hands {
            let active = host.local_player().and_then(|me| me.selected_slot(host)).unwrap_or(0);
            let tags = host.tags();
            let two = |thing: &Thing| {
                Identifier::parse(text(&v["two_handed"]))
                    .ok()
                    .and_then(|id| tags.key(&id))
                    .and_then(|tag| tags.is_in_tag(thing.stack().item(), tag))
                    == Some(true)
            };
            let focus = t.look.id.contains("staff") && panel(host)[active].as_ref().is_some_and(|s| spell(host, s).is_some());
            let blocked = (two(t) && !focus) || self.goods.iter().any(|x| x.slot == Some(active) && two(x));
            let shield = t.look.id.contains("shield");
            for (i, title) in [tr("В правую руку", "Right hand"), tr("В левую руку", "Left hand")].into_iter().enumerate()
            {
                let cell = [r[0], floor + 11.0 + 16.0 * i as f32, r[2], 15.0];
                if i == 0 && (shield || t.slot == Some(active)) {
                    continue;
                }
                if i == 1 && blocked {
                    continue;
                }
                self.button(p, cell, title, GOLD, Act::Hand(i == 1));
            }
            let title = if two(t) && !focus {
                tr("Обе руки", "Both hands").into()
            } else {
                local_format!("Ячейка {}", "Slot {}", active + 1)
            };
            p.text(&title, [r[0], floor], DIM);
            return;
        }
        let label = match t.act() {
            "equip" if KINDS[t.look.kind].0 == "weapon" => tr("Взять в руку", "Wield"),
            "equip" => tr("Надеть", "Equip"),
            "unequip" => tr("Снять", "Unequip"),
            "use" if KINDS[t.look.kind].0 == "food" => tr("Съесть", "Eat"),
            "use" if t.look.id.contains(":book_") || t.look.id.contains(":note_") => tr("Читать", "Read"),
            "use" if t.look.id == "common:map" || t.look.id.starts_with("common:map_") => tr("Открыть карту", "Open map"),
            "use" => tr("Применить", "Use"),
            _ => return,
        };
        self.button(p, [r[0], floor + 4., r[2], 16.], label, GOLD, Act::Item(n));
    }

    /// Числа видны при прокрутке описания. Если места мало, листаем всё вместе.
    pub(super) fn item_details(
        &mut self,
        p: &mut Pen,
        id: &str,
        [x, y, w, h]: Rect,
        mut lines: Vec<(String, u32)>,
        facts: Vec<(&str, String)>,
    ) {
        let color = |name: &str| if name == tr("Ковка", "Forging") { 0xFF9C_CCF2 } else { TEXT };
        let fits = facts.iter().all(|(name, n)| p.width(name) + 5. + p.width(n) <= w);
        let room = h - facts.len() as f32 * 10. - 4.;
        if !fits || room < 10. {
            for (name, n) in facts {
                lines.extend(p.wrap(&format!("{name}  {n}"), w - 7.).into_iter().map(|l| (l, color(name))));
            }
            self.description(p, id, [x, y, w, h], &lines);
        } else {
            self.description(p, id, [x, y, w, room], &lines);
            let mut at = y + (lines.len() as f32 * 10.).min((room / 10.).floor() * 10.) + 4.;
            for (name, n) in facts {
                p.text(name, [x, at], DIM);
                p.right(&n, [x + w, at], color(name));
                at += 10.;
            }
        }
    }

    /// Герой и то, что на нём надето.
    fn worn(&mut self, p: &mut Pen, host: &dyn ClientHost, all: &[Thing], r: Rect) {
        p.frame("well", r);
        let tall = r[3] - 44.0;
        if let Some(player) = host.local_player() {
            let view = GuiEntityView::new(
                [r[0] + 2.0, r[1] + 2.0, r[0] + r[2] - 2.0, r[1] + tall],
                (tall / 2.4).min(56.0),
                0.0625,
                GuiEntityLook::At(p.mouse),
            );
            let _ = p.d.entity(&GuiEntity::existing(player.entity()), view);
        }
        for (i, (slot, name)) in [
            (39, tr("Шлем", "Helmet")),
            (38, tr("Нагрудник", "Chestplate")),
            (37, tr("Поножи", "Leggings")),
            (36, tr("Сапоги", "Boots")),
            (40, tr("Левая рука", "Left hand")),
            (41, tr("Рубаха", "Shirt")),
            (42, tr("Штаны", "Trousers")),
            (43, tr("Обувь", "Shoes")),
        ]
        .into_iter()
        .enumerate()
        {
            let shift = 1.5;
            let at = [r[0] + shift + (i % 4) as f32 * 19.0, r[1] + tall + 2.0 + (i / 4) as f32 * 20.0];
            let cell = [at[0], at[1], 18.0, 18.0];
            if let Some((n, t)) = all.iter().enumerate().find(|(_, t)| t.slot == Some(slot)) {
                picture(p, host, t.stack(), t.count, at);
                self.hit(p, cell, Act::Item(n));
                if inside(cell, p.mouse) {
                    self.tips.extend([(t.look.name.clone(), GOLD), (tr("Щелчок — снять", "Click to unequip").into(), DIM)]);
                }
            } else {
                p.picture("slot", at, [18.0, 18.0], None);
                if inside(cell, p.mouse) {
                    self.tips.push((local_format!("{name}: ничего не надето", "{name}: empty"), DIM));
                }
            }
        }
    }

    /// Сундук. Под окном живёт обычное меню игры, а вещи перекладывает движок: по стопке за щелчок.
    pub fn chest(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        let Some(menu) = host.screen_menu() else { return };
        // Пока не пришёл номер нового сундука, не обещаем, что можно брать.
        if !self.window["id"].is_number() {
            return;
        }
        self.window["state"] = menu.state_id(host).into();
        let size = menu.slot_count(host).unwrap_or(0).saturating_sub(36);
        let within: Vec<(usize, ItemStack)> =
            (0..size).filter_map(|i| Some((i, menu.slot(host, i)??))).filter(|(_, s)| spell(host, s).is_none()).collect();
        self.chest_rows(p, host, &within);
    }

    pub(super) fn chest_rows(&mut self, p: &mut Pen, host: &dyn ClientHost, within: &[(usize, ItemStack)]) {
        let title = text(&self.window["title"]).to_string();
        let theft = self.window["theft"] == true;
        let (one, whole, accent) = if theft {
            (tr("Украсть", "Steal"), tr("Украсть всё", "Steal all"), RED)
        } else {
            (tr("Взять", "Take"), tr("Взять всё", "Take all"), GREEN)
        };
        let hint = if within.is_empty() {
            tr("Щелчок — положить   ·   Esc — закрыть", "Click to store   ·   Esc to close")
        } else if theft {
            tr(
                "Щелчок — украсть или положить   ·   R — украсть всё   ·   Esc — закрыть",
                "Click to steal or store   ·   R to steal all   ·   Esc to close",
            )
        } else {
            tr(
                "Щелчок — взять или положить   ·   R — взять всё   ·   Esc — закрыть",
                "Click to take or store   ·   R to take all   ·   Esc to close",
            )
        };
        let r = self.panel(p, [420.0, 236.0], if title.is_empty() { tr("Сундук", "Chest") } else { &title }, hint);
        let half = ((r[2] - 6.0) / 2.0).floor();
        let (top, tall) = (r[1] + 10.0, r[3] - 23.0);
        let all = self.goods.clone();
        let own: Vec<usize> = (0..all.len()).filter(|i| !all[*i].worn()).collect();
        let lens = [within.len(), own.len()];
        if lens[self.focus] == 0 && lens[1 - self.focus] > 0 {
            self.focus = 1 - self.focus;
        }
        self.whole = within.iter().map(|(i, _)| *i).collect();
        for side in 0..2 {
            let x = r[0] + side as f32 * (half + 6.0);
            p.text(if side == 0 { tr("Внутри", "Contents") } else { tr("Твои вещи", "Inventory") }, [x + 2.0, top - 8.0], GOLD);
            if side == 0 && lens[0] > 0 {
                let wide = p.width(whole);
                let hit = [x + half - wide - 6.0, top - 10.0, wide + 6.0, 11.0];
                let over = inside(hit, p.mouse);
                p.text(whole, [hit[0] + 3.0, top - 8.0], if over { BRIGHT } else { accent });
                self.hit(p, hit, Act::Whole);
            }
            let well = [x, top + 2.0, half, tall - 2.0];
            p.frame("well", well);
            if lens[side] == 0 {
                p.center(tr("Пусто", "Empty"), [x + half / 2.0, well[1] + 14.0], FAINT);
                continue;
            }
            let acts =
                if side == 0 { within.iter().map(|(i, _)| Act::Move(*i)).collect() } else { own.iter().map(|i| Act::Stow(*i)).collect() };
            let area = [x + 2.0, well[1] + 2.0, half - 4.0, ((well[3] - 4.0) / ROW).floor() * ROW];
            for (i, r, on) in self.rows(p, side, area, &vec![ROW; lens[side]], acts) {
                let (stack, count, name) = if side == 0 {
                    let s = &within[i].1;
                    (s, s.count(), host.hover_name(s))
                } else {
                    let t = &all[own[i]];
                    (t.stack(), t.count, t.look.label.clone())
                };
                let (extra, stolen) = picture(p, host, stack, count, [r[0] + 2.0, r[1] + 1.0]);
                stack_label(p, &name, [r[0] + 24.0 + extra, r[1]], r[2] - 28.0 - extra, on, stolen);
            }
        }
        if self.selected(self.focus) < lens[self.focus] {
            let line = if self.focus == 0 { one } else { tr("Положить", "Store") };
            p.center(line, [r[0] + r[2] / 2.0, r[1] + r[3] - 9.0], if self.focus == 0 && theft { RED } else { DIM });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Compound, Tag, pace, place, signed_short, temper_of};

    #[test]
    fn silver_and_balance_survive_together_and_legacy_items_still_work() {
        let mut data = Compound::new();
        data.insert("saga_temper".into(), Tag::String("silver".into()));
        assert_eq!(temper_of(&data), Some("Посеребрённый (+нежить)"));
        data.insert("saga_balance".into(), Tag::String("light".into()));
        data.insert("saga_silver".into(), Tag::Byte(1));
        assert_eq!(temper_of(&data), Some("Облегчённый, серебро"));
        assert_eq!(pace(-1.6), "2,4");
        assert_eq!(pace(-1.6 + 0.15), "2,55");
    }

    #[test]
    fn search_keeps_original_bag_indices_and_respects_the_category() {
        let items = [(1, "меч"), (4, "зелье огня"), (5, "огненная трава"), (4, "зелье маны")];
        let find = |sort, query| super::bag_rows(items.into_iter(), sort, query);
        assert_eq!(find(0, " ОГн "), [1, 2]);
        assert_eq!(find(4, "Гн"), [1]);
        assert_eq!(find(4, ""), [1, 3]);
        assert!(find(1, "огн").is_empty());
    }

    #[test]
    fn every_carried_slot_has_its_own_number() {
        let mut all: Vec<usize> = (0..=45).filter_map(place).collect();
        assert_eq!([place(5), place(8), place(36), place(45), place(1)], [Some(39), Some(36), Some(0), Some(40), None]);
        all.sort_unstable();
        assert_eq!(all, (0..=40).collect::<Vec<_>>());
    }

    #[test]
    fn delta_uses_comma_and_drops_float_tail() {
        assert_eq!(signed_short(0.30000000000000004).as_deref(), Some("+0,3"));
        assert_eq!(signed_short(-1.5000000000000002).as_deref(), Some("−1,5"));
        assert_eq!(signed_short(2.0).as_deref(), Some("+2"));
        assert_eq!(signed_short(0.01), None);
    }
}
