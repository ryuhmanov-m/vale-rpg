//! В записи героя хранится только имя. Тело жителя то же, что на работе, зверь в мир не записывается.
use super::*;
use crate::play::{along, look};

#[derive(Clone)]
pub struct Follower {
    pub id: String,
    pub entity: EntityRef,
    owner: u32,
    down: u64,
    ready: u64,
    bark: u64,
    /// Когда спутник в последний раз приблизился к герою хотя бы на шаг.
    progress: Option<(u64, f64)>,
}

fn stalled(progress: &mut Option<(u64, f64)>, now: u64, far: f64) -> bool {
    if far <= 10. {
        *progress = None;
        return false;
    }
    if let Some((since, best)) = *progress
        && far > best - 1.
    {
        return now.saturating_sub(since) >= if far > 24. { 20 } else { 60 };
    }
    *progress = Some((now, far));
    false
}

fn behind(host: &dyn ServerHost, p: PlayerRef, at: [f64; 3]) -> Option<[f64; 3]> {
    let level = p.level(host)?;
    let yaw = p.entity().rotation(host)?[0];
    for angle in [150., -150., 180., 120., -120.] {
        let [x, y, z] = along(at, look([yaw + angle, 0.]), 4.);
        let Some(hit) = level.clip(host, [x, y + 1.5, z], [x, y - 2.5, z], ClipBlock::Collider, ClipFluid::Any).filter(|h| !h.miss) else {
            continue;
        };
        let y = hit.location[1];
        if crate::wild::fits(host, level, [x - 0.4, y, z - 0.4, x + 0.4, y + 1.9, z + 0.4]) {
            return Some([x, y, z]);
        }
    }
    None
}

impl Engine {
    pub fn is_follower(&self, id: u32) -> bool {
        self.live.lock().unwrap().values().any(|l| l.companion.as_ref().is_some_and(|a| a.entity.id() == id))
    }
    /// За кем идёт спутник: номер сущности героя.
    pub fn follows(&self, id: u32) -> Option<u32> {
        self.live.lock().unwrap().values().filter_map(|l| l.companion.as_ref()).find(|a| a.entity.id() == id).map(|a| a.owner)
    }
    pub fn protects(&self, id: u32, by: u32) -> bool {
        self.live
            .lock()
            .unwrap()
            .values()
            .any(|l| l.companion.as_ref().is_some_and(|a| a.entity.id() == id && (a.owner == by || a.down != 0)))
    }
    pub fn is_townsman(&self, id: u32) -> bool {
        self.people.lock().unwrap().values().any(|p| p.entity.is_some_and(|e| e.id() == id))
    }
    pub fn is_resident(&self, e: EntityRef) -> bool {
        self.is_townsman(e.id())
    }

    pub fn fallen_friend(&self, host: &mut dyn ServerHost, e: EntityRef) -> bool {
        let fell = {
            let mut live = self.live.lock().unwrap();
            let Some(friend) = live.values_mut().filter_map(|l| l.companion.as_mut()).find(|a| a.entity == e) else { return false };
            friend.down = self.now() + 400;
            friend.progress = None;
            friend.id.clone()
        };
        if let Some(m) = host.mob(e) {
            m.stop(host);
            m.living().set_health(host, 1.);
        }
        e.set_invulnerable(host, true);
        e.clear_fire(host);
        self.strikes.lock().unwrap().retain(|s| s.attacker != e);
        self.person(&fell, |a| a.job = "down".into());
        e.run_command_silent(host, "saga_moves hold down", PermissionLevel::Gamemasters);
        true
    }

    pub fn send_home(&self, host: &mut dyn ServerHost, me: u128) {
        let Some(a) = self.live(me, |l| l.companion.take()) else { return };
        let e = a.entity;
        self.strikes.lock().unwrap().retain(|s| s.attacker != e);
        let lib = self.lib();
        if let Some(n) = lib.npcs.get(&a.id) {
            if let Some(m) = host.mob(e) {
                m.stop(host);
                m.living().set_attribute_base(host, "minecraft:max_health", n.health);
                m.living().set_health(host, n.health as f32);
            }
            e.set_invulnerable(host, true);
            if let Some(at) = e.position(host) {
                self.ready_person(host, e, n, at);
            }
            self.person(&a.id, |p| {
                p.job.clear();
                p.chasing = None;
                p.walking = false;
                p.place = None;
            });
            self.pose(host, e, true);
            // Распорядок сам поведёт бывшего спутника домой с места расставания.
        } else {
            e.discard(host);
            self.people.lock().unwrap().remove(&a.id);
        }
    }

    fn enlist(&self, host: &mut dyn ServerHost, p: PlayerRef, here: [f64; 3], id: &str) -> Option<Follower> {
        let lib = self.lib();
        let (e, hp) = if let Some(species) = id.strip_prefix("beast:") {
            let beast = lib.beasts.get(species)?;
            let pos = behind(host, p, here)?;
            let e = p.level(host)?.spawn_mob(host, &beast.entity, pos, SpawnReason::MobSummoned)?;
            e.set_saved(host, false);
            e.add_tag(host, "saga.friend");
            e.run_command_silent(host, &format!("team join {TEAM} @s"), PermissionLevel::Gamemasters);
            let _ = e.set_custom_name(host, Some(Text::literal(&beast.name)));
            if let Some(m) = host.mob(e) {
                m.set_no_ai(host, true);
                m.set_persistence_required(host);
                m.set_can_float(host, true);
                m.living().set_attribute_base(host, "minecraft:movement_speed", beast.speed.unwrap_or(0.35));
            }
            (e, beast.health.unwrap_or(20.))
        } else {
            let npc = lib.npcs.get(id)?;
            if self.live.lock().unwrap().values().any(|l| l.companion.as_ref().is_some_and(|a| a.id == id)) {
                return None;
            }
            if self.resident(host, id).is_none() && npc.at.is_some() {
                let [x, y, z] = behind(host, p, here)?;
                self.settle(host, p, id, npc, [x, y, z, 0.]);
            }
            let e = self.resident(host, id)?;
            if self.down(e) {
                return None;
            }
            self.get_up(host, id, e);
            self.person(id, |a| {
                a.fright = None;
                a.chasing = None;
            });
            (e, npc.ally.as_ref().map_or(npc.health, |a| a.health))
        };
        if let Some(m) = host.mob(e) {
            m.set_navigation_ticks(host, true);
            m.living().set_attribute_base(host, "minecraft:max_health", hp);
            m.living().set_health(host, hp as f32);
        }
        e.set_invulnerable(host, false);
        Some(Follower { id: id.into(), entity: e, owner: p.entity().id(), ready: 0, down: 0, bark: 0, progress: None })
    }

    pub(crate) fn follow(&self, host: &mut dyn ServerHost, p: PlayerRef, here: [f64; 3], observers: &Seen, now: u64) {
        let Some((mut old, wanted)) = self.live(p.uuid(), |l| {
            (!l.unreadable && !l.starting && (!l.companion_id.is_empty() || l.companion.is_some()))
                .then(|| (l.companion.clone(), l.companion_id.clone()))
        }) else {
            return;
        };
        let id = &wanted;
        if old.as_ref().is_some_and(|a| a.id != *id || a.entity.is_alive(host) != Some(true)) {
            self.send_home(host, p.uuid());
            old = None;
        }
        if id.is_empty() || p.entity().is_alive(host) != Some(true) {
            return;
        }
        let Some(mut f) = old.or_else(|| self.enlist(host, p, here, id)) else { return };
        self.live(p.uuid(), |l| l.companion = Some(f.clone()));
        let e = f.entity;
        let (Some(at), Some(mob)) = (e.position(host), host.mob(e)) else { return };
        let lib = self.lib();
        let human = lib.npcs.get(id);
        if human.is_some() {
            self.person(id, |a| a.last = at);
        }
        if f.down > now {
            return;
        }
        if f.down != 0 {
            f.down = 0;
            e.set_invulnerable(host, false);
            let health = mob.living().max_health(host).unwrap_or(20.);
            mob.living().set_health(host, health);
            e.run_command_silent(host, "saga_moves hold stop", PermissionLevel::Gamemasters);
            if human.is_some() {
                self.person(id, |a| a.job.clear());
            }
            self.live(p.uuid(), |l| l.companion = Some(f.clone()));
        }
        if self.live(p.uuid(), |l| l.partner.as_ref().is_some_and(|(_, other)| *other == e)) || self.aiming(e) {
            mob.stop(host);
            return;
        }
        let far = distance(at, here);
        // По разные стороны обрыва навигатор может ходить по кругу, так и не
        // приближаясь. Не переносим идущего или видимого спутника на коротком пути.
        let stuck = self.live(p.uuid(), |l| l.companion.as_mut().is_some_and(|a| stalled(&mut a.progress, now, far)));
        let lost =
            far > 48. || (stuck && e.level(host).is_some_and(|level| crate::wild::unseen_by_players(host, level, observers, at, 1.9)));
        if lost && let Some(to) = behind(host, p, here) {
            mob.stop(host);
            e.teleport_to(host, to, None);
            return;
        }
        if far > 24. {
            if mob.is_done(host) != Some(false) {
                self.walk(host, mob, at, here, 0, 0.9);
            }
            return;
        }
        let beast = id.strip_prefix("beast:").and_then(|b| lib.beasts.get(b));
        let ally = human.and_then(|n| n.ally.as_ref());
        let attacks = ally.map(|a| &a.attacks).or_else(|| beast.map(|b| &b.attacks));
        let damage = ally.map(|a| a.damage).or_else(|| human.map(|n| n.damage)).or_else(|| beast.and_then(|b| b.damage)).unwrap_or(3.);
        let mut weapon = "";
        if let Some(n) = human {
            let h = hour(self.clock(host, p));
            let shift = n.day.iter().rev().find(|d| d.from <= h).or(n.day.last());
            weapon = ally
                .map(|a| a.weapon.as_str())
                .filter(|w| !w.is_empty())
                .or_else(|| shift.and_then(|d| d.weapon.as_deref()))
                .unwrap_or(&n.weapon);
            self.equip_resident(host, id, e, weapon);
        }
        let threat = p
            .level(host)
            .and_then(|l| l.entities_in(host, here.map(|x| x - 15.), here.map(|x| x + 15.)))
            .unwrap_or_default()
            .into_iter()
            .filter(|&t| t != e && host.mob(t).and_then(|m| m.target(host)).is_some_and(|v| v.entity() == p.entity() || v.entity() == e))
            .filter_map(|t| Some((t, t.position(host)?)))
            .min_by(|a, b| distance(a.1, here).total_cmp(&distance(b.1, here)));
        if let Some((t, to)) = threat {
            if let Some(a) = attacks
                && self.try_ranged(host, p, e, t, a, true)
            {
                return;
            }
            let d = distance(at, to);
            let shoot = bow::bow(weapon) && d > strike::REACH && d <= bow::RANGE && bow::Shot::clear(host, e, t).is_some();
            if (d > strike::REACH && !shoot) || !crate::law::visible(host, e, to) {
                mob.move_to(host, to, 0.88);
                return;
            }
            mob.stop(host);
            e.set_rotation(host, facing(at, to) as f32, 0.);
            if f.ready <= now
                && let Some(start) = e.level(host).and_then(|l| l.game_time(host))
            {
                self.strikes.lock().unwrap().push(Strike {
                    attacker: e,
                    target: t,
                    item: weapon.into(),
                    start,
                    hit: start + if shoot { bow::DRAW } else { 8 },
                    stance: None,
                    blow: strike::Blow::Friend { damage: damage as f32, shoot },
                });
                self.live(p.uuid(), |l| {
                    if let Some(a) = &mut l.companion {
                        a.ready = now + 22;
                    }
                });
            }
        } else {
            if (far > 5. || far < 2.8)
                && let Some(to) = behind(host, p, here)
            {
                mob.move_to(host, to, if far > 8. { 0.9 } else { 0.55 });
            } else {
                mob.stop(host);
            }
            if let Some(a) = ally.filter(|a| !a.barks.is_empty() && now >= f.bark && far < 6.) {
                let line = &a.barks[(self.roll() * a.barks.len() as f64) as usize];
                let name = human.map_or("", |n| n.name.as_str());
                let said = crate::play::colored(&format!("{name}: "), "#e8c872").append(crate::play::colored(line, "#ffffff"));
                let _ = p.tell(host, said);
                self.live(p.uuid(), |l| {
                    if let Some(a) = &mut l.companion {
                        a.bark = now + 1200;
                    }
                });
            }
        }
    }
}

#[test]
fn a_follower_can_be_stranded_across_a_ledge_without_falling_far_behind() {
    let mut trail = None;
    assert!(!stalled(&mut trail, 10, 34.));
    assert!(!stalled(&mut trail, 26, 33.6));
    assert!(stalled(&mut trail, 30, 34.1));
    assert!(!stalled(&mut trail, 34, 4.));
    assert!(!stalled(&mut trail, 80, 21.));
    // Даже при обходе с остановками сокращение расстояния даёт время идти дальше.
    assert!(!stalled(&mut trail, 130, 19.5));
    assert!(!stalled(&mut trail, 150, 21.));
    assert!(stalled(&mut trail, 190, 19.));
    assert!(!stalled(&mut trail, 200, 8.));
    assert_eq!(trail, None);
}
