//! Игра в кости на деньги: два кубика, один переброс любой кости на выбор.
use crate::play::{Engine, colored};
use crate::state;
use crate::windows::Window;
use mod_api::serde_json::{Value, json};
use mod_api::*;

fn die(roll: f64) -> u8 {
    ((roll * 6.0).floor() as u8).clamp(0, 5) + 1
}

/// Счёт пары костей: дубль всегда бьёт не-дубль, иначе сумма.
pub fn score(pair: [u8; 2]) -> (u8, u8) {
    (u8::from(pair[0] == pair[1]), pair[0] + pair[1])
}

impl Engine {
    pub fn open_dice(&self, host: &mut dyn ServerHost, player: PlayerRef, npc: &str, bets: Vec<f64>) {
        let Some(npc_id) =
            (if npc.is_empty() { self.live(player.uuid(), |l| l.partner.as_ref().map(|p| p.0.clone())) } else { Some(npc.to_string()) })
        else {
            return;
        };
        self.publish_dice(host, player, npc_id, bets, 0.0, [0, 0], [0, 0], 0, "");
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_dice(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        npc: String,
        bets: Vec<f64>,
        bet: f64,
        mine: [u8; 2],
        theirs: [u8; 2],
        phase: u8,
        outcome: &str,
    ) {
        let lib = self.lib();
        let name = lib.npcs.get(&npc).map_or("Игрок", |n| n.name.as_str()).to_string();
        let gold = state::load(host, player.uuid()).gold;
        let token = self.open(host, player, Window::Dice { npc, bets: bets.clone(), bet, mine, theirs, phase });
        self.publish_window(
            host,
            player,
            json!({
                "id": token,
                "kind": "dice",
                "title": format!("Кости · {name}"),
                "gold": gold,
                "bets": bets,
                "bet": bet,
                "mine": mine,
                "theirs": theirs,
                "phase": phase,
                "outcome": outcome,
            }),
        );
    }

    pub fn dice_action(&self, host: &mut dyn ServerHost, player: PlayerRef, v: &Value) {
        let Some((_, Window::Dice { npc, bets, bet, mut mine, mut theirs, phase })) = self.live(player.uuid(), |l| l.window.clone()) else {
            return;
        };
        let act = v["act"].as_str().unwrap_or_default();
        match (act, phase) {
            ("bet", 0) => {
                let Some(idx) = v["n"].as_u64().and_then(|n| usize::try_from(n).ok()) else { return };
                let Some(&stake) = bets.get(idx) else { return };
                let paid = state::change(host, player.uuid(), |s| {
                    if s.gold < stake {
                        return false;
                    }
                    s.gold -= stake;
                    true
                });
                if !paid {
                    let _ = player.action_bar(host, colored("Не хватает золота", "#d04040"));
                    return;
                }
                mine = [die(self.roll()), die(self.roll())];
                theirs = [die(self.roll()), die(self.roll())];
                player.play_sound(host, "minecraft:block.wood.hit", SoundSource::Players, 0.6, 1.35);
                self.publish_dice(host, player, npc, bets, stake, mine, theirs, 1, "");
            }
            ("reroll", 1) => {
                let Some(which) = v["n"].as_u64().filter(|&n| n <= 1) else { return };
                mine[which as usize] = die(self.roll());
                self.resolve_dice(host, player, npc, bets, bet, mine, theirs);
            }
            ("keep", 1) => {
                self.resolve_dice(host, player, npc, bets, bet, mine, theirs);
            }
            ("again", 2) => {
                self.publish_dice(host, player, npc, bets, 0.0, [0, 0], [0, 0], 0, "");
            }
            _ => {}
        }
    }

    /// Если игрок закрыл окно костей посреди партии, доигрываем бросок без потери ставки.
    pub fn settle_abandoned_dice(&self, host: &mut dyn ServerHost, player: PlayerRef, bet: f64, mine: [u8; 2], mut theirs: [u8; 2]) {
        if score(theirs) < score(mine) && theirs[0] != theirs[1] {
            let weaker = usize::from(theirs[1] < theirs[0]);
            theirs[weaker] = die(self.roll());
        }
        let note = match score(mine).cmp(&score(theirs)) {
            std::cmp::Ordering::Greater => {
                state::change(host, player.uuid(), |s| s.gold += bet * 2.0);
                crate::sound::earned(self, host, player, bet);
                format!("В кости выиграно: +{} з.", bet.round() as i64)
            }
            std::cmp::Ordering::Equal => {
                state::change(host, player.uuid(), |s| s.gold += bet);
                "Ничья в кости — ставка вернулась".into()
            }
            std::cmp::Ordering::Less => format!("В кости проиграно: {} з.", bet.round() as i64),
        };
        let _ = player.action_bar(host, colored(&note, "#e8c872"));
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_dice(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        npc: String,
        bets: Vec<f64>,
        bet: f64,
        mine: [u8; 2],
        mut theirs: [u8; 2],
    ) {
        // Соперник тоже имеет право на один переброс, если его бросок слабый.
        if score(theirs) < score(mine) && theirs[0] != theirs[1] {
            let weaker = usize::from(theirs[1] < theirs[0]);
            theirs[weaker] = die(self.roll());
        }
        let outcome = match score(mine).cmp(&score(theirs)) {
            std::cmp::Ordering::Greater => {
                state::change(host, player.uuid(), |s| s.gold += bet * 2.0);
                player.play_sound(host, "minecraft:entity.experience_orb.pickup", SoundSource::Players, 0.5, 1.25);
                format!("Выигрыш: +{} з.", bet.round() as i64)
            }
            std::cmp::Ordering::Equal => {
                state::change(host, player.uuid(), |s| s.gold += bet);
                player.play_sound(host, "minecraft:block.wood.hit", SoundSource::Players, 0.5, 1.0);
                "Ничья — ставки вернулись".into()
            }
            std::cmp::Ordering::Less => {
                player.play_sound(host, "minecraft:block.wooden_button.click_off", SoundSource::Players, 0.6, 0.8);
                format!("Проигрыш: −{} з.", bet.round() as i64)
            }
        };
        self.publish_dice(host, player, npc, bets, bet, mine, theirs, 2, &outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_beat_higher_non_doubles() {
        assert!(score([1, 1]) > score([6, 5]));
        assert!(score([4, 4]) > score([3, 3]));
        assert!(score([5, 4]) > score([4, 4 - 1]));
        assert_eq!(score([2, 5]), score([5, 2]));
    }
}
