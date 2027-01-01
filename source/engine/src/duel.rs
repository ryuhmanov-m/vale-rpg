//! Нелетальные кулачные споры со ставками: без виры, стражи и смерти в лечебнице.
use crate::law::armed;
use crate::people::Seen;
use crate::play::{Engine, colored, distance};
use crate::state;
use mod_api::*;
use saga_protocol::locale::tr;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone)]
struct Duel {
    npc_id: String,
    entity: EntityRef,
    bet: f64,
    win: String,
    lose: String,
    started: u64,
    swing_at: u64,
    cheered: u64,
}

static DUELS: LazyLock<Mutex<HashMap<u128, Duel>>> = LazyLock::new(Mutex::default);

pub fn cancel(me: u128) {
    DUELS.lock().unwrap().remove(&me);
}

pub fn reset() {
    DUELS.lock().unwrap().clear();
}

pub fn is_target(me: u128, victim: u32) -> bool {
    DUELS.lock().unwrap().get(&me).is_some_and(|d| d.entity.id() == victim)
}

pub fn target_id(me: u128) -> Option<u32> {
    DUELS.lock().unwrap().get(&me).map(|d| d.entity.id())
}

impl Engine {
    pub fn start_duel(&self, host: &mut dyn ServerHost, player: PlayerRef, npc: &str, bet: f64, win: &str, lose: &str) {
        let Some((id, entity)) = (if npc.is_empty() {
            self.live(player.uuid(), |l| l.partner.clone())
        } else {
            self.resident(host, npc).map(|e| (npc.to_string(), e))
        }) else {
            return;
        };
        if self.down(entity) {
            return;
        }
        let ok = state::change(host, player.uuid(), |s| {
            if s.gold < bet {
                return false;
            }
            s.gold -= bet;
            true
        });
        if !ok {
            let _ = player.action_bar(host, colored(tr("Не хватает золота на ставку", "Not enough gold to place that bet"), "#d04040"));
            return;
        }
        self.close(host, player);
        let lib = self.lib();
        let hp = lib.npcs.get(&id).map_or(24.0, |n| n.health.max(20.0));
        entity.set_invulnerable(host, false);
        if let Some(l) = host.living(entity) {
            l.set_attribute_base(host, "minecraft:max_health", hp);
            l.set_health(host, hp as f32);
            let _ = l.set_equipment(host, EquipmentSlot::MainHand, None);
        }
        let now = self.now();
        DUELS.lock().unwrap().insert(
            player.uuid(),
            Duel {
                npc_id: id.clone(),
                entity,
                bet,
                win: win.to_string(),
                lose: lose.to_string(),
                started: now,
                swing_at: now + 25,
                cheered: now,
            },
        );
        self.set_foes(host, player.uuid(), vec![entity.id()]);
        let name = lib.npcs.get(&id).map_or(tr("Соперник", "Opponent"), |n| n.name.as_str());
        let _ = player.tell(
            host,
            colored(
                &format!(
                    "{name}: {} {} {}",
                    tr("На кулаках, без железа! Ставка —", "Bare fists, no steel! We stake"),
                    bet.round() as i64,
                    tr("з.", "gold.")
                ),
                "#edcb90",
            ),
        );
        let _ = player.action_bar(host, colored(tr("Кулачный спор — убери оружие!", "Fists only! Put your weapon away."), "#e8c872"));
    }

    /// Обрабатывает удар игрока по сопернику в кулачном споре. `true` — это дуэль, виру не начислять.
    pub fn duel_hit(&self, host: &mut dyn ServerHost, player: PlayerRef, victim: u32) -> bool {
        let Some(duel) = DUELS.lock().unwrap().get(&player.uuid()).cloned() else { return false };
        if duel.entity.id() != victim {
            return false;
        }
        // Железо в кулачном споре — фол и потеря ставки!
        if armed(&self.hand(host, player)) {
            self.finish_duel(
                host,
                player,
                false,
                Some(tr("Эй! Без железа договаривались! Спор окончен.", "Hey! We agreed on bare fists. Fight's over.")),
            );
            return true;
        }
        if let Some(l) = host.living(duel.entity)
            && l.health(host).is_some_and(|h| h <= 4.0)
        {
            self.finish_duel(host, player, true, None);
        }
        true
    }

    /// Перехватывает «смерть» соперника или самого игрока во время кулачного спора.
    pub fn duel_prevent_death(&self, host: &mut dyn ServerHost, dead: EntityRef) -> bool {
        let found = DUELS.lock().unwrap().iter().find_map(|(me, d)| {
            let p = host.player(*me)?;
            if d.entity.id() == dead.id() {
                Some((p, true))
            } else if p.entity().id() == dead.id() {
                Some((p, false))
            } else {
                None
            }
        });
        let Some((player, won)) = found else { return false };
        if let Some(l) = host.living(dead) {
            l.set_health(host, 4.0);
        }
        self.finish_duel(host, player, won, None);
        true
    }

    /// Логика соперника в кулачном споре (вызывается в цикле жителя). `true` — житель занят дуэлью.
    pub fn duel_tick(&self, host: &mut dyn ServerHost, players: &Seen, id: &str, e: EntityRef, at: [f64; 3]) -> bool {
        let active = DUELS.lock().unwrap().iter().find(|(_, d)| d.npc_id == id && d.entity.id() == e.id()).map(|(me, d)| (*me, d.clone()));
        let Some((me, duel)) = active else { return false };
        let Some(&(player, here)) = players.iter().find(|(p, _)| p.uuid() == me) else {
            DUELS.lock().unwrap().remove(&me);
            return false;
        };
        let now = self.now();
        let far = distance(at, here);
        if far > 18.0 || now > duel.started + 1800 {
            self.finish_duel(host, player, false, Some(tr("Сбежал со двора — значит, проиграл.", "You ran out of the yard. You lose.")));
            return true;
        }
        if let Some(l) = host.living(e)
            && l.health(host).is_some_and(|h| h <= 4.0)
        {
            self.finish_duel(host, player, true, None);
            return true;
        }
        if let Some(l) = host.living(player.entity())
            && l.health(host).is_some_and(|h| h <= 3.0)
        {
            self.finish_duel(host, player, false, None);
            return true;
        }
        // Зрители поблизости поворачиваются и смотрят бой.
        if now >= duel.cheered + 80 {
            if let Some(d) = DUELS.lock().unwrap().get_mut(&me) {
                d.cheered = now;
            }
            for (other, bystander, _) in self.nearby_people(host, at, 10.0) {
                if other != id {
                    self.hear_blow(host, &other, bystander, at);
                }
            }
        }
        let yaw = (at[0] - here[0]).atan2(here[2] - at[2]).to_degrees() as f32;
        e.set_rotation(host, yaw, 0.0);
        e.set_head_yaw(host, yaw);
        if let Some(mob) = host.mob(e) {
            mob.set_navigation_ticks(host, true);
            if far > 1.85 {
                mob.move_to(host, here, 0.58);
            } else {
                mob.stop(host);
            }
        }
        // Удар кулаком соперника: честный ритм, без смертельного добивания.
        if far <= 2.05 && now >= duel.swing_at {
            if let Some(d) = DUELS.lock().unwrap().get_mut(&me) {
                d.swing_at = now + 26;
            }
            if let Some(body) = host.living(e) {
                body.swing(host, Hand::Main, true);
            }
            let dmg = self.lib().npcs.get(id).map_or(3.0, |n| (n.damage * 0.65).clamp(2.0, 4.0)) as f32;
            if let Some(l) = host.living(player.entity())
                && let Some(hp) = l.health(host)
            {
                let blocked = l.is_blocking(host) == Some(true);
                let dealt = if blocked { (dmg * 0.25).max(0.5) } else { dmg };
                let after = (hp - dealt).max(2.0);
                l.set_health(host, after);
                if let Some(lvl) = player.level(host) {
                    lvl.play_sound(
                        host,
                        if blocked { "minecraft:item.shield.block" } else { "minecraft:entity.player.attack.strong" },
                        here,
                        SoundSource::Players,
                        0.7,
                        0.95,
                    );
                }
                if after <= 3.0 {
                    self.finish_duel(host, player, false, None);
                }
            }
        }
        true
    }

    fn finish_duel(&self, host: &mut dyn ServerHost, player: PlayerRef, won: bool, custom: Option<&str>) {
        let Some(duel) = DUELS.lock().unwrap().remove(&player.uuid()) else { return };
        self.set_foes(host, player.uuid(), Vec::new());
        let lib = self.lib();
        let name = lib.npcs.get(&duel.npc_id).map_or(tr("Соперник", "Opponent"), |n| n.name.as_str());
        if let Some(l) = host.living(duel.entity) {
            let max_hp = lib.npcs.get(&duel.npc_id).map_or(20.0, |n| n.health) as f32;
            l.set_health(host, max_hp);
        }
        if let Some(m) = host.mob(duel.entity) {
            m.stop(host);
        }
        if won {
            let prize = duel.bet * 2.0;
            let first = state::change(host, player.uuid(), |s| {
                s.gold += prize;
                let was = !duel.win.is_empty() && s.flag(&duel.win) > 0.0;
                if !duel.win.is_empty() {
                    s.flags.insert(duel.win.clone(), 1.0);
                }
                !was
            });
            if first {
                let ctx = self.story_ctx(host, player);
                self.run(host, &ctx, &[crate::data::Step::Xp(35.0)]);
            }
            let msg = custom.unwrap_or(tr("Хорош удар! Сдаюсь, забирай монеты.", "Good punch! I yield. Take the money."));
            let _ = player.tell(host, colored(&format!("{name}: {msg}"), "#a8d070"));
            let _ = player.action_bar(
                host,
                colored(
                    &format!("{}: {} {}", tr("Победа! Выигрыш", "Victory! Winnings"), prize.round() as i64, tr("з.", "gold")),
                    "#e8c872",
                ),
            );
            player.play_sound(host, "minecraft:entity.player.levelup", SoundSource::Players, 0.45, 1.2);
        } else {
            if !duel.lose.is_empty() {
                state::change(host, player.uuid(), |s| s.flags.insert(duel.lose.clone(), 1.0));
            }
            if let Some(l) = host.living(player.entity())
                && l.health(host).is_some_and(|h| h < 6.0)
            {
                l.set_health(host, 6.0);
            }
            let msg = custom.unwrap_or(tr("Хватит с тебя, отдышись. Монеты мои.", "That's enough. Catch your breath. The money's mine."));
            let _ = player.tell(host, colored(&format!("{name}: {msg}"), "#e08048"));
            let _ = player.action_bar(host, colored(tr("Поражение в кулачном споре", "You lost the fistfight"), "#e08048"));
        }
    }
}
