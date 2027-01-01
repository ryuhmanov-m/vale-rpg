//! Цель выбирают дежурство и ИИ самой игры. Между замахом и попаданием есть время уйти или поднять щит.
use super::*;
use crate::{law::visible, state::SWINGS};
use mod_api::serde_json::{Value, json};
use std::collections::HashMap;

const STAGGER: u64 = 20;
const SPEED: &str = "minecraft:movement_speed";

// Во время LivingIncomingDamageEvent уровень ещё занят ударом. Только запоминаем пару.
#[derive(Default)]
pub struct Melee {
    pub other: std::collections::BTreeSet<u32>,
    pending: Vec<(u32, u32, f32)>,
    hitting: Option<(u32, u32)>,
    contact_until: HashMap<(u32, u32), u64>,
    voices: HashMap<u32, (i64, bool)>,
    // До исчезновения стрелы: если кто-то пересёк путь уже после спуска, он не пострадает.
    arrows: HashMap<u32, u32>,
    // moves ставит метку при разборе попадания, иногда на следующем такте после снятия замаха.
    recent: HashMap<u32, u64>,
    stopped: HashMap<u32, u64>,
    /// Кого только что по-настоящему парировали (`saga.stagger`), чтобы отличить парирование от пассивного щита.
    pub(crate) just_parried: HashMap<u32, u64>,
    pub(super) planted: HashMap<u32, u64>,
}

impl Melee {
    pub(crate) fn track_arrow(&mut self, arrow: u32, target: EntityRef) {
        self.arrows.insert(arrow, target.id());
    }

    pub fn delay(&mut self, event: &LivingIncomingDamageEvent<'_>) -> bool {
        let source = event.source;
        if source.damage_type == "minecraft:arrow" {
            return self.arrows.get(&(source.direct as u32)).is_some_and(|to| *to != event.entity as u32);
        }
        if !matches!(source.damage_type, "minecraft:mob_attack" | "minecraft:sting")
            || source.causing <= 0
            || (source.direct != 0 && source.direct != source.causing)
        {
            return false;
        }
        let pair = (source.causing as u32, event.entity as u32);
        if self.hitting == Some(pair) || self.other.contains(&pair.0) {
            return false;
        }
        if !self.stopped.contains_key(&pair.0) && !self.contact_until.contains_key(&pair) {
            self.pending.push((pair.0, pair.1, event.container.new_damage()));
        }
        true
    }

    fn resume(&mut self, now: u64) -> Vec<u32> {
        let mut released = Vec::new();
        self.stopped.retain(|&id, until| {
            if *until <= now {
                released.push(id);
                return false;
            }
            true
        });
        released
    }

    pub fn forget(&mut self, entity: u32) {
        self.recent.remove(&entity);
        self.stopped.remove(&entity);
        self.just_parried.remove(&entity);
        self.planted.remove(&entity);
        self.other.remove(&entity);
        self.voices.remove(&entity);
        self.arrows.remove(&entity);
        self.pending.retain(|&(a, t, _)| a != entity && t != entity);
    }
}

fn size(name: &str, height: f64) -> i64 {
    if name.contains("bear") {
        9
    } else if name.contains("troll") || height > 2.5 {
        12
    } else if height < 1.5 {
        6
    } else {
        8
    }
}

fn voice(name: &str) -> &'static str {
    if ["zombie", "skeleton", "husk", "drowned", "stray", "bogged", "parched", "wither", "phantom", "frostbite"]
        .iter()
        .any(|k| name.contains(k))
    {
        "undead"
    } else if ["bandit", "pillager", "vindicator", "evoker", "illager"].iter().any(|k| name.contains(k)) {
        "human"
    } else {
        "beast"
    }
}

pub(super) const REACH: f64 = 2.6;

pub(super) enum Blow {
    Guard { id: String, damage: f32, shoot: bool, provoke: bool },
    Friend { damage: f32, shoot: bool },
    Mob,
    Contact(f32),
}

pub struct Strike {
    pub(super) blow: Blow,
    pub(crate) attacker: EntityRef,
    pub(crate) target: EntityRef,
    pub(super) item: String,
    pub(super) start: i64,
    pub(super) hit: i64,
    pub(super) stance: Option<footwork::Stance>,
}

impl Blow {
    fn kind(&self, item: &str) -> saga_protocol::SwingKind {
        use saga_protocol::SwingKind;
        match self {
            Self::Friend { shoot: true, .. } | Self::Guard { shoot: true, .. } => SwingKind::Shoot,
            Self::Guard { .. } if !crate::law::armed(item) => SwingKind::Punch,
            _ if item.is_empty() => SwingKind::Beast,
            _ if item.contains("bow") => SwingKind::Punch,
            _ if item.contains("axe") => SwingKind::Chop,
            _ if ["dagger", "spear", "trident"].iter().any(|k| item.contains(k)) => SwingKind::Thrust,
            _ => SwingKind::Cut,
        }
    }
}

fn faces(at: [f64; 3], yaw: f32, target: [f64; 3]) -> bool {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    cos * (target[2] - at[2]) - sin * (target[0] - at[0]) >= 0.0
}

impl Strike {
    fn dto(&self, aim: Option<[f32; 2]>) -> saga_protocol::SwingDto {
        let mut dto = saga_protocol::SwingDto::melee(
            self.attacker.id(),
            self.target.id(),
            self.blow.kind(&self.item),
            &self.item,
            self.start,
            self.hit,
        );
        dto.aim = aim;
        dto
    }

    /// Пропала одна из фигур — пропадает и замах. Другую цель задним числом не выбираем.
    fn advance(&mut self, engine: &Engine, host: &mut dyn ServerHost, shown: &mut Vec<([f64; 3], LevelRef, Value)>) -> Option<()> {
        let (e, t) = (self.attacker, self.target);
        let level = e.level(host)?;
        if matches!(&self.blow, Blow::Guard {id,..} if engine.resident(host, id) != Some(e))
            || matches!(self.blow, Blow::Friend { .. }) && !engine.is_follower(e.id())
            || e.is_alive(host) != Some(true)
            || engine.down(e)
            || engine.down(t)
            || t.level(host) != Some(level)
            || t.is_alive(host) != Some(true)
        {
            return None;
        }
        let at = e.position(host)?;
        let shooting = matches!(self.blow, Blow::Guard { shoot: true, .. } | Blow::Friend { shoot: true, .. });
        let there = t.position(host)?;
        let d = distance(at, there);
        let tick = level.game_time(host)?;
        if tick == self.start && matches!(self.blow, Blow::Mob | Blow::Guard { shoot: false, .. }) {
            self.stance = footwork::Stance::plant(engine, host, self, at, there);
        }
        if tick < self.hit {
            if let Some(stance) = self.stance {
                stance.advance(host, self, at, there, tick);
            }
            let aim = if shooting {
                let eye = t.eye_position(host)?;
                if d <= REACH || d > bow::RANGE || !visible(host, e, eye) {
                    return None;
                }
                Some(bow::Shot::track(host, e, t)?)
            } else {
                None
            };
            let mut dto = self.dto(aim);
            if dto.kind == saga_protocol::SwingKind::Beast
                && let Some(kind) = e.kind(host)
            {
                let name = kind.id(host);
                let lib = engine.lib();
                let breed = lib.beast_of(&name);
                let body = breed.map_or(name.as_str(), |(id, _)| id.as_str());
                dto.body = Some(body.split_once(':').map_or(body, |p| p.1).to_owned());
                dto.heft = Some(breed.map_or(1, |(_, b)| b.heft));
            }
            shown.push((at, level, dto.to_value()));
            return Some(());
        }
        if let Some(stance) = self.stance {
            stance.recover(host, e, at, there);
            if !stance.in_arc(at, there) {
                return None;
            }
        }
        let reaches = if shooting {
            d > REACH && d <= bow::RANGE
        } else if matches!(self.blow, Blow::Guard { .. }) {
            self.stance.map_or(d <= REACH, |stance| stance.reaches(at, there))
        } else if matches!(self.blow, Blow::Friend { .. }) {
            d <= REACH
        } else {
            self.stance.is_some_and(|stance| stance.reaches(at, there)) || host.living(e)?.in_melee_range(host, t) == Some(true)
        };
        if !reaches || !faces(at, e.rotation(host)?[0], there) || !visible(host, e, t.eye_position(host)?) {
            return None;
        }
        let victim = host.living(t)?;
        if let Some(p) = victim.player(host) {
            if p.is_spectator(host) != Some(false) || p.is_creative(host) == Some(true) {
                return None;
            }
            if let Blow::Guard { id, .. } = &self.blow {
                let lib = engine.lib();
                let area = &lib.npcs.get(id)?.guard.as_ref()?.area;
                let s = state::load(host, p.uuid());
                if !engine.hostile_guard(host, p, &s, area) {
                    return None;
                }
            }
        }
        if let Blow::Friend { shoot: true, damage } = self.blow {
            if let Some(shot) = bow::Shot::clear(host, e, t)
                && let Some(arrow) = shot.loose(host, e, damage)
            {
                engine.melee.lock().unwrap().track_arrow(arrow, t);
                let mut dto = self.dto(Some(shot.angles()));
                dto.released = Some(true);
                shown.push((at, level, dto.to_value()));
            }
            return None;
        }
        if let Blow::Guard { shoot: true, damage, ref id, .. } = self.blow {
            let lib = engine.lib();
            let guard = lib.npcs.get(id)?.guard.as_ref()?;
            if d <= guard.reach
                && crate::law::inside(&lib, lib.areas.get(&guard.area)?, there)
                && host.living(e)?.hand_item(host, Hand::Main)?.item().id(host) == self.item
                && let Some(shot) = bow::Shot::clear(host, e, t)
            {
                if let Some(arrow) = shot.loose(host, e, damage) {
                    engine.melee.lock().unwrap().track_arrow(arrow, t);
                    // Цель могла сместиться за последний такт. Показываем спуск один раз,
                    // по скорости выпущенной стрелы. Сам замах сразу убираем из очереди.
                    let mut dto = self.dto(Some(shot.angles()));
                    dto.released = Some(true);
                    shown.push((at, level, dto.to_value()));
                } else {
                    note(host, &format!("не удалось пустить стрелу {id}"));
                }
            }
            return None;
        }
        if !matches!(self.blow, Blow::Mob) && victim.is_blocking(host) == Some(true) && faces(there, t.rotation(host)?[0], at) {
            return None;
        }
        let mob = host.mob(e)?;
        let beast_kind = e.kind(host).map(|k| k.id(host)).unwrap_or_default();
        let heavy_target = if matches!(self.blow, Blow::Mob) && crate::gear::is_heavy_beast(&beast_kind) {
            victim.player(host).and_then(|p| {
                let off = victim.hand_item(host, Hand::Off).map(|s| s.item().id(host)).unwrap_or_default();
                let wooden_shield = matches!(off.as_str(), "common:shield_wood" | "minecraft:shield");
                if !wooden_shield {
                    return None;
                }
                let hp_before = victim.health(host)?;
                let base_dmg = engine.lib().beast_of(&beast_kind).and_then(|(_, b)| b.damage).unwrap_or(6.0) as f32;
                Some((p, hp_before, base_dmg))
            })
        } else {
            None
        };
        // do_hurt_target сам проводит удар через защиту, эффекты породы и события урона.
        // Вложенный вызов пропускаем ровно для этой пары. Замок при обращении к игре свободен.
        engine.melee.lock().unwrap().hitting = Some((e.id(), t.id()));
        match self.blow {
            Blow::Guard { damage, .. } | Blow::Friend { damage, .. } | Blow::Contact(damage) => {
                t.hurt(host, "minecraft:mob_attack", damage, Some(e), Some(e));
            }
            Blow::Mob => {
                if let Err(reason) = mob.do_hurt_target(host, t) {
                    note(host, &format!("удар {} по {} отклонён: {reason:?}", e.id(), t.id()));
                }
            }
        }
        engine.melee.lock().unwrap().hitting = None;
        // Если крупный зверь ударил по поднятому деревянному щиту и урон был поглощён,
        // проверим на следующем такте (после `moves::settle`), было ли это настоящее парирование.
        if let Some((p, hp_before, base_dmg)) = heavy_target
            && victim.health(host).is_some_and(|hp_after| hp_after >= hp_before - 0.01)
        {
            let due = engine.now() + 1;
            engine.live(p.uuid(), |l| l.heavy_block_check = Some((e, base_dmg, due)));
        }
        if matches!(self.blow, Blow::Guard { provoke: true, .. })
            && let (Some(target), Some(attacker)) = (host.mob(t), host.living(e))
        {
            target.set_target(host, Some(attacker));
        }
        None
    }
}

impl Engine {
    pub(super) fn staggered(&self, e: EntityRef) -> bool {
        self.melee.lock().unwrap().stopped.contains_key(&e.id())
    }

    /// Проверяем только тех, кто замахивался. До хода ИИ убираем метку и гасим шаг.
    /// NoAI и ai_paused сохранились бы с существом. Временный модификатор при выгрузке пропадает.
    pub fn parries(&self, host: &mut dyn ServerHost) {
        let now = self.now();
        self.release_feet(host, now);
        let (recent, released) = {
            let mut melee = self.melee.lock().unwrap();
            melee.recent.retain(|_, until| *until > now);
            melee.just_parried.retain(|_, until| *until > now);
            (melee.recent.keys().copied().collect::<Vec<_>>(), melee.resume(now))
        };
        for by in released {
            if let Some(e) = host.entity(by)
                && let Some(l) = host.living(e)
                && let Ok(id) = Identifier::parse("saga:stagger")
            {
                l.remove_attribute_modifier(host, SPEED, &id);
            }
        }
        for by in recent {
            let Some(e) = host.entity(by) else { continue };
            if !e.remove_tag(host, "saga.stagger") {
                continue;
            }
            let Some(mob) = host.mob(e) else { continue };
            {
                let mut melee = self.melee.lock().unwrap();
                melee.stopped.insert(by, now + STAGGER);
                melee.just_parried.insert(by, now + 3);
                melee.pending.retain(|p| p.0 != by);
            }
            self.strikes.lock().unwrap().retain(|s| s.attacker != e);
            mob.stop(host);
            if let Ok(id) = Identifier::parse("saga:stagger") {
                let freeze = AttributeModifier::new(id, -1., AttributeOperation::AddMultipliedTotal);
                if !mob.living().replace_attribute_modifier(host, SPEED, freeze, ModifierLifetime::Transient) {
                    note(host, &format!("не удалось остановить движение {by} после парирования"));
                }
            }
        }
    }

    fn mob_strike(&self, host: &mut dyn ServerHost, by: u32, to: u32, damage: f32) -> Option<Strike> {
        let attacker = host.entity(by)?;
        let target = host.entity(to)?;
        let mob = host.mob(attacker)?;
        let name = attacker.kind(host)?.id(host);
        let [lo, hi] = attacker.bounding_box(host)?;
        let start = attacker.level(host)?.game_time(host)?;
        // Слизень пытается задеть цель каждый такт. Равный урон пропускает защита
        // от повторного попадания раз в 10 тактов. У лавового куба он включает ещё +2.
        let contact = matches!(name.as_str(), "minecraft:slime" | "minecraft:magma_cube" | "minecraft:sulfur_cube" | "common:slime_moss");
        let blow = if contact { Blow::Contact(damage) } else { Blow::Mob };
        let hit = start + size(&name, hi[1] - lo[1]);
        let item =
            mob.living().hand_item(host, Hand::Main).map(|s| s.item().id(host)).filter(|item| crate::law::armed(item)).unwrap_or_default();
        let bit = {
            let mut melee = self.melee.lock().unwrap();
            if let Some((_, pause)) = footwork::approach(&name) {
                melee.contact_until.insert((by, to), self.now() + pause);
            } else if contact {
                melee.contact_until.insert((by, to), self.now() + 10);
            }
            let (ready, bit) = melee.voices.entry(by).or_default();
            (start >= *ready).then(|| {
                *ready = start + 10;
                *bit = !*bit;
                if *bit { "a" } else { "b" }
            })
        };
        if let Some(bit) = bit {
            crate::sound::world(host, attacker, &format!("common:windup.{}.{bit}", voice(&name)), 0.9);
        }
        Some(Strike { blow, attacker, target, item, start, hit, stance: None })
    }

    pub fn clear_swings(&self, host: &mut dyn ServerHost, me: u128) {
        self.set_foes(host, me, Vec::new());
        self.live(me, |l| l.swings.clear());
        let _ = SWINGS.set(host, me, json!([]));
    }

    // Штатная попытка удара приходит, когда пасть уже касается цели.
    // Для выпада нужен замах раньше. Цель по-прежнему выбирает только ИИ.
    fn approaching(&self, host: &dyn ServerHost, players: &[PlayerRef], pending: &mut Vec<(u32, u32, f32)>) {
        for &p in players {
            let hero = p.entity();
            let (Some(level), Some(at), Some(eye)) = (p.level(host), hero.position(host), hero.eye_position(host)) else { continue };
            if self.down(hero) || p.is_creative(host) != Some(false) || p.is_spectator(host) != Some(false) {
                continue;
            }
            for e in level.entities_in(host, at.map(|x| x - 4.5), at.map(|x| x + 4.5)).unwrap_or_default() {
                let Some((reach, _)) = e.kind(host).and_then(|k| footwork::approach(&k.id(host))) else { continue };
                let Some(mob) = host.mob(e) else { continue };
                if mob.target(host).is_none_or(|t| t.entity() != hero)
                    || mob.no_ai(host) != Some(false)
                    || e.on_ground(host) != Some(true)
                    || e.position(host).is_none_or(|pos| distance(at, pos) > reach)
                    || e.is_alive(host) != Some(true)
                {
                    continue;
                }
                let pair = (e.id(), hero.id());
                let free = {
                    let m = self.melee.lock().unwrap();
                    !m.stopped.contains_key(&pair.0) && !m.contact_until.contains_key(&pair) && !m.other.contains(&pair.0)
                };
                if free && visible(host, e, eye) {
                    pending.push((pair.0, pair.1, 0.));
                }
            }
        }
    }

    pub fn strike_tick(&self, host: &mut dyn ServerHost, players: &[PlayerRef]) {
        let mut strikes = std::mem::take(&mut *self.strikes.lock().unwrap());
        let mut pending = {
            let mut melee = self.melee.lock().unwrap();
            let next = self.now() + 1;
            melee.contact_until.retain(|_, expiry| *expiry > next);
            std::mem::take(&mut melee.pending)
        };
        if self.now() % 2 == 0 {
            self.approaching(host, players, &mut pending);
        }
        for (by, to, damage) in pending {
            if !host.entity(by).is_some_and(|e| self.aiming(e))
                && !strikes.iter().any(|s| s.attacker.id() == by && s.target.id() == to)
                && let Some(s) = self.mob_strike(host, by, to, damage)
            {
                strikes.push(s);
            }
        }
        let mut shown = self.hero_swings(host, players);
        self.ranged(host, &mut shown);
        if shown.is_empty() && strikes.is_empty() && !self.live.lock().unwrap().values().any(|l| !l.swings.is_empty()) {
            return;
        }
        {
            let mut melee = self.melee.lock().unwrap();
            for s in &strikes {
                melee.recent.insert(s.attacker.id(), self.now() + 2);
            }
        }
        strikes.retain_mut(|s| s.advance(self, host, &mut shown).is_some());
        *self.strikes.lock().unwrap() = strikes;
        for &p in players {
            let me = p.uuid();
            let next = match (p.entity().position(host), p.level(host)) {
                (Some(here), Some(level)) if p.entity().is_alive(host) == Some(true) => shown
                    .iter()
                    .filter(|(at, l, _)| *l == level && distance(*at, here) <= APPEAR)
                    .map(|(_, _, s)| s.clone())
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            if self.live(me, |l| l.swings != next) && SWINGS.set(host, me, Value::Array(next.clone())).is_ok() {
                self.live(me, |l| l.swings = next);
            }
        }
    }
}

#[test]
fn at_impact_the_attacker_still_has_to_face_the_victim() {
    assert!(faces([0.; 3], 0., [0., 0., 1.]));
    assert!(!faces([0.; 3], 180., [0., 0., 1.]));
}

#[test]
fn the_guard_never_attacks_like_an_animal() {
    use saga_protocol::SwingKind;
    let guard = |shoot| Blow::Guard { id: "hunter".into(), damage: 3., provoke: false, shoot };
    let hand = guard(false);
    assert_eq!(hand.kind(""), SwingKind::Punch);
    assert_eq!(hand.kind("common:bow_hunter"), SwingKind::Punch);
    assert_eq!(guard(true).kind("common:bow_hunter"), SwingKind::Shoot);
    assert_eq!(
        [hand.kind("common:sword_guard"), hand.kind("common:axe_wood"), hand.kind("common:dagger"), Blow::Mob.kind("")],
        [SwingKind::Cut, SwingKind::Chop, SwingKind::Thrust, SwingKind::Beast]
    );
}

#[test]
fn size_and_voice_are_independent_of_weapons() {
    assert_eq!(
        [size("common:grey_rat", 0.4), size("common:bandit", 1.82), size("common:forest_bear", 1.55), size("common:swamp_troll", 2.9)],
        [6, 8, 9, 12]
    );
    assert_eq!([voice("common:bandit"), voice("minecraft:husk"), voice("common:grey_wolf")], ["human", "undead", "beast"]);
}

#[test]
fn the_guard_and_the_native_blow_do_not_queue_their_own_damage() {
    let mut melee = Melee::default();
    let attempt = |melee: &mut Melee, damage_type, direct| {
        let source = HurtSource { damage_type, causing: 3, direct, position: Some([0., 0., 1.]) };
        let victim = Victim { position: [0.; 3], view: [0., 0., 1.] };
        let mut damage = DamageContainer::new(4.);
        melee.delay(&LivingIncomingDamageEvent {
            entity: 2,
            kind: "minecraft:player",
            source: &source,
            victim: &victim,
            weapon: None,
            container: &mut damage,
            cancelled: false,
        })
    };
    assert!(!attempt(&mut melee, "minecraft:arrow", 8));
    melee.arrows.insert(8, 2);
    assert!(!attempt(&mut melee, "minecraft:arrow", 8));
    melee.arrows.insert(8, 4);
    assert!(attempt(&mut melee, "minecraft:arrow", 8));
    melee.forget(8);
    assert!(!attempt(&mut melee, "minecraft:arrow", 8));
    assert!(!attempt(&mut melee, "minecraft:mob_attack", 8));
    assert!(!attempt(&mut melee, "minecraft:player_attack", 3));
    melee.other.insert(3);
    assert!(!attempt(&mut melee, "minecraft:mob_attack", 3));
    melee.forget(3);
    assert!(attempt(&mut melee, "minecraft:mob_attack", 3));
    melee.hitting = Some((3, 2));
    assert!(!attempt(&mut melee, "minecraft:mob_attack", 3));
    assert_eq!(melee.pending, [(3, 2, 4.)]);
    melee.forget(2);
    assert!(melee.pending.is_empty());
}

#[test]
fn stagger_blocks_twenty_ticks_and_ends_on_unload() {
    let mut melee = Melee::default();
    melee.stopped.insert(3, 10 + STAGGER);
    melee.stopped.insert(4, 10 + STAGGER);
    melee.recent.insert(4, 12);
    melee.forget(4);
    assert!(!melee.recent.contains_key(&4));
    for now in 10..30 {
        assert!(melee.resume(now).is_empty());
        assert!(melee.stopped.contains_key(&3));
    }
    assert_eq!(melee.resume(30), [3]);
    assert!(melee.stopped.is_empty());
}
