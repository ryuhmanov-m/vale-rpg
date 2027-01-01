//! Различия отдельных партий снаряжения. Штучные вещи и лежащие на
//! карте экземпляры сохраняют свойства, заданные автором.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Make {
    pub id: u8,
    pub name: &'static str,
    pub stat: &'static str,
    pub amount: f64,
    pub slot: &'static str,
}

impl Make {
    pub fn operation(self) -> &'static str {
        if self.stat == "movement_speed" { "add_multiplied_total" } else { "add_value" }
    }
}

/// Индекс 0 — обычный экземпляр. Индексы и смысл выпущенных вариантов
/// сохраняются, поскольку ими различают вещи при продаже.
pub fn variant(item: &str, id: u8) -> Option<Make> {
    let name = item.strip_prefix("common:")?;
    let (label, stat, amount, slot) = match name {
        "sword_short" | "sword_guard" | "sword_iron" | "dagger" | "axe_wood" | "mace_iron" => match id {
            1 => ("Удобный хват", "attack_speed", 0.1, "mainhand"),
            2 if name == "mace_iron" => ("Литое навершие", "attack_damage", 0.5, "mainhand"),
            2 => ("Тонкая заточка", "attack_damage", 0.5, "mainhand"),
            3 => ("Точный баланс", "attack_speed", 0.2, "mainhand"),
            _ => return None,
        },
        "bow_hunter" | "bow_long" => match id {
            1 => ("Лёгкое древко", "movement_speed", 0.02, "mainhand"),
            2 => ("Гибкие плечи", "movement_speed", 0.03, "mainhand"),
            3 => ("Облегчённый лук", "movement_speed", 0.04, "mainhand"),
            _ => return None,
        },
        _ => {
            let (line, piece) = name.split_once('_')?;
            if !matches!(line, "hunter" | "plate" | "guard") {
                return None;
            }
            let slot = match piece {
                "helmet" => "head",
                "chest" => "chest",
                "legs" => "legs",
                "boots" => "feet",
                _ => return None,
            };
            match id {
                1 => ("Крепкая подкладка", "armor", 0.5, slot),
                2 if piece == "boots" => ("Мягкая подошва", "movement_speed", 0.04, slot),
                2 => ("По мерке", "movement_speed", 0.02, slot),
                3 => ("Усиленная отделка", "armor", 1., slot),
                _ => return None,
            }
        }
    };
    Some(Make { id, name: label, stat, amount, slot })
}

pub fn finish(item: &str, draw: u64) -> Option<Make> {
    let index = match draw % 10 {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    variant(item, index)
}

/// Один мастер в один день показывает одну и ту же партию. Перезагрузка,
/// повторный разговор и количество в заказе не меняют обещанных свойств.
pub fn stock(merchant: &str, day: u64, item: &str) -> Option<Make> {
    let seed = merchant.bytes().chain(item.bytes()).fold(day, |n, b| n.wrapping_mul(31).wrapping_add(u64::from(b)));
    let draw = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 41;
    finish(item, draw)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stock_changes_between_masters_and_days_but_never_on_reopening() {
        let dagger = "common:dagger";
        assert_eq!(stock("smith", 8, dagger), stock("smith", 8, dagger));
        assert!((1..12).any(|d| stock("torm", d, dagger) != stock("holger", d, dagger)));
        let series: Vec<_> = (0..35).map(|d| stock("smith", d, dagger)).collect();
        for index in 0..=3 {
            assert!(series.contains(&variant(dagger, index)));
        }
        for item in ["common:map", "common:sword_warden", "common:dagger_silver", "common:work_legs", "other:dagger", "common:bread"] {
            assert!((0..10).all(|n| finish(item, n).is_none()));
        }
    }

    #[test]
    fn a_bonus_uses_the_equipped_piece_and_only_speed_is_a_fraction() {
        for (item, slot) in [("hunter_boots", "feet"), ("guard_legs", "legs"), ("plate_chest", "chest"), ("sword_iron", "mainhand")] {
            for id in 1..=3 {
                let v = variant(&format!("common:{item}"), id).unwrap();
                assert_eq!(v.slot, slot);
                assert!(v.amount > 0.);
                assert_eq!(v.operation() == "add_multiplied_total", v.stat == "movement_speed");
            }
        }
    }
}
