//! Всё имущество игрока: ячейки и запись `saga:bag…`, куда движок складывает то, что в них не вошло.
//! Одинаковые вещи — одна строка с общим числом. Список собираем, только когда что-то сменилось.
use crate::bag::{Look, look, place, spell};
use mod_api::*;
use saga_ids::ItemId;
use saga_protocol::{ChestAct, ItemAct, UiCommand};
use std::collections::HashMap;
use std::sync::Arc;

const PARTS_N: usize = 16;

pub(super) const fn raw(name: &'static str) -> OwnerAttachmentType<Compound> {
    OwnerAttachmentType::new(
        saga_protocol::attachments::SAGA_NAMESPACE,
        name,
        Compound::new,
        AttachmentCodec { encode: |c| Ok(c.clone()), decode: |c| Ok(c.clone()) },
    )
}

static GEAR: OwnerAttachmentType<Compound> = raw("gear");
static INDEX: OwnerAttachmentType<Compound> = raw("bag");
static PARTS: [OwnerAttachmentType<Compound>; PARTS_N] = [
    raw("bag0"),
    raw("bag1"),
    raw("bag2"),
    raw("bag3"),
    raw("bag4"),
    raw("bag5"),
    raw("bag6"),
    raw("bag7"),
    raw("bag8"),
    raw("bag9"),
    raw("bag10"),
    raw("bag11"),
    raw("bag12"),
    raw("bag13"),
    raw("bag14"),
    raw("bag15"),
];

/// Строка списка. `slot` — ячейка инвентаря: 0–8 панель, 36–39 доспехи снизу вверх, 40 вторая рука.
/// Вещь, которой в ячейках нет, движок узнаёт по ключу записи `key`.
#[derive(Clone)]
pub struct Thing {
    pub slot: Option<usize>,
    pub key: u32,
    pub count: u32,
    pub look: Arc<Look>,
}

impl Thing {
    pub fn worn(&self) -> bool {
        self.slot.is_some_and(|n| n >= 36)
    }

    /// Команда действия над вещью с указанием слота или ключа записи и имени вещи.
    pub fn item_command(&self, act: ItemAct, to: Option<u32>) -> UiCommand {
        UiCommand::Item {
            id: None,
            act,
            slot: self.slot.map(|n| n as u32),
            bag: self.slot.is_none().then_some(self.key),
            item: ItemId::new(self.look.id.clone()),
            to,
        }
    }

    /// Команда перекладывания этой вещи в открытый сундук.
    pub fn chest_put_command(&self) -> UiCommand {
        UiCommand::Chest {
            id: None,
            state: None,
            act: ChestAct::Put,
            slots: None,
            slot: self.slot.map(|n| n as u32),
            bag: self.slot.is_none().then_some(self.key),
            item: Some(ItemId::new(self.look.id.clone())),
        }
    }
}

fn whole(c: &Compound, key: &str) -> Option<i32> {
    match c.get(&key.into()) {
        Some(Tag::Int(n)) => Some(*n),
        _ => None,
    }
}

/// Сколько тактов при смене ячейки держим прежнюю картинку левых рук, пока сервер переносит вещи.
const HOLD_TICKS: u32 = 12;
/// Как часто без смены ячейки перечитываем закреплённые левые руки.
const GEAR_EVERY: u32 = 4;

/// Левые руки ячеек 1–9, какими их видно на панели. При смене ячейки сервер переносит вещь
/// между второй рукой и записью `gear` за один-два такта: всё это время картинка стоит как была,
/// пока новые данные не сойдутся с ней или не выйдет срок.
pub struct Steady<K, V> {
    shown: [Option<(K, V)>; 9],
    active: Option<usize>,
    since: Option<u32>,
}

impl<K, V> Default for Steady<K, V> {
    fn default() -> Self {
        Self { shown: std::array::from_fn(|_| None), active: None, since: None }
    }
}

impl<K: PartialEq, V> Steady<K, V> {
    pub fn holding(&self) -> bool {
        self.since.is_some()
    }

    /// `fresh` — что говорит игра сейчас: у выбранной ячейки вторая рука, у остальных запись.
    pub fn update(&mut self, active: Option<usize>, fresh: [Option<(K, V)>; 9], tick: u32) {
        if active != self.active {
            if self.active.is_some() && active.is_some() {
                self.since = Some(tick);
            }
            self.active = active;
        }
        if let Some(at) = self.since {
            let same = fresh.iter().zip(&self.shown).all(|(a, b)| a.as_ref().map(|a| &a.0) == b.as_ref().map(|b| &b.0));
            if !same && tick.wrapping_sub(at) < HOLD_TICKS {
                return;
            }
            self.since = None;
        }
        self.shown = fresh;
    }

    pub fn get(&self, i: usize) -> Option<&V> {
        self.shown.get(i)?.as_ref().map(|(_, v)| v)
    }

    /// В левой руке выбранной ячейки что-то есть.
    pub fn hand(&self) -> bool {
        self.active.is_some_and(|i| self.get(i).is_some())
    }
}

#[derive(Default)]
pub struct Pack {
    gear: Compound,
    /// Закреплённые левые руки из `gear`, разобранные один раз на каждое изменение записи.
    gear_hands: [Option<(ItemResource, ItemStack)>; 9],
    gear_fresh: bool,
    offhands: Steady<ItemResource, ItemStack>,
    tick: u32,
    revs: [i32; PARTS_N],
    parts: [Vec<Thing>; PARTS_N],
    cells: Vec<(usize, ItemResource, u32)>,
    looks: HashMap<ItemResource, Arc<Look>>,
    russian: bool,
    stale: bool,
    all: Arc<Vec<Thing>>,
}

impl Pack {
    fn look(&mut self, host: &dyn ClientHost, what: &ItemResource) -> Arc<Look> {
        if self.looks.len() > 4000 {
            self.looks.clear();
        }
        self.looks.entry(what.clone()).or_insert_with(|| Arc::new(look(host, what))).clone()
    }

    /// Быстрое чтение только закреплённых вещей второй руки (для мини-значков на панели 1–9).
    fn read_gear(&mut self, host: &mut dyn ClientHost, me: u128) {
        let gear = GEAR.get_existing(host, me).ok().flatten().unwrap_or_default();
        if self.gear != gear {
            self.gear = gear;
            self.stale = true;
            self.gear_fresh = false;
        }
    }

    /// Раз в такт: левые руки ячеек панели. Запись `gear` без смены ячейки читаем раз в
    /// несколько тактов, при смене ячейки и пока картинка ждёт сервер — сразу.
    /// `full` — запись уже прочитана целиком (`read`) на этом такте.
    pub fn panel(&mut self, host: &mut dyn ClientHost, me: u128, full: bool) {
        self.tick = self.tick.wrapping_add(1);
        let player = host.local_player();
        let active = player.and_then(|p| p.selected_slot(host));
        let due = active != self.offhands.active || self.offhands.holding() || self.tick % GEAR_EVERY == 0;
        if due && !full {
            self.read_gear(host, me);
        }
        if !self.gear_fresh {
            self.gear_fresh = true;
            self.gear_hands = std::array::from_fn(|i| match self.gear.get(&(44 + i).to_string().as_str().into()) {
                Some(Tag::Compound(raw)) => ItemStack::from_nbt(host, raw).map(|s| (ItemResource::of(&s), s)),
                _ => None,
            });
        }
        // Чары во второй руке — не оружие: значка для них нет.
        let live = player
            .and_then(|p| host.living(p.entity()))
            .and_then(|l| l.hand_item(host, Hand::Off))
            .filter(|s| spell(host, s).is_none())
            .map(|s| (ItemResource::of(&s), s));
        let mut live = Some(live);
        let fresh = std::array::from_fn(|i| if active == Some(i) { live.take().flatten() } else { self.gear_hands[i].clone() });
        self.offhands.update(active, fresh, self.tick);
    }

    /// Предмет левой руки для каждой из 9 ячеек нижней панели: устойчивый снимок с прошлого такта.
    pub fn hotbar_offhands(&self) -> [Option<&ItemStack>; 9] {
        std::array::from_fn(|i| self.offhands.get(i))
    }

    /// В левой руке выбранной ячейки что-то есть (тот же снимок, без мигания при смене ячейки).
    pub fn left_hand(&self) -> bool {
        self.offhands.hand()
    }

    /// Раз в такт при открытом окне: перечитывает только сменившиеся части записи.
    pub fn read(&mut self, host: &mut dyn ClientHost, me: u128) {
        self.read_gear(host, me);
        let index = INDEX.get_existing(host, me).ok().flatten();
        let revs: [i32; PARTS_N] = match index.as_ref().and_then(|c| c.get(&"rev".into())) {
            Some(Tag::IntArray(v)) => v.as_slice().try_into().unwrap_or_default(),
            _ => Default::default(),
        };
        for n in 0..PARTS_N {
            if self.revs[n] == revs[n] {
                continue;
            }
            // Часть и указатель приходят порознь: не совпали — подождём следующего такта.
            let Some(c) = PARTS[n].get_existing(host, me).ok().flatten().filter(|c| whole(c, "rev") == Some(revs[n])) else { continue };
            let Some(Tag::List(all)) = c.get(&"things".into()) else { continue };
            self.parts[n] = all.iter().filter_map(|t| self.thing(host, t)).collect();
            self.revs[n] = revs[n];
            self.stale = true;
        }
    }

    fn thing(&mut self, host: &dyn ClientHost, t: &Tag) -> Option<Thing> {
        let Tag::Compound(t) = t else { return None };
        let Some(Tag::Compound(raw)) = t.get(&"item".into()) else { return None };
        let what = ItemResource::of(&ItemStack::from_nbt(host, raw)?);
        Some(Thing { slot: None, key: whole(t, "k")? as u32, count: whole(t, "n")? as u32, look: self.look(host, &what) })
    }

    /// Внутри вида — надетое первым, еда по сытости, при равенстве по имени.
    pub fn all(&mut self, host: &dyn ClientHost) -> Arc<Vec<Thing>> {
        // Ревизия инвентаря при смене языка не меняется. Обновляем также
        // названия и ключи поиска вещей в уже прочитанных частях сумки.
        let russian = saga_protocol::locale::is_ru();
        if self.russian != russian {
            self.russian = russian;
            self.looks.clear();
            self.stale = true;
            let mut parts = std::mem::take(&mut self.parts);
            for thing in parts.iter_mut().flatten() {
                thing.look = self.look(host, &thing.look.what);
            }
            self.parts = parts;
        }
        let mut cells = cells(host);
        for n in 41..53 {
            if let Some(Tag::Compound(raw)) = self.gear.get(&n.to_string().as_str().into())
                && let Some(stack) = ItemStack::from_nbt(host, raw)
            {
                cells.push((n, ItemResource::of(&stack), stack.count()));
            }
        }
        if !self.stale && self.cells == cells {
            return self.all.clone();
        }
        let own: Vec<Thing> =
            cells.iter().map(|(n, what, count)| Thing { slot: Some(*n), key: 0, count: *count, look: self.look(host, what) }).collect();
        let mut out = merge(own.into_iter().chain(self.parts.iter().flatten().cloned()));
        out.sort_by(|a, b| {
            let by = |t: &Thing| (t.look.kind, !t.worn(), std::cmp::Reverse(t.look.nutrition));
            by(a).cmp(&by(b)).then_with(|| a.look.name.cmp(&b.look.name)).then_with(|| a.look.id.cmp(&b.look.id))
        });
        (self.cells, self.stale, self.all) = (cells, false, Arc::new(out));
        self.all.clone()
    }
}

/// Складывает одинаковое. Место строки — первое встреченное: панель, потом сумка, потом запись.
fn merge(all: impl Iterator<Item = Thing>) -> Vec<Thing> {
    let mut out: Vec<Thing> = Vec::new();
    let mut at: HashMap<ItemResource, usize> = HashMap::new();
    for t in all {
        // Оружие/щиты/фонари не склеиваем в стопки, чтобы два одинаковых кинжала можно было брать в правую и левую руку.
        if t.worn() || t.handheld() {
            out.push(t);
            continue;
        }
        match at.get(&t.look.what) {
            Some(i) => out[*i].count = out[*i].count.saturating_add(t.count),
            None => {
                at.insert(t.look.what.clone(), out.len());
                out.push(t);
            }
        }
    }
    out
}

/// Занятые ячейки игрока по порядку: панель, сумка, надетое. В чужом меню (сундук) надетого не видно.
fn cells(host: &dyn ClientHost) -> Vec<(usize, ItemResource, u32)> {
    let chest = host.screen_menu().and_then(|m| Some((m, m.slot_count(host)?.checked_sub(36)?)));
    let chest = chest.filter(|(m, _)| m.kind(host).flatten().is_some_and(|k| crate::bag::is_chest(&k)));
    let (menu, slots): (_, Vec<(usize, usize)>) = match chest {
        Some((m, from)) => (Some(m), (0..36).map(|i| (from + i, (i + 9) % 36)).collect()),
        None => (host.local_player().and_then(|p| p.container_menu(host)), (5..=45).filter_map(|i| Some((i, place(i)?))).collect()),
    };
    let Some(menu) = menu else { return Vec::new() };
    let mut out: Vec<_> = slots
        .into_iter()
        .filter_map(|(i, slot)| {
            let stack = menu.slot(host, i)??;
            spell(host, &stack).is_none().then(|| (slot, ItemResource::of(&stack), stack.count()))
        })
        .collect();
    out.sort_by_key(|(n, ..)| *n);
    out
}
