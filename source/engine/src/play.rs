//! Выполнение действий, чар и сцен на сервере. Замки не держим, пока обращаемся к игре:
//! команда из действия может снова прийти сюда.
mod decor;
mod deferred;
mod magic;
mod ranged;
pub(crate) use ranged::bow_attack;
mod reset;
use magic::{Channel, Magic, Origin};
use saga_content::data::locale::{Editions, TranslationReader};
use saga_protocol::locale::{is_ru, set_russian, tr};
mod rewards;
use crate::cond::Cond;
use crate::data::*;
use crate::hero::{Body, hour, mana_max, stat};
use crate::pack::{SHARDS, Shard};
use crate::people::{Person, Seen, TEAM};
use crate::state::{self, State, VIEW};
use crate::wild::Beastling;
use crate::windows::Window;
use mod_api::serde_json::json;
use mod_api::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

pub static ENGINE: LazyLock<Engine> = LazyLock::new(Engine::default);

/// То, что нужно только на время игры.
#[derive(Default)]
pub struct Live {
    ready_at: u64,
    due: Option<u64>,
    retry: BTreeSet<String>,
    pub(crate) starting: bool,
    chant: Option<Chant>,
    channel: Option<Channel>,
    ward: Option<(u64, f64)>,
    pub companion: Option<crate::people::Follower>,
    pub(crate) companion_id: String,
    /// Открытое окно и его номер.
    pub window: Option<(i32, Window)>,
    /// С кем сейчас говорит герой.
    pub partner: Option<(String, EntityRef)>,
    inside: BTreeSet<String>,
    pub area: String,
    pub ear: crate::sound::Ear,
    pub morning: Option<crate::sleep::Morning>,
    pub infirmary: Option<crate::sleep::Infirmary>,
    pub map_tile: Option<[i32; 2]>,
    pub night: Option<crate::sleep::Night>,
    pub body: Option<Body>,
    pub limp: u8,
    /// Номер героя в мире и сила его стрел: удар считается там, где состояние не прочесть.
    pub arrow: (u32, f64),
    /// Сколько тактов длится нынешний отдых целиком.
    rest: u64,
    /// Когда кнопка чар нажималась в последний раз: частые нажатия — это зажатая кнопка.
    pressed_at: u64,
    /// Чары на панели: ячейка, имя, цена.
    pub panel: Vec<(u32, String, f64)>,
    /// Имена чар на предметах записаны вместе с панелью героя.
    pub panel_russian: Option<bool>,
    /// До этого времени прохожие молчат.
    pub bark_at: u64,
    /// Цель на экране может измениться между проверками поручений по выбору игрока.
    tracked: String,
    view: serde_json::Value,
    /// Вещи менялись: на ближайшем такте навести порядок в сумке.
    pub untidy: bool,
    pub hand: Option<usize>,
    pub swap: Option<(String, String)>,
    pub unreadable: bool,
    pub local: bool,
    pub entry: crate::law::entry::Entry,
    pub remind: u64,
    pub blows: crate::law::Notices,
    pub stop: BTreeMap<String, (u64, [f64; 3])>,
    pub greetings: BTreeMap<String, u64>,
    pub heard_lines: Vec<(u64, EntityRef, String, String)>,
    /// Нажатия в окне сундука с прошлого такта.
    pub chest: Option<serde_json::Value>,
    pub container: Option<(String, [i32; 3])>,
    pub chest_id: Option<i32>,
    /// Пока герой отбивается, стража не начинает принудительный разговор заново.
    pub danger_until: u64,
    /// Такт окончания реального боя (удар от врага/снаряда или свой удар по врагу): еда лечит постепенно.
    pub combat_until: u64,
    /// Уровень и очки. Время надписи расходуется только при видимой панели.
    pub promotion: Option<([String; 2], u8)>,
    pub swings: Vec<mod_api::serde_json::Value>,
    pub foes: Option<Vec<u32>>,
    /// Столько тактов ещё ждём команды, кладущей вещь на панель: что там появится, там и останется.
    pub bless: u8,
    /// Команда `clear`: что убрать и из записи сумки. Пусто — всё.
    pub wipe: Option<String>,
    /// Подтверждение выброса ценной вещи по Q: имя вещи и такт истечения.
    pub drop_confirm: Option<(String, u64)>,
    /// Поедание еды или зелья из сумки с естественной задержкой (как из руки).
    pub chew: Option<Chew>,
    /// Активное масло на клинке (яд, смола, серебряная мазь).
    pub oil: Option<crate::gear::ActiveOil>,
    /// Такт окончания окна контрудара после блока/парирования («Клинок дозорного»).
    pub riposte_until: u64,
    /// Временный блок света от факела или фонаря в руке (измерение, клетка, яркость).
    pub held_light: Option<(String, [i32; 3], u8)>,
    /// Попадания стрелами за такт (для начисления практики стрельбы на безопасном такте).
    pub arrow_hits: u8,
    /// Цели стрел за такт: `(entity_id, was_sneaking, arrow_entity_id)` — для практики скрытности, вехи лука 25, масел и чар.
    pub arrow_targets: Vec<(u32, bool, u32)>,
    /// Кэш приседа и уровня стрельбы (для чтения внутри `living_incoming_damage`).
    pub sneaking: bool,
    pub archery_lvl: u32,
    /// Личные таймеры перезарядки заклинаний (`spell_id -> (ready_at, duration_ticks)`).
    pub own_cd: HashMap<String, (u64, u64)>,
    /// Последний ввод WASD (`[fwd, strafe]`) от `quick_cast` для направленного рывка.
    pub dash_input: Option<(u64, [f32; 2])>,
    /// Защита от урона от падения после ветрового рывка.
    pub no_fall_until: u64,
    /// Окно «Ветреной тетивы» для лучника после «Порывка».
    pub wind_bow_until: u64,
    /// Заряды чар «Жар клинка» (ближний бой и стрелы).
    pub fire_blade_charges: u8,
    /// Такт окончания чар «Остриё ветра» (18с).
    pub wind_edge_until: u64,
    /// Такт окончания парящего огонька «Светоч».
    pub wisp_until: u64,
    /// Счётчик импульсов `CAMERA_FX`.
    pub camera_fx_seq: u64,
    /// Кэш network id игрока (для `living_fall` без ServerHost).
    pub entity_id: u32,
    /// Существа, которые прямо сейчас целятся в героя (для проверки скрытного выстрела).
    pub targeting_me: BTreeSet<u32>,
    /// Кулдаун и прошлая позиция для тихого передвижения в приседе рядом с врагами.
    pub stealth_tick_until: u64,
    pub stealth_last_pos: Option<[f64; 3]>,
    /// Замки, на которых уже использована «первая ошибка без поломки» (веха взлома 25).
    pub lock_grace: BTreeSet<[i32; 3]>,
    /// Счётчик ударов парой клинков (вехи `dual` 50 / 75).
    pub dual_hits: u8,
    /// Такт окончания боевого благословения школы Света (+15% к ближайшему удару).
    pub light_blessing_until: u64,
    /// Отложенная проверка пробоя пассивного деревянного щита крупным зверем: `(атакующий, базовый_урон, такт)`.
    pub heavy_block_check: Option<(EntityRef, f32, u64)>,
    /// Короткая плашка роста навыка в углу экрана: (имя, уровень, доп. строка, осталось тиков).
    pub skill_up: Option<(String, u32, String, u8)>,
    /// Счётчик и активная пачка наград в углу экрана (`saga:view["rewards"]`).
    pub reward_seq: u64,
    pub rewards: Option<rewards::RewardNotice>,
    /// Окно предупреждения при первом случайном ударе по мирному жителю (`npc_id -> NpcWarn`).
    pub npc_hit_warn: HashMap<String, crate::people::NpcWarn>,
    /// Кэш состояния скрытности для `saga:view` (`0`..=`3`) и такт следующего обновления.
    pub stealth: u8,
    pub stealth_at: u64,
    /// Такт, после которого ближайший житель может снова обронить настороженную реплику при скрытности.
    pub stealth_remark_at: u64,
}

struct Bleed {
    entity: EntityRef,
    player: u128,
    left: u8,
    dmg: f32,
}

#[derive(Clone)]
pub struct Chew {
    pub item: String,
    pub nbt: Option<Compound>,
    pub sound: String,
    pub meal: bool,
    pub until: u64,
    pub next_sound: u64,
}

#[derive(Clone)]
struct Chant {
    spell: String,
    /// Событие со свитком, либо самостоятельный шаг cast.
    forced: Option<(f64, Option<String>)>,
    standing: bool,
    start: i64,
    from: u64,
    until: u64,
    pos: [f64; 3],
}

struct Flying {
    bolt: Arc<Bolt>,
    ctx: Ctx,
    left: f64,
    arc: Option<[f64; 3]>,
    /// Сколько уже пролетел.
    gone: f64,
}

struct Later {
    at: u64,
    player: u128,
    ctx: Ctx,
    steps: Steps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Injury {
    Attack(u32),
    Projectile,
    PossiblePoison,
    Other,
}

impl Injury {
    fn from_hit(source: &HurtSource<'_>, loss: f32) -> Self {
        if matches!(source.damage_type, "minecraft:mob_projectile" | "minecraft:thrown") || (source.causing == 0 && source.direct > 0) {
            Self::Projectile
        } else if source.causing > 0 {
            Self::Attack(source.causing as u32)
        } else if source.direct == 0 && source.damage_type == "minecraft:magic" && loss <= 1. {
            // У тика яда нет отдельного типа урона. Сам эффект проверим
            // на такте сервера, когда снова можно читать состояние героя.
            Self::PossiblePoison
        } else {
            Self::Other
        }
    }
}

/// Где и с какой силой идёт действие.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub player: PlayerRef,
    magic: Option<Magic>,
    target: Option<EntityRef>,
    pub pos: [f64; 3],
    /// Смещение ладони от начала полёта. Только для глаз: луч идёт от взгляда.
    palm: Option<[f64; 3]>,
    /// Задетый блок и сторона, с которой попали.
    block: Option<[i32; 3]>,
    normal: [i32; 3],
    dir: [f64; 3],
    mastery: f64,
    power: f64,
    depth: u8,
    /// Действие чар: блоки меняются только на время.
    pub fleeting: bool,
}

#[derive(Default)]
pub struct Engine {
    lib: RwLock<Arc<Library>>,
    pub(crate) editions: RwLock<Editions>,
    pub live: Mutex<HashMap<u128, Live>>,
    pub people: Mutex<BTreeMap<String, Person>>,
    pub beasts: Mutex<Vec<Beastling>>,
    pub(crate) waiting_dens: Mutex<Vec<String>>,
    pub(crate) life: Mutex<BTreeMap<u32, crate::wild::Life>>,
    /// Кого и до какого такта гонит страх.
    pub(crate) scared: Mutex<BTreeMap<u32, u64>>,
    /// Пострадавший и тот, кто его ударил, до ближайшего решения зверя.
    pub alerted: Mutex<BTreeMap<u32, u32>>,
    /// Двери, открытые жителями, и когда их закрыть.
    pub doors: Mutex<Vec<([i32; 3], u64)>>,
    pub rattles: Mutex<Vec<(EntityRef, u64)>>,
    /// Норы, где зверь не появился: в журнал об этом один раз.
    pub barren: Mutex<BTreeSet<String>>,
    /// Кому и когда заново показать его движение.
    pub gestures: Mutex<Vec<(u64, EntityRef)>>,
    /// Урон героям с прошлого такта и его причина.
    injuries: Mutex<Vec<(u32, Injury)>>,
    pub hits: Mutex<Vec<(u32, u32, bool, f32)>>,
    /// Короткие динамические вспышки света в темноте: `(измерение, позиция, такт снятия)`.
    light_flashes: Mutex<Vec<(String, [i32; 3], u64)>>,
    /// Стрелы «Ветреной тетивы»: `arrow_entity_id -> expire_tick`.
    pub wind_arrows: Mutex<HashMap<u32, u64>>,
    pub melee: Mutex<crate::people::Melee>,
    pub strikes: Mutex<Vec<crate::people::Strike>>,
    pub calls: Mutex<crate::people::Calls>,
    /// Прочитанные записи сумок: пока номер части тот же, заново её не разбираем.
    pub packs: Mutex<HashMap<u128, [Shard; SHARDS]>>,
    /// След намокания от водных чар: `entity_id -> until_tick`.
    pub wet_until: Mutex<HashMap<u32, u64>>,
    bleeds: Mutex<Vec<Bleed>>,
    window: AtomicI32,
    flying: Mutex<Vec<Flying>>,
    aims: Mutex<Vec<ranged::Aim>>,
    pub cooldown: Mutex<HashMap<(u32, usize), u64>>,
    later: Mutex<Vec<Later>>,
    waits: RwLock<BTreeMap<String, Steps>>,
    tick: AtomicU64,
    dice: AtomicU64,
    /// Содержание, которое ещё читается, и оставшиеся файлы.
    unread: Mutex<Option<TranslationReader>>,
}

/// Сколько файлов содержания разбирать за такт.
const PORTION: usize = 40;

const OP: PermissionLevel = PermissionLevel::Gamemasters;

pub fn uuid(n: u128) -> String {
    let h = format!("{n:032x}");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn cell(p: [f64; 3]) -> [i32; 3] {
    p.map(|x| x.floor() as i32)
}

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn along(p: [f64; 3], d: [f64; 3], n: f64) -> [f64; 3] {
    [p[0] + d[0] * n, p[1] + d[1] * n, p[2] + d[2] * n]
}

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Направление взгляда по повороту головы.
pub(crate) fn look(rotation: [f32; 2]) -> [f64; 3] {
    let (yaw, pitch) = (f64::from(rotation[0]).to_radians(), f64::from(rotation[1]).to_radians());
    [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()]
}

/// Метка, по которой игра узнаёт персонажа: в метках нельзя `:` и `/`.
pub fn npc_tag(id: &str) -> String {
    format!("saga.npc.{}", id.replace([':', '/'], "."))
}

pub fn colored(text: &str, color: &str) -> Text {
    let mut style = text::TextStyle::default();
    style.color = Some(color.to_string());
    Text::literal(text).with_style(style)
}

/// Строка в журнал игры.
pub fn note(host: &dyn ServerHost, line: &str) {
    let _ = host.messages().console_log("saga", ConsoleLevel::Warn, line);
}

/// `common:bread 3` → имя (со свойствами) и количество. В скобках тоже бывают пробелы, поэтому смотрим с конца.
pub fn split_count(item: &str) -> (&str, Option<u32>) {
    match item.rsplit_once(' ') {
        Some((id, n)) if n.parse::<u32>().is_ok() => (id.trim_end(), n.parse().ok()),
        _ => (item.trim_end(), None),
    }
}

pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Engine {
    pub fn lib(&self) -> Arc<Library> {
        self.lib.read().unwrap().clone()
    }

    #[cfg(test)]
    pub fn set_test_lib(&self, lib: Library) {
        self.index_waits(&lib);
        *self.lib.write().unwrap() = Arc::new(lib);
    }

    /// Файлы содержания пришли. До конца разбора в силе прежнее содержание.
    pub fn receive(&self, files: Vec<(String, Vec<u8>)>) {
        *self.unread.lock().unwrap() = Some(TranslationReader::new(files));
    }

    /// Разбирает очередную порцию файлов. Когда всё разобрано, содержание вступает в силу.
    fn digest(&self, host: &mut dyn ServerHost) {
        let editions = {
            let mut unread = self.unread.lock().unwrap();
            let Some(reader) = unread.as_mut() else { return };
            if !reader.advance(PORTION / 2) {
                return;
            }
            unread.take().unwrap().finish()
        };
        let lib = editions.select(is_ru());
        *self.editions.write().unwrap() = editions;
        lib.problems.iter().for_each(|p| note(host, p));
        note(
            host,
            &format!(
                "история «{}», заклинаний {}, сцен {}, персонажей {}, событий {}, ошибок {}",
                lib.story_id,
                lib.spells.len(),
                lib.scenes.len(),
                lib.npcs.len(),
                lib.triggers.len(),
                lib.problems.len()
            ),
        );
        let first = self.lib().story.is_none();
        *self.lib.write().unwrap() = lib.clone();
        self.index_waits(&lib);
        self.arrange(host, &lib);
        // Кто вошёл раньше, чем история прочиталась, начинает её сейчас.
        for player in host.players().server_players() {
            // Номер строки старого окна мог уже означать другой товар или ответ.
            if !first {
                self.close(host, player);
                self.break_cast(host, player);
            }
            if first || self.live(player.uuid(), |l| l.unreadable) || state::load(host, player.uuid()).story != lib.story_id {
                self.join(host, player);
            }
        }
    }

    pub fn reset(&self) {
        crate::sound::reset();
        self.live.lock().unwrap().clear();
        self.flying.lock().unwrap().clear();
        self.aims.lock().unwrap().clear();
        self.cooldown.lock().unwrap().clear();
        self.later.lock().unwrap().clear();
        self.waits.write().unwrap().clear();
        self.people.lock().unwrap().clear();
        self.beasts.lock().unwrap().clear();
        self.waiting_dens.lock().unwrap().clear();
        self.alerted.lock().unwrap().clear();
        self.life.lock().unwrap().clear();
        self.scared.lock().unwrap().clear();
        self.doors.lock().unwrap().clear();
        self.barren.lock().unwrap().clear();
        self.gestures.lock().unwrap().clear();
        self.packs.lock().unwrap().clear();
        self.wet_until.lock().unwrap().clear();
        self.bleeds.lock().unwrap().clear();
        self.hits.lock().unwrap().clear();
        self.light_flashes.lock().unwrap().clear();
        self.wind_arrows.lock().unwrap().clear();
        *self.melee.lock().unwrap() = Default::default();
        self.strikes.lock().unwrap().clear();
        *self.calls.lock().unwrap() = Default::default();
        self.injuries.lock().unwrap().clear();
        self.unread.lock().unwrap().take();
        // Следующий мир прочитает содержание заново.
        *self.lib.write().unwrap() = Arc::default();
        *self.editions.write().unwrap() = Editions::default();
    }

    /// Сколько активных вспышек света разрешено одновременно и общий предел отложенных очисток.
    const MAX_ACTIVE_LIGHT_FLASHES: usize = 24;
    const MAX_LIGHT_FLASHES: usize = 256;

    fn is_held_light_cell(&self, dim: &str, pos: [i32; 3]) -> bool {
        self.live.lock().unwrap().values().any(|l| l.held_light.as_ref().is_some_and(|(d, p, _)| d == dim && *p == pos))
    }

    fn is_flash_cell(&self, dim: &str, pos: [i32; 3]) -> bool {
        self.light_flashes.lock().unwrap().iter().any(|(d, p, _)| d == dim && *p == pos)
    }

    /// Пытается убрать временный `minecraft:light` в клетке `(dim, pos)`.
    /// Возвращает `true`, если уборка завершена (блок снят или там уже не `minecraft:light`),
    /// и `false`, если участок не загружен или `set_block` не сработал.
    fn try_remove_light_block(&self, host: &mut dyn ServerHost, dim: &str, pos: [i32; 3]) -> bool {
        let Some(level) = host.level(dim) else { return false };
        if !level.is_loaded(host, pos) {
            return false;
        }
        let Some(block) = level.block(host, pos) else { return false };
        if block.id(host) != "minecraft:light" {
            return true;
        }
        let Some(air) = host.block_state_id("minecraft:air") else { return false };
        matches!(level.set_block(host, pos, air, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::SUPPRESS_DROPS), Ok(true))
    }

    fn defer_light_cleanup(&self, dim: String, pos: [i32; 3]) {
        let mut flashes = self.light_flashes.lock().unwrap();
        if flashes.iter().any(|(d, p, _)| d == &dim && *p == pos) {
            return;
        }
        if flashes.len() < Self::MAX_LIGHT_FLASHES {
            flashes.push((dim, pos, 0));
        }
    }

    /// Ставит короткую временную вспышку `minecraft:light[level=12..15]` на `duration` тиков,
    /// не затирая чужие блоки и не конфликтуя с `tick_held_light`.
    pub fn flash_light(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [f64; 3], bright: u8, duration: u64) {
        let Some(dim) = level.dimension().id(host) else { return };
        let c = cell(pos);
        let now = self.now();
        let until = now + duration.clamp(4, 12);
        let bright = bright.clamp(12, 15);
        let target = [c, [c[0], c[1] + 1, c[2]], [c[0], c[1] - 1, c[2]]].into_iter().find(|&at| {
            if self.is_held_light_cell(&dim, at) || !level.is_loaded(host, at) {
                return false;
            }
            if self.is_flash_cell(&dim, at) {
                return true;
            }
            level.block(host, at).is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:air" | "minecraft:cave_air"))
        });
        let Some(at) = target else { return };
        {
            let mut flashes = self.light_flashes.lock().unwrap();
            if let Some(existing) = flashes.iter_mut().find(|(d, p, _)| d == &dim && *p == at) {
                if existing.2 > now {
                    existing.2 = existing.2.max(until);
                    return;
                }
            } else if flashes.iter().filter(|(_, _, u)| *u > now).count() >= Self::MAX_ACTIVE_LIGHT_FLASHES
                || flashes.len() >= Self::MAX_LIGHT_FLASHES
            {
                return;
            }
        }
        if let Some(state) = host.block_state_id(&format!("minecraft:light[level={bright}]"))
            && level.set_block(host, at, state, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::SUPPRESS_DROPS).is_ok()
        {
            let mut flashes = self.light_flashes.lock().unwrap();
            if let Some(existing) = flashes.iter_mut().find(|(d, p, _)| d == &dim && *p == at) {
                existing.2 = existing.2.max(until);
            } else if flashes.len() < Self::MAX_LIGHT_FLASHES {
                flashes.push((dim, at, until));
            }
        }
    }

    pub fn tick_light_flashes(&self, host: &mut dyn ServerHost, now: u64) {
        self.tick_light_flashes_with(now, |dim, pos| self.try_remove_light_block(host, dim, pos));
    }

    fn tick_light_flashes_with(&self, now: u64, mut remove: impl FnMut(&str, [i32; 3]) -> bool) {
        let expired: Vec<(String, [i32; 3], u64)> = {
            let mut flashes = self.light_flashes.lock().unwrap();
            let mut out = Vec::new();
            flashes.retain(|(dim, pos, until)| {
                if *until <= now {
                    out.push((dim.clone(), *pos, *until));
                    false
                } else {
                    true
                }
            });
            out
        };
        if expired.is_empty() {
            return;
        }
        let mut deferred = Vec::new();
        for (dim, pos, until) in expired {
            if self.is_held_light_cell(&dim, pos) {
                continue;
            }
            if !remove(&dim, pos) {
                deferred.push((dim, pos, until));
            }
        }
        if !deferred.is_empty() {
            let mut flashes = self.light_flashes.lock().unwrap();
            for (dim, pos, until) in deferred {
                if !flashes.iter().any(|(d, p, _)| d == &dim && *p == pos) && flashes.len() < Self::MAX_LIGHT_FLASHES {
                    flashes.push((dim, pos, until));
                }
            }
        }
    }

    pub fn clear_held_light(&self, host: &mut dyn ServerHost, uuid: u128) {
        self.clear_held_light_with(uuid, |dim, pos| self.try_remove_light_block(host, dim, pos));
    }

    fn clear_held_light_with(&self, uuid: u128, mut remove: impl FnMut(&str, [i32; 3]) -> bool) {
        let old = self.live(uuid, |l| l.held_light.take());
        let Some((dim, pos, _)) = old else { return };
        if self.is_flash_cell(&dim, pos) || self.is_held_light_cell(&dim, pos) {
            return;
        }
        if !remove(&dim, pos) {
            self.defer_light_cleanup(dim, pos);
        }
    }

    /// Перед остановкой сервера чистит все загруженные временные блоки света (и вспышки, и свет в руках игроков).
    pub fn clear_all_lights(&self, host: &mut dyn ServerHost) {
        self.clear_all_lights_with(|dim, pos| self.try_remove_light_block(host, dim, pos));
    }

    fn clear_all_lights_with(&self, mut remove: impl FnMut(&str, [i32; 3]) -> bool) {
        let held: Vec<(String, [i32; 3])> = {
            let mut all = self.live.lock().unwrap();
            all.values_mut().filter_map(|l| l.held_light.take().map(|(d, p, _)| (d, p))).collect()
        };
        let flashes: Vec<(String, [i32; 3], u64)> = std::mem::take(&mut *self.light_flashes.lock().unwrap());
        let mut seen = BTreeSet::new();
        let mut remaining = Vec::new();
        for (dim, pos) in held {
            if seen.insert((dim.clone(), pos)) && !remove(&dim, pos) {
                remaining.push((dim, pos, 0));
            }
        }
        for (dim, pos, until) in flashes {
            if seen.insert((dim.clone(), pos)) && !remove(&dim, pos) {
                remaining.push((dim, pos, until));
            }
        }
        if !remaining.is_empty() {
            let mut out = self.light_flashes.lock().unwrap();
            for entry in remaining {
                if out.len() < Self::MAX_LIGHT_FLASHES {
                    out.push(entry);
                }
            }
        }
    }

    pub fn tick_held_light(&self, host: &mut dyn ServerHost, now: u64) {
        let players = host.players().server_players();
        for p in players {
            let uuid = p.uuid();
            let alive = p.entity().is_alive(host) == Some(true) && p.is_spectator(host) == Some(false);
            let wisp_active = alive && self.live(uuid, |l| l.wisp_until > now);
            let held_level = if alive {
                host.living(p.entity())
                    .map(|l| {
                        [Hand::Main, Hand::Off]
                            .into_iter()
                            .filter_map(|h| l.hand_item(host, h))
                            .map(|s| crate::bag::held_light_level(&s.item().id(host)))
                            .max()
                            .unwrap_or(0)
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            let level_val = if wisp_active { held_level.max(13) } else { held_level };
            if wisp_active && now % 4 == 0 {
                p.entity().run_command_silent(
                    host,
                    "execute at @s anchored eyes positioned ^0.42 ^0.18 ^-0.18 run particle minecraft:end_rod ~ ~ ~ 0.04 0.06 0.04 0.005 1 force",
                    OP,
                );
                if now % 8 == 0 {
                    p.entity().run_command_silent(
                        host,
                        "execute at @s anchored eyes positioned ^0.42 ^0.18 ^-0.18 run particle minecraft:flame ~ ~ ~ 0.03 0.04 0.03 0.002 1 force",
                        OP,
                    );
                }
            }
            if level_val == 0 {
                if self.live(uuid, |l| l.held_light.is_some()) {
                    self.clear_held_light(host, uuid);
                }
                continue;
            }
            let Some(level) = p.level(host) else { continue };
            let Some(dim) = level.dimension().id(host) else { continue };
            let Some(at) = p.entity().position(host) else { continue };
            let [fx, fy, fz] = at.map(|v| v.floor() as i32);
            let target = [[fx, fy + 1, fz], [fx, fy + 2, fz], [fx, fy, fz]].into_iter().find(|&pos| {
                level.is_loaded(host, pos)
                    && level
                        .block(host, pos)
                        .is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:air" | "minecraft:cave_air" | "minecraft:light"))
            });
            let Some(pos) = target else {
                if self.live(uuid, |l| l.held_light.is_some()) {
                    self.clear_held_light(host, uuid);
                }
                continue;
            };
            let current = self.live(uuid, |l| l.held_light.clone());
            if current.as_ref() == Some(&(dim.clone(), pos, level_val)) {
                continue;
            }
            if current.is_some() {
                self.clear_held_light(host, uuid);
            }
            if let Some(state) = host.block_state_id(&format!("minecraft:light[level={level_val}]"))
                && level.set_block(host, pos, state, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::SUPPRESS_DROPS).is_ok()
            {
                self.live(uuid, |l| l.held_light = Some((dim, pos, level_val)));
            }
        }
    }

    /// Отправляет импульс в отдельный attachment `saga_camera:fx` (без конфликта с `saga:view`).
    pub fn send_camera_fx(&self, host: &mut dyn ServerHost, player: PlayerRef, kind: saga_protocol::CameraFxKind, strafe: f32, power: f32) {
        let seq = self.live(player.uuid(), |l| {
            l.camera_fx_seq = l.camera_fx_seq.wrapping_add(1);
            l.camera_fx_seq
        });
        let dto = saga_protocol::CameraFxDto::new(seq, kind, strafe, power);
        let _ = state::CAMERA_FX.set(host, player.uuid(), dto.to_value());
    }

    /// Активна ли защита от урона от падения у игрока (после ветрового рывка).
    pub fn has_no_fall(&self, entity_id: u32) -> bool {
        let now = self.now();
        self.live.lock().unwrap().values().any(|l| (l.entity_id == entity_id || l.arrow.0 == entity_id) && now <= l.no_fall_until)
    }

    /// Ускорение эффективного натяга лука от навыка `archery`, «Острия ветра» и «Ветреной тетивы».
    pub fn on_arrow_loose(&self, host: &mut dyn ServerHost, player: PlayerRef, charge: &mut i32) {
        let now = self.now();
        let s = state::load(host, player.uuid());
        let arch_lvl = crate::mastery::level_f(&s, "archery");
        let (wind_edge, wind_bow) = self.live(player.uuid(), |l| (l.wind_edge_until > now, l.wind_bow_until > now));
        let mult = crate::gear::bow_draw_mult(arch_lvl, wind_edge, wind_bow);
        if mult > 1.0001 && *charge > 0 {
            *charge = ((f64::from(*charge) * mult).round() as i32).max(*charge);
        }
    }

    /// Повышение скорости и настильности стрелы от `archery`, «Острия ветра» и «Ветреной тетивы».
    pub fn on_shoot_bow(&self, host: &mut dyn ServerHost, player: PlayerRef, projectile_id: u32, _force: f32) {
        let now = self.now();
        let s = state::load(host, player.uuid());
        let arch_lvl = crate::mastery::level_f(&s, "archery");
        let (wind_edge, wind_bow) = self.live(player.uuid(), |l| {
            let we = l.wind_edge_until > now;
            let wb = l.wind_bow_until > now;
            if wb {
                l.wind_bow_until = 0;
            }
            (we, wb)
        });
        let mult = crate::gear::bow_speed_mult(arch_lvl, wind_edge, wind_bow);
        if let Some(arrow) = host.entity(projectile_id) {
            if mult > 1.0001 {
                if let Some(vel) = arrow.velocity(host) {
                    arrow.set_velocity(host, [vel[0] * mult, vel[1] * mult, vel[2] * mult]);
                }
                // Компенсируем рост ванильного урона от скорости, чтобы урон стрел задавался навыками, а скорость давала настильность.
                if let Some(proj) = host.projectile(arrow)
                    && let Some(base) = proj.base_damage(host)
                {
                    proj.set_base_damage(host, base / mult);
                }
            }
            if wind_bow {
                self.wind_arrows.lock().unwrap().insert(projectile_id, now + 200);
                player.play_sound(host, "common:spell.air.cast", SoundSource::Players, 0.5, 1.35);
            }
            if (wind_edge || wind_bow)
                && let Some(at) = arrow.position(host)
            {
                let p_id = if wind_bow { "minecraft:gust" } else { "minecraft:small_gust" };
                let _ = host
                    .commands()
                    .run_command(&format!("particle {p_id} {:.2} {:.2} {:.2} 0.12 0.12 0.12 0.02 2 force", at[0], at[1], at[2]));
            }
        }
    }

    /// Отменяет активный замах ближнего или дальнего боя у существа `entity_id` (вехи `polearm` 75, `unarmed` 25).
    pub fn cancel_windup(&self, entity_id: u32) -> bool {
        let mut hit = false;
        {
            let mut s = self.strikes.lock().unwrap();
            let before = s.len();
            s.retain(|x| x.attacker.id() != entity_id);
            hit |= s.len() < before;
        }
        {
            let mut a = self.aims.lock().unwrap();
            let before = a.len();
            a.retain(|x| !x.is_by(entity_id));
            hit |= a.len() < before;
        }
        hit
    }

    pub fn add_bleed(&self, entity: EntityRef, player: PlayerRef, ticks: u8, dmg: f32) {
        let mut all = self.bleeds.lock().unwrap();
        if let Some(b) = all.iter_mut().find(|b| b.entity == entity) {
            b.left = b.left.max(ticks);
            b.dmg = b.dmg.max(dmg);
        } else {
            all.push(Bleed { entity, player: player.uuid(), left: ticks, dmg });
        }
    }

    fn tick_bleeds(&self, host: &mut dyn ServerHost) {
        let mut all = std::mem::take(&mut *self.bleeds.lock().unwrap());
        all.retain_mut(|b| {
            if b.left == 0 || b.entity.is_alive(host) != Some(true) {
                return false;
            }
            b.left = b.left.saturating_sub(20);
            if let Some(l) = host.living(b.entity)
                && let Some(hp) = l.health(host)
            {
                if hp <= b.dmg {
                    l.set_health(host, 0.5);
                    let cause = host.player(b.player).map(|p| p.entity());
                    let _ = b.entity.hurt(host, "minecraft:generic", 2.0, cause, cause);
                    return false;
                }
                l.set_health(host, hp - b.dmg);
                if let Some(at) = b.entity.position(host) {
                    let _ = host.commands().run_command(&format!(
                        "particle minecraft:damage_indicator {:.2} {:.2} {:.2} 0.25 0.35 0.25 0.02 3",
                        at[0],
                        at[1] + 1.0,
                        at[2]
                    ));
                }
            }
            b.left > 0
        });
        *self.bleeds.lock().unwrap() = all;
    }

    /// Мокрая ли цель сейчас (в воде, под дождём или под недавним следом водных чар).
    pub fn is_wet(&self, host: &dyn ServerHost, e: EntityRef) -> bool {
        if e.is_in_water(host) == Some(true) {
            return true;
        }
        if self.wet_until.lock().unwrap().get(&e.id()).is_some_and(|&u| u > self.now()) {
            return true;
        }
        e.level(host).is_some_and(|l| l.is_raining(host) == Some(true))
    }

    fn douse_fire_around(&self, host: &mut dyn ServerHost, ctx: &Ctx, center: [f64; 3]) {
        let Some(level) = ctx.player.entity().level(host) else { return };
        let Some(air) = host.block_state_id("minecraft:air") else { return };
        let c = cell(center);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let pos = [c[0] + dx, c[1] + dy, c[2] + dz];
                    if level.block(host, pos).is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:fire" | "minecraft:soul_fire")) {
                        let _ = level.set_block(host, pos, air, BlockUpdateFlags::CLIENTS);
                    }
                }
            }
        }
    }

    fn spell_element(&self, ctx: &Ctx) -> saga_domain::magic::ElementalTag {
        let Some(m) = &ctx.magic else { return saga_domain::magic::ElementalTag::Neutral };
        let id = m.spell_id();
        if id.is_empty() {
            return saga_domain::magic::ElementalTag::Neutral;
        }
        let lib = self.lib();
        let school = lib.spells.get(id).map_or("", |sp| sp.school.as_str());
        saga_domain::magic::ElementalTag::from_spell(id, school)
    }

    fn check_heavy_block(&self, host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
        let pending = self.live(player.uuid(), |l| {
            let (attacker, dmg, due) = l.heavy_block_check?;
            if now >= due {
                l.heavy_block_check = None;
                Some((attacker, dmg))
            } else {
                None
            }
        });
        let Some((attacker, base_dmg)) = pending else { return };
        if attacker.is_alive(host) != Some(true) || player.entity().is_alive(host) != Some(true) {
            return;
        }
        // Настоящее парирование (атакующий получил `saga.stagger`) полностью спасает.
        let parried = attacker.tags(host).is_some_and(|t| t.iter().any(|x| x == "saga.stagger"))
            || self.melee.lock().unwrap().just_parried.get(&attacker.id()).is_some_and(|&u| u >= now);
        if parried {
            return;
        }
        let st = state::load(host, player.uuid());
        // Веха «Блок и парирование» 75: держит даже удар крупного зверя без пробоя щита!
        if crate::mastery::has_milestone(&st, "block", 75) {
            let _ = player.action_bar(host, colored(tr("Щит выдержал натиск зверя!", "Your shield held against the beast!"), "#e8c872"));
            return;
        }
        // Пассивный деревянный щит пробит: 35% урона, сильный отброс, короткая задержка, звук треска.
        player.entity().remove_tag(host, "saga.parried");
        self.live(player.uuid(), |l| l.riposte_until = 0);
        let dmg = (base_dmg * 0.35).max(1.5);
        let _ = player.entity().hurt(host, "minecraft:generic", dmg, Some(attacker), Some(attacker));
        if let (Some(ap), Some(pp)) = (attacker.position(host), player.entity().position(host)) {
            let dx = pp[0] - ap[0];
            let dz = pp[2] - ap[2];
            let len = dx.hypot(dz).max(0.01);
            player.entity().push(host, [dx / len * 0.95, 0.28, dz / len * 0.95]);
        }
        let _ = host.commands().run_command(&format!("effect give {} minecraft:slowness 1 2 true", uuid(player.uuid())));
        player.play_sound(host, "minecraft:item.shield.break", SoundSource::Players, 0.9, 0.85);
        let _ = player.action_bar(host, colored(tr("Щит треснул под ударом зверя!", "The beast cracked your shield!"), "#e08048"));
    }

    fn check_stealth_sneak(&self, host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
        if !self.plain_for(host, player) || player.entity().is_shift_key_down(host) != Some(true) {
            return;
        }
        let Some(here) = player.entity().position(host) else { return };
        let ready = self.live(player.uuid(), |l| {
            let moved = l.stealth_last_pos.is_some_and(|p| distance(p, here) >= 0.35);
            l.stealth_last_pos = Some(here);
            moved && now >= l.stealth_tick_until
        });
        if !ready {
            return;
        }
        let lib = self.lib();
        let eye = player.entity().eye_position(host).unwrap_or(here);
        let night = self.is_night(host, player);
        let near_guard = self.nearby_people(host, here, 12.0).into_iter().any(|(id, e, _)| {
            lib.npcs.get(&id).is_some_and(|n| n.guard.is_some())
                && !self.live(player.uuid(), |l| l.foes.as_ref().is_some_and(|f| f.contains(&e.id())))
                && !crate::crime::spots(host, e, player, eye, night, false)
        });
        let near_hostile = if near_guard {
            true
        } else {
            player.level(host).is_some_and(|lvl| {
                lvl.entities_in(host, here.map(|x| x - 12.0), here.map(|x| x + 12.0)).unwrap_or_default().into_iter().any(|e| {
                    e != player.entity()
                        && e.is_alive(host) == Some(true)
                        && !self.is_follower(e.id())
                        && e.kind(host).is_some_and(|k| {
                            let id = k.id(host);
                            !crate::people::is_person(host, &id)
                                && lib.beast_of(&id).map_or_else(|| k.category(host) == Some(MobCategory::Monster), |(_, b)| b.hostile)
                        })
                        && host.mob(e).and_then(|m| m.target(host)).is_none_or(|t| t.entity() != player.entity())
                })
            })
        };
        if near_hostile {
            self.live(player.uuid(), |l| l.stealth_tick_until = now + 120);
            self.practice(host, player, "stealth", 0.18);
        }
    }

    pub fn leave(&self, player: u128) {
        crate::cook::cancel(player);
        crate::duel::cancel(player);
        self.live.lock().unwrap().remove(&player);
        self.packs.lock().unwrap().remove(&player);
        self.flying.lock().unwrap().retain(|f| f.ctx.player.uuid() != player);
        self.later.lock().unwrap().retain(|l| l.player != player);
    }

    pub fn live<T>(&self, player: u128, f: impl FnOnce(&mut Live) -> T) -> T {
        f(self.live.lock().unwrap().entry(player).or_default())
    }

    pub fn now(&self) -> u64 {
        self.tick.load(Ordering::Relaxed)
    }

    pub fn window_id(&self) -> i32 {
        self.window.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Есть ли мод экрана. Если нет, окна рисует сам движок.
    pub fn has_ui(&self, host: &dyn ServerHost) -> bool {
        host.mods().get("saga_ui").is_some()
    }

    /// Есть ли мод движений. Без него жители просто стоят на своих местах.
    pub fn has_moves(&self, host: &dyn ServerHost) -> bool {
        host.mods().get("saga_moves").is_some()
    }

    /// Число от 0 до 1.
    pub fn roll(&self) -> f64 {
        let mut x = self.dice.load(Ordering::Relaxed) ^ self.now().wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.dice.store(x, Ordering::Relaxed);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Действия истории: от лица игрока, на месте игрока.
    pub fn story_ctx(&self, host: &dyn ServerHost, player: PlayerRef) -> Ctx {
        let e = player.entity();
        let pos = e.position(host).unwrap_or_default();
        Ctx {
            player,
            magic: None,
            target: Some(e),
            pos,
            palm: None,
            block: Some(add(cell(pos), [0, -1, 0])),
            normal: [0, 1, 0],
            dir: look(e.rotation(host).unwrap_or_default()),
            mastery: 0.0,
            power: 1.0,
            depth: 0,
            fleeting: false,
        }
    }

    // ---------- Условия ----------

    pub fn value(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State, name: &str) -> f64 {
        let e = player.entity();
        let yes = |b: bool| if b { 1.0 } else { 0.0 };
        if let Some((kind, arg)) = name.split_once(':') {
            match kind {
                "with" => return yes(s.companion == arg),
                "lit" => return self.lit(host, player, arg) as f64,
                "knows" => return yes(s.spells.iter().any(|x| x == arg)),
                "has" => return self.count_item(host, player, arg) as f64,
                "gift" => return yes(s.gifts.contains(arg)),
                "kills" => return s.kills.get(arg).copied().unwrap_or(0.0),
                "den_kills" => return s.flag(&format!("~den_kills:{arg}")),
                // Номер шага, считая с единицы.
                "quest" => return s.quests.get(arg).map_or(0.0, |q| q.step as f64 + 1.0),
                "done" => return yes(s.done.contains(arg)),
                "after_dawn" => return yes(crate::hero::after_dawn(s, arg, self.clock(host, player))),
                "hospital" => return yes(s.hospital == arg),
                "wears" => {
                    return yes(crate::pack::clothes(host, player.uuid()).iter().any(|id| !id.is_empty() && id == arg)
                        || player
                            .inventory_slots(host)
                            .is_some_and(|slots| slots.iter().any(|(n, item)| (36..40).contains(n) && item.item().id(host) == arg)));
                }
                "fine" => return crate::law::fine(s, arg, self.clock(host, player)),
                "biome" | "dimension" => {
                    let Some(level) = player.level(host) else { return 0.0 };
                    if kind == "biome" {
                        let at = e.block_position(host).unwrap_or_default();
                        return yes(level.biome_at(host, at).as_deref() == Some(arg));
                    }
                    return yes(level.dimension().id(host).as_deref() == Some(arg));
                }
                _ => {}
            }
        }
        if let Some(m) = name.strip_prefix("day_mod:") {
            if let Ok(modulus) = m.parse::<u64>()
                && modulus > 0
            {
                return (crate::hero::day_index(self.clock(host, player)) % modulus) as f64;
            }
            return 0.0;
        }
        if let Some(school) = name.strip_prefix("mastery.") {
            return s.mastery(school);
        }
        if let Some(id) = name.strip_prefix("stat.") {
            return stat(&self.lib(), s, id);
        }
        match name {
            "fair_day" => yes(crate::hero::is_fair_day(self.clock(host, player))),
            "mana" => s.mana,
            "strain" => s.strain,
            "gold" => s.gold,
            "points" => s.points,
            "level" => f64::from(s.level),
            "xp" => s.xp,
            "wound" => self.wound(host, player, s),
            "hour" => hour(self.clock(host, player)),
            "y" => e.position(host).unwrap_or_default()[1],
            "wounded" => host.living(e).map_or(0.0, |l| yes(l.health(host).unwrap_or(0.0) < l.max_health(host).unwrap_or(0.0))),
            "health" => host.living(e).and_then(|l| l.health(host)).map_or(0.0, f64::from),
            "at_gate" => yes(self.at_gate(host, player)),
            "dressed" => {
                let clothes = crate::pack::clothes(host, player.uuid());
                let slots = player.inventory_slots(host).unwrap_or_default();
                let decent = |id: &str| crate::pack::two(host, "saga:decent", id);
                yes([38, 37]
                    .into_iter()
                    .enumerate()
                    .all(|(i, slot)| decent(&clothes[i]) || slots.iter().any(|(n, item)| *n == slot && decent(&item.item().id(host)))))
            }
            "sneaking" => yes(e.is_shift_key_down(host).unwrap_or(false)),
            "hot_items" => yes(self.has_hot_items(host, player)),
            "armed_hand" => {
                let h = self.hand(host, player);
                yes(crate::law::armed(&h) && !h.contains("bow") && !h.contains("staff"))
            }
            "in_water" => yes(e.is_in_water(host).unwrap_or(false)),
            "temperature" | "downfall" | "night" | "day" | "raining" => {
                let Some(level) = player.level(host) else { return 0.0 };
                match name {
                    "raining" => yes(level.is_raining(host).unwrap_or(false)),
                    "night" | "day" => {
                        let t = level.day_time(host).unwrap_or(0).rem_euclid(24000);
                        yes((13000..23000).contains(&t) == (name == "night"))
                    }
                    _ => {
                        let at = e.block_position(host).unwrap_or_default();
                        let biome = level.biome_at(host, at).unwrap_or_default();
                        level
                            .biome_properties(host, &biome)
                            .map_or(0.5, |b| f64::from(if name == "downfall" { b.downfall } else { b.temperature }))
                    }
                }
            }
            // `hunting>=1` — то же, что `stat.hunting>=1`, если такой метки нет.
            flag => {
                let lib = self.lib();
                if !s.flags.contains_key(flag) && lib.stats.contains_key(flag) { stat(&lib, s, flag) } else { s.flag(flag) }
            }
        }
    }

    pub fn check(&self, host: &mut dyn ServerHost, player: PlayerRef, conds: &[Cond]) -> bool {
        if conds.is_empty() {
            return true;
        }
        let s = state::load(host, player.uuid());
        conds.iter().all(|c| {
            let v = self.value(host, player, &s, &c.name);
            c.test(v)
        })
    }

    /// Сколько таких вещей у игрока всего: в ячейках и в записи.
    pub fn count_item(&self, host: &mut dyn ServerHost, player: PlayerRef, item: &str) -> u32 {
        let own: u32 = player.inventory(host).unwrap_or_default().iter().filter(|i| i.item().id(host) == item).map(ItemStack::count).sum();
        own.saturating_add(self.stored(host, player, item))
    }

    // ---------- Действия ----------

    pub fn fill(&self, host: &mut dyn ServerHost, ctx: &Ctx, text: &str) -> String {
        self.fill_from(host, ctx, text, None)
    }

    fn fill_from(&self, host: &mut dyn ServerHost, ctx: &Ctx, text: &str, staged: Option<&State>) -> String {
        if !text.contains('{') {
            return text.to_string();
        }
        let mut out = text
            .replace("{player}", &ctx.player.name(host).unwrap_or_default())
            .replace("{x}", &format!("{:.2}", ctx.pos[0]))
            .replace("{y}", &format!("{:.2}", ctx.pos[1]))
            .replace("{z}", &format!("{:.2}", ctx.pos[2]))
            .replace("{power}", &format!("{:.2}", ctx.power))
            .replace("{mastery}", &format!("{:.2}", ctx.mastery));
        if !out.contains("{gold}") && !out.contains("{level}") && !out.contains("{flag:") {
            return out;
        }
        let loaded;
        let s = match staged {
            Some(s) => s,
            None => {
                loaded = state::load(host, ctx.player.uuid());
                &loaded
            }
        };
        if out.contains("{gold}") || out.contains("{level}") {
            out = out.replace("{gold}", &s.gold.to_string()).replace("{level}", &s.level.to_string());
        }
        // `{flag:gold}` — значение метки сюжета.
        if out.contains("{flag:") {
            while let Some(i) = out.find("{flag:") {
                let Some(end) = out[i..].find('}') else { break };
                let value = s.flag(&out[i + 6..i + end]);
                out.replace_range(i..=i + end, &value.to_string());
            }
        }
        out
    }

    /// Команда от имени игрока в точке действия.
    pub fn command(&self, host: &mut dyn ServerHost, ctx: &Ctx, line: &str) -> bool {
        let [x, y, z] = ctx.pos;
        ctx.player.entity().run_command_silent(host, &format!("execute positioned {x:.3} {y:.3} {z:.3} run {line}"), OP)
    }

    fn block_id(&self, host: &dyn ServerHost, ctx: &Ctx, at: [i32; 3]) -> String {
        ctx.player.entity().level(host).and_then(|l| l.block(host, at)).map(|b| b.id(host)).unwrap_or_default()
    }

    fn step(&self, host: &mut dyn ServerHost, ctx: &Ctx, step: &Step) {
        let big = |n: &Num| n.at(ctx.mastery) * ctx.power;
        let projectile = ctx.magic.as_ref().filter(|m| ctx.foreign() && m.projectile);
        let target =
            ctx.target.filter(|t| t.is_alive(host) == Some(true) && !projectile.is_some_and(|m| m.deflected.load(Ordering::Relaxed)));
        match step {
            Step::Light { radius, lit } => self.lights(host, ctx, *radius, *lit),
            Step::Ward { fraction, seconds } if ctx.caster() == ctx.player.entity() => {
                let until = self.now() + magic::ticks(*seconds);
                self.live(ctx.player.uuid(), |l| l.ward = Some((until, *fraction)));
                ctx.applied();
            }
            Step::Scare { seconds, health } => {
                if let Some(t) = target
                    && self.scare(host, t, *health, magic::ticks(big(seconds)))
                {
                    ctx.applied();
                }
            }
            Step::Cast { spell, mastery } => {
                self.begin_cast(host, ctx.player, spell, Some((*mastery, None)));
            }
            Step::Bolt(b) => {
                let fly = Flying { bolt: b.clone(), ctx: ctx.clone(), left: b.range.at(ctx.mastery), arc: None, gone: 0. };
                if b.speed > 0.0 {
                    self.flying.lock().unwrap().push(fly);
                } else {
                    let all = fly.left;
                    self.fly(host, fly, all);
                }
            }
            Step::Damage { amount, kind } => {
                if let Some(t) = target {
                    let from = ctx.caster();
                    let cause = (t != from).then_some(from);
                    let fraction = self.ward_for(host, t, ctx);
                    let element = self.spell_element(ctx);
                    let target_kind = t.kind(host).map(|k| k.id(host)).unwrap_or_default();
                    let target_state = saga_domain::magic::ElementalTarget::from_entity_kind(&target_kind, self.is_wet(host, t), false);
                    let reaction = saga_domain::magic::evaluate_synergy(element, target_state);
                    // Защита moves распознаёт тип снаряда. Если удар отражён, его яд и огонь тоже не проходят.
                    let kind = if projectile.is_some() { "minecraft:mob_projectile" } else { kind };
                    if fraction > 0.
                        && t.hurt(host, kind, (big(amount) * reaction.damage_mult * fraction) as f32, cause, cause) == Some(true)
                    {
                        ctx.applied();
                        if !ctx.foreign() && t != from {
                            let killed =
                                t.is_alive(host) == Some(false) || host.living(t).and_then(|l| l.health(host)).is_some_and(|h| h <= 0.0);
                            ctx.damaged_target(t.id(), killed);
                        }
                        if let Some((secs, amp)) = reaction.slowness
                            && let Some(u) = t.uuid(host)
                        {
                            self.command(host, ctx, &format!("effect give {} minecraft:slowness {secs} {amp} true", uuid(u)));
                        }
                        if let Some(particle) = reaction.particle
                            && let Some(at) = t.position(host)
                        {
                            let _ = host.commands().run_command(&format!(
                                "particle {particle} {:.2} {:.2} {:.2} 0.4 0.5 0.4 0.03 12",
                                at[0],
                                at[1] + 1.0,
                                at[2]
                            ));
                        }
                        if let Some(wet_ticks) = reaction.wet_ticks {
                            self.wet_until.lock().unwrap().insert(t.id(), self.now() + wet_ticks);
                        }
                        if reaction.douse_fire {
                            t.clear_fire(host);
                            if let Some(at) = t.position(host) {
                                self.douse_fire_around(host, ctx, at);
                            }
                        }
                        if let Some(ignite_ticks) = reaction.ignite_ticks {
                            t.set_remaining_fire_ticks(host, ignite_ticks);
                        }
                        if reaction.clear_regeneration {
                            t.run_command_silent(host, "effect clear @s minecraft:regeneration", OP);
                        }
                        if let Some((msg, color)) = reaction.action_bar
                            && !ctx.foreign()
                        {
                            let _ = ctx.player.action_bar(host, colored(msg, color));
                        }
                    } else if let Some(m) = projectile {
                        m.deflected.store(true, Ordering::Relaxed);
                    }
                }
            }
            Step::Burn(seconds) => {
                if let Some(t) = target {
                    let ticks = (big(seconds) * self.ward_for(host, t, ctx) * 20.) as i32;
                    if ticks > 0 && t.set_remaining_fire_ticks(host, ticks) {
                        ctx.applied();
                        let target_kind = t.kind(host).map(|k| k.id(host)).unwrap_or_default();
                        let reaction = saga_domain::magic::evaluate_synergy(
                            saga_domain::magic::ElementalTag::Fire,
                            saga_domain::magic::ElementalTarget::from_entity_kind(&target_kind, false, false),
                        );
                        if reaction.clear_regeneration {
                            t.run_command_silent(host, "effect clear @s minecraft:regeneration", OP);
                        }
                        if let Some((msg, color)) = reaction.action_bar
                            && !ctx.foreign()
                        {
                            let _ = ctx.player.action_bar(host, colored(msg, color));
                        }
                    }
                }
            }
            Step::Unburn => {
                let reaction =
                    saga_domain::magic::evaluate_synergy(self.spell_element(ctx), saga_domain::magic::ElementalTarget::default());
                if let Some(t) = target {
                    if let Some(wet_ticks) = reaction.wet_ticks {
                        self.wet_until.lock().unwrap().insert(t.id(), self.now() + wet_ticks);
                    }
                    if t.is_on_fire(host) == Some(true) && t.clear_fire(host) {
                        ctx.applied();
                    }
                    if reaction.douse_fire
                        && let Some(at) = t.position(host)
                    {
                        self.douse_fire_around(host, ctx, at);
                    }
                }
            }
            Step::Push { force, lift } => {
                if let Some(t) = target {
                    let fraction = self.ward_for(host, t, ctx);
                    let f = big(force) * fraction;
                    if fraction > 0.
                        && (f != 0. || *lift != 0.)
                        && t.push(host, [ctx.dir[0] * f, ctx.dir[1] * f * 0.5 + lift * fraction, ctx.dir[2] * f])
                    {
                        ctx.applied();
                    }
                }
            }
            Step::Effect { id, seconds, level } => {
                if let Some(body) = target
                    && let Some(t) = body.uuid(host)
                {
                    let fraction = self.ward_for(host, body, ctx);
                    if fraction <= 0. {
                        return;
                    }
                    let seconds = (big(seconds) * fraction).round().max(1.0);
                    if self.command(host, ctx, &format!("effect give {} {id} {seconds} {}", uuid(t), level - 1)) {
                        ctx.applied();
                    }
                }
            }
            Step::Block { id, at, replace, only_on } => {
                let Some(b) = ctx.block else { return };
                if !only_on.is_empty() && !matches(only_on, &self.block_id(host, ctx, b)) {
                    return;
                }
                let [x, y, z] = match at {
                    At::Before => add(b, ctx.normal),
                    At::On => b,
                    At::Here => cell(ctx.pos),
                };
                if self.put(host, ctx, [x, y, z], id, if *replace { "replace" } else { "keep" }) {
                    ctx.applied();
                }
            }
            Step::Clear { only, radius, drop } => {
                let r = (*radius).clamp(0, 6);
                let c = cell(ctx.pos);
                for d in (-r..=r).flat_map(|x| (-r..=r).flat_map(move |y| (-r..=r).map(move |z| [x, y, z]))) {
                    let [x, y, z] = add(c, d);
                    if matches(only, &self.block_id(host, ctx, [x, y, z])) {
                        let how = if *drop { "destroy" } else { "replace" };
                        let id = self.block_id(host, ctx, [x, y, z]);
                        if id != "minecraft:air" && self.put(host, ctx, [x, y, z], "minecraft:air", how) {
                            ctx.changed([x, y, z], id);
                        }
                    }
                }
            }
            Step::Column { height, only_on, swap } => {
                let Some(b) = ctx.block else { return };
                let id = self.block_id(host, ctx, b);
                if !matches(only_on, &id) {
                    return;
                }
                let id = swap.get(&id).unwrap_or(&id).clone();
                for i in 1..=(big(height).round() as i32).clamp(1, 8) {
                    let [x, y, z] = add(b, ctx.normal.map(|n| n * i));
                    if !self.put(host, ctx, [x, y, z], &id, "keep") {
                        break;
                    }
                    ctx.applied();
                }
            }
            Step::Crumble { only, count } => {
                let Some(b) = ctx.block else { return };
                let id = self.block_id(host, ctx, b);
                if !matches(only, &id) {
                    return;
                }
                let most = (big(count).round() as usize).clamp(1, 64);
                let mut queue = vec![b];
                let mut done = 0;
                while done < queue.len() && queue.len() < most {
                    for d in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]] {
                        let n = add(queue[done], d);
                        if queue.len() < most && !queue.contains(&n) && self.block_id(host, ctx, n) == id {
                            queue.push(n);
                        }
                    }
                    done += 1;
                }
                for [x, y, z] in queue {
                    if self.put(host, ctx, [x, y, z], "minecraft:air", "replace") {
                        ctx.changed([x, y, z], id.clone());
                    }
                    self.command(host, ctx, &format!("particle minecraft:ash {x} {y} {z} 0.4 0.4 0.4 0.01 12"));
                }
            }
            Step::Particles { id, count, spread } => {
                let ctx = &Ctx { pos: magic::drift(ctx.pos, ctx.palm, 0.), ..ctx.clone() };
                self.command(host, ctx, &format!("particle {id} ~ ~ ~ {spread} {spread} {spread} 0.02 {count} force"));
            }
            Step::Sound { id, volume, pitch } => {
                self.command(host, ctx, &format!("playsound {id} player @a ~ ~ ~ {volume} {pitch}"));
            }
            Step::Run(line) => {
                let line = self.fill(host, ctx, line);
                match target.filter(|t| *t != ctx.player.entity()).and_then(|t| t.uuid(host)) {
                    Some(t) => self.command(host, ctx, &format!("execute as {} run {line}", uuid(t))),
                    None => self.command(host, ctx, &line),
                };
            }

            Step::Say { text, from } => {
                let text = self.fill(host, ctx, text);
                let line = if from.is_empty() {
                    Text::literal(text)
                } else {
                    colored(&format!("{from}: "), "#e8c872").append(colored(&text, "#ffffff"))
                };
                let _ = ctx.player.tell(host, line);
            }
            Step::Title { title, subtitle } => {
                let (title, subtitle) = (self.fill(host, ctx, title), self.fill(host, ctx, subtitle));
                ctx.player.title_times(host, 15, 70, 25);
                let _ = ctx.player.subtitle(host, Text::literal(subtitle));
                let _ = ctx.player.title(host, Text::literal(title));
            }
            Step::Scene(id) => self.scene(host, ctx, id),
            Step::Close => self.close(host, ctx.player),
            Step::Npc { id, at, yaw } => {
                let lib = self.lib();
                let to = at.as_ref().and_then(|s| lib.at(s)).map(|[x, y, z, own]| [x, y, z, yaw.unwrap_or(own)]);
                match lib.npcs.get(id) {
                    Some(npc) if npc.at.is_some() => self.move_resident(host, ctx, id, npc, to),
                    _ => {
                        let [x, y, z, own] = to.unwrap_or([ctx.pos[0], ctx.pos[1], ctx.pos[2], yaw.unwrap_or(0.0)]);
                        self.npc(host, ctx, id, [x, y, z], own);
                    }
                }
            }
            Step::NpcGone(id) if self.lib().npcs.get(id).is_some_and(|n| n.at.is_some()) => self.dismiss(host, ctx, id),
            Step::NpcGone(id) => {
                let who = format!("@e[tag={}]", npc_tag(id));
                self.command(host, ctx, &format!("execute as {who} at @s run tp @s ~ -300 ~"));
                self.command(host, ctx, &format!("kill {who}"));
            }
            Step::Teleport(spot) => {
                if let Some(to) = self.lib().at(spot) {
                    self.clear_held_light(host, ctx.player.uuid());
                    let turn = matches!(spot, Spot::Named(_)) || to[3] != 0.0;
                    ctx.player.entity().teleport_to(host, [to[0], to[1], to[2]], turn.then_some([to[3] as f32, 0.0]));
                }
            }
            Step::Pardon(id) => self.show_pardon(host, ctx.player, id),
            Step::Trade(id) => self.trade(host, ctx.player, id),
            Step::Teach(id) => self.teach(host, ctx.player, id),
            Step::Duel { npc, bet, win, lose } => self.start_duel(host, ctx.player, npc, *bet, win, lose),
            Step::Dice { npc, bets } => self.open_dice(host, ctx.player, npc, bets.clone()),
            Step::Book(id) => {
                self.open_book(host, ctx.player, id, 0);
            }
            Step::Launder(fee) => self.launder_stolen(host, ctx.player, *fee),
            Step::Temper { kind, fee } => {
                self.temper_weapon(host, ctx.player, kind, *fee);
            }
            // Изменения героя уже применены до вызова внешних действий.
            Step::HealFull => self.heal_body(host, ctx.player),
            _ => {}
        }
    }

    /// Полёт сгустка на `by` блоков; если ещё летит, вернёт его обратно в очередь.
    fn fly(&self, host: &mut dyn ServerHost, mut f: Flying, by: f64) {
        let me = f.ctx.caster();
        let Some(level) = me.level(host) else { return };
        let from = f.ctx.pos;
        let by = if let Some(v) = &mut f.arc {
            let speed = distance(*v, [0.; 3]).max(0.01);
            f.ctx.dir = v.map(|x| x / speed);
            v[1] -= 0.05;
            speed
        } else {
            by
        };
        let by = by.min(f.left);
        let to = along(from, f.ctx.dir, by);
        let fluid = if f.bolt.in_water { ClipFluid::None } else { ClipFluid::Any };
        let wall = level.clip(host, from, to, ClipBlock::Collider, fluid).filter(|h| !h.miss);
        let reach = wall.as_ref().map_or(by, |h| distance(from, h.location));
        let hit = level
            .ray_trace_entities(host, from, along(from, f.ctx.dir, reach), 0.3, Some(me))
            .unwrap_or_default()
            .into_iter()
            .filter(|h| {
                host.living(h.entity).is_some() && h.entity.is_alive(host).unwrap_or(false) && self.valid_target(host, &f.ctx, h.entity)
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let end = hit.as_ref().map(|h| h.location).unwrap_or_else(|| along(from, f.ctx.dir, reach));
        // След: точка на каждые полблока.
        let long = distance(from, end);
        for i in 1..=((long * 2.0).ceil() as usize).min(64) {
            let d = (i as f64 / 2.0).min(long);
            f.ctx.pos = magic::drift(along(from, f.ctx.dir, d), f.ctx.palm, f.gone + d);
            self.command(host, &f.ctx.clone(), &format!("particle {} ~ ~ ~ 0.06 0.06 0.06 0.005 2 force", f.bolt.particle));
        }
        f.ctx.pos = end;
        f.gone += long;
        let bolt = f.bolt.clone();
        let palm = f.ctx.palm.take();
        if let Some(h) = hit {
            if f.ctx.foreign() && self.blocked(host, h.entity, f.ctx.dir) {
                return;
            }
            if let Some(m) = &mut f.ctx.magic {
                m.projectile = true;
                if let Some(sp) = self.lib().spells.get(m.spell_id())
                    && let Some((lvl, dur)) = magic::is_flash_spell(m.spell_id(), &sp.school)
                {
                    self.flash_light(host, level, end, lvl, dur);
                }
            }
            self.touched(host, &f.ctx, h.entity);
            let feet = h.entity.block_position(host).unwrap_or(cell(end));
            f.ctx.target = Some(h.entity);
            f.ctx.block = Some(add(feet, [0, -1, 0]));
            f.ctx.normal = [0, 1, 0];
            self.run(host, &f.ctx, &bolt.on_entity);
        } else if let Some(h) = wall {
            if let Some(m) = &f.ctx.magic
                && let Some(sp) = self.lib().spells.get(m.spell_id())
                && let Some((lvl, dur)) = magic::is_flash_spell(m.spell_id(), &sp.school)
            {
                self.flash_light(host, level, end, lvl, dur);
            }
            f.ctx.target = None;
            f.ctx.block = Some(h.block);
            f.ctx.normal = match format!("{:?}", h.face).to_lowercase().as_str() {
                "down" => [0, -1, 0],
                "north" => [0, 0, -1],
                "south" => [0, 0, 1],
                "west" => [-1, 0, 0],
                "east" => [1, 0, 0],
                _ => [0, 1, 0],
            };
            // Вода гасит то, что в ней не летает.
            let wet = !bolt.in_water && self.block_id(host, &f.ctx, h.block) == "minecraft:water";
            f.ctx.struck(h.block, self.block_id(host, &f.ctx, h.block));
            self.run(host, &f.ctx, if wet { &bolt.on_end } else { &bolt.on_block });
        } else {
            f.left -= by;
            if f.left > 0.01 {
                f.ctx.palm = palm;
                self.flying.lock().unwrap().push(f);
            } else {
                f.ctx.target = None;
                f.ctx.block = None;
                self.run(host, &f.ctx, &bolt.on_end);
            }
        }
    }

    // ---------- Чары ----------

    /// Игрок просит сотворить выбранное заклинание. `item` — что у него в руке.
    pub fn cast(&self, host: &mut dyn ServerHost, player: PlayerRef, item: &str) {
        let s = state::load(host, player.uuid());
        self.cast_spell(host, player, &s.chosen, item, true);
    }

    /// Быстрая кнопка чар (`R`): творит `s.quick_spell` не переключая слот в руке и не меняя `s.chosen`.
    pub fn quick_cast(&self, host: &mut dyn ServerHost, player: PlayerRef, input: [f32; 2]) {
        let me = player.uuid();
        let now = self.now();
        self.live(me, |l| l.dash_input = Some((now, input)));
        let s = state::load(host, me);
        if s.quick_spell.is_empty() || !s.spells.contains(&s.quick_spell) {
            return;
        }
        let lib = self.lib();
        if lib.spells.get(&s.quick_spell).is_none_or(|sp| sp.hold.is_some()) {
            return;
        }
        let main = self.hand(host, player);
        let focus = if lib.focuses.values().any(|f| f.item == main) {
            main
        } else {
            host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Off)).map(|i| i.item().id(host)).unwrap_or_default()
        };
        self.cast_spell(host, player, &s.quick_spell, &focus, false);
    }

    fn cast_spell(&self, host: &mut dyn ServerHost, player: PlayerRef, spell_id: &str, item: &str, warn_missing: bool) {
        let lib = self.lib();
        let me = player.uuid();
        if !lib.story.as_ref().is_some_and(|s| s.magic)
            || player.is_spectator(host).unwrap_or(true)
            || player.entity().is_alive(host) != Some(true)
        {
            return;
        }
        let now = self.now();
        let s = state::load(host, me);
        let Some(spell) = lib.spells.get(spell_id) else {
            if warn_missing {
                let _ = player.action_bar(host, colored(lib.text("no_spell"), "#c0c0c0"));
            }
            return;
        };
        // Личная перезарядка игнорирует общую паузу `pause`; `instant_cancel` прерывает долгий замах другого заклинания.
        let gate = self.live(me, |l| {
            magic::resolve_cast_gate(
                spell,
                spell_id,
                now,
                l.ready_at,
                &l.own_cd,
                l.chant.as_ref().map(|c| c.spell.as_str()),
                l.channel.is_some(),
            )
        });
        if gate == magic::CastGate::Blocked {
            return;
        }
        let refuse = |host: &mut dyn ServerHost, text: &str| {
            let _ = player.action_bar(host, colored(text, "#c0c0c0"));
        };
        if !self.check(host, player, &spell.conds) {
            let own = !spell.cond_text.is_empty();
            return refuse(host, if own { &spell.cond_text } else { lib.text("cannot") });
        }
        let odds = self.odds(host, player, &lib, &s, spell, item);
        if odds.chance <= 0.0 {
            return refuse(host, lib.text("too_hard"));
        }
        if !self.has_needs(host, player, spell) {
            let items = player.is_creative(host) == Some(true) || self.has_items(host, player, spell);
            return refuse(host, lib.text(if items { "need_near" } else { "need_items" }));
        }
        if gate == magic::CastGate::CancelAndCast {
            // Прерываем долгий замах другого заклинания без списания маны за старое.
            self.break_cast(host, player);
        }
        if spell.own_cooldown > 0.0 {
            let cd = magic::ticks(spell.own_cooldown);
            self.live(me, |l| {
                l.own_cd.insert(spell_id.to_string(), (now + cd, cd));
            });
        } else {
            let pause = saga_domain::magic::cast_pause_ticks(lib.rules.pause, crate::mastery::has_milestone(&s, "sorcery", 25));
            self.live(me, |l| (l.ready_at, l.rest) = (now + pause, pause));
        }
        self.begin_cast(host, player, spell_id, None);
    }

    /// Чары в руке: кнопка нажата или всё ещё зажата. Зажатая творит снова, только пока хватает сил.
    pub fn cast_held(&self, host: &mut dyn ServerHost, player: PlayerRef, fresh: bool) {
        let me = player.uuid();
        let Some(id) = self.held_spell(host, player) else { return };
        let lib = self.lib();
        let s = state::load(host, me);
        let Some(spell) = lib.spells.get(&id).filter(|_| s.spells.contains(&id)) else { return };
        let now = self.now();
        let held = self.live(me, |l| now.saturating_sub(std::mem::replace(&mut l.pressed_at, now)) <= 8 && !fresh);
        let busy = self.live(me, |l| l.chant.is_some() || l.channel.is_some());
        if busy && (held || !spell.instant_cancel) {
            return;
        }
        let focus = self.focus(host, player);
        if held && s.mana < self.odds(host, player, &lib, &s, spell, &focus).cost {
            return;
        }
        state::change(host, me, |s| s.chosen = id.clone());
        self.cast_spell(host, player, &id, &focus, true);
    }

    /// Вещь, которая помогает чарам: в руке, а если там сами чары — в другой.
    pub fn focus(&self, host: &dyn ServerHost, player: PlayerRef) -> String {
        let main = self.hand(host, player);
        if main != crate::bag::SPELL {
            return main;
        }
        host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Off)).map(|i| i.item().id(host)).unwrap_or_default()
    }

    /// В списке одна вещь может встретиться несколько раз. Без числа нужна одна штука.
    fn has_items(&self, host: &mut dyn ServerHost, player: PlayerRef, spell: &Spell) -> bool {
        let mut needed = BTreeMap::<&str, u32>::new();
        for item in &spell.items {
            let (id, count) = split_count(item);
            let sum = needed.entry(id).or_default();
            let Some(total) = sum.checked_add(count.unwrap_or(1)) else { return false };
            *sum = total;
        }
        needed.into_iter().all(|(id, n)| self.count_item(host, player, id) >= n)
    }

    fn has_needs(&self, host: &mut dyn ServerHost, player: PlayerRef, spell: &Spell) -> bool {
        if player.is_creative(host) != Some(true) && !self.has_items(host, player, spell) {
            return false;
        }
        if spell.near.is_empty() {
            return true;
        }
        let ctx = self.story_ctx(host, player);
        let r = spell.near_radius.clamp(1, 8);
        let mut found: HashMap<&str, usize> = HashMap::new();
        for d in (-r..=r).flat_map(|x| (-r..=r).flat_map(move |y| (-r..=r).map(move |z| [x, y, z]))) {
            let id = self.block_id(host, &ctx, add(cell(ctx.pos), d));
            for want in spell.near.keys() {
                if matches(std::slice::from_ref(want), &id) {
                    *found.entry(want).or_default() += 1;
                }
            }
        }
        spell.near.iter().all(|(k, n)| found.get(k.as_str()).copied().unwrap_or(0) >= *n)
    }

    fn odds(&self, host: &mut dyn ServerHost, player: PlayerRef, lib: &Library, s: &State, spell: &Spell, item: &str) -> Odds {
        let focus = lib.focuses.values().find(|f| f.item == item);
        let active_places: Vec<&Place> = lib
            .places
            .values()
            .filter(|p| (p.school.is_empty() || p.school == spell.school) && self.check(host, player, &p.conds))
            .collect();
        saga_domain::magic::evaluate_odds(
            &saga_domain::magic::OddsInput {
                rules: &lib.rules,
                spell,
                mastery: s.mastery(&spell.school),
                has_gift: s.gifts.contains(&spell.school),
                focus,
                active_places: &active_places,
                sorcery_level: crate::mastery::level_f(s, "sorcery"),
                intellect_above_base: crate::hero::intellect_above_base(lib, s),
            },
            &saga_domain::magic::InnatePolicy::empty(),
        )
    }

    fn release(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, item: &str) {
        let lib = self.lib();
        let Some(spell) = lib.spells.get(id) else { return };
        let me = player.uuid();
        let Some(mut s) = state::restore(host, player) else { return };
        if !s.spells.iter().any(|known| known == id) || player.is_spectator(host) != Some(false) {
            return;
        }
        let odds = self.odds(host, player, &lib, &s, spell, item);
        if odds.chance <= 0. {
            return;
        }
        let success = self.roll() < odds.chance;
        let free = player.is_creative(host) == Some(true);
        let mastery = s.mastery(&spell.school);
        let res = saga_domain::magic::resolve_cast_cost(
            &lib.rules,
            &odds,
            mastery,
            s.gifts.contains(&spell.school),
            s.mana,
            s.strain,
            success,
            free,
        );
        let better = res.new_mastery;
        s.mastery.insert(spell.school.clone(), better);
        if success && self.plain_for(host, player) {
            crate::mastery::gain_in_state(&mut s, &lib, "sorcery", 0.35);
        }
        let strain = res.triggered_strain;
        let mut payment = None;
        if !free {
            s.mana = res.new_mana;
            s.strain = res.new_strain;
            if !spell.items.is_empty() {
                let Some(mut pack) = self.pack(host, player) else { return };
                for item in &spell.items {
                    let (id, count) = split_count(item);
                    let n = count.unwrap_or(1);
                    if pack.remove(id, n) != n {
                        return;
                    }
                }
                payment = Some(pack);
            }
        }
        // Мана, долг, мастерство и все составляющие меняются одной сделкой.
        let snapshot = s.clone();
        let paid = host.transaction(|host, _| {
            if let Some(pack) = payment {
                self.keep(host, player, pack)?;
            }
            state::save(host, me, s)
        });
        if paid.is_err() {
            return note(host, "не вышло записать плату за чары, сотворение отменено");
        }
        let base = self.story_ctx(host, player);
        let eye = player.entity().eye_position(host).unwrap_or(base.pos);
        let ctx = Ctx { pos: along(eye, base.dir, 0.5), mastery, power: res.effective_power, fleeting: self.plain(), ..base };
        if success {
            let ctx = Ctx { magic: Some(Magic::new(id, Origin::Hero)), palm: Some(magic::palm(ctx.dir)), ..ctx };
            self.run(host, &ctx, &spell.steps);
            self.apply_spell_specials(host, player, id, spell, &snapshot, ctx.pos);
            self.start_hold(host, player, id, spell);
            // Короткие боевые благословения школ Света и Земли (8с).
            if spell.school == "light" {
                let now = self.now();
                self.live(me, |l| l.light_blessing_until = now + 160);
            } else if spell.school == "earth" && !id.contains("stoneskin") {
                let _ = host.commands().run_command(&format!("effect give {} minecraft:resistance 8 0 true", uuid(me)));
            }
            if !odds.place.is_empty() {
                let _ = player.action_bar(host, colored(&odds.place, "#c0c0c0"));
            }
        } else {
            // Дым у руки: на шаг с лишним вперёд, правее и ниже глаз, чтобы не закрывал обзор.
            let hand = "execute at @s anchored eyes positioned ^-0.35 ^-0.45 ^1.2 run";
            self.command(host, &ctx, &format!("{hand} particle minecraft:smoke ~ ~ ~ 0.05 0.05 0.05 0.01 5 force"));
            self.command(host, &ctx, "playsound minecraft:block.fire.extinguish player @a ~ ~ ~ 0.5 1.4");
            let _ = player.action_bar(host, colored(lib.text("fizzle"), "#c0c0c0"));
        }
        if lib.rank(better) != lib.rank(mastery) {
            let school = lib.schools.get(&spell.school);
            let line = lib.text("rank_up").replacen("{}", school.map_or("", |s| &s.name), 1).replacen("{}", &lib.rank(better), 1);
            let _ = player.tell(host, colored(&line, school.map_or("#ffffff", |s| &s.color)));
        }
        if let Some(strain) = strain {
            self.backlash(host, player, &lib, strain);
        }
        if success {
            let id = id.to_string();
            self.happen(host, player, |on| matches!(on, On::Cast(s) if s.is_empty() || *s == id));
        }
    }

    /// Расплата за чары сверх своих сил. Веха «Общее колдовство» 75 смягчает урон по здоровью.
    fn backlash(&self, host: &mut dyn ServerHost, player: PlayerRef, lib: &Library, strain: f64) {
        let e = player.entity();
        let ctx = self.story_ctx(host, player);
        let sorcery_lvl = crate::mastery::level_f(&state::load(host, player.uuid()), "sorcery");
        let Some(outcome) =
            saga_domain::magic::evaluate_backlash(&lib.rules, strain, sorcery_lvl, &saga_domain::magic::InnatePolicy::empty())
        else {
            return;
        };
        for eff in &outcome.effects {
            self.command(host, &ctx, &format!("effect give @s minecraft:{} {} {}", eff.effect_id, eff.seconds, eff.amplifier));
        }
        if let Some(pause) = outcome.pause_ticks {
            let until = self.now() + pause;
            self.live(player.uuid(), |l| (l.ready_at, l.rest) = (until, pause));
        }
        self.command(host, &ctx, "particle minecraft:damage_indicator ~ ~1.6 ~ 0.1 0.1 0.1 0.05 6 force");
        let _ = player.action_bar(host, colored(lib.text(outcome.text_key), "#d04040"));
        e.hurt(host, "saga:overdraw", outcome.damage, None, None);
    }

    // ---------- Персонажи и разговоры ----------

    pub fn npc(&self, host: &mut dyn ServerHost, ctx: &Ctx, id: &str, [x, y, z]: [f64; 3], yaw: f64) {
        let lib = self.lib();
        let Some(npc) = lib.npcs.get(id) else { return };
        let tag = npc_tag(id);
        // Персонаж уже найден. Прямой перенос работает и внутри команды действия.
        if npc.at.is_none()
            && let Some(e) = self.resident(host, id)
        {
            if e.teleport_to(host, [x, y, z], Some([yaw as f32, 0.0])) {
                self.reposition(host, id, [x, y, z]);
            }
            return;
        }
        // Тело могло загрузиться раньше файлов истории.
        if self.command(host, ctx, &format!("tp @e[tag={tag},limit=1] {x} {y} {z} {yaw} 0")) {
            if npc.at.is_none() {
                self.reposition(host, id, [x, y, z]);
            }
            return;
        }
        let extra = &npc.nbt;
        let comma = if extra.is_empty() { "" } else { "," };
        let name = quoted(&npc.name);
        let line = format!(
            "summon {} {x} {y} {z} {{Tags:[\"saga.npc\",\"{tag}\"],CustomName:{name},CustomNameVisible:1b,NoAI:1b,Silent:1b,Invulnerable:1b,PersistenceRequired:1b,Rotation:[{yaw}f,0f]{comma}{extra}}}",
            npc.entity
        );
        if !self.command(host, ctx, &line) {
            note(host, &format!("персонаж {id} не появился, проверь entity и nbt"));
        }
    }

    /// Правый щелчок по существу. true — это персонаж, и разговор начат.
    pub fn talk_to(&self, host: &mut dyn ServerHost, player: PlayerRef, entity: EntityRef) -> bool {
        if self.locked(player.uuid()) {
            return true;
        }
        if self.down(entity) || self.live(player.uuid(), |l| l.unreadable) || entity.is_alive(host) != Some(true) {
            return false;
        }
        let tags = entity.tags(host).unwrap_or_default();
        if !tags.iter().any(|t| t == "saga.npc") {
            return false;
        }
        let lib = self.lib();
        let Some((id, npc)) = lib.npcs.iter().find(|(id, _)| tags.contains(&npc_tag(id))) else { return true };
        let s = state::load(host, player.uuid());
        if npc.guard.as_ref().is_some_and(|g| self.hostile_guard(host, player, &s, &g.area)) {
            return false;
        }
        if s.flag(&format!("~gone:{id}")) > 0.0 {
            return true;
        }
        if self.afraid(id) {
            self.say_line(host, player, npc, "fear", tr("Не подходи!", "Stay back!"));
            return true;
        }
        if self.try_pickpocket(host, player, id, entity) {
            return true;
        }
        let ctx = self.story_ctx(host, player);
        self.live(player.uuid(), |l| l.partner = Some((id.clone(), entity)));
        self.show_again(entity);
        if self.demand(host, player, id, entity, false) {
            if self.window_now(player.uuid()).is_none() {
                self.live(player.uuid(), |l| l.partner = None);
            }
            return true;
        }
        let scene = npc.scenes.iter().find(|(conds, _)| self.check(host, player, conds));
        match scene {
            Some((_, scene)) => self.scene(host, &ctx, scene),
            // Говорить не о чем: сразу к делу.
            None if !npc.sell.is_empty() || !npc.buy.is_empty() => self.trade(host, player, id),
            None if !npc.teach.is_empty() => self.teach(host, player, id),
            None => {
                let remark = self.remark(host, player);
                self.live(player.uuid(), |l| l.partner = None);
                if let Some(text) = remark.as_ref().or(npc.barks.first()) {
                    let text = self.fill(host, &ctx, text);
                    let _ = player.tell(host, colored(&format!("{}: ", npc.name), "#e8c872").append(colored(&text, "#c8c8c8")));
                }
            }
        }
        true
    }

    // ---------- Ход времени и события ----------

    pub fn happen(&self, host: &mut dyn ServerHost, player: PlayerRef, fits: impl Fn(&On) -> bool) {
        let lib = self.lib();
        for (id, t) in lib.triggers.iter().filter(|(_, t)| fits(&t.on)) {
            self.fire(host, player, id, t);
        }
    }

    /// Событие со свитком само оплачивает срыв. Штатное применение вещи в этом случае отменяем.
    pub fn use_event(&self, host: &mut dyn ServerHost, player: PlayerRef, item: &str) -> bool {
        let lib = self.lib();
        let mut scroll = false;
        for (id, t) in &lib.triggers {
            if matches!(&t.on,On::Use(i) if i==item) {
                if magic::scroll(&t.steps).is_some() {
                    scroll = true;
                }
                self.fire(host, player, id, t);
            }
        }
        scroll
    }

    /// Герой тронул блок. Отвечает, было ли до этого дело истории.
    pub fn touch(&self, host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3]) -> bool {
        let lib = self.lib();
        if self.locked(player.uuid()) {
            return true;
        }
        let block = player.level(host).and_then(|l| l.block(host, pos)).map(|b| b.id(host)).unwrap_or_default();
        let near = |a| lib.point(a).is_some_and(|p| p.map(|x| x.floor() as i32) == pos);
        let within = |a, r| lib.point(a).is_some_and(|p| distance(p, pos.map(|x| f64::from(x) + 0.5)) <= r);
        let mut any = false;
        for (id, t) in &lib.triggers {
            if let On::Touch { block: b, at, radius } = &t.on
                && (b.is_empty() || matches(std::slice::from_ref(b), &block))
                && at.as_ref().is_none_or(|a| near(a) || within(a, *radius))
            {
                let fired = self.fire_at(host, player, id, t, Some(pos));
                if fired && t.steps.iter().any(|s| matches!(s, Step::Give(_) | Step::Craft(_))) {
                    if let Some((area, area_name)) = self.owner_area(host, player, pos)
                        && self.plain_for(host, player)
                        && let Some(mut pack) = self.pack(host, player)
                    {
                        let clock = self.clock(host, player);
                        let hot_ticks = self.hot_ticks();
                        let mut marked = false;
                        for step in t.steps.iter() {
                            if let Step::Give(item) | Step::Craft(item) = step
                                && item != "common:coin"
                                && !self.keepsake(host, item)
                            {
                                marked |= pack.mark_stolen_one(item, &area, &area_name, clock, hot_ticks);
                            }
                        }
                        if marked {
                            let _ = host.transaction(|host, _| self.keep(host, player, pack));
                            self.tidy(host, player);
                        }
                    }
                    self.stolen(host, player, pos);
                }
                any |= fired;
            }
        }
        any
    }

    fn fire(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, t: &Trigger) -> bool {
        self.fire_at(host, player, id, t, None)
    }

    fn fire_at(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, t: &Trigger, block: Option<[i32; 3]>) -> bool {
        if self.live(player.uuid(), |l| l.unreadable) {
            return false;
        }
        let mark = format!("~{id}");
        let spent = t.once && state::load(host, player.uuid()).flag(&mark) > 0.0;
        if !spent && !self.check(host, player, &t.conds) {
            return false;
        }
        // Если пришли до рассвета, можно дождаться его здесь. Посещение
        // засчитываем только при выполненных условиях. Уже сыгранное событие
        // тоже отмечаем, чтобы до выхода больше не читать сохранение.
        if matches!(t.on, On::Enter { .. }) {
            self.live(player.uuid(), |l| l.inside.insert(id.to_string()));
        }
        if spent {
            return false;
        }
        if let On::Use(item) = &t.on
            && let Some((spell, mastery)) = magic::scroll(&t.steps)
        {
            return self.count_item(host, player, item) > 0 && self.begin_cast(host, player, spell, Some((mastery, Some(id.into()))));
        }
        let mut ctx = self.story_ctx(host, player);
        // Действие «на блоке» относится к месту, которого коснулись,
        // в том числе когда герой тянется к нему через стол.
        if let Some(at) = block {
            ctx.block = Some(at);
        }
        let is_alch_use = matches!(&t.on, On::Use(item) if crate::gear::is_alchemy_drink(item));
        if is_alch_use {
            let lib = self.lib();
            let st_now = state::load(host, player.uuid());
            ctx.power = crate::mastery::alchemy_mult(&st_now)
                * crate::hero::intellect_alchemy_mult(&lib, &st_now)
                * if crate::mastery::has_milestone(&st_now, "alchemy", 50) { 1.30 } else { 1.0 };
        }
        let mut initial = None;
        if t.once {
            let Some(mut s) = state::restore(host, player) else { return false };
            s.flags.insert(mark, 1.0);
            initial = Some(s);
        }
        if !self.batch(host, &ctx, &t.steps, initial) {
            if t.once && !matches!(t.on, On::Check) {
                self.live(player.uuid(), |l| l.retry.insert(id.to_string()));
            }
            return false;
        }
        if is_alch_use {
            self.practice(host, player, "alchemy", 0.35);
        }
        // Тронул и получил вещь — значит, сорвал: герой нагибается (и получает практику травничества за травы).
        if matches!(t.on, On::Touch { .. }) && t.steps.iter().any(|s| matches!(s, Step::Give(_) | Step::Craft(_))) {
            if self.has_moves(host) {
                player.entity().run_command_silent(host, "saga_moves play gather", OP);
            }
            let gave_herb = t.steps.iter().any(|s| match s {
                Step::Give(item) | Step::Craft(item) => crate::gear::is_herb_item(split_count(item).0),
                _ => false,
            });
            if gave_herb {
                self.practice(host, player, "alchemy", 0.30);
            }
        }
        true
    }

    pub fn join(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        // Окно, с которым игрок вышел, уже ничьё.
        state::show_window(host, player, serde_json::Value::Null);
        self.clear_swings(host, player.uuid());
        let Some(story) = &lib.story else { return };
        let Some(mut saved) = state::restore(host, player) else {
            self.live(player.uuid(), |l| l.unreadable = true);
            return;
        };
        if !saved.story.is_empty() && saved.story != lib.story_id {
            self.live(player.uuid(), |l| l.unreadable = true);
            note(host, &format!("запись для истории {}, загружена {}", saved.story, lib.story_id));
            let _ = player.tell(
                host,
                Text::literal(tr(
                    "Этот герой из другой истории. Запись оставлена без изменений.",
                    "This character belongs to another story. Your save is unchanged.",
                )),
            );
            return;
        }
        self.live(player.uuid(), |l| l.unreadable = false);
        if saved.story == lib.story_id {
            self.live(player.uuid(), |l| l.companion_id = saved.companion.clone());
            self.old_pass(host, player, &mut saved, true);
            crate::wild::restore_den_progress(&lib, &mut saved);
            // Отсутствующие чары и поручения сохраняем на случай возвращения их в историю.
            if !lib.spells.contains_key(&saved.chosen) {
                saved.chosen = saved.spells.iter().find(|id| lib.spells.contains_key(*id)).cloned().unwrap_or_default();
            }
            if saved.panel.is_none() {
                self.live(player.uuid(), |l| l.untidy = true);
            }
            self.resume_waits(host, player.uuid(), &mut saved);
            let _ = state::save(host, player.uuid(), saved);
            return;
        }
        let mut start = State {
            story: lib.story_id.clone(),
            hospital: story.hospital.clone(),
            panel: Some(vec![String::new(); 9]),
            ..State::default()
        };
        start.mana = mana_max(&lib, &start, 0.0);
        self.old_pass(host, player, &mut start, false);
        let mut ctx = self.story_ctx(host, player);
        let spawn = story.spawn.as_ref().and_then(|s| lib.at(s));
        if let Some([x, y, z, yaw]) = spawn {
            ctx.pos = [x, y, z];
            ctx.block = Some(add(cell(ctx.pos), [0, -1, 0]));
            ctx.dir = look([yaw as f32, 0.0]);
        }
        let started = self.start_batch(host, &ctx, &story.start, start, spawn);
        self.live(player.uuid(), |l| l.starting = !started);
    }

    pub fn respawn(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        self.cancel_chew(host, player);
        crate::cook::cancel(player.uuid());
        crate::duel::cancel(player.uuid());
        if self.live(player.uuid(), |l| l.unreadable) {
            return;
        }
        self.send_home(host, player.uuid());
        let least = self.lib().rules.mana_after_death;
        state::change(host, player.uuid(), |s| {
            s.strain = 0.0;
            s.mana = s.mana.max(least);
            s.companion.clear();
        });
        state::change(host, player.uuid(), |s| s.flags.retain(|name, _| !name.starts_with("~pursuit:")));
        self.live(player.uuid(), |l| {
            *l = Live {
                local: l.local,
                due: l.due,
                retry: std::mem::take(&mut l.retry),
                remind: self.now() + 1200,
                promotion: l.promotion.take(),
                reward_seq: l.reward_seq,
                ..Live::default()
            }
        });
        state::show_window(host, player, serde_json::Value::Null);
        self.clear_swings(host, player.uuid());
        if let Some([x, y, z, yaw]) = self.bed(host, player.uuid()) {
            self.clear_held_light(host, player.uuid());
            if player.entity().teleport_to(host, [x, y, z], Some([yaw as f32, 0.0])) {
                self.arrive_at_infirmary(host, player, [x, y, z, yaw]);
            }
        }
        self.wake(host, player);
        self.happen(host, player, |on| *on == On::Respawn);
        // Новый герой ещё до первого такта получает и облик, и данные экрана.
        self.appearance(host, player);
        self.show(host, player, self.now());
    }

    pub fn slept(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        self.slept_with(
            host,
            player,
            |engine, host, player| engine.heal_sleep(host, player),
            |host, player, line| {
                let _ = player.tell(host, colored(line, "#e8c872"));
            },
        );
    }

    fn slept_with(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mut heal: impl FnMut(&Self, &mut dyn ServerHost, PlayerRef),
        mut notify: impl FnMut(&mut dyn ServerHost, PlayerRef, &str),
    ) {
        self.live(player.uuid(), |l| l.companion_id.clear());
        heal(self, host, player);
        let max = self.mana_top(host, player);
        self.send_home(host, player.uuid());
        state::change(host, player.uuid(), |s| {
            s.companion.clear();
            (s.strain, s.mana) = (0., max);
        });
        let lib = self.lib();
        let line = lib.text("slept");
        if !line.is_empty() {
            notify(host, player, line);
        }
        self.happen(host, player, |on| *on == On::Sleep);
    }

    pub fn hurt_player(&self, victim: u32, source: &HurtSource<'_>, loss: f32) {
        self.injuries.lock().unwrap().push((victim, Injury::from_hit(source, loss)));
    }

    /// Яд не мешает достать еду, поговорить и купить лекарство. Здоровье
    /// по-прежнему убывает на глазах. Новый замах или удар прерывает занятие.
    fn poisoned(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        host.living(player.entity())
            .and_then(|b| b.effects(host))
            .is_some_and(|effects| effects.iter().any(|e| e.id.id(host) == "minecraft:poison"))
    }

    /// Смена языка не запускает вступление заново и не меняет шаги заданий.
    /// Язык меняется на штатном экране настроек, вне игровых окон.
    fn language(&self, host: &mut dyn ServerHost) {
        let russian = match host.translate("saga_ui.locale").as_deref() {
            Some("ru_ru") => true,
            Some("en_us") => false,
            _ => return, // во время перезагрузки ресурсов ещё нет нового словаря
        };
        if russian == is_ru() {
            return;
        }
        set_russian(russian);
        let lib = self.editions.read().unwrap().select(russian);
        if lib.story.is_none() {
            return;
        }
        *self.lib.write().unwrap() = lib.clone();
        self.index_waits(&lib);
        for l in self.live.lock().unwrap().values_mut() {
            l.view = serde_json::Value::Null;
            l.untidy = true;
            l.heard_lines.clear();
            // Эти одноразовые уведомления уже отформатированы на прежнем языке.
            // Сами вещи, опыт, обучение и расчёт наград от них не зависят.
            l.promotion = None;
            l.skill_up = None;
            l.rewards = None;
        }
        self.refresh_names(host);
    }

    pub fn tick(&self, host: &mut dyn ServerHost) {
        let now = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        self.language(host);
        self.digest(host);
        self.gestures(host, now);
        self.end_rattle(host, now);
        self.tick_chew(host, now);
        self.tick_light_flashes(host, now);
        if now % 2 == 0 {
            self.tick_held_light(host, now);
        }
        let flying = std::mem::take(&mut *self.flying.lock().unwrap());
        for f in flying {
            let by = f.bolt.speed / 20.0;
            self.fly(host, f, by);
        }
        let due: Vec<Later> = {
            let mut later = self.later.lock().unwrap();
            let (due, rest) = later.drain(..).partition(|l| l.at <= now);
            *later = rest;
            due
        };
        for l in due {
            self.run(host, &l.ctx, &l.steps);
        }
        let players = host.players().server_players();
        let injuries = std::mem::take(&mut *self.injuries.lock().unwrap());
        for &(victim, injury) in &injuries {
            if let Injury::Attack(beast) = injury {
                self.bitten(host, &players, victim, beast);
            }
        }
        let hits = std::mem::take(&mut *self.hits.lock().unwrap());
        for (victim, attacker, melee, damage) in hits {
            let warned = self.hit_person(host, &players, victim, attacker, damage);
            if melee && !warned {
                self.gear_hit(host, &players, victim, attacker);
            }
            self.wake_beast(victim, attacker);
        }
        self.pass_night(host, &players, now);
        self.voices(host, now);
        self.surroundings(host, &players, now);
        crate::sound::steps(self, host, &players, now);
        for &player in &players {
            if injuries
                .iter()
                .any(|&(victim, injury)| victim == player.entity().id() && matches!(injury, Injury::Attack(_) | Injury::Projectile))
            {
                self.live(player.uuid(), |l| l.combat_until = now + 100);
                if !self.live(player.uuid(), |l| l.chant.as_ref().is_some_and(|c| c.standing)) {
                    self.break_cast(host, player);
                }
            }
        }
        self.strike_tick(host, &players);
        self.routes(host, now);
        if now % 12 == 2 {
            self.mend(host);
            self.restore_pending_chests(host);
        }
        if now % 20 == 0 {
            self.tick_bleeds(host);
            self.wet_until.lock().unwrap().retain(|_, until| *until > now);
            self.wind_arrows.lock().unwrap().retain(|_, until| *until > now);
        }
        for player in players {
            let (no_fall, wind_expired) = self.live(player.uuid(), |l| {
                l.entity_id = player.entity().id();
                let nf = l.no_fall_until >= now;
                let we = l.wind_edge_until > 0 && now >= l.wind_edge_until;
                if we {
                    l.wind_edge_until = 0;
                }
                (nf, we)
            });
            if no_fall {
                player.entity().reset_fall_distance(host);
            }
            if wind_expired {
                self.temper(host, player);
            }
            if player.entity().remove_tag(host, "saga.parried") {
                self.mark_parry_window(player.uuid());
                self.practice(host, player, "block", 0.45);
                // Веха «Блок и парирование» 50: удачное парирование восстанавливает немного сил и дыхания.
                let st_p = state::load(host, player.uuid());
                if crate::mastery::has_milestone(&st_p, "block", 50) {
                    if let Some(l) = host.living(player.entity()) {
                        l.heal(host, 1.5);
                    }
                    let lib = self.lib();
                    let w = self.wound(host, player, &st_p);
                    state::change(host, player.uuid(), |s| {
                        let max = mana_max(&lib, s, w);
                        s.mana = (s.mana + 2.0).min(max);
                    });
                }
            }
            self.check_heavy_block(host, player, now);
            let (arrow_hits, arrow_targets) =
                self.live(player.uuid(), |l| (std::mem::take(&mut l.arrow_hits), std::mem::take(&mut l.arrow_targets)));
            if arrow_hits > 0 {
                self.practice(host, player, "archery", 0.28 * f64::from(arrow_hits));
            }
            if !arrow_targets.is_empty() {
                let st_a = state::load(host, player.uuid());
                let slow_arrow = crate::mastery::has_milestone(&st_a, "archery", 25);
                let targeting = self.live(player.uuid(), |l| l.targeting_me.clone());
                for (eid, was_sneak, arrow_id) in arrow_targets {
                    self.apply_arrow_hit_effects(host, player, eid, was_sneak, arrow_id, slow_arrow, &targeting);
                }
            }
            if now % 2 == 0 {
                let snk = player.entity().is_shift_key_down(host) == Some(true);
                self.live(player.uuid(), |l| l.sneaking = snk);
            }
            if now % 8 == 1
                && let (Some(lvl), Some(here)) = (player.level(host), player.entity().position(host))
            {
                let targeting: BTreeSet<u32> = lvl
                    .entities_in(host, here.map(|x| x - 32.0), here.map(|x| x + 32.0))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|&e| host.mob(e).and_then(|m| m.target(host)).is_some_and(|t| t.entity() == player.entity()))
                    .map(|e| e.id())
                    .collect();
                self.live(player.uuid(), |l| l.targeting_me = targeting);
            }
            if let Some(ward) = self.live(player.uuid(), |l| l.infirmary.take()) {
                self.infirmary_rest(host, player, ward, now);
            } else if let Some(bed) = self.live(player.uuid(), |l| l.morning) {
                self.rest_in_bed(host, player, bed);
            }
            if self.live(player.uuid(), |l| l.unreadable) || self.lib().story.is_none() {
                continue;
            }
            if self.live(player.uuid(), |l| l.starting) {
                if now % 10 == 0 {
                    self.join(host, player);
                }
                continue;
            }
            // Достаточно начала замаха именно на этого героя. Стрелу,
            // взрыв или огонь без замаха замечаем по фактическому урону.
            if injuries.iter().any(|&(victim, injury)| {
                victim == player.entity().id() && (injury != Injury::PossiblePoison || !self.poisoned(host, player))
            }) || self.strikes.lock().unwrap().iter().any(|s| s.target == player.entity())
            {
                self.interrupt_window(host, player);
            }
            if now % 4 == 2
                && let Some(living) = host.living(player.entity())
            {
                let active = self.plain_for(host, player) && player.is_spectator(host) == Some(false);
                let old = self.live(player.uuid(), |l| l.limp);
                let next = crate::hero::adjust_pace(host, living, old, active);
                self.live(player.uuid(), |l| l.limp = next);
            }
            self.due(host, player, now);
            self.chanting(host, player, now);
            if let Some(what) = self.live(player.uuid(), |l| l.wipe.take())
                && self.staging(host, player)
            {
                self.wipe(host, player, &what);
            }
            if let Some(v) = self.live(player.uuid(), |l| l.chest.take()) {
                self.chest(host, player, &v);
            }
            self.sync_hands(host, player);
            if self.live(player.uuid(), |l| std::mem::take(&mut l.untidy)) {
                self.tidy(host, player);
            }
            self.live(player.uuid(), |l| l.bless = l.bless.saturating_sub(1));
            // Фаза 2: сюжетные проверки, области, атмосфера и поручения (не пересекаются с фазами 0, 1, 3).
            if now % 8 == 2 {
                self.check_stealth_sneak(host, player, now);
                self.hear_street(host, player, now);
                for id in self.live(player.uuid(), |l| std::mem::take(&mut l.retry)) {
                    if let Some(t) = self.lib().triggers.get(&id) {
                        self.fire(host, player, &id, t);
                    }
                }
                self.places(host, player);
                self.areas(host, player);
                self.chart_walk(host, player);
                crate::sound::ambience(self, host, player, now);
                self.quests(host, player);
                if self.out_of_earshot(host, player) {
                    self.close(host, player);
                }
            }
            // Фаза 3: проходы и порядок панели чар.
            if now % 8 == 3 {
                self.entrances(host, player, now);
                self.tidy_panel(host, player);
            }
            // Фаза 0: статы, тело и восстановление маны (раз в секунду).
            if now % 20 == 0 {
                let arch_lvl = crate::mastery::level_f(&state::load(host, player.uuid()), "archery") as u32;
                self.live(player.uuid(), |l| l.archery_lvl = arch_lvl);
                self.conform(host, player);
                self.temper(host, player);
                self.recover(host, player);
            }
            if now % 2 == 0 {
                self.show(host, player, now);
            }
        }
    }

    /// Наибольшая мана сейчас: со статами, наградами и слабостью.
    pub fn mana_top(&self, host: &mut dyn ServerHost, player: PlayerRef) -> f64 {
        let s = state::load(host, player.uuid());
        mana_max(&self.lib(), &s, self.wound(host, player, &s))
    }

    /// Один раз на мир: граница, точка появления, вещи остаются при герое.
    fn arrange(&self, host: &mut dyn ServerHost, lib: &Library) {
        let Some(story) = &lib.story else { return };
        let Some(level) = host.level("minecraft:overworld") else { return };
        // Жители никого не толкают и сами не застревают друг в друге.
        host.commands().run_command(&format!("team add {TEAM}"));
        host.commands().run_command(&format!("team modify {TEAM} collisionRule never"));
        level.set_game_rule(host, "minecraft:keep_inventory", GameRuleValue::Bool(true));
        self.world_rules(host, level);
        if let Some((center, radius)) = story.map {
            // Отодвигаем визуальный барьер далеко за горы: реальный край держит мягкая граница в denied_crossing.
            level.set_world_border_center(host, center);
            level.set_world_border_size(host, (radius + 160.0) * 2.0, 0);
        }
        if let Some([x, y, z, yaw]) = story.spawn.as_ref().and_then(|s| lib.at(s)) {
            level.set_respawn_data(host, cell([x, y, z]), yaw as f32, 0.0);
        }
    }

    /// Жители и звери живут только в обычном мире и только рядом с игроками.
    fn surroundings(&self, host: &mut dyn ServerHost, players: &[PlayerRef], now: u64) {
        let lib = self.lib();
        if now % 20 == 1 {
            self.scripted_flights(host, &lib, now);
        }
        if lib.story.is_none() {
            return;
        }
        let seen: Seen = players
            .iter()
            .filter(|p| p.dimension(host).is_some_and(|d| d.to_string() == "minecraft:overworld"))
            .filter_map(|p| Some((*p, p.entity().position(host)?)))
            .collect();
        if seen.is_empty() {
            return;
        }
        // Распределяем тяжёлые обходы по фазам `now % 4`:
        // 0: убранство (props), жители (чётные), 1: логова и фонари, 2: взгляды и жители (чётные), 3: спутники и ИИ зверей.
        if now % 20 == 0 && !lib.props.is_empty() {
            self.decorate(host, &lib, &seen);
        }
        if now % 40 == 1 {
            self.lanterns(host, &lib, &seen, now);
        }
        if now % 4 == 3 {
            for &(p, at) in &seen {
                self.follow(host, p, at, &seen, now);
            }
        }
        self.people(host, &seen, now);
        self.dens(host, &seen, now);
        self.life_tick(host, &seen, now);
        if now % 12 == 2 {
            self.glances(host, &seen);
        }
    }

    pub fn hand(&self, host: &dyn ServerHost, player: PlayerRef) -> String {
        host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Main)).map(|i| i.item().id(host)).unwrap_or_default()
    }

    fn places(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        for (id, t) in &lib.triggers {
            match &t.on {
                On::Check => drop(self.fire(host, player, id, t)),
                On::Enter { at, radius } => {
                    let (Some(at), Some(here)) = (lib.point(at), player.entity().position(host)) else { continue };
                    let me = player.uuid();
                    if distance(here, at) > *radius {
                        self.live(me, |l| l.inside.remove(id));
                    } else if !self.live(me, |l| l.inside.contains(id)) {
                        self.fire(host, player, id, t);
                    }
                }
                _ => {}
            }
        }
    }

    /// Наяву сначала уходит долг, потом понемногу возвращается мана.
    fn recover(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        if !lib.story.as_ref().is_some_and(|s| s.magic) {
            return;
        }
        let s = state::load(host, player.uuid());
        let max = self.mana_top(host, player);
        if s.strain <= 0.0 && s.mana == max {
            return;
        }
        let mut gain =
            lib.rules.mana_per_minute / 60.0 * self.mana_gear_mult(host, player) * crate::hero::intellect_mana_regen_mult(&lib, &s);
        for p in lib.places.values().filter(|p| p.regen != 1.0) {
            if self.check(host, player, &p.conds) {
                gain *= p.regen;
            }
        }
        state::change(host, player.uuid(), |s| {
            if s.strain > 0.0 {
                s.strain = (s.strain - gain).max(0.0);
            } else {
                s.mana = (s.mana + gain).min(max);
            }
        });
    }

    fn spell_cooldown_state(&self, me: u128, spell_id: &str, spell: &Spell, now: u64) -> (u64, u64) {
        if spell.own_cooldown > 0.0 {
            self.live(me, |l| {
                l.own_cd.get(spell_id).map_or((0, magic::ticks(spell.own_cooldown)), |(until, total)| (until.saturating_sub(now), *total))
            })
        } else {
            self.live(me, |l| (l.ready_at.saturating_sub(now), l.rest))
        }
    }

    fn panel_view(&self, host: &mut dyn ServerHost, player: PlayerRef, lib: &Library, s: &State, now: u64) -> serde_json::Value {
        let me = player.uuid();
        let have = self.panel(host, player);
        let known = self.live(me, |l| l.panel.iter().map(|p| (p.0, p.1.clone())).collect::<Vec<_>>());
        // Цена зависит от места и времени: пересчитываем дважды в секунду и когда панель сменилась.
        if now % 8 == 2 || known != have {
            let focus = self.focus(host, player);
            let mut panel = Vec::new();
            for (slot, id) in have {
                let cost = lib.spells.get(&id).map_or(0.0, |sp| self.odds(host, player, lib, s, sp, &focus).cost);
                panel.push((slot, id, cost));
            }
            self.live(me, |l| l.panel = panel);
        }
        let seconds = |t: u64| (t as f64 / 2.0).ceil() / 10.0;
        let panel = self.live(me, |l| l.panel.clone());
        panel
            .iter()
            .filter_map(|(slot, id, cost)| {
                let sp = lib.spells.get(id)?;
                let color = lib.schools.get(&sp.school).map_or("#ffffff", |x| &x.color);
                let (left, rest) = self.spell_cooldown_state(me, id, sp, now);
                Some(json!({
                    "slot": slot, "id": id, "name": sp.name, "color": color, "mana": cost,
                    "rest": seconds(left), "rest_of": seconds(rest), "enough": s.mana >= *cost,
                }))
            })
            .collect()
    }

    /// Отложенный звук (например, аккорды лютни).
    pub fn schedule_sound(&self, player: u128, at: u64, ctx: Ctx, id: &str, volume: f64, pitch: f64) {
        self.later.lock().unwrap().push(Later {
            at,
            player,
            ctx,
            steps: Arc::new(vec![Step::Sound { id: id.to_string(), volume, pitch }]),
        });
    }

    /// Готовит и отправляет игроку то, что видно на экране.
    fn show(&self, host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
        let lib = self.lib();
        let Some(story) = &lib.story else { return };
        let me = player.uuid();
        // Чары в руке и есть выбранные.
        if let Some(id) = self.held_spell(host, player) {
            state::change(host, me, |s| {
                if s.spells.contains(&id) {
                    s.chosen = id
                }
            });
        }
        let s = state::load(host, me);
        self.show_foes(host, player, &s);
        self.report_fines(host, player, &s, now);
        // Условия шага могут требовать пересчёта вещей. Сверяем цель в тот же
        // такт, что и поручения, а между проверками обновляем только панель.
        let last = self.live(me, |l| {
            if l.tracked != s.tracked {
                l.tracked.clone_from(&s.tracked);
                return None;
            }
            if now % 8 == 2 {
                return None;
            }
            Some((l.view["quest"].as_str()?.to_owned(), l.view["goal"].as_str()?.to_owned()))
        });
        let (quest, goal) = last.unwrap_or_else(|| self.aim(host, player, &s));
        if now % 8 == 2
            && let Some(id) = self.live(me, |l| match l.window {
                Some((id, Window::Hero)) => Some(id),
                _ => None,
            })
        {
            self.hero_sheet(host, player, &s, &goal, Some(id));
        }
        let wound = self.wound(host, player, &s);
        let area = self.live(me, |l| lib.areas.get(&l.area).map_or("", |a| &a.name).to_string());
        let stealth = self.stealth_state(host, player, &s, now);
        let mut v = json!({
            "goal": goal, "quest": quest, "goal_word": lib.text("goal"), "area": area,
            "level": s.level, "xp": s.xp.floor(), "xp_next": lib.rules.xp_next(s.level),
            "gold": s.gold, "points": s.points, "wound": (wound * 100.0).round() / 100.0,
            "sandbox": story.sandbox, "stealth": stealth,
        });
        let (chest, rested, oil, fire_blade, wind_edge_left) = self.live(me, |l| {
            let active = l.oil.filter(|o| o.hits > 0 && now < o.until);
            if l.oil.is_some() && active.is_none() {
                l.oil = None;
            }
            let we = l.wind_edge_until.saturating_sub(now);
            (l.chest_id, l.morning.is_some(), active.map(|o| (o.kind.label(), o.hits)), l.fire_blade_charges, we)
        });
        if rested {
            v["rested"] = true.into();
        }
        if let Some(id) = chest {
            v["chest"] = id.into();
            let foreign = self
                .live(me, |l| l.container.clone())
                .filter(|(world, _)| world == "minecraft:overworld")
                .and_then(|(_, pos)| self.owner_area(host, player, pos))
                .is_some();
            v["theft"] = foreign.into();
        }
        if let Some((name, hits)) = oil {
            v["oil"] = json!({"name": name, "hits": hits});
        }
        if fire_blade > 0 {
            v["fire_blade"] = json!(fire_blade);
        }
        if wind_edge_left > 0 {
            let secs = (wind_edge_left as f64 / 2.0).ceil() / 10.0;
            v["wind_edge"] = json!(secs);
        }
        self.live(me, |l| {
            if l.window.is_none()
                && chest.is_none()
                && let Some((lines, left)) = &mut l.promotion
            {
                v["promotion"] = json!(lines);
                *left = left.saturating_sub(2); // show вызывается через такт
                if *left == 0 {
                    l.promotion = None;
                }
            }
            if l.window.is_none()
                && chest.is_none()
                && let Some((name, level, extra, left)) = &mut l.skill_up
            {
                v["skill_up"] = json!({"name": name, "level": level, "extra": extra});
                *left = left.saturating_sub(2);
                if *left == 0 {
                    l.skill_up = None;
                }
            }
            if let Some(rewards) = rewards::RewardNotice::tick_view(&mut l.rewards, l.window.is_none() && chest.is_none()) {
                v["rewards"] = rewards;
            }
        });
        if story.magic {
            v["panel"] = self.panel_view(host, player, &lib, &s, now);
            if !s.quick_spell.is_empty()
                && s.spells.contains(&s.quick_spell)
                && let Some(qsp) = lib.spells.get(&s.quick_spell)
            {
                let focus = self.focus(host, player);
                let qcost = self.odds(host, player, &lib, &s, qsp, &focus).cost;
                let (qleft, qrest) = self.spell_cooldown_state(me, &s.quick_spell, qsp, now);
                if let Some(qv) = magic::build_quick_view(&lib, &s, &s.quick_spell, qcost, qleft, qrest) {
                    v["quick"] = qv;
                }
            }
        }
        if let (true, Some(spell)) = (story.magic, lib.spells.get(&s.chosen)) {
            let hand = self.focus(host, player);
            let odds = self.odds(host, player, &lib, &s, spell, &hand);
            let school = lib.schools.get(&spell.school);
            let chant = self.live(me, |l| l.chant.as_ref().map(|c| (now - c.from) as f64 / (c.until - c.from).max(1) as f64));
            v["mana"] = json!(s.mana.floor());
            v["max"] = json!(mana_max(&lib, &s, wound));
            v["cost"] = json!(odds.cost);
            v["chance"] = json!((odds.chance * 100.0).round());
            v["spell"] = json!(spell.name);
            v["color"] = json!(school.map_or("#ffffff", |s| &s.color));
            v["school"] = json!(school.map_or("", |s| &s.name));
            v["rank"] = json!(lib.rank(s.mastery(&spell.school)));
            v["strain"] = json!(s.strain > 0.0);
            v["chant"] = json!(chant);
        }
        if self.live(me, |l| std::mem::replace(&mut l.view, v.clone()) != v) {
            let _ = VIEW.set(host, me, v);
        }
    }
}

type Odds = saga_domain::magic::SpellOdds;

#[test]
fn slept_restores_health_mana_clears_strain_and_notifies_player() {
    let e = Engine::default();
    let lib = Library::read([("a:story/main".into(), br#"{"title":"Test","magic":true,"rules":{"mana_max":40}}"#.as_slice())]);
    e.set_test_lib(lib);
    let mut host = mod_api::testing::FakeHost::new();
    host.join(9, 19);
    let server: &mut dyn ServerHost = &mut host;
    let player = server.player(9).unwrap();
    state::save(server, 9, State { story: "a:main".into(), mana: 5.0, strain: 6.0, companion: "a:ally".into(), ..State::default() })
        .unwrap();
    e.live(9, |l| l.companion_id = "a:ally".into());

    let mut hp = 6.0_f32;
    let max_hp = 20.0_f32;
    let mut told = Vec::new();
    e.slept_with(
        server,
        player,
        |_, _, p| {
            assert_eq!(p.uuid(), 9);
            hp = crate::hero::sleep_health_after(hp, max_hp);
        },
        |_, p, line| {
            assert_eq!(p.uuid(), 9);
            told.push(line.to_string());
        },
    );

    assert!((hp - 16.0).abs() < 1e-6, "30% + 50% = 80% (16/20), got {hp}");
    assert!((crate::hero::sleep_health_after(12.0, 20.0) - 20.0).abs() < 1e-6);
    assert_eq!(told, vec!["Сон до утра вернул силы."]);
    let after = state::load(server, 9);
    assert_eq!(after.mana, 40.0);
    assert_eq!(after.strain, 0.0);
    assert!(after.companion.is_empty());
    assert!(e.live(9, |l| l.companion_id.is_empty()));
}

#[test]
fn magic_hits_from_an_attacker_or_projectile_are_not_poison_ticks() {
    let mut source = HurtSource { damage_type: "minecraft:magic", causing: 0, direct: 0, position: None };
    assert_eq!(Injury::from_hit(&source, 1.), Injury::PossiblePoison);
    assert_eq!(Injury::from_hit(&source, 2.), Injury::Other);
    source.direct = 38;
    assert_eq!(Injury::from_hit(&source, 1.), Injury::Projectile);
    source.causing = 17;
    assert_eq!(Injury::from_hit(&source, 1.), Injury::Attack(17));
    source.causing = 0;
    source.direct = 0;
    source.damage_type = "minecraft:on_fire";
    assert_eq!(Injury::from_hit(&source, 1.), Injury::Other);
}

#[test]
fn players_keep_separate_windows_and_command_effects() {
    let e = Engine::default();
    let mut host = mod_api::testing::FakeHost::new();
    host.join(1, 21);
    host.join(2, 22);
    let server: &mut dyn ServerHost = &mut host;
    let a = server.player(1).unwrap();
    let b = server.player(2).unwrap();
    let first = e.open(server, a, Window::Hero);
    let second = e.open(server, b, Window::Hero);
    assert_ne!(first, second);
    e.heard(1, "clear another_player");
    assert_eq!(e.live(1, |l| l.wipe.take()), None);
    e.heard(1, "clear @s minecraft:bone");
    assert_eq!(e.live(2, |l| l.wipe.take()), None);
    e.leave(1);
    assert_eq!(e.window_now(1), None);
    assert_eq!(e.window_now(2), Some(second));
}

#[test]
fn light_flashes_defer_until_loaded_and_clear_all_cleans_everything() {
    let e = Engine::default();
    let dim = "minecraft:overworld";
    let p1 = [10, 64, 10];
    let p2 = [20, 64, 20];
    let p3 = [30, 64, 30];
    e.light_flashes.lock().unwrap().push((dim.into(), p1, 5));
    e.light_flashes.lock().unwrap().push((dim.into(), p2, 15));

    // Участок p1 не загружен: запись не теряется и ждёт загрузки.
    let mut loaded = BTreeSet::new();
    let mut removed = Vec::new();
    e.tick_light_flashes_with(10, |d, pos| {
        if loaded.contains(&(d.to_string(), pos)) {
            removed.push((d.to_string(), pos));
            true
        } else {
            false
        }
    });
    assert!(removed.is_empty());
    assert!(e.is_flash_cell(dim, p1));
    assert!(e.is_flash_cell(dim, p2));

    // Участок p1 загрузился: блок очистился и запись удалена, p2 ещё не истёк.
    loaded.insert((dim.into(), p1));
    e.tick_light_flashes_with(11, |d, pos| {
        if loaded.contains(&(d.to_string(), pos)) {
            removed.push((d.to_string(), pos));
            true
        } else {
            false
        }
    });
    assert_eq!(removed, vec![(dim.into(), p1)]);
    assert!(!e.is_flash_cell(dim, p1));
    assert!(e.is_flash_cell(dim, p2));

    // Выход/телепорт игрока с незагруженным held_light: переносится в light_flashes с немедленным сроком.
    e.live(1, |l| l.held_light = Some((dim.into(), p3, 15)));
    e.clear_held_light_with(1, |_, _| false);
    assert!(e.live(1, |l| l.held_light.is_none()));
    assert!(e.is_flash_cell(dim, p3));

    // При остановке сервера чистятся все загруженные light_flashes и все held_light игроков.
    let p4 = [40, 64, 40];
    e.live(2, |l| l.held_light = Some((dim.into(), p4, 14)));
    loaded.insert((dim.into(), p2));
    loaded.insert((dim.into(), p3));
    loaded.insert((dim.into(), p4));
    removed.clear();
    e.clear_all_lights_with(|d, pos| {
        if loaded.contains(&(d.to_string(), pos)) {
            removed.push((d.to_string(), pos));
            true
        } else {
            false
        }
    });
    assert!(e.live(2, |l| l.held_light.is_none()));
    assert!(e.light_flashes.lock().unwrap().is_empty());
    assert_eq!(removed.len(), 3);
    assert!(removed.contains(&(dim.into(), p2)));
    assert!(removed.contains(&(dim.into(), p3)));
    assert!(removed.contains(&(dim.into(), p4)));
}
