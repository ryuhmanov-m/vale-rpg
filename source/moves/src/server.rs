//! Бой на сервере: кто, когда и куда попал. Экран только просит начать удар и держать защиту.
use crate::fight::{self, Gate, RULES, Strike, any};
use crate::lifetime::Stamp;
use crate::parry;
use crate::sound::{self, Sound};
use crate::{Contact, Guard, Hold, LINKS, Meal, Show, Skin, StrikeAsk, UseBlocks};
use mod_api::serde_json::{self, Value};
use mod_api::*;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

pub static CRIT: std::sync::OnceLock<ParticleKey> = std::sync::OnceLock::new();
const PARRIED: &str = "saga.parried";

pub static SERVER: LazyLock<Server> = LazyLock::new(Server::default);

#[derive(Default)]
pub struct Server {
    archers: Mutex<HashMap<u32, Stamp>>,
    fighters: Mutex<HashMap<u128, Fighter>>,
    /// Наш удар, который игра проводит прямо сейчас: номер героя и множитель урона.
    blow: Mutex<Option<Impact>>,
    /// Что случилось внутри чужого удара, где мир менять нельзя: разбирается в такте.
    after: Mutex<Vec<After>>,
    /// Блоки, которые трогают по сюжету: из файлов trigger.
    touch: Mutex<Vec<String>>,
    /// Картинка облика героя из файла истории.
    skin: Mutex<String>,
    /// Кто какую позу держит: рассказать подошедшим.
    holds: Mutex<HashMap<u32, (Stamp, String)>>,
    /// Кто сейчас ест или пьёт из сумки: рассказать подошедшим.
    meals: Mutex<HashMap<u32, (Stamp, String, String, u64)>>,
    /// Счётчик тактов сервера для сроков временной еды.
    clock: Mutex<u64>,
    /// Кто стоит и летит рядом с теми, кто держит защиту: внутри удара мир уже не спросить.
    near: Mutex<HashMap<i32, Threat>>,
    /// Пробные записи `saga_moves swing`: сама запись, такт начала и до какого такта её показывать.
    trials: Mutex<Vec<(Value, i64, i64)>>,
}

#[derive(Default)]
struct Fighter {
    archery: bool,
    gate: Gate,
    sounds: u8,
    ticks: u64,
    pending: Option<Windup>,
    /// До какого такта идёт удар: в это время защита опущена.
    busy: u64,
    window: parry::Window,
    stunned_until: u64,
    parried_until: u64,
    guard: Option<Shield>,
    /// С кем говорит: у собеседника включён жест.
    partner: Option<Stamp>,
    /// Какой облик герою уже сообщили.
    skin: Option<(Stamp, String)>,
}

#[derive(Clone, Copy)]
struct Impact {
    attacker: i32,
    target: i32,
    power: f32,
    retreat: bool,
    landed: bool,
}

struct Windup {
    at: u64,
    strike: Strike,
    item: String,
    other: String,
    target: Option<Stamp>,
}

impl Windup {
    fn valid(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        let Some(living) = host.living(player.entity()) else {
            return false;
        };
        living.alive(host) == Some(true)
            && player.is_spectator(host) == Some(false)
            && living.is_sleeping(host) != Some(true)
            && living.item_use_remaining(host).unwrap_or(0) <= 0
            && item_id(host, living.hand_item(host, Hand::Main)) == self.item
            && item_id(host, living.hand_item(host, Hand::Off)) == self.other
    }
}

/// Поднятая защита, как её видит расчёт урона.
#[derive(Clone, Copy)]
struct Shield {
    entity: i32,
    kind: usize,
    clip: &'static str,
    yaw: f32,
    pos: [f64; 3],
}

#[derive(Clone, Copy)]
struct Threat {
    pos: [f64; 3],
    opponent: Option<(Stamp, bool)>,
}

enum After {
    Parry { player: u128, attacker: Stamp, shield: bool, at: [f64; 3] },
    Blocked { player: u128, kind: usize, damage: f32, at: [f64; 3] },
    Bite { beast: i32 },
}

impl After {
    fn parried(&self) -> Option<u128> {
        match self {
            Self::Parry { player, .. } => Some(*player),
            Self::Blocked { player, kind: 0, .. } if RULES.guards[0].take <= 0. => Some(*player),
            _ => None,
        }
    }
}

fn sparks(host: &mut dyn ServerHost, who: EntityRef, [x, y, z]: [f64; 3]) {
    if let Some(l) = LINKS.get() {
        tell(host, &l.sparks, who, &crate::Sparks { entity: who.id() as i32, x, y, z });
    }
}

/// Удары, которые можно остановить щитом: от чьей-то руки, зубов или стрелы.
fn stoppable(kind: &str, arrows: bool) -> bool {
    let k = kind.trim_start_matches("minecraft:");
    match k {
        "arrow" | "trident" | "mob_projectile" | "thrown" | "spit" | "fireball" | "unattributed_fireball" => arrows,
        _ => matches!(k, "mob_attack" | "mob_attack_no_aggro" | "player_attack" | "sting" | "mace_smash" | "spear"),
    }
}

// На сервере читаем снимок живой записи. В сохранённых данных игрока
// ещё может быть прежний рукав, а временных записей там вообще нет.
const fn record(key: saga_protocol::AttachmentKey) -> OwnerAttachmentType<Compound> {
    OwnerAttachmentType::new(
        key.namespace,
        key.name,
        Compound::new,
        AttachmentCodec { encode: |c| Ok(c.clone()), decode: |c| Ok(c.clone()) },
    )
}

static PLAIN: OwnerAttachmentType<Compound> = record(saga_protocol::attachments::PLAIN);
static WINDOW: OwnerAttachmentType<Compound> = record(saga_protocol::attachments::WINDOW);
// На клиенте у каждого мода своя копия.
pub static FOES: OwnerAttachmentType<Compound> = record(saga_protocol::attachments::FOES_MOVES);

fn snapshot(host: &dyn ServerHost, player: PlayerRef, key: &OwnerAttachmentType<Compound>) -> Option<Compound> {
    host.query(key.key()).ok()?.get(AttachmentHolder::Player(player)).ok()?
}

fn json_text(data: Option<&Compound>) -> Option<String> {
    let Some(Tag::String(text)) = data.and_then(|c| c.get(&"json".into())) else { return None };
    text.to_string().ok()
}

fn read(host: &dyn ServerHost, player: PlayerRef, key: &OwnerAttachmentType<Compound>) -> Value {
    json_text(snapshot(host, player, key).as_ref()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn relative_damage(host: &dyn Host, living: LivingRef, stack: impl Fn(Hand) -> Option<ItemStack>) -> f32 {
    // Ваниль применяет только вклад правой руки. Сохраняем прибавки героя,
    // меняем вклад оружия, не переставляя вещи в инвентаре.
    let contribution = |hand| {
        stack(hand)
            .and_then(|item| host.item_stack_attribute_modifiers(&item, EquipmentSlot::MainHand))
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.attribute.to_string() == "minecraft:attack_damage")
            .map(|m| m.modifier.amount)
            .sum::<f64>()
    };
    let main = living.attribute_value(host, "minecraft:attack_damage").unwrap_or(1.0);
    if main > 0.0 { ((main - contribution(Hand::Main) + contribution(Hand::Off)).max(0.0) / main) as f32 } else { 0.0 }
}

pub fn item_id(host: &dyn Host, stack: Option<ItemStack>) -> String {
    stack.map(|s| s.item().id(host)).filter(|i| i != "minecraft:air").unwrap_or_default()
}

/// Вид существа из списка; `#мод:имя` — все из этой метки.
pub fn kind_is(host: &dyn Host, list: &[String], kind: &str) -> bool {
    any(list, kind) || list.iter().filter_map(|p| p.strip_prefix('#')).any(|tag| host.entity_type_in_tag(kind, tag))
}

/// Ступень мастерства с таким оружием. Её ставит кто угодно прибавкой к свойству `saga_moves:<имя>`.
pub fn tier(host: &dyn Host, living: LivingRef, class: usize) -> usize {
    let skill = &RULES.classes[class].skill;
    if skill.is_empty() {
        return fight::MIDDLE;
    }
    fight::tier(living.attribute_modifiers(host, &format!("saga_moves:{skill}")).unwrap_or_default().into_iter().map(|m| m.amount))
}

pub fn has_shield(host: &dyn Host, living: LivingRef) -> bool {
    item_id(host, living.hand_item(host, Hand::Off)).contains("shield")
}

/// Рассказать всем, кто видит сущность, и ей самой, если это игрок.
fn tell<T: PayloadCodec + 'static>(host: &mut dyn ServerHost, to: &ToClient<T>, about: EntityRef, value: &T) {
    let _ = to.send_tracking_entity(host, about, value);
    if let Some(me) = host.living(about).and_then(|l| l.player(host)) {
        let _ = to.send(host, me, value);
    }
}

pub fn show(host: &mut dyn ServerHost, who: EntityRef, what: &str, speed: f32, own: bool) {
    if let Some(l) = LINKS.get() {
        tell(host, &l.show, who, &Show { entity: who.id() as i32, what: what.into(), speed, own });
    }
}

pub fn hold(host: &mut dyn ServerHost, who: EntityRef, what: &str) {
    {
        let mut holds = SERVER.holds.lock().unwrap();
        match what {
            "" => holds.remove(&who.id()),
            _ => holds.insert(who.id(), (Stamp::of(host, who), what.into())),
        };
    }
    if let Some(l) = LINKS.get() {
        tell(host, &l.hold, who, &Hold { entity: who.id() as i32, what: what.into() });
    }
}

/// Строго под прицелом: первый живой на луче без расширения коробки.
/// Проверяем на сервере и при замахе, и при попадании.
fn aimed(host: &dyn ServerHost, player: PlayerRef, reach: f32) -> Option<Stamp> {
    let me = player.entity();
    let mut eye = me.position(host)?;
    eye[1] += me.eye_height(host)?;
    let dir = me.view_vector(host)?;
    let end = std::array::from_fn(|i| eye[i] + dir[i] * f64::from(reach));
    let level = player.level(host)?;
    let hit = level
        .ray_trace_entities(host, eye, end, 0.0, Some(me))?
        .into_iter()
        .find(|hit| host.living(hit.entity).is_some_and(|l| l.alive(host) == Some(true)))?;
    // Луч Horizon пропускает того, в чьей коробке уже находятся глаза.
    // В тесноте он не должен подтверждать щелчок по мирному за спиной врага.
    // Стоящего в упор противника подберёт дуга на нулевой дистанции.
    if level.entities_in(host, eye, eye)?.into_iter().any(|e| e != me && host.living(e).is_some_and(|l| l.alive(host) == Some(true))) {
        return None;
    }
    (level.line_of_sight(host, eye, hit.location) == Some(true)).then(|| Stamp::of(host, hit.entity))
}

pub fn foe_ids(data: Option<&Compound>) -> Vec<u32> {
    json_text(data).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn opponents(host: &dyn ServerHost, player: PlayerRef) -> Vec<u32> {
    foe_ids(snapshot(host, player, &FOES).as_ref())
}

/// Мирного взрослого бьют только отдельным щелчком по нему самому.
/// Стражник, который уже дерётся с этим героем, попадает в обычную дугу удара.
fn resident_target(id: u32, at_start: Option<Stamp>, at_hit: Option<Stamp>, guards: &[u32]) -> bool {
    (at_hit.is_some_and(|s| s.id() == id) && at_start == at_hit) || guards.contains(&id)
}

/// Ездовых животных щадит случайный широкий взмах, но прицельный удар по ним проходит.
fn mount(kind: &str) -> bool {
    matches!(kind.trim_start_matches("minecraft:"), "horse" | "donkey" | "mule")
}

// Полка bow_shoot относительно пояса в точках модели. Саму стрелу,
// её разброс, эффекты и скорость по-прежнему задаёт игра.
fn shelf([x, y, z]: [f64; 3], [vx, vy, vz]: [f64; 3]) -> [f64; 3] {
    let flat = vx.hypot(vz).max(0.001);
    let (sin, cos) = (-vy).atan2(flat).sin_cos();
    let reach = (11.94 * cos + 11.32 * sin) / 16.;
    [x + vx / flat * reach, y + (12. + 11.32 * cos - 11.94 * sin) / 16., z + vz / flat * reach]
}

fn reposition<C: ?Sized>(
    ctx: &mut C,
    by_pos: [f64; 3],
    vel: [f64; 3],
    clear: impl FnOnce(&mut C, [f64; 3]) -> bool,
    teleport: impl FnOnce(&mut C, [f64; 3]) -> bool,
    set_velocity: impl FnOnce(&mut C, [f64; 3]),
) -> bool {
    if !vel.iter().all(|v| v.is_finite()) || vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2] < 1e-6 {
        return false;
    }
    let to = shelf(by_pos, vel);
    if clear(ctx, to) && teleport(ctx, to) {
        // `teleport_to` в Horizon работает как `/tp` и сбрасывает импульс стрелы: восстанавливаем прежнюю скорость.
        set_velocity(ctx, vel);
        true
    } else {
        false
    }
}

pub fn loose(host: &mut dyn ServerHost, id: u32) -> Option<()> {
    let arrow = host.entity(id)?;
    let by = host.projectile(arrow)?.owner(host)?;
    if !skeleton(&by.kind(host)?.id(host)) {
        return None;
    }
    let vel = arrow.velocity(host)?;
    let from = arrow.position(host)?;
    let by_pos = by.position(host)?;
    let level = arrow.level(host)?;
    reposition(
        host,
        by_pos,
        vel,
        |h, to| level.clip(h, from, to, ClipBlock::Collider, ClipFluid::None).is_some_and(|hit| hit.miss),
        |h, to| arrow.teleport_to(h, to, None),
        |h, v| {
            arrow.set_velocity(h, v);
        },
    );
    Some(())
}

#[test]
fn short_backhand_does_not_cancel_unrelated_knockback() {
    let server = Server::default();
    assert!(!server.retreating_hit(7));
    *server.blow.lock().unwrap() = Some(Impact { attacker: 3, target: 7, power: 1., retreat: true, landed: false });
    assert!(server.retreating_hit(7));
    assert!(!server.retreating_hit(3));
}

#[test]
fn the_skeleton_releases_at_shoulder_height() {
    let [x, y, z] = shelf([0.; 3], [0., 0., 1.6]);
    assert!(x == 0. && (1.45..1.47).contains(&y) && (0.74..0.75).contains(&z));
    assert!(shelf([0.; 3], [1., 0.4, 0.])[1] > y);
    assert!(!skeleton("minecraft:player"));
}

#[test]
fn repositioning_a_skeleton_arrow_preserves_its_velocity() {
    let original = [0.6, 0.35, 1.45];
    let mut state = ([0.; 3], original);
    let moved = reposition(
        &mut state,
        [10., 64., -5.],
        original,
        |_, _| true,
        |s, to| {
            s.0 = to;
            // Имитация `teleport_to`, который обнуляет скорость сущности.
            s.1 = [0.; 3];
            true
        },
        |s, v| s.1 = v,
    );
    assert!(moved);
    assert_eq!(state.1, original);
    assert!((state.0[1] - 65.65).abs() < 0.2 && state.0[2] > -5.);

    // За стеной стрела остаётся на месте и не теряет скорость.
    let mut called = false;
    assert!(!reposition(
        &mut called,
        [0.; 3],
        original,
        |_, _| false,
        |c, _| {
            *c = true;
            true
        },
        |c, _| *c = true,
    ));
    assert!(!called);

    // Нулевую скорость не переносим.
    assert!(!reposition(
        &mut called,
        [0.; 3],
        [0.; 3],
        |_, _| true,
        |c, _| {
            *c = true;
            true
        },
        |c, _| *c = true,
    ));
    assert!(!called);
}

#[test]
fn mounts_are_spared_from_sweeps_but_take_aimed_strikes() {
    for id in ["minecraft:horse", "minecraft:donkey", "minecraft:mule", "horse", "donkey", "mule"] {
        assert!(mount(id), "{id}");
        assert!(!any(&RULES.spare, id), "{id} не должен быть в жёстком spare");
    }
    assert!(!mount("minecraft:zombie"));
    let horse = Some(Stamp::test(55));
    let wolf = Some(Stamp::test(99));
    // Прицельный удар прямо в лошадь проходит.
    assert!(resident_target(55, horse, horse, &[]));
    // Широкий взмах (target = None) или удар по врагу рядом щадит лошадь.
    assert!(!resident_target(55, None, horse, &[]));
    assert!(!resident_target(55, horse, None, &[]));
    assert!(!resident_target(55, wolf, horse, &[]));
    assert!(!resident_target(55, wolf, wolf, &[]));
    assert!(!resident_target(55, None, None, &[]));
}

fn skeleton(kind: &str) -> bool {
    matches!(kind, "minecraft:skeleton" | "minecraft:stray" | "minecraft:bogged" | "minecraft:parched")
}

impl Server {
    // Короткий удар на отходе оставляет только толчок из fight.json.
    // Штатный второй толчок подбрасывал врага над землёй на весь его выпад.
    pub fn retreating_hit(&self, victim: i32) -> bool {
        self.blow.lock().unwrap().is_some_and(|hit| hit.target == victim && hit.retreat)
    }

    pub fn reset(&self) {
        self.archers.lock().unwrap().clear();
        self.fighters.lock().unwrap().clear();
        self.after.lock().unwrap().clear();
        self.near.lock().unwrap().clear();
        self.holds.lock().unwrap().clear();
        self.meals.lock().unwrap().clear();
        *self.clock.lock().unwrap() = 0;
        *self.blow.lock().unwrap() = None;
    }

    pub fn leave(&self, player: u128) {
        self.fighters.lock().unwrap().remove(&player);
    }

    pub fn greet(&self, host: &mut dyn ServerHost, player: u128, entity: u32) {
        let (Some(l), Some(player)) = (LINKS.get(), host.player(player)) else { return };
        let Some(e) = host.entity(entity) else { return };
        let current = Stamp::of(host, e);
        if e.kind(host).is_some_and(|k| skeleton(&k.id(host))) {
            self.archers.lock().unwrap().insert(entity, current);
        }
        if e.kind(host).is_some_and(|k| crate::gear::holds(host, &k.id(host)))
            && let Some(living) = host.living(e)
        {
            let item = item_id(host, living.hand_item(host, Hand::Main));
            if !item.is_empty() {
                let _ = l.equip.send(host, player, &crate::Equip { entity: entity as i32, item });
            }
        }
        let what = self.holds.lock().unwrap().get(&entity).cloned();
        if let Some((stamp, what)) = what
            && stamp == current
        {
            let _ = l.hold.send(host, player, &Hold { entity: entity as i32, what });
        }
        let now = *self.clock.lock().unwrap();
        let active_meal = self.meals.lock().unwrap().get(&entity).cloned();
        if let Some((stamp, kind, item, until)) = active_meal
            && stamp == current
            && until > now
        {
            let left = (until - now).min(u64::from(u16::MAX)) as u16;
            let _ = l.meal.send(host, player, &Meal { entity: entity as i32, kind, item, ticks: left });
        }
        let picture = self
            .fighters
            .lock()
            .unwrap()
            .values()
            .filter_map(|f| f.skin.as_ref())
            .find(|(stamp, _)| *stamp == current)
            .map(|(_, image)| image.clone());
        if let Some(picture) = picture {
            let _ = l.skin.send(host, player, &Skin { entity: entity as i32, picture });
        }
    }

    pub fn set_skin(&self, picture: String) {
        *self.skin.lock().unwrap() = picture;
    }

    pub fn set_touch(&self, blocks: Vec<String>) {
        *self.touch.lock().unwrap() = blocks;
    }

    pub fn join(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let blocks = self.touch.lock().unwrap().clone();
        if let Some(l) = LINKS.get() {
            let _ = l.blocks.send(host, player, &UseBlocks { like: blocks });
        }
    }

    fn fighter<T>(&self, player: u128, f: impl FnOnce(&mut Fighter) -> T) -> T {
        f(self.fighters.lock().unwrap().entry(player).or_default())
    }

    /// Игрок просит ударить. Верим только стороне: остальное проверяем сами.
    pub fn ask(&self, host: &mut dyn ServerHost, player: PlayerRef, ask: &StrikeAsk) {
        let me = player.entity();
        let Some(living) = host.living(me) else { return };
        let item = item_id(host, living.hand_item(host, Hand::Main));
        let Some(class) = RULES.class(&item) else { return };
        let other = item_id(host, living.hand_item(host, Hand::Off));
        let off = fight::pair(&RULES.classes[class], &other);
        let relative = if off.is_some() && !ask.heavy { relative_damage(host, living, |hand| living.hand_item(host, hand)) } else { 1. };
        let s = Strike { class, off, relative, heavy: ask.heavy, side: ask.side as usize, step: 0, tier: tier(host, living, class) };
        let shielded = other.contains("shield");
        let able = living.alive(host) == Some(true)
            && player.is_spectator(host) == Some(false)
            && living.is_sleeping(host) != Some(true)
            && living.item_use_remaining(host).unwrap_or(0) <= 0;
        if !able || !s.valid() || (!RULES.directions && s.side != 0) || (s.heavy && shielded) {
            return;
        }
        let rate = living.attribute_value(host, "minecraft:attack_speed").unwrap_or(4.0) as f32;
        let direct = ask.pressed == 1 && s.blow().targets == 1 && !matches!(s.side, 2 | 3);
        let accepted = self.fighter(player.uuid(), |f| {
            if f.pending.is_some() || f.ticks < f.stunned_until { None } else { f.gate.accept(f.ticks as f64 * 0.05, s, rate) }
        });
        if let Some((s, time)) = accepted {
            let target = if direct {
                let reach = s.reach(living.attribute_value(host, "minecraft:entity_interaction_range").unwrap_or(3.0) as f32);
                aimed(host, player, reach)
            } else {
                None
            };
            self.fighter(player.uuid(), |f| {
                // На такт раньше: ответ доходит до экрана как раз к кадру попадания.
                let at = f.ticks + ((time.hit / fight::TICK).round() as u64).saturating_sub(1).max(1);
                f.pending = Some(Windup { at, strike: s, item, other, target });
                f.window.close();
                f.busy = f.ticks + (time.total / fight::TICK) as u64;
            });
            if self.fighter(player.uuid(), |f| f.guard.take().is_some()) {
                hold(host, me, "");
            }
            show(host, me, s.clip_name(), time.speed, false);
        }
    }

    pub fn ask_guard(&self, host: &mut dyn ServerHost, player: PlayerRef, ask: &Guard) {
        if self.fighter(player.uuid(), |f| f.window.held == ask.on) {
            return;
        }
        let skill = if ask.on {
            host.living(player.entity()).and_then(|l| {
                let item = item_id(host, l.hand_item(host, Hand::Main));
                if !parry::eligible(&item, has_shield(host, l)) {
                    return None;
                }
                let class =
                    RULES.class(&item).filter(|i| RULES.classes[*i].name != "fist").or_else(|| RULES.class("minecraft:iron_sword"))?;
                Some(tier(host, l, class))
            })
        } else {
            None
        };
        let ping = player.latency(host).unwrap_or_default();
        self.fighter(player.uuid(), |f| f.window.button(f.ticks, ask.on, f.ticks >= f.busy && f.ticks >= f.stunned_until, skill, ping));
        self.raise(host, player);
    }

    pub fn tick(&self, host: &mut dyn ServerHost) {
        self.near.lock().unwrap().clear();
        let clock = {
            let mut c = self.clock.lock().unwrap();
            *c += 1;
            *c
        };
        if clock % 20 == 0 {
            self.meals.lock().unwrap().retain(|_, (_, _, _, until)| *until > clock);
        }
        let players = host.players().server_players();
        self.trials(host, &players);
        self.draw_bows(host, &players);
        // Вызов entity_leave_level может пропасть, пока Wasm рисует руку.
        if players.first().is_some_and(|p| self.fighter(p.uuid(), |f| f.ticks % 40 == 0)) {
            self.holds.lock().unwrap().retain(|&id, (stamp, _)| Stamp::current(host, id) == Some(*stamp));
        }
        // Сначала щиты всех участников и направления ударов. Порядок игроков не даёт лишний такт защиты.
        for &player in &players {
            if self.fighter(player.uuid(), |f| {
                f.ticks += 1;
                // Первый такт после входа, смены мира или возрождения убирает старую метку.
                f.ticks == 1 || f.ticks == f.parried_until
            }) {
                player.entity().remove_tag(host, PARRIED);
            }
            self.raise(host, player);
        }
        for player in players {
            let id = player.uuid();
            // Даже короткая смена вещи прерывает замах, в том числе если её успели вернуть.
            let (now, pending) = self.fighter(id, |f| (f.ticks, f.pending.take()));
            if let Some(w) = pending.filter(|w| w.valid(host, player)) {
                if w.at <= now {
                    self.strike(host, player, w.strike, w.target);
                } else {
                    self.fighter(id, |f| f.pending = Some(w));
                }
            }
            // Чтение записей недёшево: дважды в секунду хватает.
            if self.fighter(id, |f| f.ticks == 1 || f.ticks % 10 == 0) {
                self.talk(host, player);
                self.dress(host, player);
            }
        }
        for a in std::mem::take(&mut *self.after.lock().unwrap()) {
            self.settle(host, a);
        }
    }

    /// Миг попадания.
    fn strike(&self, host: &mut dyn ServerHost, player: PlayerRef, s: Strike, target: Option<Stamp>) {
        let me = player.entity();
        let (Some(living), Some(pos), Some([yaw, pitch]), Some(level)) =
            (host.living(me), me.position(host), me.rotation(host), player.level(host))
        else {
            return;
        };
        let eye = [pos[0], pos[1] + me.eye_height(host).unwrap_or(1.62), pos[2]];
        let blow = s.blow();
        let reach = s.reach(living.attribute_value(host, "minecraft:entity_interaction_range").unwrap_or(3.0) as f32);
        let r = f64::from(reach) + 0.5;
        let near = level.entities_in(host, eye.map(|x| x - r), eye.map(|x| x + r)).unwrap_or_default();
        let mut hits: Vec<(f64, EntityRef, [f64; 3])> = Vec::new();
        let at_hit = if blow.targets == 1 { aimed(host, player, reach) } else { None };
        let mut foes = None;
        for e in near {
            let Some(l) = host.living(e).filter(|_| e != me) else { continue };
            let kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
            if l.alive(host) != Some(true) {
                continue;
            }
            let tags = e.tags(host).unwrap_or_default();
            if tags.iter().any(|t| t == "saga.law") {
                // Упавший житель жив, пока лежит. Удар предназначен тому, кто ещё на ногах.
                if e.permanently_invulnerable(host) == Some(true) {
                    continue;
                }
                // Только серверный список на такте попадания. Одно чтение на весь взмах.
                let guards: &[u32] =
                    if tags.iter().any(|t| t == "saga.guard") { foes.get_or_insert_with(|| opponents(host, player)) } else { &[] };
                if !resident_target(e.id(), target, at_hit, guards) {
                    continue;
                }
            } else if kind_is(host, &RULES.spare, &kind) || tags.iter().any(|t| t == "saga.npc") {
                continue;
            } else if mount(&kind) && !resident_target(e.id(), target, at_hit, &[]) {
                continue;
            }
            if l.player(host).is_some_and(|p| player.can_harm(host, p) != Some(true)) {
                continue;
            }
            let Some([lo, hi]) = e.bounding_box(host) else { continue };
            let mid: [f64; 3] = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
            // Луч уже проверил дальность и стену до точки касания. Даже самый край
            // видимой фигуры под прицелом важнее центра другой, чуть ближе сбоку.
            if at_hit.is_some_and(|s| s.id() == e.id()) {
                hits.push((-1., e, mid));
                continue;
            }
            let Some((far, off)) = fight::reaches(eye, yaw, pitch, lo, hi, reach, blow.arc) else { continue };
            // Достаточно видеть середину или ближний бок: зверь на склоне бывает наполовину за кочкой.
            let side = [0, 2].map(|i| visible_side(eye[i], lo[i], hi[i]));
            let clear = [[mid[0], mid[2]], side].into_iter().any(|[x, z]| {
                [mid[1], hi[1] - 0.15, lo[1] + 0.2].into_iter().any(|y| level.line_of_sight(host, eye, [x, y, z]) == Some(true))
            });
            if clear {
                hits.push((if blow.targets == 1 { off + far * 0.15 } else { far }, e, mid));
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        hits.truncate(blow.targets);
        let (volume, pitch) = sound::sweep(s.heavy);
        level.play_sound(host, sound::SWEEP, eye, SoundSource::Players, volume, pitch);
        let mut contact = None;
        let mut back_hit = None;
        let before = self.after.lock().unwrap().len();
        let relative =
            if s.left() || (s.heavy && s.off.is_some()) { relative_damage(host, living, |hand| living.hand_item(host, hand)) } else { 1. };
        let mut struck = Vec::new();
        for (i, (_, e, mid)) in hits.iter().enumerate() {
            let to = [mid[0] - eye[0], mid[2] - eye[2]];
            let mut k = s.power(relative) * if i == 0 { 1.0 } else { blow.rest };
            // Раскрыт тот, кто стоит спиной.
            let back = e.body_yaw(host).or(e.rotation(host).map(|r| r[0])).is_some_and(|y| fight::faces(y, to, 120.0));
            if back {
                k *= blow.behind;
            }
            // Замах уже отсчитан нами: ванильный отдых не должен ослаблять удар, а «мигание» цели — съедать его.
            player.set_attack_strength_ticker(host, 1000);
            e.set_damage_cooldown_time(host, 0);
            *self.blow.lock().unwrap() =
                Some(Impact { attacker: me.id() as i32, target: e.id() as i32, power: k, retreat: s.side == 4 && !s.heavy, landed: false });
            let done = player.attack(host, *e);
            let landed = self.blow.lock().unwrap().take().is_some_and(|v| v.landed);
            if self.after.lock().unwrap().iter().any(|a| matches!(a,After::Parry{attacker,..} if attacker.id()==me.id())) {
                break;
            }
            if done != Ok(true) || !landed {
                continue;
            }
            // Ближняя сторона цели: искры не должны скрываться внутри панциря.
            let mut at = *mid;
            if let Some([lo, hi]) = e.bounding_box(host) {
                for j in [0, 2] {
                    at[j] = eye[j].clamp(lo[j], hi[j]);
                }
            }
            let material = sound::target(host, *e);
            if matches!(material, Sound::Metal | Sound::Stone) {
                sparks(host, *e, at);
            }
            if back {
                back_hit.get_or_insert(at);
                if let Some(&key) = CRIT.get() {
                    level.send_particles(host, &ParticleOptions::simple(key), None, at, [0.18, 0.22, 0.18], 0.16, 9);
                }
            }
            contact.get_or_insert((material, at));
            struck.push(e.id() as i32);
            let len = to[0].hypot(to[1]).max(0.01);
            let firm = 1.0
                - host.living(*e).and_then(|l| l.attribute_value(host, "minecraft:knockback_resistance")).unwrap_or(0.0).clamp(0.0, 1.0);
            let push = f64::from(blow.push) * firm;
            if push > 0.0 {
                e.push(host, [to[0] / len * push, 0.08 * firm, to[1] / len * push]);
            }
        }
        // Даже при полном блоке Player.attack может вернуть true. Подтверждение
        // урона даёт LivingDamagePost. Звук принятого блока идёт только из settle.
        let defended =
            self.after.lock().unwrap()[before..].iter().any(|a| matches!(a, After::Parry { .. } | After::Blocked { kind: 0 | 1, .. }));
        if hits.is_empty()
            && let Some((kind, at)) = sound::wall(host, level, me, eye, reach)
        {
            contact = Some((kind, at));
            if matches!(kind, Sound::Metal | Sound::Stone) {
                sparks(host, me, at);
            }
        }
        if !defended && let Some((kind, at)) = contact {
            let key = self.fighter(player.uuid(), |f| kind.next(&mut f.sounds));
            let (gain, pitch) = kind.impact(s.heavy);
            level.play_sound(host, &key, at, SoundSource::Players, gain, pitch);
        }
        if let Some(at) = back_hit {
            let (key, gain, pitch) = sound::BACK;
            level.play_sound(host, key, at, SoundSource::Players, gain, pitch);
        }
        if let Some(l) = LINKS.get()
            && (contact.is_some() || defended)
        {
            let pause = if back_hit.is_some() {
                0.13
            } else if s.heavy {
                0.1
            } else {
                0.065
            };
            tell(host, &l.contact, me, &Contact { entity: me.id() as i32, heavy: s.heavy, pause, targets: struck });
        }
    }

    /// Обновляет защиту: чем держит, куда смотрит.
    fn raise(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let me = player.entity();
        let (wants, free, was, open) = self.fighter(player.uuid(), |f| {
            (f.window.held, f.ticks >= f.busy && f.ticks >= f.stunned_until, f.guard.map(|g| g.clip), f.window.active(f.ticks))
        });
        let mut now = None;
        if wants
            && free
            && player.is_spectator(host) == Some(false)
            && let Some(living) = host.living(me).filter(|l| l.alive(host) == Some(true))
        {
            let class = RULES.class(&item_id(host, living.hand_item(host, Hand::Main)));
            let kind = if has_shield(host, living) {
                Some(0)
            } else {
                class.filter(|_| RULES.guard_key).map(|c| if RULES.classes[c].name == "fist" { 2 } else { 1 })
            };
            if let (Some(kind), Some(pos), Some([yaw, _])) = (kind, me.position(host), me.rotation(host)) {
                if let Some(level) = player.level(host) {
                    let seen = level.entities_in(host, pos.map(|x| x - 8.0), pos.map(|x| x + 8.0)).unwrap_or_default();
                    let mut near = self.near.lock().unwrap();
                    for e in seen {
                        let Some(pos) = e.position(host) else { continue };
                        let t = near.entry(e.id() as i32).or_insert(Threat { pos, opponent: None });
                        if open
                            && t.opponent.is_none()
                            && e != me
                            && let Some(kind) = e.kind(host)
                            && let Some([lo, hi]) = e.bounding_box(host)
                        {
                            t.opponent = Some((Stamp::of(host, e), parry::large(&kind.id(host), hi[1] - lo[1])));
                        }
                    }
                }
                let style = class.map(|c| &RULES.classes[c].styles[tier(host, living, c)]);
                let own = style.map_or("", |s| match kind {
                    0 => s.shield.as_str(),
                    _ => s.guard.as_str(),
                });
                let pair = class.and_then(|i| fight::pair(&RULES.classes[i], &item_id(host, living.hand_item(host, Hand::Off))));
                let clip = if pair.is_some() {
                    "guard_pair"
                } else if own.is_empty() {
                    RULES.guards[kind].clip.as_str()
                } else {
                    own
                };
                now = Some(Shield { entity: me.id() as i32, kind, clip, yaw, pos });
            }
        }
        self.fighter(player.uuid(), |f| {
            if now.is_none() || f.guard.is_some_and(|g| now.is_none_or(|new| new.kind != g.kind || new.clip != g.clip)) {
                f.window.close();
            }
            f.guard = now;
        });
        let clip = now.map(|g| g.clip);
        if clip != was {
            hold(host, me, clip.unwrap_or(""));
        }
    }

    /// Урон, который сейчас придёт: наш удар усиливаем, удар по защите ослабляем.
    pub fn incoming(&self, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        if event.cancelled {
            return Flow::Continue;
        }
        if let Some(hit) = *self.blow.lock().unwrap()
            && event.source.causing == hit.attacker
            && event.source.damage_type.ends_with("player_attack")
        {
            let _ = event.container.scale_original(hit.power);
        }
        if event.kind != "minecraft:player" {
            return Flow::Continue;
        }
        let found = self.fighters.lock().unwrap().iter().find_map(|(p, f)| f.guard.filter(|g| g.entity == event.entity).map(|g| (*p, g)));
        let Some((player, g)) = found else { return Flow::Continue };
        let rule = &RULES.guards[g.kind];
        // Откуда удар, неизвестно — считаем, что спереди: держащий защиту смотрит на врага.
        let (sin, cos) = g.yaw.to_radians().sin_cos();
        let ahead = [g.pos[0] - f64::from(sin), g.pos[1], g.pos[2] + f64::from(cos)];
        let source = event.source;
        let direct = if source.direct == 0 { source.causing } else { source.direct };
        let threat = self.near.lock().unwrap().get(&direct).copied();
        let from = source.position.or_else(|| threat.map(|t| t.pos)).or(Some(ahead));
        let Some(from) = from.filter(|_| stoppable(event.source.damage_type, rule.arrows)) else { return Flow::Continue };
        if !fight::faces(g.yaw, [from[0] - g.pos[0], from[2] - g.pos[2]], rule.arc) {
            return Flow::Continue;
        }
        let dx = from[0] - g.pos[0];
        let dz = from[2] - g.pos[2];
        let k = 0.85 / dx.hypot(dz).max(0.85);
        let at = [g.pos[0] + dx * k, g.pos[1] + 1.25, g.pos[2] + dz * k];
        if source.causing == direct
            && direct != event.entity
            && g.kind != 2
            && stoppable(source.damage_type, false)
            && let Some((attacker, false)) = threat.and_then(|t| t.opponent)
            && self.fighter(player, |f| {
                if !f.window.active(f.ticks) {
                    return false;
                }
                f.window.close();
                f.gate = Gate::default();
                true
            })
        {
            self.after.lock().unwrap().push(After::Parry { player, attacker, shield: g.kind == 0, at });
            event.cancelled = true;
            return Flow::Cancel;
        }
        let mut after = self.after.lock().unwrap();
        after.push(After::Blocked { player, kind: g.kind, damage: event.container.new_damage(), at });
        if rule.take <= 0.0 && event.source.damage_type.contains("mob_attack") {
            after.push(After::Bite { beast: event.source.causing });
        }
        if rule.take <= 0.0 {
            event.cancelled = true;
            return Flow::Cancel;
        }
        let _ = event.container.scale_original(rule.take);
        Flow::Continue
    }

    pub fn bit(&self, beast: i32) {
        let mut after = self.after.lock().unwrap();
        if !after.iter().any(|a| matches!(a, After::Bite { beast: b } if *b == beast)) {
            after.push(After::Bite { beast });
        }
    }

    pub fn landed(&self, event: &LivingDamagePostEvent<'_>) {
        if let Some(hit) = self.blow.lock().unwrap().as_mut()
            && hit.attacker == event.source.causing
            && hit.target == event.entity
            && event.source.damage_type.ends_with("player_attack")
            && event.container.health_damage() > 0.
        {
            hit.landed = true;
        }
    }

    fn ring(&self, host: &mut dyn ServerHost, player: PlayerRef, shield: bool, parry: bool) {
        let kind = if shield { Sound::Shield } else { Sound::Blade };
        let key = self.fighter(player.uuid(), |f| kind.next(&mut f.sounds));
        let (gain, pitch) = if parry { (1., 1.) } else { (0.65, 0.85) };
        player.entity().play_bound_sound(host, &key, SoundSource::Players, gain, pitch);
    }

    pub fn ours(&self) -> bool {
        self.blow.lock().unwrap().is_some()
    }

    /// Паузу для игрока ведёт сам бой. Метку забирает движок только у существ.
    fn stagger(&self, player: Option<u128>, mark: impl FnOnce()) {
        if let Some(id) = player {
            self.fighter(id, |f| {
                f.stunned_until = f.ticks + RULES.stagger;
                f.pending = None;
                f.window.close();
            });
        } else {
            mark();
        }
    }

    fn settle(&self, host: &mut dyn ServerHost, after: After) {
        // Во время incoming менять мир нельзя. Движок может забрать метку уже в этом такте.
        if let Some(id) = after.parried()
            && let Some(player) = host.player(id)
        {
            player.entity().add_tag(host, PARRIED);
            self.fighter(id, |f| f.parried_until = f.ticks + 5);
        }
        match after {
            After::Parry { player, attacker, shield, at } => {
                let Some(p) = host.player(player) else { return };
                let me = p.entity();
                show(host, me, if shield { "parry_shield" } else { "parry_weapon" }, 1., true);
                self.ring(host, p, shield, true);
                sparks(host, me, at);
                if let Some(e) = attacker.resolve(host) {
                    let other = host.living(e).and_then(|l| l.player(host)).map(|other| other.uuid());
                    self.stagger(other, || {
                        e.add_tag(host, "saga.stagger");
                    });
                    show(host, e, "stagger", 1., true);
                }
            }
            After::Blocked { player, kind, damage, at } => {
                let Some(player) = host.player(player) else { return };
                let me = player.entity();
                show(host, me, "guard_hit", 1.0, true);
                let (slot, wear) = match kind {
                    0 => (EquipmentSlot::OffHand, 1 + damage as i32),
                    1 => (EquipmentSlot::MainHand, 1),
                    _ => return,
                };
                self.ring(host, player, kind == 0, false);
                sparks(host, me, at);
                if player.has_infinite_materials(host) != Some(true)
                    && let Some(l) = host.living(me)
                {
                    l.hurt_and_break(host, slot, wear);
                }
            }
            After::Bite { beast } => {
                if let Some(e) = host.entity(beast as u32)
                    && !e.tags(host).is_some_and(|tags| tags.iter().any(|t| t == "saga.guard"))
                {
                    show(host, e, "beast_strike", 1.0, true);
                }
            }
        }
    }

    /// Имя облика шлём и повторно: в первый миг экран ещё не готов его принять.
    fn dress(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let entity = player.entity();
        let stamp = Stamp::of(host, entity);
        let plain = read(host, player, &PLAIN);
        let picture = plain["skin"].as_str().map(str::to_owned).unwrap_or_else(|| self.skin.lock().unwrap().clone());
        if self.fighter(player.uuid(), |f| {
            let changed = f.skin.as_ref().is_none_or(|(id, name)| *id != stamp || *name != picture);
            if changed {
                f.skin = Some((stamp, picture.clone()));
            }
            changed || f.ticks % 100 == 0
        }) && let Some(l) = LINKS.get()
        {
            tell(host, &l.skin, entity, &Skin { entity: entity.id() as i32, picture });
        }
    }

    /// С кем разговор, видно по записи движка: собеседник жестикулирует.
    fn talk(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let window = read(host, player, &WINDOW);
        let talk = window["npc"].as_u64().filter(|_| window["kind"] == "talk").and_then(|n| Stamp::current(host, n as u32));
        let old = self.fighter(player.uuid(), |f| std::mem::replace(&mut f.partner, talk));
        if old != talk {
            for (who, what) in [(old, ""), (talk, "talk")] {
                if let Some(e) = who.and_then(|stamp| stamp.resolve(host)) {
                    hold(host, e, what);
                }
            }
        }
    }

    /// Команда `saga_moves …`: показать движение по имени.
    /// `saga_moves swing {"kind":"cast","school":"fire","ticks":14}` — показать замах без самого удара.
    /// Запись того же вида, что `saga:swings`, но своя; `held` — сколько тактов держать чары, `cut` — на каком такте сбить.
    fn swing(&self, host: &mut dyn ServerHost, who: EntityRef, text: &str) {
        let Ok(mut row) = serde_json::from_str::<Value>(text) else {
            eprintln!("saga_moves: не запись: {text}");
            return;
        };
        let Some(now) = who.level(host).and_then(|l| l.game_time(host)) else { return };
        let ticks = row["ticks"].as_i64().unwrap_or(12).max(1);
        let held = row["held"].as_i64().unwrap_or(0);
        let end = now + 1 + row["cut"].as_i64().unwrap_or(ticks + held);
        row["npc"] = who.id().into();
        row["start"] = (now + 1).into();
        row["hit"] = (now + 1 + ticks).into();
        row["held"] = (held > 0).into();
        if row["item"].is_null() {
            row["item"] = "".into();
        }
        self.trials.lock().unwrap().push((row, now + 1, end));
    }

    // ИИ сам выбирает цель и такт спуска. Показываем фактический счётчик натяжения.
    fn draw_bows(&self, host: &mut dyn ServerHost, players: &[PlayerRef]) {
        let mut archers = self.archers.lock().unwrap();
        let mut shots = Vec::new();
        archers.retain(|_, stamp| {
            let Some(e) = stamp.resolve(host) else {return false};
            if let Some(mob) = host.mob(e)
                && let Some(left) = mob.living().item_use_remaining(host).filter(|n| *n>0)
                && let Some(target) = mob.target(host)
                && let Some(level) = e.level(host)
                && let Some(now) = level.game_time(host)
                && let Some(at) = e.position(host)
                && let Some([x,y,z]) = target.entity().position(host)
                && item_id(host,mob.living().hand_item(host,Hand::Main))=="minecraft:bow"
            {
                let start = now - i64::from((72000-left).clamp(0,19));
                let yaw = (at[0]-x).atan2(z-at[2]).to_degrees() as f32;
                let d = (x-at[0]).hypot(z-at[2]);
                let pitch = (at[1]+0.85-y-0.2*d).atan2(d).to_degrees() as f32;
                let _ = e.set_body_yaw(host,yaw);
                shots.push((level,at,serde_json::json!({"npc":e.id(),"target":target.entity().id(),"item":"minecraft:bow","kind":"shoot","start":start,"hit":start+20,"aim":[yaw,pitch]})));
            }
            true
        });
        drop(archers);
        for p in players {
            let Some(at) = p.entity().position(host) else { continue };
            let level = p.level(host);
            let rows: Vec<_> = shots
                .iter()
                .filter(|(l, pos, _)| Some(*l) == level && (pos[0] - at[0]).hypot(pos[2] - at[2]) < 64.)
                .map(|r| &r.2)
                .collect();
            let active = !rows.is_empty();
            if self.fighter(p.uuid(), |f| std::mem::replace(&mut f.archery, active)) || active {
                let text = serde_json::to_string(&rows).unwrap_or_default();
                let _ = crate::watch::ARCHERS.set(host, p.uuid(), Compound::from([("json".into(), Tag::String(text.as_str().into()))]));
            }
        }
    }

    fn trials(&self, host: &mut dyn ServerHost, players: &[PlayerRef]) {
        let mut all = self.trials.lock().unwrap();
        if all.is_empty() {
            return;
        }
        let Some(now) = players.first().and_then(|p| p.level(host)).and_then(|l| l.game_time(host)) else { return };
        all.retain(|t| now < t.2);
        let rows: Vec<&Value> = all.iter().filter(|t| now >= t.1).map(|t| &t.0).collect();
        let text = serde_json::to_string(&rows).unwrap_or_default();
        for p in players {
            let _ = crate::watch::TRIALS.set(host, p.uuid(), Compound::from([("json".into(), Tag::String(text.as_str().into()))]));
        }
    }

    fn meal_cmd(&self, host: &mut dyn ServerHost, who: EntityRef, kind: &str, item: &str, ticks: u16) {
        let stop = kind == "stop" || ticks == 0 || item.is_empty();
        if !stop && !matches!(kind, "eat" | "drink") {
            eprintln!("saga_moves: неверный вид meal: {kind} (ожидается eat, drink или stop)");
            return;
        }
        let now = *self.clock.lock().unwrap();
        {
            let mut meals = self.meals.lock().unwrap();
            if stop {
                meals.remove(&who.id());
            } else {
                meals.insert(who.id(), (Stamp::of(host, who), kind.into(), item.into(), now + u64::from(ticks)));
            }
        }
        if let Some(l) = LINKS.get() {
            let msg = if stop {
                Meal { entity: who.id() as i32, kind: String::new(), item: String::new(), ticks: 0 }
            } else {
                Meal { entity: who.id() as i32, kind: kind.into(), item: item.into(), ticks }
            };
            tell(host, &l.meal, who, &msg);
        }
    }

    pub fn command(&self, host: &mut dyn ServerHost, c: &CommandInvocation) {
        let word = |name: &str| match c.argument(name) {
            Some(CommandArgumentValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let Some(who) = c.entity.or(c.player().map(PlayerRef::entity)) else { return };
        let act = c.literals.get(1).map(String::as_str);
        if act == Some("swing") {
            return self.swing(host, who, &word("row"));
        }
        if act == Some("meal") {
            let target = match c.argument("who") {
                Some(CommandArgumentValue::Entity(e)) => *e,
                _ => who,
            };
            let kind = word("kind");
            let item = word("item");
            let ticks = match c.argument("ticks") {
                Some(CommandArgumentValue::Integer(n)) => (*n).clamp(0, 600) as u16,
                _ => 32,
            };
            return self.meal_cmd(host, target, &kind, &item, ticks);
        }
        let what = word("move");
        if what != "stop" && crate::draw::known(&what).is_none() {
            eprintln!("saga_moves: нет движения {what}");
            return;
        }
        match act {
            Some("play") => show(host, who, &what, 1.0, true),
            Some("hold") => {
                if what == "stop" && self.meals.lock().unwrap().contains_key(&who.id()) {
                    self.meal_cmd(host, who, "stop", "", 0);
                }
                hold(host, who, if what == "stop" { "" } else { &what });
            }
            _ => {}
        }
    }
}

fn visible_side(eye: f64, lo: f64, hi: f64) -> f64 {
    if hi - lo <= 0.1 { (lo + hi) * 0.5 } else { eye.clamp(lo + 0.05, hi - 0.05) }
}

#[test]
fn the_guard_is_a_foe_only_to_the_player_he_is_fighting() {
    let a = Some(Stamp::test(13));
    let b = Some(Stamp::test(42));
    let foes = [13, 42];
    let peace = [];
    for (start, hit) in [(None, None), (None, a), (a, None), (b, a), (a, b)] {
        assert!(resident_target(13, start, hit, &foes));
        assert!(!resident_target(13, start, hit, &peace));
        assert!(!resident_target(113, start, hit, &foes));
    }
    assert!(resident_target(13, a, a, &peace));
    assert!(!resident_target(13, b, b, &peace));
}

#[test]
fn even_a_tiny_target_has_a_visible_side() {
    assert_eq!(visible_side(1., 0., 0.08), 0.04);
}

#[test]
fn cancelled_windup_then_impact_costs_one_block() {
    let source = HurtSource { damage_type: "minecraft:mob_attack", causing: 3, direct: 3, position: Some([0., 0., 1.]) };
    let victim = Victim { position: [0.; 3], view: [0., 0., 1.] };
    for kind in 0..3 {
        let server = Server::default();
        server.fighter(1, |f| f.guard = Some(Shield { entity: 2, kind, clip: "guard_weapon", yaw: 0., pos: [0.; 3] }));
        let hit = |cancelled| {
            let mut damage = DamageContainer::new(4.);
            let mut event = LivingIncomingDamageEvent {
                entity: 2,
                kind: "minecraft:player",
                source: &source,
                victim: &victim,
                weapon: None,
                container: &mut damage,
                cancelled,
            };
            server.incoming(&mut event);
            damage.new_damage()
        };
        assert_eq!(hit(true), 4.);
        assert!(server.after.lock().unwrap().is_empty());
        hit(false);
        let after = server.after.lock().unwrap();
        assert_eq!(after.iter().filter(|a| matches!(a, After::Blocked { .. })).count(), 1);
    }
}

#[test]
fn parry_is_one_frontal_melee_hit_and_only_against_a_small_attacker() {
    for (damage, kind, large, z, expected) in [
        ("mob_attack", 1, false, 1., true),
        ("mob_attack", 0, false, 1., true),
        ("player_attack", 1, false, 1., true),
        ("player_attack", 0, false, 1., true),
        ("player_attack", 1, false, -1., false),
        ("mob_attack", 1, true, 1., false),
        ("mob_attack", 0, true, 1., false),
        ("mob_attack", 2, false, 1., false),
        ("arrow", 0, false, 1., false),
        ("arrow", 1, false, 1., false),
    ] {
        let server = Server::default();
        server.fighter(1, |f| {
            f.guard = Some(Shield { entity: 2, kind, clip: "guard_weapon", yaw: 0., pos: [0.; 3] });
            f.window.button(0, true, true, Some(0), 0);
            f.gate.pass(0., 2.);
        });
        let pos = [0., 0., z];
        server.near.lock().unwrap().insert(3, Threat { pos, opponent: Some((Stamp::test(3), large)) });
        let source = HurtSource { damage_type: damage, causing: 3, direct: 3, position: Some(pos) };
        let victim = Victim { position: [0.; 3], view: [0., 0., 1.] };
        for i in 0..2 {
            let mut amount = DamageContainer::new(4.);
            let mut event = LivingIncomingDamageEvent {
                entity: 2,
                kind: "minecraft:player",
                source: &source,
                victim: &victim,
                weapon: None,
                container: &mut amount,
                cancelled: false,
            };
            server.incoming(&mut event);
            let deflected = i == 0 && expected;
            assert_eq!(event.cancelled, deflected || kind == 0);
            let after = std::mem::take(&mut *server.after.lock().unwrap());
            assert_eq!(after.iter().any(|a| matches!(a, After::Parry { .. })), deflected);
            assert_eq!(after.iter().find_map(After::parried), event.cancelled.then_some(1));
            assert_eq!(after.iter().any(|a| matches!(a, After::Bite { .. })), damage == "mob_attack" && kind == 0 && !deflected);
            if deflected {
                assert_eq!(after.len(), 1);
                assert!(server.fighter(1, |f| f.gate.pass(0., 1.)));
            } else if z < 0. || damage == "arrow" && kind == 1 {
                assert!(after.is_empty() && amount.new_damage() == 4.);
            } else if kind == 1 {
                assert_eq!(amount.new_damage(), 2.);
            }
        }
    }
}

#[test]
fn stagger_marks_only_non_players() {
    let server = Server::default();
    let mut marked = false;
    server.fighter(15, |f| {
        f.ticks = 120;
        f.window.button(120, true, true, Some(3), 0);
    });
    server.stagger(Some(15), || marked = true);
    assert!(!marked);
    assert!(server.fighter(15, |f| f.stunned_until == 140 && !f.window.active(120)));
    server.stagger(None, || marked = true);
    assert!(marked);
}

#[test]
fn only_health_lost_to_this_exact_blow_confirms_contact() {
    let server = Server::default();
    let damage = DamageContainer::new(4.);
    let probe = |attacker, target, damage_type, health_damage| {
        let source = HurtSource { damage_type, causing: attacker, direct: attacker, position: None };
        let mut values = DamageValues::from(&damage);
        values.health_damage = health_damage;
        *server.blow.lock().unwrap() = Some(Impact { attacker: 3, target: 7, power: 1., retreat: false, landed: false });
        server.landed(&LivingDamagePostEvent { entity: target, kind: "common:grey_rat", source: &source, container: &values.into() });
        server.blow.lock().unwrap().take().unwrap().landed
    };
    assert!(!probe(3, 7, "minecraft:player_attack", 0.));
    assert!(!probe(3, 7, "minecraft:arrow", 2.));
    assert!(!probe(1, 7, "minecraft:player_attack", 2.));
    assert!(!probe(3, 8, "minecraft:player_attack", 2.));
    assert!(probe(3, 7, "minecraft:player_attack", 2.));
}
