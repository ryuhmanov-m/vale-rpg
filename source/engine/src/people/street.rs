//! Двор и улица. Слышно только тем, кто рядом, реплики идут по очереди.
use super::*;
use crate::law::{armed, visible};

impl crate::play::Live {
    /// Предупреждения и крики о помощи идут отдельно от разговоров прохожих.
    pub(super) fn busy(&self) -> bool {
        self.window.is_some() || self.foes.as_ref().is_some_and(|ids| !ids.is_empty())
    }
}

impl Engine {
    pub(super) fn street(
        &self,
        host: &mut dyn ServerHost,
        id: &str,
        n: &Npc,
        e: EntityRef,
        at: [f64; 3],
        spot: [f64; 4],
        hour: f64,
        player: PlayerRef,
        far: f64,
        now: u64,
        with: &str,
    ) -> bool {
        let lib = self.lib();
        let Some(level) = e.level(host) else { return false };
        if n.guard.is_none()
            && level.is_raining(host) == Some(true)
            && let Some(refuge) = n.shelter.as_ref().or(n.home.as_ref()).and_then(|a| lib.point(a))
            // Если смена уже в укрытии, идём к своему месту в зале. Иначе дождь
            // каждую секунду сбивал бы обход стойки и тянул всех в центр.
            && distance([spot[0], spot[1], spot[2]], refuge) > 2.2
            && distance(at, refuge) > 2.2
        {
            self.rush(host, id, e, refuge, 0.56);
            return true;
        }
        let quiet = self.live(player.uuid(), |l| l.busy() || now < l.bark_at);
        if !quiet && far <= NOTICE && !n.lines.is_empty() && player.entity().eye_position(host).is_some_and(|p| visible(host, e, p)) {
            let unknown = n.lines.contains_key("stranger")
                && crate::law::district(&lib, n, at)
                    .and_then(|id| lib.areas.get(id))
                    .is_some_and(|a| !a.known.is_empty() && !self.check(host, player, &a.known));
            let key = if armed(&self.hand(host, player)) && n.lines.contains_key("armed") {
                "armed"
            } else if unknown {
                "stranger"
            } else {
                "greet"
            };
            let name = format!("{key}:{id}");
            if n.lines.contains_key(key) && self.live(player.uuid(), |l| l.greetings.get(&name).is_none_or(|t| *t <= now)) {
                self.say_line(host, player, n, key, "");
                self.live(player.uuid(), |l| {
                    l.greetings.insert(name, now + 3600);
                    l.bark_at = now + 160;
                });
                return false;
            }
        }
        if !quiet && far < 12.0 && !n.chat.is_empty() && self.person(id, |p| p.chat_at <= now) {
            if with.is_empty() {
                self.person(id, |p| p.chat_at = now + 140);
            }
            let near = self.nearby_people(host, at, 5.0);
            let mut choices: Vec<(usize, bool, bool, String, EntityRef, &crate::data::Chat)> = Vec::new();
            for (idx, chat) in n.chat.iter().enumerate() {
                let Some((other, partner, _)) = near.iter().find(|(k, partner, _)| {
                    k != id
                        && (with.is_empty() || k == with)
                        && (chat.with.is_empty() || k == &chat.with)
                        && !self.afraid(k)
                        && !self.talking(*partner)
                        && self.person(k, |p| p.asleep.is_none() && p.job != "sleep" && p.chat_at <= now && (with.is_empty() || !p.walking))
                }) else {
                    continue;
                };
                if !self.check(host, player, &chat.conds) {
                    continue;
                }
                let key = format!("chat:{id}:{idx}");
                let fresh = self.live(player.uuid(), |l| l.greetings.get(&key).is_none_or(|t| *t <= now));
                choices.push((idx, fresh, !chat.with.is_empty(), other.clone(), *partner, chat));
            }
            if !choices.is_empty() {
                // Сначала — ещё не слышанные, среди них приоритет парным диалогам, дальше случайно.
                let best_fresh = choices.iter().any(|c| c.1);
                choices.retain(|c| c.1 == best_fresh);
                let has_paired = choices.iter().any(|c| c.2);
                if has_paired {
                    choices.retain(|c| c.2);
                }
                let pick = ((self.roll() * choices.len() as f64) as usize).min(choices.len() - 1);
                let (idx, _, _, ref other, partner, chat) = choices[pick];
                if let Some(friend) = lib.npcs.get(other) {
                    for k in [id, other.as_str()] {
                        self.person(k, |p| p.chat_at = now + 2000);
                    }
                    let key = format!("chat:{id}:{idx}");
                    self.live(player.uuid(), |l| {
                        l.greetings.insert(key, now + 18_000);
                        l.bark_at = now + 200;
                        for (i, text) in chat.text.iter().enumerate() {
                            let (speaker, who) = if i % 2 == 0 { (n, e) } else { (friend, partner) };
                            l.heard_lines.push((now + 50 * i as u64, who, speaker.name.clone(), text.clone()));
                        }
                    });
                }
            }
        }
        let daytime = (7.0..20.0).contains(&hour);
        let at_home = n.home.as_ref().and_then(|a| lib.point(a)).is_some_and(|h| distance([spot[0], spot[1], spot[2]], h) < 3.0);
        if n.child && daytime && !at_home && with.is_empty() && far < 22.0 && distance(at, [spot[0], spot[1], spot[2]]) < 7.0 {
            let center = [spot[0], spot[1], spot[2]];
            // Если рядом кто-то говорит с героем (например, хозяйка за прилавком), ребёнок не носится вокруг.
            let near_talk = self.nearby_people(host, at, 4.5).into_iter().any(|(_, other, _)| other != e && self.talking(other));
            if near_talk {
                if let Some(m) = host.mob(e) {
                    m.stop(host);
                }
                self.person(id, |p| p.roaming = Some((at, now + 40)));
                return true;
            }
            let (goal, until) = self.person(id, |p| *p.roaming.get_or_insert((at, now)));
            if until > now {
                if distance(goal, at) < 1.5
                    && let Some(m) = host.mob(e)
                {
                    m.stop(host);
                }
                return true;
            }
            let others: Vec<[f64; 3]> =
                self.nearby_people(host, center, 6.0).into_iter().filter(|(_, other, _)| *other != e).map(|(_, _, pos)| pos).collect();
            let y = center[1].floor() as i32;
            let clear_path = |to: [f64; 3]| {
                [0.5, 1.5].into_iter().all(|h| {
                    level
                        .clip(host, [at[0], center[1] + h, at[2]], [to[0], center[1] + h, to[2]], ClipBlock::Collider, ClipFluid::Any)
                        .is_none_or(|hit| hit.miss)
                })
            };
            let picked = (0..6).find_map(|_| {
                let angle = self.roll() * std::f64::consts::TAU;
                let dist = 1.6 + self.roll() * 1.4;
                let gx = (center[0] + angle.cos() * dist).floor();
                let gz = (center[2] + angle.sin() * dist).floor();
                let cell = [gx as i32, y, gz as i32];
                let to = [gx + 0.5, center[1], gz + 0.5];
                let free_of_people = others.iter().all(|o| (to[0] - o[0]).hypot(to[2] - o[2]) >= 1.5);
                (level.is_loaded(host, cell) && free_of_people && self.standable(host, level, cell) && clear_path(to)).then_some(to)
            });
            if let Some(goal) = picked {
                self.person(id, |p| p.roaming = Some((goal, now + 90)));
                self.rush(host, id, e, goal, 0.62);
            } else {
                self.person(id, |p| p.roaming = Some((at, now + 40)));
            }
            return true;
        }
        false
    }

    pub fn hear_street(&self, host: &mut dyn ServerHost, p: PlayerRef, now: u64) {
        let line = self.live(p.uuid(), |l| {
            if l.busy() {
                l.heard_lines.clear();
            }
            l.heard_lines.first().is_some_and(|t| t.0 <= now).then(|| l.heard_lines.remove(0))
        });
        let Some((_, who, from, text)) = line else { return };
        let near = who.position(host).zip(p.entity().position(host)).is_some_and(|(a, b)| distance(a, b) <= 14.0);
        if !near || who.level(host) != p.level(host) || self.down(who) {
            self.live(p.uuid(), |l| l.heard_lines.clear());
            return;
        }
        let ctx = self.story_ctx(host, p);
        self.run(host, &ctx, &[Step::Say { from, text }]);
    }

    /// Проверяем только отмеченные точки в загруженной части поселения.
    pub fn lanterns(&self, host: &mut dyn ServerHost, lib: &Library, players: &Seen, now: u64) {
        let Some(level) = host.level("minecraft:overworld") else { return };
        let time = self.clock(host, players[0].0).rem_euclid(crate::rules::DAY);
        let dark = (12000.0..23500.0).contains(&time);
        for a in lib.areas.values().filter(|a| !a.lamps.is_empty()) {
            let Some(center) = lib.point(&a.at) else { continue };
            if nearest(players, center).is_none_or(|(_, d)| d > a.radius + 32.0) {
                continue;
            }
            for (i, spot) in a.lamps.iter().enumerate() {
                if (now / 40 + i as u64) % 3 != 0 {
                    continue;
                }
                let Some(p) = lib.point(spot) else { continue };
                let at = p.map(|x| x.floor() as i32);
                if !level.is_loaded(host, at) {
                    continue;
                }
                let Some(block) = level.block(host, at) else { continue };
                let to = match (dark, block.id(host).as_str()) {
                    (true, "minecraft:air") => {
                        let [x, y, z] = at;
                        if level.block(host, [x, y + 1, z]).is_some_and(|b| b.id(host) != "minecraft:air") {
                            "minecraft:lantern[hanging=true]"
                        } else {
                            "minecraft:lantern"
                        }
                    }
                    (false, "minecraft:lantern") => "minecraft:air",
                    _ => continue,
                };
                if let Some(state) = host.block_state_id(to) {
                    let _ = level.set_block(host, at, state, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::SUPPRESS_DROPS);
                }
            }
        }
    }
}
