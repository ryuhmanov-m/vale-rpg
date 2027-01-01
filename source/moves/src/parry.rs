//! Время защиты задаёт сервер. Повтор пакета и удержание клавиши не поднимают руку заново.
use crate::fight::RULES;

#[derive(Default)]
pub struct Window {
    pub held: bool,
    down: Option<u64>,
    until: Option<u64>,
}

impl Window {
    pub fn button(&mut self, now: u64, on: bool, free: bool, tier: Option<usize>, latency_ms: i32) -> bool {
        if self.held == on {
            return false;
        }
        self.held = on;
        self.until = None;
        if !on {
            self.down = Some(now);
        } else if free
            && self.down.is_none_or(|t| now.saturating_sub(t) >= RULES.rearm)
            && let Some(n) = tier.and_then(|i| RULES.parry.get(i))
        {
            // Половина подтверждённого сервером RTT, только полные такты. Прошлый урон не отменяем.
            let grace = (latency_ms.max(0) as u64 / 100).min(RULES.slack);
            self.until = Some(now.saturating_add(n + grace));
        }
        true
    }

    pub fn active(&self, now: u64) -> bool {
        self.until.is_some_and(|end| now < end)
    }
    pub fn close(&mut self) {
        self.until = None;
    }
}

pub fn large(kind: &str, height: f64) -> bool {
    kind.contains("bear") || kind.contains("troll") || height > 2.5
}

pub fn eligible(item: &str, shield: bool) -> bool {
    shield || RULES.class(item).is_some_and(|i| RULES.classes[i].name != "fist")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fresh_press_can_parry() {
        for (tier, n) in [4, 5, 6, 7].into_iter().enumerate() {
            for ping in [-1, 0, 99, 100, 199, 200, 600] {
                let mut w = Window::default();
                w.button(11, true, true, Some(tier), ping);
                for i in 0..=12 {
                    assert!(!w.button(11 + i, true, true, Some(tier), ping));
                    assert_eq!(w.active(11 + i), i < n + (ping.clamp(0, 200) / 100) as u64);
                }
            }
        }
        for delay in 0..=12 {
            for free in [false, true] {
                let mut w = Window::default();
                w.button(20, true, true, Some(0), 0);
                w.button(22, false, true, None, 0);
                assert!(!w.active(22));
                w.button(22 + delay, true, free, Some(3), 400);
                w.button(23 + delay, true, true, Some(3), 400);
                assert_eq!(w.active(23 + delay), free && delay >= 10);
            }
        }
    }

    #[test]
    fn weapons_and_size() {
        for id in ["sword_guard", "axe_wood", "staff_fire", "dagger"] {
            assert!(eligible(&format!("common:{id}"), false));
        }
        for id in ["", "common:bow_hunter", "minecraft:bow", "minecraft:bread"] {
            assert!(!eligible(id, false));
            assert!(eligible(id, true));
        }
        for name in ["common:forest_bear", "common:swamp_troll"] {
            assert!(large(name, 1.55));
        }
        assert!(!large("common:grey_rat", 0.4) && !large("common:bandit", 1.82));
    }
}
