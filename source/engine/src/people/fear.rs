//! Испуг живёт у жителя, вира — у виновника. Промах сам по себе виры не стоит.
use super::watch::{ACCIDENTAL_HIT_WARN_TICKS, NpcWarn};
use super::*;
use crate::law::{district, inside, visible};
use crate::play::look;
use saga_protocol::locale::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThreatReaction {
    Warn,
    Flee,
    Ignore,
}

pub(super) fn evaluate_resident_threat(peaceful: bool, prev: Option<NpcWarn>, now: u64) -> (ThreatReaction, Option<NpcWarn>) {
    if !peaceful {
        return (ThreatReaction::Flee, prev);
    }
    if let Some(w) = prev
        && now < w.until
    {
        if w.from_sweep && now <= w.at.saturating_add(2) {
            return (ThreatReaction::Ignore, Some(w));
        }
        return (ThreatReaction::Flee, Some(w));
    }
    (ThreatReaction::Warn, Some(NpcWarn { at: now, until: now.saturating_add(ACCIDENTAL_HIT_WARN_TICKS), from_sweep: true }))
}

#[derive(Clone, Copy)]
pub(super) struct Fright {
    until: u64,
    attacker: u128,
    danger: [f64; 3],
    origin: [f64; 3],
    last: [f64; 3],
    check: u64,
    attempt: usize,
}

impl Fright {
    fn new(now: u64, rules: &crate::rules::Rules, attacker: u128, danger: [f64; 3], at: [f64; 3]) -> Self {
        Self { until: now + (rules.fear_seconds * 20.0) as u64, attacker, danger, origin: at, last: at, check: now, attempt: 0 }
    }

    /// Даже если преследователь сменился, после испуга надо вернуться к исходной точке.
    fn renew(&mut self, next: Self) {
        if self.attacker != next.attacker {
            *self = Self { origin: self.origin, ..next };
        } else {
            self.until = next.until;
            self.danger = next.danger;
        }
    }

    pub(super) fn active(self, now: u64) -> bool {
        now < self.until
    }
}

fn flees(n: &Npc, down: u64) -> bool {
    n.guard.is_none() && down == 0
}

fn ahead(eye: [f64; 3], dir: [f64; 3], [x, y, z]: [f64; 3]) -> bool {
    let chest = [x, y + 1.1, z];
    let dot: f64 = (0..3).map(|i| (chest[i] - eye[i]) * dir[i]).sum();
    dot > distance(eye, chest) * 0.8
}

impl Engine {
    pub fn afraid(&self, id: &str) -> bool {
        self.person(id, |p| p.fright.is_some_and(|f| f.active(self.now())))
    }

    pub fn threaten(&self, host: &mut dyn ServerHost, p: PlayerRef) {
        let Some(eye) = p.entity().eye_position(host) else { return };
        let Some(rotation) = p.entity().rotation(host) else { return };
        let dir = look(rotation);
        let lib = self.lib();
        let now = self.now();
        for (id, e, at) in self.nearby_people(host, eye, lib.rules.fear_threat) {
            if self.is_follower(e.id()) || crate::duel::is_target(p.uuid(), e.id()) || !ahead(eye, dir, at) || !visible(host, e, eye) {
                continue;
            }
            let Some(n) = lib.npcs.get(&id) else { continue };
            let me = self.person(&id, |m| m.clone());
            if !flees(n, me.down) {
                continue;
            }
            let peaceful = self.is_peaceful_resident(host, p, n, &me, e.id(), now);
            let prev = self.live(p.uuid(), |l| l.npc_hit_warn.get(&id).copied());
            let (reaction, next_warn) = evaluate_resident_threat(peaceful, prev, now);
            self.live(p.uuid(), |l| match next_warn {
                Some(w) => {
                    l.npc_hit_warn.insert(id.clone(), w);
                }
                None => {
                    l.npc_hit_warn.remove(&id);
                }
            });
            match reaction {
                ThreatReaction::Warn => {
                    self.scold_resident(host, p, &id, n, e, me.seated.map(|(s, _)| s), now);
                    break;
                }
                ThreatReaction::Flee => {
                    if self.start_flight(host, p, &id, e) {
                        self.say_line(host, p, n, "alarm", tr("Караул!", "Guards!"));
                        break;
                    }
                }
                ThreatReaction::Ignore => {}
            }
        }
    }

    pub(super) fn alarm(&self, host: &mut dyn ServerHost, p: PlayerRef, victim: EntityRef, struck: Option<&str>) {
        let Some(at) = victim.eye_position(host) else { return };
        let Some(eye) = p.entity().eye_position(host) else { return };
        let lib = self.lib();
        for (id, e, _) in self.nearby_people(host, at, lib.rules.fear_witness) {
            if e != victim && visible(host, e, at) && visible(host, e, eye) {
                self.start_flight(host, p, &id, e);
            }
        }
        if let Some(id) = struck {
            self.start_flight(host, p, id, victim);
        }
    }

    fn start_flight(&self, host: &mut dyn ServerHost, p: PlayerRef, id: &str, e: EntityRef) -> bool {
        let lib = self.lib();
        let Some(n) = lib.npcs.get(id) else { return false };
        if self.is_follower(e.id())
            || !flees(n, self.person(id, |m| m.down))
            || p.level(host) != e.level(host)
            || p.is_spectator(host) != Some(false)
        {
            return false;
        }
        let Some(danger) = p.entity().position(host) else { return false };
        let now = self.now();
        let Some(at) = e.position(host) else { return false };
        let next = Fright::new(now, &lib.rules, p.uuid(), danger, at);
        if self.person(id, |m| {
            if let Some(f) = &mut m.fright
                && f.active(now)
            {
                f.renew(next);
                return true;
            }
            false
        }) {
            return false;
        }
        for player in host.players().server_players() {
            if self.live(player.uuid(), |l| {
                if l.heard_lines.iter().any(|line| line.1 == e) {
                    l.heard_lines.clear();
                }
                l.partner.as_ref().is_some_and(|w| w.1 == e)
            }) {
                self.close(host, player);
            }
        }
        self.get_up(host, id, e);
        let at = e.position(host).unwrap_or(at);
        let origin = self.person(id, |m| m.fright.map_or(at, |f| f.origin));
        let f = Fright { origin, last: at, ..next };
        self.person(id, |m| {
            m.tries = 0;
            m.roaming = None;
            m.fright = Some(f);
        });
        self.call_for_help(id, e, distance(at, danger));
        true
    }

    /// Тревогу уже услышали все. Дорогой поиск дороги запускаем по двое за такт,
    /// сначала для тех, кто ждёт дольше. Вторая очередь не нужна, срок есть у каждого.
    pub fn routes(&self, host: &mut dyn ServerHost, now: u64) {
        let mut due: Vec<_> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, m)| {
                let f = m.fright?;
                (f.active(now) && f.check <= now).then_some((f.check, id.clone(), m.entity?, f))
            })
            .collect();
        if due.is_empty() {
            return;
        }
        due.sort_by_key(|row| row.0);
        let lib = self.lib();
        for (_, id, e, f) in due.into_iter().take(2) {
            // Отсутствующая фигура или подброшенный ударом житель не задерживают остальных.
            self.person(&id, |m| {
                if let Some(f) = &mut m.fright {
                    f.check = now + 15;
                }
            });
            let Some(n) = lib.npcs.get(&id) else { continue };
            let Some(at) = e.position(host) else { continue };
            self.person(&id, |m| m.last = at);
            self.flee(host, &id, n, e, at, f);
        }
    }

    /// У поставленных действием npc нет смены. После испуга возвращаем их к точке сцены.
    pub fn scripted_flights(&self, host: &mut dyn ServerHost, lib: &Library, now: u64) {
        let active: Vec<_> = self
            .people
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, m)| {
                let f = m.fright?;
                let n = lib.npcs.get(id)?;
                (n.at.is_none() && !f.active(now)).then_some((id.clone(), m.entity?, f))
            })
            .collect();
        for (id, e, f) in active {
            let Some(at) = e.position(host) else { continue };
            self.person(&id, |m| m.last = at);
            if let Some(mob) = host.mob(e) {
                if distance(at, f.origin) > 1.2 {
                    if now < f.until + 20 || mob.is_done(host) != Some(false) {
                        self.walk(host, mob, at, f.origin, 0, PACE);
                    }
                    continue;
                }
                mob.stop(host);
                mob.set_navigation_ticks(host, false);
                self.person(&id, |m| (m.fright, m.walking, m.awake) = (None, false, false));
            }
        }
    }

    fn flee(&self, host: &mut dyn ServerHost, id: &str, n: &Npc, e: EntityRef, at: [f64; 3], mut f: Fright) {
        let now = self.now();
        // От удара жителя подбрасывает. В воздухе навигатор отвергает даже свободную дорогу.
        if now < f.check || e.on_ground(host) == Some(false) {
            return;
        }
        let Some(mob) = host.mob(e) else { return };
        let Some(level) = e.level(host) else { return };
        let lib = self.lib();
        let radius = lib.rules.fear_distance;
        if let Some(p) = host.player(f.attacker).filter(|p| p.level(host) == Some(level))
            && let Some(here) = p.entity().position(host)
        {
            f.danger = here;
        }
        let far = distance(at, f.danger);
        let moved = distance(at, f.last);
        let running = mob.is_done(host) == Some(false);
        if running && moved > 0.5 && distance(at, f.origin) < radius {
            f.last = at;
            f.check = now + 15;
            self.person(id, |m| m.fright = Some(f));
            return;
        }
        if running {
            mob.stop(host);
        }
        let bounds = district(&lib, n, f.origin).and_then(|key| lib.areas.get(key));
        let safe = |to: [f64; 3]| {
            distance(to, f.origin) <= radius && distance(to, f.danger) > far + 2.0 && bounds.is_none_or(|a| inside(&lib, a, to))
        };
        // Если дорога оборвалась у стены, меняем направление. В укрытии стоим до конца испуга.
        if far < radius * 0.65 && f.attempt < 8 {
            let home = n.home.as_ref().and_then(|s| lib.point(s));
            let guards = self
                .nearby_people(host, at, radius)
                .into_iter()
                .filter(|(k, _, _)| lib.npcs.get(k).is_some_and(|x| x.guard.is_some()))
                .map(|t| t.2);
            let angle = (at[2] - f.danger[2]).atan2(at[0] - f.danger[0]);
            // За прилавком прямой путь от нападающего часто упирается в заднюю стену.
            // Под крышей сначала ищем путь на улицу за ближайшей дверью.
            let [x, y, z] = f.origin;
            let exit = level
                .clip(host, [x, y + 1.6, z], [x, y + 8., z], ClipBlock::Collider, ClipFluid::None)
                .filter(|h| !h.miss)
                .and_then(|_| {
                    self.around(host, level, [x, y, z, 0.], 7, |b| b.ends_with("_door") && b != "minecraft:iron_door").first().copied()
                })
                .map(|[dx, _, dz]| (dz as f64 + 0.5 - z).atan2(dx as f64 + 0.5 - x));
            let angles = [0., 45., -45., 90., -90., 135., -135., 180.].into_iter().map(|turn: f64| angle + turn.to_radians());
            let ways = exit.into_iter().chain(angles).filter_map(|a| {
                let x = (f.origin[0] + radius * 0.85 * a.cos()).floor() as i32;
                let z = (f.origin[2] + radius * 0.85 * a.sin()).floor() as i32;
                [0, 1, -1, 2, -2, 3, -3]
                    .into_iter()
                    .map(|dy| at[1].floor() as i32 + dy)
                    .find(|&y| level.is_loaded(host, [x, y, z]) && self.footing(host, level, [x, y, z]))
                    .map(|y| [x as f64 + 0.5, y as f64, z as f64 + 0.5])
            });
            let goals: Vec<_> = home.into_iter().chain(guards).chain(ways).filter(|&to| safe(to)).collect();
            if !goals.is_empty() {
                let start = f.attempt % goals.len();
                for &goal in goals.iter().cycle().skip(start).take(goals.len().min(2)) {
                    f.attempt += 1;
                    if mob.move_to(host, goal, lib.rules.fear_speed) {
                        break;
                    }
                }
            } else {
                f.attempt = 8;
            }
        }
        f.last = at;
        f.check = now + 15;
        self.person(id, |m| m.fright = Some(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;

    #[test]
    fn fear_lines_are_optional_and_can_vary() {
        let lib = Library::read([
            ("a:npc/b".into(), br#"{"name":"B","fear":"Stop!"}"#.as_slice()),
            ("a:npc/c".into(), br#"{"name":"C","fear":["Stop!","Help!"]}"#.as_slice()),
            ("a:npc/d".into(), br#"{"name":"D"}"#.as_slice()),
        ]);
        assert_eq!(lib.npcs["a:b"].lines["fear"], ["Stop!"]);
        assert_eq!(lib.npcs["a:c"].lines["fear"], ["Stop!", "Help!"]);
        assert!(!lib.npcs["a:d"].lines.contains_key("fear"));
    }

    #[test]
    fn only_civilians_on_their_feet_flee() {
        let lib = Library::read([
            ("a:npc/baker".into(), br#"{"name":"B"}"#.as_slice()),
            ("a:npc/hunter".into(), br#"{"name":"H","guard":{"area":"town"},"weapon":"common:bow_hunter"}"#.as_slice()),
            ("a:npc/watch".into(), br#"{"name":"W","guard":{"area":"town","chief":true}}"#.as_slice()),
        ]);
        assert!(flees(&lib.npcs["a:baker"], 0));
        assert!(!flees(&lib.npcs["a:baker"], 10));
        assert!(!flees(&lib.npcs["a:hunter"], 0));
        assert!(!flees(&lib.npcs["a:watch"], 0));
    }

    #[test]
    fn a_missed_blow_threatens_only_people_in_front() {
        let eye = [0., 1.62, 0.];
        let dir = look([0., 0.]);
        assert!(ahead(eye, dir, [0.8, 0., 2.]));
        assert!(!ahead(eye, dir, [2., 0., 0.]));
        assert!(!ahead(eye, dir, [0., 0., -2.]));
    }

    #[test]
    fn a_second_attacker_does_not_move_the_scene() {
        let rules = Rules::default();
        let mut f = Fright::new(1, &rules, 7, [0.; 3], [1.; 3]);
        f.renew(Fright::new(90, &rules, 9, [3.; 3], [5.; 3]));
        assert_eq!((f.attacker, f.danger, f.origin, f.until), (9, [3.; 3], [1.; 3], 1290));
    }

    #[test]
    fn first_close_swing_warns_instead_of_panicking_and_second_flees() {
        let (r1, w1) = evaluate_resident_threat(true, None, 100);
        assert_eq!(r1, ThreatReaction::Warn);
        assert_eq!(w1, Some(NpcWarn { at: 100, until: 600, from_sweep: true }));

        // Повторный звук того же взмаха игнорируется.
        assert_eq!(evaluate_resident_threat(true, w1, 101), (ThreatReaction::Ignore, w1));

        // Новый взмах в окне предупреждения — уже паническое бегство, предупреждение сохраняется для hit_person.
        assert_eq!(evaluate_resident_threat(true, w1, 120), (ThreatReaction::Flee, w1));

        // После истечения 500 тактов снова даётся предупреждение.
        let (r_late, w_late) = evaluate_resident_threat(true, w1, 600);
        assert_eq!(r_late, ThreatReaction::Warn);
        assert_eq!(w_late, Some(NpcWarn { at: 600, until: 1100, from_sweep: true }));
    }

    #[test]
    fn fear_expires_after_a_minute_unless_overridden() {
        let mut rules = Rules::default();
        assert!(rules.fear_speed > PACE);
        let mut f = Fright::new(100, &rules, 7, [0.; 3], [1.; 3]);
        assert!(f.active(1299));
        assert!(!f.active(1300));
        rules.apply(&mod_api::serde_json::json!({"fear_seconds":3,"fear_distance":9})).unwrap();
        f = Fright::new(100, &rules, 8, [2.; 3], [1.; 3]);
        assert_eq!(f.attacker, 8);
        assert!(f.active(159));
        assert!(!f.active(160));
        assert_eq!(rules.fear_distance, 9.);
        assert!(rules.apply(&mod_api::serde_json::json!({"fear_speed":-1})).is_err());
    }
}
