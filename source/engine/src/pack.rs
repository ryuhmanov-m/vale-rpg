//! Бесконечная сумка. Игра видит обычные ячейки игрока, а всё, что в них лишнее, лежит в записи
//! `saga:bag0…15` того же игрока: она сохраняется в одном файле с ячейками и переживает смерть.
//! Каждое перекладывание — одна сделка (`transaction`): либо сменилось всё, либо ничего.
use crate::bag::{SPELL, is_spell};
use crate::play::{Engine, note};
use crate::state;
use mod_api::serde_json;
use mod_api::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Запись разбита на части по имени вещи: перемена одной вещи не пересылает всю сумку.
pub const SHARDS: usize = 16;
/// Ячейки: панель, сумка, надетое и вторая рука.
/// 40 — настоящая левая рука. В записи лежат только остальные восемь и одежда.
const LEFT: usize = 44;
const CELLS: usize = LEFT + 9;
static GEAR: OwnerAttachmentType<Compound> =
    OwnerAttachmentType::new("saga", "gear", Compound::new, AttachmentCodec { encode: |c| Ok(c.clone()), decode: |c| Ok(c.clone()) })
        .copy_on_death();

fn clothing(id: &str) -> Option<usize> {
    match id {
        "common:work_chest" | "common:robe_chest" => Some(41),
        "common:work_legs" | "common:robe_legs" => Some(42),
        "common:work_boots" | "common:robe_boots" => Some(43),
        _ => None,
    }
}

pub fn two(host: &dyn Host, tag: &str, id: &str) -> bool {
    let Some(item) = Identifier::parse(id).ok().and_then(|i| host.item_key(&i)) else { return false };
    let tags = host.tags();
    Identifier::parse(tag).ok().and_then(|i| tags.key(&i)).and_then(|k| tags.is_in_tag(item, k)) == Some(true)
}

fn compatible(host: &dyn Host, tag: &str, right: &str, left: &str) -> bool {
    // Чары — не вещь. В левой руке посох по-прежнему служит средоточием.
    left.is_empty() || (!two(host, tag, right) && (!two(host, tag, left) || (right == SPELL && left.contains("staff"))))
}

impl Pack {
    fn left(&self, n: usize) -> usize {
        if self.active == Some(n) { 40 } else { LEFT + n }
    }

    fn id(&self, n: usize) -> &str {
        self.cells[n].as_ref().map_or("", |c| &c.id)
    }

    fn move_out(&mut self, n: usize) {
        if let Some(c) = self.cells[n].take() {
            self.put(n, None);
            self.stow(c);
        }
    }

    fn switch(&mut self, to: usize) {
        if self.active != Some(to) {
            if let Some(old) = self.active {
                let hand = self.cells[40].take();
                self.put(LEFT + old, hand);
                let next = self.cells[LEFT + to].take();
                self.put(40, next);
                self.put(LEFT + to, None);
            }
            self.active = Some(to);
            self.gear_changed = true;
        }
        // Старое сохранение или ванильное надевание правой кнопкой.
        for n in 36..=38 {
            if let Some(dest) = clothing(self.id(n)) {
                self.move_out(dest);
                let c = self.cells[n].take();
                self.put(n, None);
                self.put(dest, c);
            }
        }
    }

    fn check_pairs(&mut self, host: &dyn Host, tag: &str) {
        for n in PANEL {
            let other = self.left(n);
            if !compatible(host, tag, self.id(n), self.id(other)) {
                self.move_out(other);
            }
        }
    }

    fn gear(&self, host: &dyn Host) -> Option<Compound> {
        let mut out = Compound::new();
        if let Some(n) = self.active {
            out.insert("active".into(), Tag::Int(n as i32));
        }
        for n in 41..CELLS {
            if let Some(c) = &self.cells[n] {
                out.insert(n.to_string().as_str().into(), Tag::Compound(stack_of(host, &c.raw, c.count)?.to_nbt(host)?));
            }
        }
        Some(out)
    }
}

pub fn clothes(host: &mut dyn ServerHost, me: u128) -> [String; 3] {
    let c = GEAR.get_existing(host, me).ok().flatten().unwrap_or_default();
    std::array::from_fn(|i| match c.get(&(41 + i).to_string().as_str().into()) {
        Some(Tag::Compound(raw)) => name_of(raw).unwrap_or_default(),
        _ => String::new(),
    })
}

impl Engine {
    pub fn sync_hands(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(n) = player.selected_slot(host) else { return };
        let changed = self.live(player.uuid(), |l| {
            if l.hand != Some(n) {
                l.untidy = true;
                l.hand = Some(n);
                true
            } else {
                false
            }
        });
        if changed {
            self.temper(host, player);
        }
    }

    pub fn dress(&self, host: &mut dyn ServerHost, player: PlayerRef, slot: usize, id: &str, act: &str, to: usize) -> bool {
        if slot < 41 && act != "left" && !(act == "equip" && clothing(id).is_some()) {
            return false;
        }
        let Some(active) = player.selected_slot(host) else { return true };
        let Some(mut p) = self.pack(host, player) else { return true };
        if slot >= CELLS || id.is_empty() || p.id(slot) != id || id == SPELL {
            return true;
        }
        p.switch(active);
        if p.id(slot) != id {
            return true;
        }
        match act {
            "unequip" if slot >= 41 => p.move_out(slot),
            "equip" if slot < 36 && clothing(id).is_some() => {
                let dest = clothing(id).unwrap();
                p.move_out(dest);
                let c = p.cells[slot].take();
                p.put(slot, None);
                p.put(dest, c);
            }
            "left" if to < 9 && slot < 36 && compatible(host, &self.lib().rules.two_handed, p.id(to), id) => {
                // Если игрок нажал «В левую руку» на предмете, который уже лежит в выбранной правой ячейке,
                // ищем второй такой же экземпляр в сумке, чтобы взять пару (например, два одинаковых кинжала).
                let src = if slot == to {
                    let spare = (9..36).find(|&k| p.id(k) == id);
                    match spare {
                        Some(k) => k,
                        None => slot,
                    }
                } else {
                    slot
                };
                let dest = p.left(to);
                p.move_out(dest);
                let c = p.cells[src].take();
                p.put(src, None);
                p.put(dest, c);
            }
            _ => return true,
        }
        if host.transaction(|host, _| self.keep(host, player, p)).is_ok() {
            if slot < 9 {
                self.choose(host, player, slot as u32, "");
            }
            self.live(player.uuid(), |l| l.untidy = true);
            self.appearance(host, player);
            self.temper(host, player);
        }
        true
    }
}

const PANEL: std::ops::Range<usize> = 0..9;
const BAG: std::ops::Range<usize> = 9..36;
/// Занято больше — лишнее уходит в запись, пока не останется `CALM`. Девять ячеек всегда
/// свободны: подобранному и выданному есть куда лечь.
const CROWD: usize = 18;
const CALM: usize = 14;

/// Вещи одного вида и состава. `raw` — вещь целиком (имя и свойства) без количества.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub key: u32,
    pub id: String,
    pub raw: Compound,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shard {
    rev: i32,
    things: Arc<Vec<Thing>>,
}

/// Номера частей: по ним видно, что сменилось, не читая вещей. Последнее число — следующий ключ.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index([i32; SHARDS], i32);

fn whole(c: &Compound, key: &str) -> Option<i32> {
    match c.get(&key.into()) {
        Some(Tag::Int(n)) => Some(*n),
        _ => None,
    }
}

fn name_of(raw: &Compound) -> Option<String> {
    match raw.get(&"id".into()) {
        Some(Tag::String(s)) => s.to_string().ok(),
        _ => None,
    }
}

fn pack(s: &Shard) -> Result<Compound, AttachmentError> {
    let all = s.things.iter().map(|t| {
        Tag::Compound(
            [("k".into(), Tag::Int(t.key as i32)), ("n".into(), Tag::Int(t.count as i32)), ("item".into(), Tag::Compound(t.raw.clone()))]
                .into(),
        )
    });
    Ok([("rev".into(), Tag::Int(s.rev)), ("things".into(), Tag::List(all.collect()))].into())
}

/// Непонятная строка — ошибка всей части: лучше отказать, чем молча потерять вещь.
fn unpack(c: &Compound) -> Result<Shard, AttachmentError> {
    let bad = AttachmentError::Decode;
    let Some(Tag::List(all)) = c.get(&"things".into()) else { return Err(bad) };
    let thing = |t: &Tag| {
        let Tag::Compound(t) = t else { return None };
        let Some(Tag::Compound(raw)) = t.get(&"item".into()) else { return None };
        Some(Thing { key: whole(t, "k")? as u32, id: name_of(raw)?, raw: raw.clone(), count: u32::try_from(whole(t, "n")?).ok()? })
    };
    let things = all.iter().map(thing).collect::<Option<Vec<_>>>().ok_or(AttachmentError::Decode)?;
    let mut keys = std::collections::BTreeSet::new();
    if things.iter().any(|t| t.count == 0 || !keys.insert(t.key) || t.key as usize % SHARDS != shard_of(&t.id)) {
        return Err(bad);
    }
    Ok(Shard { rev: whole(c, "rev").ok_or(AttachmentError::Decode)?, things: Arc::new(things) })
}

const fn part(name: &'static str) -> OwnerAttachmentType<Shard> {
    OwnerAttachmentType::new("saga", name, Shard::default, AttachmentCodec { encode: pack, decode: unpack }).copy_on_death()
}

static PARTS: [OwnerAttachmentType<Shard>; SHARDS] = [
    part("bag0"),
    part("bag1"),
    part("bag2"),
    part("bag3"),
    part("bag4"),
    part("bag5"),
    part("bag6"),
    part("bag7"),
    part("bag8"),
    part("bag9"),
    part("bag10"),
    part("bag11"),
    part("bag12"),
    part("bag13"),
    part("bag14"),
    part("bag15"),
];

static INDEX: OwnerAttachmentType<Index> = OwnerAttachmentType::new(
    "saga",
    "bag",
    Index::default,
    AttachmentCodec {
        encode: |x| Ok([("rev".into(), Tag::IntArray(x.0.to_vec())), ("next".into(), Tag::Int(x.1))].into()),
        decode: |c| match c.get(&"rev".into()) {
            Some(Tag::IntArray(v)) => {
                Ok(Index(v.as_slice().try_into().map_err(|_| AttachmentError::Decode)?, whole(c, "next").ok_or(AttachmentError::Decode)?))
            }
            _ => Err(AttachmentError::Decode),
        },
    },
)
.copy_on_death();

fn shard_of(id: &str) -> usize {
    id.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)) as usize % SHARDS
}

/// Содержимое одной ячейки.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub id: String,
    pub raw: Compound,
    pub count: u32,
    pub most: u32,
}

/// У двух вещей с одним именем предел стопки может быть разным.
fn stack_limit(raw: &Compound, default: u32) -> u32 {
    let own = match raw.get(&"components".into()) {
        Some(Tag::Compound(parts)) => whole(parts, "minecraft:max_stack_size"),
        _ => None,
    };
    own.and_then(|n| u32::try_from(n).ok()).unwrap_or(default).max(1)
}

/// Стрела, которую возьмёт лук.
fn is_arrow(id: &str) -> bool {
    id.ends_with("arrow")
}

/// Всё имущество игрока на время одного дела.
#[derive(Clone)]
pub struct Pack {
    pub cells: Vec<Option<Cell>>,
    parts: [Shard; SHARDS],
    next: u32,
    /// Сколько в стопке у вещей, которым отведено место на панели.
    sizes: BTreeMap<String, u32>,
    active: Option<usize>,
    gear_changed: bool,
    touched: [bool; CELLS],
    stirred: [bool; SHARDS],
}

impl Pack {
    pub(crate) fn new(parts: [Shard; SHARDS], next: u32) -> Self {
        Self {
            active: None,
            gear_changed: false,
            cells: vec![None; CELLS],
            parts,
            next,
            sizes: BTreeMap::new(),
            touched: [false; CELLS],
            stirred: [false; SHARDS],
        }
    }

    fn put(&mut self, n: usize, cell: Option<Cell>) {
        self.cells[n] = cell.filter(|c| c.count > 0);
        self.touched[n] = true;
    }

    fn things(&mut self, shard: usize) -> &mut Vec<Thing> {
        self.stirred[shard] = true;
        Arc::make_mut(&mut self.parts[shard].things)
    }

    pub fn stored(&self) -> impl Iterator<Item = &Thing> {
        self.parts.iter().flat_map(|p| p.things.iter())
    }

    fn has_same(&self, c: &Cell) -> bool {
        self.parts[shard_of(&c.id)].things.iter().any(|t| t.raw == c.raw)
    }

    /// В запись. Предела нет.
    pub(crate) fn store(&mut self, c: Cell) {
        let shard = shard_of(&c.id);
        let mut left = c.count;
        for t in self.things(shard).iter_mut().filter(|t| t.raw == c.raw) {
            let add = left.min(i32::MAX as u32 - t.count);
            t.count += add;
            left -= add;
            if left == 0 {
                return;
            }
        }
        // Количество в NBT — положительный Int. Ключ использует все 32 бита.
        while left > 0 {
            let key = self.next.wrapping_mul(SHARDS as u32) + shard as u32;
            self.next = self.next.wrapping_add(1) % (u32::MAX / SHARDS as u32 + 1);
            if self.parts[shard].things.iter().any(|t| t.key == key) {
                continue;
            }
            let count = left.min(i32::MAX as u32);
            self.things(shard).push(Thing { key, id: c.id.clone(), raw: c.raw.clone(), count });
            left -= count;
        }
    }

    /// Из записи: не больше `most` штук вещи с этим ключом.
    pub fn fetch(&mut self, key: u32, most: u32) -> Option<(Compound, u32)> {
        let shard = key as usize % SHARDS;
        let at = self.parts[shard].things.iter().position(|t| t.key == key)?;
        let all = self.things(shard);
        let n = all[at].count.min(most);
        all[at].count -= n;
        let raw = if all[at].count == 0 { all.remove(at).raw } else { all[at].raw.clone() };
        Some((raw, n))
    }

    pub fn vacant(&self) -> Option<usize> {
        BAG.into_iter().find(|n| self.cells[*n].is_none())
    }

    fn crowd(&self) -> usize {
        BAG.into_iter().filter(|n| self.cells[*n].is_some()).count()
    }

    /// В песочнице и творческом режиме нет автоматического переноса в запись.
    /// Если награда не помещается, оставляем её целиком до следующей попытки.
    pub fn give_in_slots(&mut self, mut c: Cell) -> Result<(), ()> {
        for same in [true, false] {
            for n in 0..36 {
                let have = match &self.cells[n] {
                    Some(x) if same && x.raw == c.raw => x.count,
                    None if !same => 0,
                    _ => continue,
                };
                let put = c.count.min(c.most.saturating_sub(have));
                if put > 0 {
                    self.put(n, Some(Cell { count: have + put, ..c.clone() }));
                    c.count -= put;
                    if c.count == 0 {
                        return Ok(());
                    }
                }
            }
        }
        Err(())
    }

    /// Кладёт вещи в сумку: к таким же, в свободную ячейку или в запись.
    pub fn stow(&mut self, mut c: Cell) {
        if self.has_same(&c) {
            return self.store(c);
        }
        for n in BAG {
            let Some(there) = &self.cells[n] else { continue };
            if there.raw == c.raw && there.count < there.most {
                let add = c.count.min(there.most - there.count);
                let more = Cell { count: there.count + add, ..there.clone() };
                self.put(n, Some(more));
                c.count -= add;
                if c.count == 0 {
                    return;
                }
            }
        }
        while c.count > 0 {
            let free = if self.crowd() < CROWD { self.vacant() } else { None };
            let Some(n) = free else { return self.store(c) };
            let add = c.count.min(c.most.max(1));
            self.put(n, Some(Cell { count: add, ..c.clone() }));
            c.count -= add;
        }
    }

    /// Берёт из сумки вещь по имени, не больше `most`: из ячеек, потом из записи.
    fn draw(&mut self, id: &str, most: u32) -> Option<(Compound, u32)> {
        let cell = BAG.into_iter().find(|n| self.cells[*n].as_ref().is_some_and(|c| c.id == id)).map(Ok);
        let at = cell.or_else(|| self.parts[shard_of(id)].things.iter().find(|t| t.id == id).map(|t| Err(t.key)))?;
        self.pull(at, most)
    }

    /// Порядок в сумке. `panel` — что игрок сам положил на панель; остальное с неё уходит в сумку.
    pub fn settle(&mut self, panel: &mut [String]) {
        for n in PANEL {
            let there = self.cells[n].clone();
            match there {
                Some(c) if c.id == SPELL => panel[n].clear(),
                Some(c) if c.id != panel[n] => {
                    panel[n].clear();
                    self.put(n, None);
                    self.stow(c);
                }
                // Стопка на панели пополняется из сумки, пока там есть такие же.
                Some(mut c) => {
                    while c.count < c.most {
                        let Some((_, add)) = self.same(&c).and_then(|k| self.pull(k, c.most - c.count)) else { break };
                        c.count += add;
                        self.put(n, Some(c.clone()));
                    }
                }
                None if panel[n].is_empty() => {}
                None => {
                    let id = panel[n].clone();
                    if let Some(slot) = BAG.into_iter().find(|&i| self.id(i) == id) {
                        let c = self.cells[slot].take();
                        self.put(slot, None);
                        self.put(n, c);
                    } else {
                        let size = self.sizes.get(&id).copied().unwrap_or(1);
                        let at = self.stored().find(|t| t.id == id).map(|t| (t.key, stack_limit(&t.raw, size)));
                        if let Some((key, most)) = at
                            && let Some((raw, count)) = self.fetch(key, most)
                        {
                            self.put(n, Some(Cell { id, raw, count, most }));
                        } else {
                            panel[n].clear();
                        }
                    }
                }
            }
        }
        // Лук ищет стрелы в обычных ячейках: одна стопка всегда там.
        // Лук не видит одежду и запасные пары рук из записи.
        let mut quiver = (0..36).chain([40]).find(|&n| is_arrow(self.id(n)));
        if quiver.is_none() {
            let at = self.stored().find(|t| is_arrow(&t.id)).map(|t| (t.key, stack_limit(&t.raw, 64)));
            if let (Some((key, most)), Some(n)) = (at, self.vacant())
                && let Some((raw, count)) = self.fetch(key, most)
            {
                let id = name_of(&raw).unwrap_or_default();
                self.put(n, Some(Cell { id, raw, count, most }));
                quiver = Some(n);
            }
        }
        // То, чего в записи уже много, лежит там целиком; потом уходит лишнее.
        let crowded = self.crowd() > CROWD;
        for n in BAG.rev() {
            let Some(c) = self.cells[n].clone().filter(|c| c.id != SPELL && Some(n) != quiver) else { continue };
            if self.has_same(&c) || (crowded && self.crowd() > CALM) {
                self.put(n, None);
                self.store(c);
            }
        }
    }

    /// Где в сумке лежит точно такая же вещь: ячейка или ключ записи.
    fn same(&self, c: &Cell) -> Option<Result<usize, u32>> {
        let cell = BAG.into_iter().find(|n| self.cells[*n].as_ref().is_some_and(|x| x.raw == c.raw)).map(Ok);
        cell.or_else(|| self.parts[shard_of(&c.id)].things.iter().find(|t| t.raw == c.raw).map(|t| Err(t.key)))
    }

    fn pull(&mut self, at: Result<usize, u32>, most: u32) -> Option<(Compound, u32)> {
        match at {
            Err(key) => self.fetch(key, most),
            Ok(n) => {
                let c = self.cells[n].clone()?;
                let take = c.count.min(most);
                self.put(n, Some(Cell { count: c.count - take, ..c.clone() }));
                Some((c.raw, take))
            }
        }
    }

    pub fn count(&self, id: &str) -> u32 {
        self.cells
            .iter()
            .flatten()
            .filter(|c| c.id == id)
            .map(|c| c.count)
            .chain(self.parts[shard_of(id)].things.iter().filter(|t| t.id == id).map(|t| t.count))
            .fold(0, u32::saturating_add)
    }

    /// Сколько в сумке чистых (`hot_only == false`) или «горячих» (`hot_only == true`) вещей с этим именем.
    pub fn count_filtered(&self, id: &str, hot_only: bool, variant: u8, clock: f64, hot_ticks: f64) -> u32 {
        let fits = |raw: &Compound| crate::crime::is_hot(raw, clock, hot_ticks) == hot_only && crate::workmanship::make_id(raw) == variant;
        self.cells
            .iter()
            .flatten()
            .filter(|c| c.id == id && fits(&c.raw))
            .map(|c| c.count)
            .chain(self.parts[shard_of(id)].things.iter().filter(|t| t.id == id && fits(&t.raw)).map(|t| t.count))
            .fold(0, u32::saturating_add)
    }

    /// Забирает чистые (`hot_only == false`) или краденые (`hot_only == true`) вещи по имени.
    pub fn remove_filtered(&mut self, id: &str, most: u32, hot_only: bool, variant: u8, clock: f64, hot_ticks: f64) -> u32 {
        let fits = |raw: &Compound| crate::crime::is_hot(raw, clock, hot_ticks) == hot_only && crate::workmanship::make_id(raw) == variant;
        let mut left = most;
        let keys: Vec<u32> = self.parts[shard_of(id)].things.iter().filter(|t| t.id == id && fits(&t.raw)).map(|t| t.key).collect();
        for at in BAG.map(Ok).chain(keys.into_iter().map(Err)).chain(PANEL.chain(36..CELLS).map(Ok)) {
            if left == 0 {
                break;
            }
            if let Ok(i) = at
                && !self.cells[i].as_ref().is_some_and(|c| c.id == id && fits(&c.raw))
            {
                continue;
            }
            if let Some((_, n)) = self.pull(at, left) {
                left -= n;
            }
        }
        most - left
    }

    /// Сколько всего «горячих» краденых вещей в сумке (любых).
    pub fn count_any_hot(&self, clock: f64, hot_ticks: f64) -> u32 {
        self.cells
            .iter()
            .flatten()
            .filter(|c| crate::crime::is_hot(&c.raw, clock, hot_ticks))
            .map(|c| c.count)
            .chain(
                self.parts.iter().flat_map(|s| s.things.iter()).filter(|t| crate::crime::is_hot(&t.raw, clock, hot_ticks)).map(|t| t.count),
            )
            .fold(0, u32::saturating_add)
    }

    /// Стирает пометку `saga_stolen` со всех горячих вещей в сумке. Возвращает число очищенных штук.
    pub fn cleanse_all_stolen(&mut self, clock: f64, hot_ticks: f64) -> u32 {
        let mut cleaned = 0u32;
        for n in 0..CELLS {
            if let Some(mut c) = self.cells[n].clone()
                && crate::crime::is_hot(&c.raw, clock, hot_ticks)
                && crate::crime::clear_stolen(&mut c.raw)
            {
                cleaned = cleaned.saturating_add(c.count);
                self.put(n, Some(c));
            }
        }
        for s in 0..SHARDS {
            let any = self.parts[s].things.iter().any(|t| crate::crime::is_hot(&t.raw, clock, hot_ticks));
            if !any {
                continue;
            }
            let list = Arc::make_mut(&mut self.parts[s].things);
            for t in list.iter_mut() {
                if crate::crime::is_hot(&t.raw, clock, hot_ticks) && crate::crime::clear_stolen(&mut t.raw) {
                    cleaned = cleaned.saturating_add(t.count);
                }
            }
            self.stirred[s] = true;
        }
        cleaned
    }

    /// Помечает одну не-горячую вещь с именем `id` как краденую (после выдачи триггером из `owner`).
    pub fn mark_stolen_one(&mut self, id: &str, area: &str, area_name: &str, clock: f64, hot_ticks: f64) -> bool {
        let fits = |raw: &Compound| !crate::crime::is_hot(raw, clock, hot_ticks);
        let at = BAG
            .into_iter()
            .find(|&i| self.cells[i].as_ref().is_some_and(|c| c.id == id && fits(&c.raw)))
            .map(Ok)
            .or_else(|| self.parts[shard_of(id)].things.iter().find(|t| t.id == id && fits(&t.raw)).map(|t| Err(t.key)))
            .or_else(|| PANEL.chain(36..CELLS).find(|&i| self.cells[i].as_ref().is_some_and(|c| c.id == id && fits(&c.raw))).map(Ok));
        let Some(at) = at else { return false };
        let Some((mut raw, n)) = self.pull(at, 1) else { return false };
        if n == 0 {
            return false;
        }
        crate::crime::mark_stolen(&mut raw, area, area_name, clock);
        let most = stack_limit(&raw, 64);
        self.stow(Cell { id: id.to_string(), raw, count: n, most });
        true
    }

    /// Проверяем свойства на самой вещи. До записи ни одну стопку не приходится вынимать в мир.
    pub fn take_matching(&mut self, host: &dyn ServerHost, item: &str, most: u32) -> u32 {
        if !item.contains(['[', '#', '*']) {
            return self.remove(item, most);
        }
        let name = item.split('[').next().unwrap_or_default();
        let wanted = if item.contains('[') {
            let Some(stack) = described(host, item) else { return 0 };
            stack.components().map(Compound::from)
        } else {
            None
        };
        let fits = |id: &str, raw: &Compound| {
            if name != "*" && id != name && !name.strip_prefix('#').is_some_and(|tag| two(host, tag, id)) {
                return false;
            }
            wanted.as_ref().is_none_or(|parts| {
                stack_of(host, raw, 1).is_some_and(|stack| {
                    parts.iter().all(|(k, v)| k.to_string().is_ok_and(|key| crate::bag::part(host, &stack, &key).as_ref() == Some(v)))
                })
            })
        };
        let mut left = most;
        let keys = self.stored().filter(|t| fits(&t.id, &t.raw)).map(|t| t.key).collect::<Vec<_>>();
        for at in BAG.map(Ok).chain(keys.into_iter().map(Err)).chain(PANEL.chain(36..CELLS).map(Ok)) {
            if left == 0 {
                break;
            }
            if let Ok(i) = at
                && !self.cells[i].as_ref().is_some_and(|c| fits(&c.id, &c.raw))
            {
                continue;
            }
            if let Some((_, n)) = self.pull(at, left) {
                left -= n;
            }
        }
        most - left
    }

    /// Забирает вещи по имени: из сумки, потом с панели, потом надетое. Возвращает, сколько вышло.
    pub fn remove(&mut self, id: &str, most: u32) -> u32 {
        let mut left = most;
        while left > 0 {
            let Some((_, n)) = self.draw(id, left) else { break };
            left -= n;
        }
        for n in PANEL.chain(36..CELLS) {
            let Some(c) = self.cells[n].clone().filter(|c| c.id == id && left > 0) else { continue };
            let take = c.count.min(left);
            self.put(n, Some(Cell { count: c.count - take, ..c }));
            left -= take;
        }
        most - left
    }
}

/// Внешние запятые отделяют компоненты. Содержимое каждого читает сам Horizon.
fn described(host: &dyn ServerHost, item: &str) -> Option<ItemStack> {
    let Some((name, body)) = item.split_once('[') else {
        return Some(ItemStack::of(host.item_key(&Identifier::parse(item).ok()?)?));
    };
    let body = body.strip_suffix(']')?;
    let (mut quote, mut depth, mut escape, mut start) = (None, 0u32, false, 0);
    let mut parts = Vec::new();
    for (i, c) in body.char_indices().chain([(body.len(), ',')]) {
        if escape {
            escape = false;
            continue;
        }
        if let Some(q) = quote {
            if c == '\\' {
                escape = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                let part = body[start..i].trim();
                let (key, value) = part.split_once('=').or_else(|| part.starts_with('!').then_some((part, "{}")))?;
                let key = key.trim();
                let prefix = if key.starts_with('!') { "!" } else { "" };
                let id = Identifier::parse(key.trim_start_matches('!')).ok()?;
                parts.push(format!(r#""{prefix}{id}":{value}"#));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start != body.len() + 1 {
        return None;
    }
    let id = Identifier::parse(name).ok()?;
    host.item_from_snbt(&format!(r#"{{id:"{id}",components:{{{}}}}}"#, parts.join(",")))
}

/// Без песочницы вещи не изнашиваются: ни полоски, ни строки в описании. `None` — уже так.
fn mended(host: &dyn Host, stack: &ItemStack) -> Option<ItemStack> {
    crate::bag::part(host, stack, "minecraft:max_damage")?;
    let mut stack = stack.clone();
    stack.clear_damage();
    let mut own = stack.components().map(Compound::from).unwrap_or_default();
    own.remove(&"minecraft:max_damage".into());
    own.insert("!minecraft:max_damage".into(), Tag::Compound(Compound::new()));
    stack.set_components(own).ok()?;
    Some(stack)
}

pub fn cell_of(host: &dyn Host, stack: &ItemStack) -> Option<Cell> {
    let mut raw = stack.to_nbt(host)?;
    raw.remove(&"count".into());
    let own = match crate::bag::part(host, stack, "minecraft:max_stack_size") {
        Some(Tag::Int(n)) => u32::try_from(n).ok(),
        _ => host.max_stack_size(stack.item()),
    };
    Some(Cell { id: stack.item().id(host), raw, count: stack.count(), most: own.unwrap_or(1) })
}

pub fn stack_of(host: &dyn Host, raw: &Compound, count: u32) -> Option<ItemStack> {
    let mut stack = ItemStack::from_nbt(host, raw)?;
    stack.set_count(count).ok()?;
    Some(stack)
}

fn chest_matches(v: &serde_json::Value, opened: Option<i32>, state: Option<i32>, legacy: bool) -> bool {
    let same = |field: &str, value: Option<i32>| value.is_some_and(|n| v[field].as_i64() == Some(i64::from(n)));
    (legacy || same("id", opened)) && ((legacy && v.get("state").is_none()) || same("state", state))
}

#[test]
fn chest_click_belongs_to_one_menu_and_one_revision() {
    let v = serde_json::json!({"id": 15, "state": 1});
    assert!(chest_matches(&v, Some(15), Some(1), false));
    assert!(!chest_matches(&v, Some(16), Some(1), false));
    assert!(!chest_matches(&v, Some(15), Some(2), false));
    assert!(!chest_matches(&serde_json::json!({}), Some(15), Some(1), false));
}

impl Engine {
    /// Команды пульта приходят в местную игру с правами консоли.
    /// У сетевого игрока команда видна до проверки прав, проверяем их сами.
    pub fn staging(&self, host: &dyn ServerHost, p: PlayerRef) -> bool {
        self.live(p.uuid(), |l| l.local) || p.permission_level(host).is_some_and(|level| level >= 2)
    }

    fn shards(&self, host: &mut dyn ServerHost, me: u128) -> Option<([Shard; SHARDS], Index)> {
        self.read_shards(host, me).map_err(|why| note(host, &why)).ok()
    }

    fn read_shards(&self, host: &mut dyn ServerHost, me: u128) -> Result<([Shard; SHARDS], Index), String> {
        let saved = INDEX.get_existing(host, me).map_err(|e| format!("не читается оглавление сумки: {e:?}"))?;
        let missing = saved.is_none();
        let mut index = saved.unwrap_or_default();
        let cached = self.packs.lock().unwrap().get(&me).cloned();
        // На первом чтении отличаем новую сумку от оставшихся без оглавления частей.
        // Если оглавление исчезло в игре, перечитываем с диска и пустые части тоже.
        let fresh = cached.is_none();
        let recover = missing && cached.as_ref().is_none_or(|rows| rows.iter().any(|s| s.rev != 0));
        let mut parts = cached.unwrap_or_default();
        for (n, p) in parts.iter_mut().enumerate() {
            if !fresh && !recover && p.rev == index.0[n] {
                continue;
            }
            match PARTS[n].get_existing(host, me) {
                Ok(None) if index.0[n] == 0 => *p = Shard::default(),
                Ok(Some(s)) if s.rev > 0 && (recover || s.rev == index.0[n]) && s.things.iter().all(|t| shard_of(&t.id) == n) => *p = s,
                other => return Err(format!("часть сумки {n} не читается, вещи не трогаем: {:?}", other.err())),
            }
        }
        if recover && parts.iter().any(|s| s.rev != 0) {
            index.0 = std::array::from_fn(|n| parts[n].rev);
            // Ключ состоит из номера выдачи и номера части. При обороте store пропустит занятые.
            index.1 = parts.iter().flat_map(|s| s.things.iter()).map(|t| t.key / SHARDS as u32 + 1).max().unwrap_or(0) as i32;
            INDEX.set(host, me, index.clone()).map_err(|e| format!("не удалось восстановить оглавление сумки: {e:?}"))?;
        }
        self.packs.lock().unwrap().insert(me, parts.clone());
        Ok((parts, index))
    }

    pub fn stored(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) -> u32 {
        let Some((parts, _)) = self.shards(host, player.uuid()) else { return 0 };
        let gear = GEAR.get_existing(host, player.uuid()).ok().flatten().unwrap_or_default();
        let equipped = (41..CELLS).filter_map(|n| {
            let Tag::Compound(raw) = gear.get(&n.to_string().as_str().into())? else { return None };
            (name_of(raw)?.as_str() == id).then(|| whole(raw, "count").unwrap_or(1) as u32)
        });
        parts[shard_of(id)].things.iter().filter(|t| t.id == id).map(|t| t.count).chain(equipped).fold(0, u32::saturating_add)
    }

    /// Игрок набрал команду о своих ячейках: `item replace … hotbar.N` кладёт на панель намеренно,
    /// а `clear` должен опустошать и запись, которой игра не видит.
    pub fn heard(&self, me: u128, line: &str) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["item", "replace", ..] if words.iter().any(|w| w.starts_with("hotbar.") || w.starts_with("weapon")) => {
                self.live(me, |l| l.bless = 5);
            }
            ["clear"] | ["clear", "@s" | "@p"] => self.live(me, |l| l.wipe = Some(String::new())),
            ["clear", "@s" | "@p", item] => self.live(me, |l| l.wipe = Some(item.to_string())),
            _ => {}
        }
    }

    /// `clear @s [вещь]`, набранное игроком: игра чистит ячейки, а здесь — запись.
    pub fn wipe(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str) {
        self.repack(host, player, |p| {
            for n in 41..CELLS {
                if p.cells[n].is_some() && (id.is_empty() || p.id(n) == id) {
                    p.put(n, None);
                }
            }
            let keys: Vec<u32> = p.stored().filter(|t| id.is_empty() || t.id == id).map(|t| t.key).collect();
            keys.into_iter().for_each(|k| drop(p.fetch(k, u32::MAX)));
        });
    }

    /// Очищает записи бесконечной сумки (`saga:bag0..15`, `saga:bag`), `saga:gear` и кэш частей игрока.
    pub fn clear_bag_attachments(&self, host: &mut dyn ServerHost, me: u128) {
        let _ = GEAR.remove(host, me);
        for part in &PARTS {
            let _ = part.remove(host, me);
        }
        let _ = INDEX.remove(host, me);
        self.packs.lock().unwrap().remove(&me);
    }

    /// Полная очистка инвентаря (слоты 0..=40), бесконечной сумки (`saga:bag0..15`, `saga:bag`) и `saga:gear` для «Новой игры».
    pub fn clear_all_storage(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        for slot in 0..=40 {
            let _ = player.set_inventory_slot(host, slot, None);
        }
        player.set_selected_slot(host, 0);
        self.clear_bag_attachments(host, player.uuid());
    }

    /// Для проверок: сколько чего у игрока всего и сколько из этого в записи.
    pub fn list(&self, host: &mut dyn ServerHost, player: PlayerRef) -> serde_json::Value {
        let Some(p) = self.pack(host, player) else { return serde_json::Value::Null };
        let (mut all, mut stored) = (BTreeMap::<String, u64>::new(), BTreeMap::<String, u64>::new());
        p.cells.iter().flatten().for_each(|c| *all.entry(c.id.clone()).or_default() += u64::from(c.count));
        for t in p.stored() {
            *all.entry(t.id.clone()).or_default() += u64::from(t.count);
            *stored.entry(t.id.clone()).or_default() += u64::from(t.count);
        }
        let kinds = p.stored().count();
        let slots: BTreeMap<&str, usize> =
            p.cells.iter().enumerate().rev().filter_map(|(n, c)| Some((c.as_ref()?.id.as_str(), n))).collect();
        let keys: BTreeMap<&str, u32> = p.stored().map(|t| (t.id.as_str(), t.key)).collect();
        serde_json::json!({ "all": all, "stored": stored, "keys": keys, "slots": slots, "kinds": kinds, "panel": state::load(host, player.uuid()).panel })
    }

    /// Всё имущество. `None` — игрока нет или запись не читается: тогда ничего не меняем.
    pub fn pack(&self, host: &mut dyn ServerHost, player: PlayerRef) -> Option<Pack> {
        let (parts, index) = self.shards(host, player.uuid())?;
        let mut pack = Pack::new(parts, index.1 as u32);
        let plain = self.plain_for(host, player);
        for (n, stack) in player.inventory_slots(host)? {
            let n = n as usize;
            if n >= 41 {
                continue;
            }
            let better = if plain { mended(host, &stack) } else { None };
            pack.touched[n] = better.is_some();
            pack.cells[n] = Some(cell_of(host, better.as_ref().unwrap_or(&stack))?);
        }
        if let Some(c) = GEAR.get_existing(host, player.uuid()).ok()? {
            let n = usize::try_from(whole(&c, "active")?).ok()?;
            if n >= 9 {
                return None;
            }
            pack.active = Some(n);
            for i in 41..CELLS {
                if let Some(t) = c.get(&i.to_string().as_str().into()) {
                    let Tag::Compound(raw) = t else { return None };
                    if i == LEFT + n {
                        return None;
                    }
                    pack.cells[i] = Some(cell_of(host, &ItemStack::from_nbt(host, raw)?)?);
                }
            }
        }
        Some(pack)
    }

    /// Записывает перемены. Только внутри сделки: ошибка здесь отменяет её целиком.
    pub fn keep(&self, host: &mut dyn ServerHost, player: PlayerRef, pack: Pack) -> Result<(), ()> {
        self.write_pack(host, player, pack, &mut || Ok(()))
    }

    /// В тесте прерываем сделку после каждой записи по очереди.
    fn write_pack(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        pack: Pack,
        written: &mut impl FnMut() -> Result<(), ()>,
    ) -> Result<(), ()> {
        let me = player.uuid();
        if pack.gear_changed || pack.touched[41..].contains(&true) {
            GEAR.set(host, me, pack.gear(host).ok_or(())?).map_err(drop)?;
            written()?;
        }
        for (n, cell) in pack.cells.iter().take(41).enumerate().filter(|(n, _)| pack.touched[*n]) {
            let stack = match cell {
                Some(c) => Some(stack_of(host, &c.raw, c.count).ok_or(())?),
                None => None,
            };
            player.set_inventory_slot(host, n as u32, stack).map_err(drop)?;
            written()?;
        }
        if !pack.stirred.contains(&true) {
            return Ok(());
        }
        let mut index = INDEX.get_existing(host, me).map_err(drop)?.unwrap_or_default();
        for n in (0..SHARDS).filter(|n| pack.stirred[*n]) {
            index.0[n] = index.0[n].wrapping_add(1).max(1);
            PARTS[n].set(host, me, Shard { rev: index.0[n], things: pack.parts[n].things.clone() }).map_err(drop)?;
            written()?;
        }
        index.1 = pack.next as i32;
        INDEX.set(host, me, index).map_err(drop)?;
        written()?;
        Ok(())
    }

    pub fn write_reward(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        pack: Option<Pack>,
        state: Option<state::State>,
        mut written: impl FnMut() -> Result<(), ()>,
    ) -> Result<(), ()> {
        host.transaction(|host, _| {
            if let Some(pack) = pack {
                self.write_pack(host, player, pack, &mut written)?;
            }
            if let Some(s) = state {
                state::save(host, player.uuid(), s)?;
                written()?;
            }
            Ok(())
        })
    }

    /// Прочитать имущество, изменить и записать одной сделкой.
    pub fn repack<R>(&self, host: &mut dyn ServerHost, player: PlayerRef, change: impl FnOnce(&mut Pack) -> R) -> Option<R> {
        let mut pack = self.pack(host, player)?;
        let out = change(&mut pack);
        let done = host.transaction(|host, _| self.keep(host, player, pack));
        if done.is_err() {
            note(host, "вещи не переложены, всё осталось как было");
            return None;
        }
        Some(out)
    }

    /// Наводит порядок: чужое с панели — в сумку, лишнее — в запись.
    pub fn tidy(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        if self.live(player.uuid(), |l| l.unreadable)
            || !self.plain_for(host, player)
            || player.is_spectator(host) != Some(false)
            || player.entity().is_alive(host) != Some(true)
        {
            return;
        }
        let me = player.uuid();
        let Some(s) = state::restore(host, player) else { return };
        let Some(mut pack) = self.pack(host, player) else { return };
        let bless = self.live(me, |l| l.bless > 0) && self.staging(host, player);
        let mut panel = match s.panel.clone() {
            Some(p) if !bless => p,
            // До появления сумки вся прежняя панель считалась выбранной.
            // Вещь положили командой: что лежит на панели, то и выбрано.
            _ => PANEL.map(|n| pack.cells[n].as_ref().map_or(String::new(), |c| c.id.clone())).collect(),
        };
        panel.resize(PANEL.len(), String::new());
        let Some(active) = player.selected_slot(host) else { return };
        if let Some((right, left)) = self.live(me, |l| l.swap.take())
            && pack.id(active) == right
            && pack.id(40) == left
        {
            panel[active] = right;
        }
        for id in panel.iter().filter(|id| !id.is_empty()) {
            let size = Identifier::parse(id).ok().and_then(|i| host.item_key(&i)).and_then(|k| host.max_stack_size(k));
            pack.sizes.insert(id.clone(), size.unwrap_or(1));
        }
        pack.settle(&mut panel);
        pack.switch(active);
        pack.check_pairs(host, &self.lib().rules.two_handed);
        let dressed = pack.touched[41..44].contains(&true);
        let moved = pack.gear_changed || pack.touched.contains(&true) || pack.stirred.contains(&true);
        self.live(me, |l| l.hand = Some(active));
        if !moved && s.panel.as_ref() == Some(&panel) {
            return;
        }
        let done = host.transaction(|host, _| {
            if s.panel.as_ref() != Some(&panel) {
                state::save(host, me, state::State { panel: Some(panel), ..s })?;
            }
            self.keep(host, player, pack)
        });
        if done.is_err() {
            self.live(me, |l| l.hand = None);
            note(host, "порядок в сумке не наведён, вещи на прежних местах");
        } else if dressed {
            self.appearance(host, player);
            self.temper(host, player);
        }
    }

    /// Игрок сам положил вещь в ячейку панели (или убрал её оттуда: пустое имя).
    pub fn choose(&self, host: &mut dyn ServerHost, player: PlayerRef, slot: u32, id: &str) {
        state::change(host, player.uuid(), |s| {
            if let Some(p) = s.panel.as_mut().and_then(|p| p.get_mut(slot as usize)) {
                *p = id.to_string();
            }
        });
    }

    /// Достаёт вещь из записи в свободную ячейку сумки, чтобы с ней можно было что-то сделать.
    pub fn bring(&self, host: &mut dyn ServerHost, player: PlayerRef, key: u32, id: &str, most: u32) -> Option<u32> {
        let size = host.item_key(&Identifier::parse(id).ok()?).and_then(|k| host.max_stack_size(k))?;
        self.repack(host, player, |p| {
            let t = p.stored().find(|t| t.key == key && t.id == id)?;
            let size = stack_limit(&t.raw, size);
            let n = p.vacant()?;
            let (raw, count) = p.fetch(key, most.min(size))?;
            p.put(n, Some(Cell { id: id.to_string(), raw, count, most: size }));
            Some(n as u32)
        })?
    }

    // ---------- Выдать и забрать ----------

    /// Обычный товар создаём прямо в сумке. Ванильный give при переполнении
    /// роняет остаток на землю и при этом сообщает об успехе.
    pub fn goods(&self, host: &dyn ServerHost, player: PlayerRef, item: &str, count: u32) -> Option<Cell> {
        let stack = described(host, item)?;
        let better = self.plain_for(host, player).then(|| mended(host, &stack)).flatten();
        Some(Cell { count, ..cell_of(host, better.as_ref().unwrap_or(&stack))? })
    }

    /// Выдаёт вещи по записи вида `common:bread` или `minecraft:potion[…]`. Сколько угодно: порциями, чтобы ничего не упало на землю.
    pub fn give(&self, host: &mut dyn ServerHost, ctx: &crate::play::Ctx, item: &str, amount: u32) -> bool {
        if self.plain_for(host, ctx.player) && !item.contains('[') {
            let Some(c) = self.goods(host, ctx.player, item, amount) else { return false };
            if self.repack(host, ctx.player, |p| p.stow(c)).is_none() {
                return false;
            }
            self.tidy(host, ctx.player);
            return true;
        }
        let id = item.split_once('[').map_or(item, |p| p.0);
        let size = Identifier::parse(id).ok().and_then(|i| host.item_key(&i)).and_then(|k| host.max_stack_size(k)).unwrap_or(1);
        let mut left = amount;
        while left > 0 {
            let n = left.min(size * 6);
            self.tidy(host, ctx.player);
            if !self.command(host, ctx, &format!("give @s {item} {n}")) {
                return false;
            }
            left -= n;
        }
        self.tidy(host, ctx.player);
        true
    }

    /// Забирает вещи отовсюду, где они есть. `None` — все такие. Возвращает, сколько забрано.
    pub fn take(&self, host: &mut dyn ServerHost, ctx: &crate::play::Ctx, item: &str, amount: Option<u32>) -> u32 {
        let player = ctx.player;
        let most = amount.unwrap_or(u32::MAX);
        if !item.contains(['[', '#', '*']) {
            return self.repack(host, player, |p| p.remove(item, most)).unwrap_or(0);
        }
        // Условие на свойства понимает только сама игра: вещи из записи показываем ей по стопке.
        let id = item.split(['[', '#', '*']).next().unwrap_or_default().to_string();
        let all = |e: &Engine, host: &mut dyn ServerHost| {
            e.pack(host, player).map_or(0, |p| p.cells.iter().flatten().map(|c| c.count).sum::<u32>())
        };
        let mut left = most;
        let sweep = |e: &Engine, host: &mut dyn ServerHost, left: &mut u32| {
            let had = all(e, host);
            e.command(host, ctx, &format!("clear @s {item} {}", (*left).min(i32::MAX as u32)));
            *left -= had.saturating_sub(all(e, host)).min(*left);
        };
        sweep(self, host, &mut left);
        let keys: Vec<(u32, String, u32)> = self
            .pack(host, player)
            .map_or(Vec::new(), |p| p.stored().filter(|t| id.is_empty() || t.id == id).map(|t| (t.key, t.id.clone(), t.count)).collect());
        for (key, id, mut count) in keys {
            while left > 0 && count > 0 {
                let before = left;
                if self.bring(host, player, key, &id, left).is_none() {
                    break;
                }
                sweep(self, host, &mut left);
                if left == before {
                    break;
                }
                count = count.saturating_sub(before - left);
            }
            self.tidy(host, player);
        }
        most - left
    }

    // ---------- Сундук ----------

    /// Открытый сундук: берёт из него ячейки `slots` или кладёт в него вещь.
    pub fn chest(&self, host: &mut dyn ServerHost, player: PlayerRef, v: &serde_json::Value) {
        if player.is_spectator(host) != Some(false) || player.entity().is_alive(host) != Some(true) {
            return;
        }
        if let Some((world, at)) = self.live(player.uuid(), |l| l.container.clone()) {
            let center = at.map(|x| f64::from(x) + 0.5);
            if player.dimension(host).is_none_or(|d| d.to_string() != world)
                || player.entity().position(host).is_none_or(|p| crate::play::distance(p, center) > 8.0)
            {
                return;
            }
        }
        let Some(menu) = player.container_menu(host) else { return };
        let opened = self.live(player.uuid(), |l| l.chest_id);
        // Старые команды постановщика не передавали номер меню.
        let legacy = v.get("id").is_none() && self.staging(host, player);
        if !chest_matches(v, opened, menu.state_id(host), legacy) {
            return;
        }
        let kind = menu.kind(host).flatten().unwrap_or_default();
        let kind = kind.strip_prefix("minecraft:").unwrap_or(&kind);
        if !(kind.starts_with("generic_") || kind == "shulker_box" || kind == "hopper") {
            return;
        }
        let Some(size) = menu.slot_count(host).and_then(|n| n.checked_sub(36)) else { return };
        let Some(mut pack) = self.pack(host, player) else { return };
        let plain = self.plain_for(host, player);
        if v["act"] == "take" {
            let slots: Vec<usize> = v["slots"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_u64())
                .filter_map(|n| usize::try_from(n).ok())
                .filter(|n| *n < size)
                .collect();
            let owner = self.live(player.uuid(), |l| l.container.clone()).and_then(|(_, at)| self.owner_area(host, player, at));
            let clock = self.clock(host, player);
            let mut took = false;
            let done = host.transaction(|host, tx| {
                for slot in slots {
                    let place = ItemPlace::MenuSlot { menu, slot };
                    let Some(stack) = place.stack(host).filter(|s| !is_spell(host, Some(s))) else { continue };
                    let n = place.extract(host, tx, &ItemResource::of(&stack), stack.count());
                    if n > 0 {
                        let better = if plain { mended(host, &stack) } else { None };
                        let mut c = cell_of(host, better.as_ref().unwrap_or(&stack)).ok_or(())?;
                        if let Some((ref area, ref area_name)) = owner
                            && c.id != "common:coin"
                            && !self.keepsake(host, &c.id)
                        {
                            crate::crime::mark_stolen(&mut c.raw, area, area_name, clock);
                        }
                        pack.stow(Cell { count: n, ..c });
                        took = true;
                    }
                }
                self.keep(host, player, pack)
            });
            if done.is_err() {
                note(host, "из сундука ничего не взято");
            } else if took && let Some((_, at)) = self.live(player.uuid(), |l| l.container.clone()) {
                self.stolen(host, player, at);
            }
            return;
        }
        // Кладём: из ячейки или из записи, сколько влезет, но не больше стопки за щелчок.
        if v["act"] != "put" {
            return;
        }
        let id = v["item"].as_str().unwrap_or_default();
        let cell = v["slot"].as_u64().and_then(|n| pack.cells.get(n as usize)?.clone().filter(|_| n < 36).map(|c| (n as usize, c)));
        let (from, raw, have) = match (cell, v["bag"].as_u64()) {
            (Some((n, c)), _) => (Ok(n), c.raw, c.count),
            (None, Some(key)) => {
                let Some(t) = pack.stored().find(|t| u64::from(t.key) == key) else { return };
                (Err(t.key), t.raw.clone(), t.count)
            }
            _ => return,
        };
        if name_of(&raw).as_deref() != Some(id) || id == SPELL {
            return;
        }
        let Some(stack) = stack_of(host, &raw, 1) else { return };
        let most = have.min(stack_limit(&raw, host.max_stack_size(stack.item()).unwrap_or(1)));
        let what = ItemResource::of(&stack);
        let done = host.transaction(|host, tx| {
            let mut left = most;
            // Сперва к таким же, потом в пустые.
            for same in [true, false] {
                for slot in 0..size {
                    let place = ItemPlace::MenuSlot { menu, slot };
                    if left > 0 && place.stack(host).is_some_and(|s| what.matches(&s)) == same {
                        left -= place.insert(host, tx, &what, left).min(left);
                    }
                }
            }
            if left == most {
                return Err(());
            }
            pack.pull(from, most - left);
            self.keep(host, player, pack)
        });
        if done.is_err() {
            self.refuse(host, player, "full");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(id: &str, count: u32, most: u32) -> Cell {
        Cell { id: id.into(), raw: [("id".into(), Tag::String(id.into()))].into(), count, most }
    }

    fn empty() -> (Pack, Vec<String>) {
        (Pack::new(Default::default(), 0), vec![String::new(); 9])
    }

    fn all(p: &Pack) -> BTreeMap<String, u32> {
        let mut out = BTreeMap::new();
        p.cells.iter().flatten().for_each(|c| *out.entry(c.id.clone()).or_default() += c.count);
        p.stored().for_each(|t| *out.entry(t.id.clone()).or_default() += t.count);
        out
    }

    fn free(p: &Pack) -> usize {
        BAG.filter(|n| p.cells[*n].is_none()).count()
    }

    #[test]
    fn missing_index_uses_only_the_latest_contents_of_each_part() {
        let engine = Engine::default();
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let host: &mut dyn ServerHost = &mut host;
        let player = host.player(7).unwrap();
        let (mut p, _) = empty();
        p.store(cell("a:stone", 81, 64));
        p.store(cell("a:bread", 3, 64));
        let before = all(&p);
        engine.keep(host, player, p).unwrap();
        let index = INDEX.remove(host, 7).unwrap().unwrap();
        let (parts, rebuilt) = engine.read_shards(host, 7).unwrap();
        let mut p = Pack::new(parts, rebuilt.1 as u32);
        assert_eq!(all(&p), before);
        assert_eq!(rebuilt, index);
        assert_eq!(INDEX.get_existing(host, 7).unwrap(), Some(rebuilt));
        assert_eq!(p.remove("a:stone", 76), 76);
        assert_eq!(p.remove("a:bread", 3), 3);
        engine.keep(host, player, p).unwrap();
        INDEX.remove(host, 7).unwrap();
        let (parts, index) = engine.read_shards(host, 7).unwrap();
        let mut p = Pack::new(parts, index.1 as u32);
        assert_eq!(all(&p), BTreeMap::from([("a:stone".to_string(), 5)]));
        assert_eq!(p.remove("a:stone", 5), 5);
        engine.keep(host, player, p).unwrap();
        INDEX.remove(host, 7).unwrap();
        let (parts, index) = engine.read_shards(host, 7).unwrap();
        assert!(all(&Pack::new(parts, index.1 as u32)).is_empty());
    }

    #[test]
    fn an_existing_index_does_not_authorize_unlisted_parts() {
        let engine = Engine::default();
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let host: &mut dyn ServerHost = &mut host;
        let (mut p, _) = empty();
        p.store(cell("a:stone", 81, 64));
        let n = shard_of("a:stone");
        p.parts[n].rev = 9;
        PARTS[n].set(host, 7, p.parts[n].clone()).unwrap();
        INDEX.set(host, 7, Index::default()).unwrap();
        assert!(engine.read_shards(host, 7).is_err());
        assert_eq!(PARTS[n].get_existing(host, 7).unwrap().as_ref(), Some(&p.parts[n]));
    }

    #[test]
    fn missing_index_never_overwrites_a_broken_part() {
        let engine = Engine::default();
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let raw: Compound = [("things".into(), Tag::Int(3))].into();
        host.attachments
            .read_saved_over([("saga".into(), Tag::compound([("bag9", Tag::compound([("value", Tag::Compound(raw.clone()))]))]))].into());
        let server: &mut dyn ServerHost = &mut host;
        assert!(engine.read_shards(server, 7).is_err());
        assert_eq!(INDEX.get_existing(server, 7).unwrap(), None);
        assert_eq!(server.saved(Holder::Player(7), "saga", "bag9").unwrap(), Some(raw));
    }

    #[test]
    fn abort_after_each_reward_write_leaves_everything_unchanged() {
        let engine = Engine::default();
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let host: &mut dyn ServerHost = &mut host;
        let player = host.player(7).unwrap();
        let mut old = state::State { story: "a:story".into(), gold: 10., ..Default::default() };
        old.quests.insert("a:q".into(), Default::default());
        old.wait.push(serde_json::json!({"path":"start/1","left":1}));
        state::save(host, 7, old.clone()).unwrap();
        let mut new = old.clone();
        new.gold = 12.;
        new.xp = 70.;
        new.flags.insert("~a:once".into(), 1.);
        new.quests.clear();
        new.done.insert("a:q".into());
        new.wait.clear();
        let (mut p, _) = empty();
        p.switch(0);
        p.store(cell("a:stone", 81, 64));
        p.store(cell("a:bread", 3, 64));
        let writes = 3 + p.stirred.iter().filter(|x| **x).count();
        for stop in 1..=writes {
            let mut n = 0;
            let result = engine.write_reward(host, player, Some(p.clone()), Some(new.clone()), || {
                n += 1;
                if n == stop { Err(()) } else { Ok(()) }
            });
            assert!(result.is_err());
            assert_eq!(n, stop);
            assert_eq!(state::load(host, 7), old);
            assert!(!GEAR.has(host, 7).unwrap() && !INDEX.has(host, 7).unwrap());
            assert!(PARTS.iter().all(|part| !part.has(host, 7).unwrap()));
        }
        engine.write_reward(host, player, Some(p), Some(new.clone()), || Ok(())).unwrap();
        assert_eq!(state::load(host, 7), new);
        let (parts, idx) = engine.read_shards(host, 7).unwrap();
        assert_eq!(Pack::new(parts, idx.1 as u32).count("a:stone"), 81);
    }

    #[test]
    fn sandbox_rewards_stay_in_slots_and_full_inventory_refuses_the_batch() {
        let (mut p, _) = empty();
        p.give_in_slots(cell("a:stone", 36 * 64 - 3, 64)).unwrap();
        assert_eq!(p.stored().count(), 0);
        let mut trial = p.clone();
        assert!(trial.give_in_slots(cell("a:stone", 4, 64)).is_err());
        assert_eq!(p.count("a:stone"), 36 * 64 - 3);
        p.give_in_slots(cell("a:stone", 3, 64)).unwrap();
        assert_eq!(p.count("a:stone"), 36 * 64);
    }

    #[test]
    fn old_clothes_and_shield_migrate_once() {
        let (mut p, _) = empty();
        for (n, id) in [
            (36, "common:work_boots"),
            (37, "common:robe_legs"),
            (38, "common:work_chest"),
            (39, "common:robe_helmet"),
            (40, "common:shield_guard"),
        ] {
            p.cells[n] = Some(cell(id, 1, 1));
        }
        let before = all(&p);
        p.switch(4);
        assert!(p.cells[36..39].iter().all(Option::is_none));
        assert_eq!(p.id(39), "common:robe_helmet");
        assert_eq!(p.id(40), "common:shield_guard");
        assert_eq!(p.id(41), "common:work_chest");
        assert_eq!(p.id(42), "common:robe_legs");
        assert_eq!(p.id(43), "common:work_boots");
        p.switch(0);
        assert_eq!(p.id(40), "");
        assert_eq!(p.id(LEFT + 4), "common:shield_guard");
        p.switch(4);
        p.switch(4);
        assert_eq!(all(&p), before);
        assert_eq!(p.id(40), "common:shield_guard");
    }

    #[test]
    fn each_pair_has_two_real_items_even_when_identical() {
        let (mut p, _) = empty();
        p.switch(0);
        for n in PANEL {
            let other = p.left(n);
            p.cells[n] = Some(cell("common:dagger", 1, 1));
            p.cells[other] = Some(cell("common:dagger", 1, 1));
            p.cells[other].as_mut().unwrap().raw.insert("serial".into(), Tag::Int(n as i32));
        }
        for n in (0..1000).map(|i| (i * 7) % 9) {
            p.switch(n);
            assert!(p.cells[LEFT + n].is_none());
            assert_eq!(whole(&p.cells[40].as_ref().unwrap().raw, "serial"), Some(n as i32));
            assert_eq!(all(&p)["common:dagger"], 18);
        }
        assert_eq!(p.remove("common:dagger", 20), 18);
        assert!(all(&p).is_empty());
    }

    #[test]
    fn the_panel_holds_only_what_was_put_there() {
        let (mut p, mut panel) = empty();
        p.put(0, Some(cell("a:bread", 10, 64)));
        p.put(3, Some(cell("a:sword", 1, 1)));
        panel[3] = "a:sword".into();
        p.settle(&mut panel);
        assert_eq!(p.cells[0], None);
        assert_eq!(p.cells[9], Some(cell("a:bread", 10, 64)));
        assert_eq!(p.cells[3], Some(cell("a:sword", 1, 1)));
    }

    #[test]
    fn a_chosen_stack_is_refilled_until_nothing_is_left() {
        let (mut p, mut panel) = empty();
        panel[2] = "a:bread".into();
        p.sizes.insert("a:bread".into(), 64);
        p.put(2, Some(cell("a:bread", 60, 64)));
        p.store(cell("a:bread", 70, 64));
        p.settle(&mut panel);
        assert_eq!(p.cells[2], Some(cell("a:bread", 64, 64)));
        p.put(2, None);
        p.settle(&mut panel);
        assert_eq!(p.cells[2], Some(cell("a:bread", 64, 64)));
        p.put(2, None);
        p.settle(&mut panel);
        assert_eq!(p.cells[2], Some(cell("a:bread", 2, 64)));
        p.put(2, None);
        p.settle(&mut panel);
        // Кончилось — место больше ничьё.
        assert_eq!((p.cells[2].clone(), panel[2].as_str()), (None, ""));
    }

    #[test]
    fn hundreds_of_things_fit_and_leave_room() {
        let (mut p, mut panel) = empty();
        for i in 0..500 {
            p.stow(cell(&format!("a:thing{i}"), 100, 64));
            p.settle(&mut panel);
        }
        assert!(free(&p) >= 9);
        assert_eq!(all(&p).len(), 500);
        assert!(all(&p).values().all(|n| *n == 100));
        // Повторный порядок ничего не двигает, иначе сумка пересылалась бы каждый такт.
        (p.touched, p.stirred) = ([false; CELLS], [false; SHARDS]);
        p.settle(&mut panel);
        assert!(!p.touched.contains(&true) && !p.stirred.contains(&true));
        // Ключи не повторяются.
        let keys: std::collections::BTreeSet<u32> = p.stored().map(|t| t.key).collect();
        assert_eq!(keys.len(), p.stored().count());
    }

    #[test]
    fn arrows_are_always_at_hand() {
        let (mut p, mut panel) = empty();
        p.store(cell("minecraft:arrow", 200, 64));
        p.settle(&mut panel);
        assert_eq!(p.cells.iter().flatten().map(|c| c.count).sum::<u32>(), 64);
        for i in 0..100 {
            p.stow(cell(&format!("a:thing{i}"), 1, 1));
        }
        p.settle(&mut panel);
        assert!(p.cells.iter().flatten().any(|c| c.id == "minecraft:arrow"));
        assert_eq!(all(&p)["minecraft:arrow"], 200);
    }

    #[test]
    fn taking_reaches_everything_and_spares_the_rest() {
        let (mut p, mut panel) = empty();
        panel[0] = "a:bread".into();
        p.put(0, Some(cell("a:bread", 5, 64)));
        p.store(cell("a:bread", 90, 64));
        p.store(cell("a:stone", 7, 64));
        assert_eq!(p.remove("a:bread", 92), 92);
        // Панель — последней.
        assert_eq!(p.cells[0], Some(cell("a:bread", 3, 64)));
        assert_eq!(p.remove("a:bread", 10), 3);
        assert_eq!(all(&p).into_iter().collect::<Vec<_>>(), [("a:stone".to_string(), 7)]);
    }

    #[test]
    fn no_shuffle_loses_or_doubles_anything() {
        let (mut p, mut panel) = empty();
        let mut want = BTreeMap::<String, u32>::new();
        let mut seed = 7_u32;
        let mut roll = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..4000 {
            let id = format!("a:{}", ["arrow", "bread", "ring", "herb"][roll(4) as usize].to_string() + &roll(20).to_string());
            let most = if id.contains("ring") { 1 } else { 64 };
            p.sizes.insert(id.clone(), most);
            match roll(5) {
                0 | 1 => {
                    let n = roll(150) + 1;
                    *want.entry(id.clone()).or_default() += n;
                    p.stow(cell(&id, n, most));
                }
                2 => {
                    let n = p.remove(&id, roll(100) + 1);
                    if n > 0 {
                        *want.get_mut(&id).unwrap() -= n;
                    }
                }
                3 => panel[roll(9) as usize] = id,
                _ => {
                    let at = roll(9) as usize;
                    panel[at].clear();
                }
            }
            p.settle(&mut panel);
            want.retain(|_, n| *n > 0);
            assert_eq!(all(&p), want);
            assert!(p.cells.iter().flatten().all(|c| c.count <= c.most));
        }
    }

    #[test]
    fn a_part_survives_the_file_and_a_broken_one_is_refused() {
        let mut thing = cell("a:potion", 3, 1);
        thing.raw.insert("components".into(), Tag::Compound([("a:x".into(), Tag::Int(5))].into()));
        let (mut p, _) = empty();
        p.store(thing);
        let shard = p.parts.iter().find(|s| !s.things.is_empty()).unwrap();
        let mut c = pack(shard).unwrap();
        assert_eq!(&unpack(&c).unwrap(), shard);
        c.insert("things".into(), Tag::List(vec![Tag::Int(1)]));
        assert!(unpack(&c).is_err());
    }

    #[test]
    fn large_stacks_survive_saving_and_key_rollover() {
        let (mut p, _) = empty();
        p.store(cell("a:stone", 1, 64));
        p.next = u32::MAX / SHARDS as u32;
        p.store(cell("a:stone", u32::MAX, 64));
        let part = &p.parts[shard_of("a:stone")];
        assert_eq!(unpack(&pack(part).unwrap()).unwrap(), *part);
        assert_eq!(p.stored().map(|t| t.key).collect::<std::collections::BTreeSet<_>>().len(), p.stored().count());
        assert_eq!(p.remove("a:stone", u32::MAX), u32::MAX);
        assert_eq!(p.remove("a:stone", 2), 1);
    }
}
