//! Звери: норы, породы, награда за убийство.
mod life;
mod night;
mod pursuit;
use crate::data::*;
use crate::people::Seen;
use crate::play::{Engine, colored, distance, note, uuid};
use crate::rules::DAY;
use crate::state::{self, WORLD};
pub(crate) use life::Life;
use mod_api::*;
pub(crate) use night::hidden as unseen_by_players;

const APPEAR: f64 = 56.0;
const VANISH: f64 = 96.0;

/// Две новые сущности за такт обхода. Только исчерпание бюджета ставит
/// логово в очередь на ближайший обход. Непригодное место её не задерживает.
fn populate(needed: u32, spawned: &mut usize, mut breed: impl FnMut() -> bool) -> bool {
    for _ in 0..needed {
        if *spawned >= 2 {
            return true;
        }
        if breed() {
            *spawned += 1;
        }
    }
    false
}

/// Нижняя грань на высоте пола. Высота и ширина приходят из реестра самой игры.
fn bounds([x, y, z]: [f64; 3], width: f64, height: f64) -> [f64; 6] {
    let r = width / 2.;
    [x - r, y, z - r, x + r, y + height, z + r]
}

fn supported(body: [f64; 6], mut collides: impl FnMut([f64; 6]) -> Option<bool>) -> bool {
    let [x, y, z, u, _, w] = body;
    // Под центром нужна настоящая опора. Луч по жидкости тоже даёт «попадание».
    let foot = bounds([(x + u) * 0.5, y - 0.01, (z + w) * 0.5], 0.01, 0.01);
    collides(body) == Some(false) && collides(foot) == Some(true)
}

pub(crate) fn fits(host: &dyn ServerHost, level: LevelRef, body: [f64; 6]) -> bool {
    if !supported(body, |a| level.has_collisions(host, a)) {
        return false;
    }
    let [x, y, z, u, v, w] = body;
    // Воздух за границей загруженного участка не считаем свободным местом.
    for i in x.floor() as i32..u.ceil() as i32 {
        for k in z.floor() as i32..w.ceil() as i32 {
            for j in y.floor() as i32..v.ceil() as i32 {
                if level.fluid_height(host, [i, j, k]).is_none_or(|h| h > 0. && f64::from(j) + f64::from(h) > y) {
                    return false;
                }
            }
        }
    }
    true
}

/// Зверь из норы.
#[derive(Clone)]
pub struct Beastling {
    pub(crate) entity: EntityRef,
    den: String,
    pub(crate) beast: String,
}

/// Сколько зверей ещё не вернулось в опустевшую нору.
/// Звери возвращаются не разом по таймеру, а постепенно — волнами по ночам:
/// сначала пусто, затем появляется разведчик (1), через ночь ещё двое (3), затем вся стая.
fn still_gone(killed: u32, count: u32, days: f64, at: f64, clock: f64) -> u32 {
    if killed == 0 || clock < at {
        return 0;
    }
    // Старые записи могли считать и уже вернувшихся зверей.
    let killed = killed.min(count);
    // Полночь приходится на 18000 такт суток: сдвиг +6000 делает границу суток ровно в полночь.
    let nights = (((clock + 6000.0) / DAY).floor() - ((at + 6000.0) / DAY).floor()).max(0.0) as u32;
    let quiet = if count <= 1 { days.round().max(1.0) as u32 } else { (days.round() as u32).saturating_sub(1).max(1) };
    if nights < quiet {
        return killed;
    }
    let wave = nights - quiet + 1;
    let returned = wave.saturating_mul(wave.saturating_add(1)) / 2;
    killed.saturating_sub(returned)
}

fn after_hunt(previous: (u32, f64), count: u32, days: f64, clock: f64) -> (u32, f64) {
    let gone = still_gone(previous.0, count, days, previous.1, clock);
    (gone.saturating_add(1).min(count), clock)
}

// Случайный разброс лесного стада не заносит его в соседский дом.
// Если само логово задано внутри (например, крысы в подвале), оставляем его на месте.
fn strays_into_house(home: [f64; 3], body: [f64; 6], min: [i32; 3], max: [i32; 3]) -> bool {
    let inside = |i: usize| (min[i]..=max[i]).contains(&(home[i].floor() as i32));
    !(0..3).all(inside) && (0..3).all(|i| body[i] < f64::from(max[i]) + 1. && body[i + 3] > f64::from(min[i]))
}

/// В старой записи текущая охота хранила только породу и число
/// убийств на начало шага. Переносим уже зачтённую часть ровно один раз.
/// Будущую охоту на другую нору той же породы это не продвигает.
pub(crate) fn restore_den_progress(lib: &Library, s: &mut state::State) {
    for (quest, progress) in &s.quests {
        let Some(step) = lib.quests.get(quest).and_then(|q| q.steps.get(progress.step)) else { continue };
        for cond in &step.conds {
            let Some(id) = cond.name.strip_prefix("den_kills:") else { continue };
            let Some(den) = lib.dens.get(id) else { continue };
            let delta = s.kills.get(&den.beast).copied().unwrap_or_default() - progress.kills.get(&den.beast).copied().unwrap_or_default();
            s.flags.entry(format!("~den_kills:{id}")).or_insert(delta.max(0.));
        }
    }
}

impl Engine {
    pub fn wake_beast(&self, id: u32, attacker: u32) {
        if self.beasts.lock().unwrap().iter().any(|b| b.entity.id() == id) {
            self.alerted.lock().unwrap().insert(id, attacker);
        }
    }

    /// Для проверки нор различаем прежних зверей и тех, кто пришёл им на смену.
    pub fn den_report(&self, host: &mut dyn ServerHost) -> mod_api::serde_json::Value {
        let beasts = self.beasts.lock().unwrap().clone();
        let mut alive = std::collections::BTreeMap::<String, Vec<u32>>::new();
        for b in beasts {
            if b.entity.is_alive(host) == Some(true) {
                alive.entry(b.den).or_default().push(b.entity.id());
            }
        }
        let killed = WORLD.get(host, Holder::Level).ok();
        mod_api::serde_json::json!({"tick":self.now(), "alive":alive, "killed":killed,"life":self.life_report()})
    }

    /// Порода с полем `hit` задела героя.
    pub fn bitten(&self, host: &mut dyn ServerHost, players: &[PlayerRef], victim: u32, beast: u32) {
        let Some(player) = players.iter().find(|p| p.entity().id() == victim) else { return };
        let Some(kind) = host.entity(beast).and_then(|e| e.kind(host)).map(|k| k.id(host)) else { return };
        let lib = self.lib();
        if let Some((_, b)) = lib.beast_of(&kind).filter(|(_, b)| !b.hit.is_empty()) {
            let ctx = self.story_ctx(host, *player);
            self.run(host, &ctx, &b.hit);
        }
    }

    pub fn dens(&self, host: &mut dyn ServerHost, players: &Seen, now: u64) {
        // Логова проверяем только в фазе 1, отдельно от обхода жителей (фазы 0 и 2) и ИИ зверей (фаза 3).
        if now % 4 != 1 {
            return;
        }
        let lib = self.lib();
        let slot = ((now / 4) % 10) as usize;
        let mut spawned = 0usize;
        let waiting = std::mem::take(&mut *self.waiting_dens.lock().unwrap());
        let mut next = Vec::new();
        // Раньше недособранная стая ждала ещё 40 тактов. Повторяем
        // проверку расстояния, времени, видимости и добычи уже через четыре.
        let current = lib.lairs.iter().skip(slot * 4).take(4).flatten().filter(|id| !waiting.contains(id));
        for id in waiting.iter().chain(current) {
            if let Some(den) = lib.dens.get(id)
                && self.den(host, &lib, players, id, den, &mut spawned)
            {
                next.push(id.clone());
            }
        }
        *self.waiting_dens.lock().unwrap() = next;
    }

    fn den(&self, host: &mut dyn ServerHost, lib: &Library, players: &Seen, id: &str, den: &Den, spawned: &mut usize) -> bool {
        let (Some(home), Some(beast)) = (lib.point(&den.at), lib.beasts.get(&den.beast)) else { return false };
        let Some(far) = players.iter().map(|p| distance(p.1, home)).min_by(f64::total_cmp) else { return false };
        let mine: Vec<EntityRef> = self.beasts.lock().unwrap().iter().filter(|b| b.den == id).map(|b| b.entity).collect();
        let cond_ok = den.conds.is_empty() || players.iter().any(|(p, _)| self.check(host, *p, &den.conds));
        if !cond_ok {
            // Если герой отвадил зверя от грядок, тот сперва убегает.
            // Не убираем живого зверя на виду и не считаем уход добычей.
            for e in mine {
                if e.is_alive(host) == Some(true) {
                    if matches!(den.mood.as_str(), "wary" | "timid")
                        && let (Some(at), Some(level)) = (e.position(host), e.level(host))
                        && players.iter().any(|p| distance(p.1, at) <= VANISH)
                        && let Some(size) = host.entity_type_dimensions(&beast.entity)
                        && !night::hidden(host, level, players, at, f64::from(size.height))
                        && self.scare(host, e, f64::INFINITY, 80)
                    {
                        continue;
                    }
                    e.discard(host);
                }
                self.beasts.lock().unwrap().retain(|b| b.entity != e);
            }
            return false;
        }
        if mine.is_empty() && far > APPEAR + den.radius {
            return false;
        }
        let clock = self.clock(host, players[0].0);
        let night = (13000.0..23000.0).contains(&clock.rem_euclid(DAY));
        let patrol = night::nocturnal(den, beast);
        let awake = if patrol { night::abroad(clock) } else { den.night.is_none_or(|n| n == night) };
        let mut alive = 0u32;
        for e in mine {
            let here = e.position(host).filter(|_| e.is_alive(host) == Some(true));
            let close = here.map(|h| players.iter().map(|p| distance(p.1, h)).fold(f64::MAX, f64::min));
            let calm = || host.mob(e).and_then(|m| m.target(host)).is_none();
            match close {
                Some(d) if d <= VANISH && (awake || patrol || d < 24.0 || !calm()) => alive += 1,
                gone => {
                    if gone.is_some() {
                        e.discard(host);
                    }
                    self.beasts.lock().unwrap().retain(|b| b.entity != e);
                }
            }
        }
        if !awake || far > APPEAR + den.radius {
            return false;
        }
        let killed = self.killed(host, id, den, clock);
        let needed = den.count.saturating_sub(alive.saturating_add(killed));
        populate(needed, spawned, || self.breed(host, lib, players, id, den, beast, home))
    }

    /// Сколько зверей норы ещё отсутствует; после зачистки нора заселяется постепенно по ночам.
    fn killed(&self, host: &mut dyn ServerHost, id: &str, den: &Den, clock: f64) -> u32 {
        let mut all = WORLD.get(host, Holder::Level).unwrap_or_default();
        let Some(&(n, at)) = all.get(id) else { return 0 };
        let gone = still_gone(n, den.count, den.days, at, clock);
        if gone > 0 {
            return gone;
        }
        all.remove(id);
        let _ = WORLD.set(host, Holder::Level, all);
        0
    }

    fn breed(&self, host: &mut dyn ServerHost, lib: &Library, players: &Seen, id: &str, den: &Den, beast: &Beast, home: [f64; 3]) -> bool {
        let Some(level) = host.level("minecraft:overworld") else { return false };
        let Some(size) = host.entity_type_dimensions(&beast.entity) else {
            if self.barren.lock().unwrap().insert(id.to_string()) {
                note(host, &format!("нора {id}: нет размеров {}", beast.entity));
            }
            return false;
        };
        let patrol = night::nocturnal(den, beast);
        let mut place = None;
        for n in 0..if patrol { 16 } else { 13 } {
            let (turn, r) = (self.roll() * std::f64::consts::TAU, self.roll().sqrt() * den.radius);
            let (x, z) = (home[0] + turn.cos() * r, home[2] + turn.sin() * r);
            // На воле смотрим с высоты, в пещере — от пола.
            let top = home[1] + [6.0, 1.5, 3.0][n % 3];
            let Some(hit) = level.clip(host, [x, top, z], [x, home[1] - 8.0, z], ClipBlock::Collider, ClipFluid::Any).filter(|h| !h.miss)
            else {
                continue;
            };
            let y = hit.location[1];
            if top - y < 0.1 {
                continue;
            }
            let at = [x, y, z];
            // Не вырастать у героя под носом, если есть куда деться.
            if n < 5 && players.iter().any(|p| distance(p.1, at) < 12.0) {
                continue;
            }
            // Если логово проснулось на глазах у героя, дождаться укрытия или его ухода.
            // У норы в девять шагов даже последняя попытка не должна породить волка в упор.
            let changing = den.night.is_some() || !den.conds.is_empty();
            let nearby = changing && players.iter().any(|p| distance(p.1, at) < 24.);
            if (patrol && self.is_safe(at)) || (patrol || nearby) && !night::hidden(host, level, players, at, f64::from(size.height)) {
                continue;
            }
            let body = bounds(at, f64::from(size.width), f64::from(size.height));
            if lib.areas.values().flat_map(|a| &a.houses).any(|h| strays_into_house(home, body, h.min, h.max)) {
                continue;
            }
            let [x, y, z, u, v, w] = body;
            if fits(host, level, body)
                && level
                    .entities_in(host, [x, y, z], [u, v, w])
                    .is_some_and(|near| !near.into_iter().any(|e| host.living(e).is_some() && e.is_alive(host) == Some(true)))
            {
                place = Some(at);
                break;
            }
        }
        let Some(at) = place else { return false };
        let Some(e) = level.spawn_mob(host, &beast.entity, at, SpawnReason::MobSummoned) else {
            // На мирной сложности чудовищ и не должно быть; об остальном говорим один раз.
            let peaceful = level.difficulty(host) == Some("peaceful");
            if !peaceful && self.barren.lock().unwrap().insert(id.to_string()) {
                note(host, &format!("нора {id}: существо {} не появилось", beast.entity));
            }
            return false;
        };
        e.set_saved(host, false);
        if !beast.nbt.is_empty()
            && let Some(n) = e.uuid(host)
        {
            let line = format!("data merge entity {} {{{}}}", uuid(n), beast.nbt);
            players[0].0.entity().run_command_silent(host, &line, PermissionLevel::Gamemasters);
        }
        // Размер слизня и данные NBT могут изменить тело уже после выбора места.
        if e.bounding_box(host).is_none_or(|[[x, y, z], [u, v, w]]| !fits(host, level, [x, y, z, u, v, w])) {
            e.discard(host);
            return false;
        }
        if !beast.name.is_empty() {
            let _ = e.set_custom_name(host, Some(Text::literal(&beast.name)));
        }
        if let Some(l) = host.living(e) {
            for (name, n) in [("max_health", beast.health), ("attack_damage", beast.damage), ("movement_speed", beast.speed)] {
                if let Some(n) = n {
                    l.set_attribute_base(host, &format!("minecraft:{name}"), n);
                }
            }
            if let Some(h) = beast.health {
                l.set_health(host, h as f32);
            }
        }
        if let Some(mob) = host.mob(e) {
            mob.set_persistence_required(host);
            mob.restrict_to(host, home.map(|x| x.floor() as i32), (den.radius.ceil() as i32 + 12).max(16));
            // Мирного от природы (волк) учим нападать самому.
            if beast.hostile && e.classification(host) != Some(MobCategory::Monster) {
                mob.add_goal(host, 2, &GoalSpec::MeleeAttack { speed: 1.2, follow_unseen: true });
                mob.add_target_goal(host, 1, &GoalSpec::HurtByTarget { alert: true });
                mob.add_target_goal(
                    host,
                    2,
                    &GoalSpec::NearestTarget { prey: MobFilter::Player, must_see: true, must_reach: false, interval: 10 },
                );
            }
        }
        if (!den.life.is_empty() || !den.mood.is_empty())
            && let Some(mob) = host.mob(e)
        {
            mob.set_no_ai(host, true);
            mob.set_target(host, None);
            mob.set_navigation_ticks(host, true);
            mob.set_can_pick_up_loot(host, false);
        }
        self.beasts.lock().unwrap().push(Beastling { entity: e, den: id.into(), beast: den.beast.clone() });
        true
    }

    /// Кто-то погиб. `killer` — игрок, если это его заслуга.
    pub fn died(&self, host: &mut dyn ServerHost, entity: EntityRef, kind: &str, killer: Option<PlayerRef>) {
        let lib = self.lib();
        let own = {
            let mut all = self.beasts.lock().unwrap();
            let i = all.iter().position(|b| b.entity == entity);
            i.map(|i| all.swap_remove(i))
        };
        // Только зачтённая герою добыча опустошает нору. Утонувшего или
        // убитого стражником зверя заменим при следующем обходе.
        let Some(player) = killer else { return };
        if let Some(b) = &own
            && let Some(den) = lib.dens.get(&b.den)
        {
            let clock = self.clock(host, player);
            let mut all = WORLD.get(host, Holder::Level).unwrap_or_default();
            let entry = all.entry(b.den.clone()).or_default();
            *entry = after_hunt(*entry, den.count, den.days, clock);
            if WORLD.set(host, Holder::Level, all).is_err() {
                note(host, "не вышло запомнить опустевшую нору");
            }
        }
        let beast = own.as_ref().and_then(|b| lib.beasts.get_key_value(&b.beast)).or_else(|| lib.beast_of(kind));
        state::change(host, player.uuid(), |s| {
            if let Some(b) = &own {
                *s.flags.entry(format!("~den_kills:{}", b.den)).or_default() += 1.;
            }
            let mut names = vec![kind];
            names.extend(beast.map(|b| b.0.as_str()).filter(|n| *n != kind));
            for name in names {
                *s.kills.entry(name.to_string()).or_default() += 1.0;
            }
        });
        let Some((_, beast)) = beast else { return };
        let gold = (beast.gold[0] + self.roll() * (beast.gold[1] - beast.gold[0])).round().max(0.0);
        for l in &beast.loot {
            if self.roll() >= l.chance || !self.check(host, player, &l.conds) {
                continue;
            }
            let nbt: Compound = [("id".into(), Tag::String(l.item.as_str().into())), ("count".into(), Tag::Int(l.count as i32))].into();
            match ItemStack::from_nbt(host, &nbt) {
                Some(stack) => drop(entity.spawn_at_location(host, stack, 0.5)),
                None => note(host, &format!("добыча: нет вещи {}", l.item)),
            }
        }
        let mut line = Vec::new();
        if beast.xp > 0.0 {
            line.push(lib.text("xp").replace("{}", &beast.xp.to_string()));
        }
        if gold > 0.0 {
            crate::sound::earned(self, host, player, gold);
            line.push(lib.text("gold").replace("{}", &format!("+{gold}")));
        }
        if !line.is_empty() {
            let _ = player.action_bar(host, colored(&line.join("   "), "#e8c872"));
        }
        if beast.xp > 0.0 {
            self.gain_xp(host, player, beast.xp);
        }
    }

    /// Своя добыча породы заменяет обычную.
    pub fn own_loot(&self, kind: &str) -> bool {
        self.lib().beasts.values().any(|b| b.entity == kind && !b.loot.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stands(body: [f64; 6], block: [f64; 3]) -> bool {
        supported(body, |a| Some(a[1] < 66. || (0..3).all(|i| a[i] < block[i] + 1. && block[i] < a[i + 3])))
    }

    #[test]
    fn the_pack_uses_spare_turns_without_bursting_or_starving_neighbours() {
        let mut needed = 6;
        let mut turns = 0;
        while needed > 0 {
            let mut used = usize::from(turns == 0);
            assert!(!populate(3, &mut used, || false));
            let mut new = 0;
            let waiting = populate(needed, &mut used, || {
                new += 1;
                true
            });
            needed -= new;
            assert_eq!(waiting, needed > 0);
            assert!(used <= 2 && new > 0);
            turns += 1;
        }
        assert_eq!(turns, 4);
    }

    #[test]
    fn returning_scout_can_be_hunted_without_overcounting_the_pack() {
        let pack = (4, 12000.);
        assert_eq!(still_gone(pack.0, 4, 2., pack.1, 17999.), 4);
        assert_eq!(still_gone(pack.0, 4, 2., pack.1, 18000.), 3);
        let hunted = after_hunt(pack, 4, 2., 18001.);
        assert_eq!(hunted.0, 4);
        assert_eq!(still_gone(hunted.0, 4, 2., hunted.1, 42000.), 3);
        assert_eq!(still_gone(5, 4, 2., 18001., 42000.), 3);
        assert_eq!(after_hunt(pack, 4, 2., 42001.).0, 2);
        assert_eq!(after_hunt(pack, 4, 2., 66001.).0, 1);
        assert_eq!(still_gone(1, 1, 3., 12000., 42000.), 1);
    }

    #[test]
    fn outdoor_dens_leave_the_floor_of_a_nearby_house_empty() {
        let forest = [-279.5, 77., -185.5];
        let floor = [-286.5, 77., -185.5];
        let (min, max) = ([-288, 77, -189], [-283, 80, -183]);
        assert!(strays_into_house(forest, bounds(floor, 1., 1.8), min, max));
        assert!(!strays_into_house(forest, bounds(forest, 1., 1.8), min, max));
        assert!(!strays_into_house(floor, bounds(floor, 0.4, 0.3), min, max));
    }

    #[test]
    fn mill_hay_and_spruce_catch_a_rats_side() {
        for (feet, block) in [([31.60, 66., 86.20], [31., 66., 85.]), ([30.85, 66., 91.81], [31., 66., 91.])] {
            assert!(stands(bounds(feet, 0.001, 1.8), block));
            assert!(!stands(bounds(feet, 0.5, 0.4), block));
        }
    }

    #[test]
    fn troll_needs_width_height_and_a_floor() {
        let feet = [0.5, 66., 0.5];
        let body = bounds(feet, 1.5, 2.9);
        assert!(stands(body, [2., 66., 0.]));
        for block in [[1., 66., 0.], [0., 68., 0.]] {
            assert!(stands(bounds(feet, 0.5, 0.4), block));
            assert!(!stands(body, block));
        }
        assert!(!supported(body, |_| Some(false)));
        assert!(!supported(body, |_| None));
    }

    #[test]
    fn existing_hunt_carries_only_the_old_steps_credit_once() {
        let lib = Library::read([
            ("vale:beast/rat".into(), r#"{"name":"Крыса","entity":"common:grey_rat"}"#.as_bytes()),
            ("vale:den/mill".into(), r#"{"beast":"rat","at":[35,66,95]}"#.as_bytes()),
            ("vale:quest/rats".into(), r#"{"title":"У мельницы","steps":[{"goal":"Пять крыс","if":"den_kills:mill>=5"}]}"#.as_bytes()),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let mut s = state::State::default();
        let progress = s.quests.entry("vale:rats".into()).or_default();
        progress.kills.insert("vale:rat".into(), 9.);
        s.kills.insert("vale:rat".into(), 13.);
        restore_den_progress(&lib, &mut s);
        let key = "~den_kills:vale:mill";
        assert_eq!(s.flags[key], 4.);
        s.kills.insert("vale:rat".into(), 18.);
        restore_den_progress(&lib, &mut s);
        assert_eq!(s.flags[key], 4.);
        s.flags.insert(key.into(), 0.);
        restore_den_progress(&lib, &mut s);
        assert_eq!(s.flags[key], 0.);
    }

    #[test]
    fn den_if_conditions_deserialize_and_validate() {
        let lib = Library::read([
            ("vale:beast/boar".into(), r#"{"name":"Кабан","entity":"common:boar"}"#.as_bytes()),
            ("vale:den/garden_boar".into(), r#"{"beast":"boar","at":[10,70,10],"if":["!turnip_2"]}"#.as_bytes()),
            ("vale:den/forest_boar".into(), r#"{"beast":"boar","at":[40,70,40],"if":["turnip_2"]}"#.as_bytes()),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        assert_eq!(lib.dens["vale:garden_boar"].conds.len(), 1);
        assert!(lib.dens["vale:garden_boar"].conds[0].test(0.0));
        assert!(!lib.dens["vale:garden_boar"].conds[0].test(1.0));
        assert!(lib.dens["vale:forest_boar"].conds[0].test(1.0));
        assert!(!lib.dens["vale:forest_boar"].conds[0].test(0.0));
    }
}
