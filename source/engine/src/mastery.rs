//! Системная практика и мастерство (Готика × Морровинд × KCD):
//! навыки растут от живого дела (0 → 100+ без жёсткого потолка), тянут смежные ветки
//! и связанные характеристики, а учителя снимают пороги замедления (20 / 40 / 60 / 80).
use crate::data::{Library, Subject};
use crate::hero;
use crate::play::Engine;
use crate::state::{self, State};
use mod_api::serde_json::{Value, json};
use mod_api::*;
use saga_domain::character as dom;
use saga_protocol::locale::tr;

pub use saga_domain::character::{
    GainReport, SKILLS, bonus_text, find_skill as find, grade_name, is_merged_legacy_skill, legacy_skill_for, rank_label, weapon_style,
};

pub fn cap_of(s: &State, id: &str) -> u8 {
    dom::cap_of(&s.caps, id)
}

pub fn value_of(s: &State, id: &str) -> f64 {
    dom::practice_value(&s.practices, id)
}

pub fn level_f(s: &State, id: &str) -> f64 {
    dom::skill_level_f(&s.practices, id)
}

pub fn has_milestone(s: &State, id: &str, at: u32) -> bool {
    dom::has_milestone(&s.practices, id, at)
}

#[cfg(test)]
pub fn level_of(s: &State, id: &str) -> u32 {
    dom::skill_level(&s.practices, id)
}

#[cfg(test)]
pub fn weapon_damage_mult(s: &State, style: &str) -> f64 {
    dom::weapon_damage_mult(&s.practices, style)
}

#[cfg(test)]
pub fn weapon_speed_mult(s: &State, style: &str) -> f64 {
    dom::weapon_speed_mult(&s.practices, style)
}

pub fn unarmed_bonus(s: &State) -> f32 {
    dom::unarmed_bonus_for(level_f(s, "unarmed"))
}

#[cfg(test)]
pub fn block_riposte_mult(s: &State) -> f64 {
    dom::block_riposte_mult_for(level_f(s, "block"))
}

pub fn stealth_notice_mult(s: &State) -> f64 {
    dom::stealth_notice_mult_for(level_f(s, "stealth"))
}

pub fn stealth_backstab_mult(s: &State) -> f64 {
    dom::stealth_backstab_mult_for(level_f(s, "stealth"))
}

pub fn lockpick_bonus(s: &State) -> f64 {
    dom::lockpick_bonus_for(level_f(s, "lockpick"))
}

pub fn pickpocket_bonus(s: &State) -> f64 {
    dom::pickpocket_bonus_for(level_f(s, "pickpocket"))
}

pub fn alchemy_mult(s: &State) -> f64 {
    dom::alchemy_mult_for(level_f(s, "alchemy"))
}

/// Учёт навыков Торговли (включая вехи 25/50/75) и Речи в цене сделки.
pub fn trade_price_for(lib: &Library, s: &State, base: f64, player_buys: bool, item_id: &str) -> f64 {
    dom::trade_price_for(level_f(s, "barter"), hero::stat(lib, s, "speech"), base, player_buys, item_id)
}

/// Учёт навыков Торговли и Речи в цене сделки (покупка дешевле, продажа дороже).
#[allow(dead_code)]
pub fn trade_price(lib: &Library, s: &State, base: f64, player_buys: bool) -> f64 {
    trade_price_for(lib, s, base, player_buys, "")
}

/// Начисляет практику по навыку и всем его перекрёстным связям.
pub fn gain_in_state(s: &mut State, lib: &Library, id: &str, raw: f64) -> GainReport {
    dom::gain_practice(&mut s.practices, &s.caps, &mut s.stats, &lib.stats, id, raw)
}

/// Когда герой учится у учителя, снимаются пороги замедления (20 → 40 → 60 → 80) для профильных навыков.
pub fn unlock_from_lesson(s: &mut State, subject: &Subject, new_val: f64) {
    dom::unlock_from_lesson(&mut s.practices, &mut s.caps, subject, new_val)
}

/// Готовит строки практических навыков для окна героя (`ui/src/hero.rs`).
pub fn sheet_rows(lib: &Library, s: &State) -> Vec<Value> {
    SKILLS
        .iter()
        .map(|def| {
            let val = value_of(s, def.id);
            let lvl = val.floor() as u32;
            let progress = (val.fract() * 100.0).round() / 100.0;
            let cap = cap_of(s, def.id);
            let slowed = lvl >= u32::from(cap);
            let stat_name = lib.stats.get(def.stat).map_or(def.stat, |x| x.name.as_str());
            let mut links: Vec<String> = def
                .cross
                .iter()
                .filter_map(|&(other, share)| Some(format!("{} ({}%)", find(other)?.name(), (share * 100.0).round() as i64)))
                .collect();
            links.push(format!("{} → {stat_name} +1", tr("каждые 5 ур.", "every 5 levels")));
            let milestones: Vec<Value> =
                def.milestones.iter().map(|m| json!({ "at": m.at, "text": m.text(), "unlocked": lvl >= m.at })).collect();
            let mut row = json!({
                "id": def.id,
                "name": def.name(),
                "about": def.about(),
                "value": lvl,
                "base": lvl,
                "progress": progress,
                "cap": cap,
                "slowed": slowed,
                "rank": rank_label(cap),
                "effect": bonus_text(def.id, f64::from(lvl)),
                "links": links.join(" · "),
                "teacher": def.teacher_hint(),
                "milestones": milestones,
            });
            if let Some(&legacy_id) = legacy_skill_for(def.id).iter().find(|&&k| lib.stats.contains_key(k)) {
                let g = hero::stat(lib, s, legacy_id).round().max(0.0) as u32;
                row["grade"] = json!(g);
                row["grade_name"] = json!(grade_name(g));
            }
            row
        })
        .collect()
}

impl Engine {
    /// Засчитывает живую практику игроку и при новом уровне мягко сообщает на экране.
    pub fn practice(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, raw: f64) {
        if raw <= 0.0 || !self.plain_for(host, player) {
            return;
        }
        let lib = self.lib();
        let report = state::change(host, player.uuid(), |s| gain_in_state(s, &lib, id, raw));
        if !report.leveled.is_empty() || report.stat_up.is_some() {
            if let Some(&(name, lvl)) = report.leveled.first() {
                let extra = match &report.stat_up {
                    Some((st, v)) => format!("{st} → {v}"),
                    None => String::new(),
                };
                self.live(player.uuid(), |l| l.skill_up = Some((name.to_string(), lvl, extra, 70)));
                player.play_sound(host, "common:ui.skill_up", SoundSource::Players, 0.45, 1.0);
            }
            self.temper(host, player);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Stat;

    fn test_lib() -> Library {
        let mut lib = Library::default();
        for (id, name) in [
            ("strength", "Сила"),
            ("agility", "Ловкость"),
            ("endurance", "Выносливость"),
            ("intellect", "Разум"),
            ("perception", "Зоркость"),
            ("speech", "Речь"),
        ] {
            lib.stats.insert(
                id.into(),
                Stat {
                    name: name.into(),
                    about: String::new(),
                    skill: false,
                    start: 5.0,
                    max: 100.0,
                    attributes: Default::default(),
                    mana: 0.0,
                    health: 0.0,
                    arrow: 0.0,
                },
            );
        }
        lib
    }

    #[test]
    fn english_hero_sheet_keeps_skill_ids_and_translates_every_detail() {
        let mut lib = test_lib();
        for (id, name) in [
            ("strength", "Strength"),
            ("agility", "Dexterity"),
            ("endurance", "Endurance"),
            ("intellect", "Intellect"),
            ("perception", "Perception"),
            ("speech", "Speech"),
        ] {
            lib.stats.get_mut(id).unwrap().name = name.into();
        }
        let s = State::default();
        let ru = sheet_rows(&lib, &s);
        saga_protocol::locale::set_russian(false);
        let en = sheet_rows(&lib, &s);
        saga_protocol::locale::set_russian(true);
        assert_eq!(en.len(), SKILLS.len());
        for (old, new) in ru.iter().zip(&en) {
            for key in ["id", "value", "base", "cap", "progress", "slowed"] {
                assert_eq!(old[key], new[key]);
            }
            assert_ne!(old["name"], new["name"]);
            assert!(!new.to_string().chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c)), "{new}");
        }
    }

    #[test]
    fn dual_wielding_cross_trains_onehand_and_raises_agility_every_five_levels() {
        let lib = test_lib();
        let mut s = State::default();
        for _ in 0..80 {
            gain_in_state(&mut s, &lib, "dual", 0.14);
        }
        assert!(level_of(&s, "dual") >= 5, "dual={}", value_of(&s, "dual"));
        assert!(value_of(&s, "onehand") > 2.0, "onehand={}", value_of(&s, "onehand"));
        assert!(hero::stat(&lib, &s, "agility") >= 6.0);
    }

    #[test]
    fn teacher_cap_slows_practice_threefold_until_unlocked() {
        let lib = test_lib();
        let mut capped = State::default();
        capped.practices.insert("onehand".into(), 20.0);
        let mut taught = capped.clone();
        unlock_from_lesson(&mut taught, &Subject::Stat("sword".into()), 1.0);
        let before_t = value_of(&taught, "onehand");
        gain_in_state(&mut capped, &lib, "onehand", 1.0);
        gain_in_state(&mut taught, &lib, "onehand", 1.0);
        let d_capped = value_of(&capped, "onehand") - 20.0;
        let d_taught = value_of(&taught, "onehand") - before_t;
        assert!(d_taught > d_capped * 2.5, "capped={d_capped}, taught={d_taught}");
    }

    #[test]
    fn practice_grows_past_hundred_without_hard_wall() {
        let lib = test_lib();
        let mut s = State::default();
        s.practices.insert("onehand".into(), 100.0);
        s.caps.insert("onehand".into(), 80);
        gain_in_state(&mut s, &lib, "onehand", 2.0);
        assert!(value_of(&s, "onehand") > 100.0);
    }

    #[test]
    fn milestones_25_50_75_unlock_and_merge_legacy_grades() {
        let mut lib = test_lib();
        lib.stats.insert(
            "sword".into(),
            Stat {
                name: "Меч".into(),
                about: String::new(),
                skill: true,
                start: 0.0,
                max: 3.0,
                attributes: Default::default(),
                mana: 0.0,
                health: 0.0,
                arrow: 0.0,
            },
        );
        let mut s = State::default();
        s.stats.insert("sword".into(), 2.0);
        s.practices.insert("onehand".into(), 24.9);
        assert!(!has_milestone(&s, "onehand", 25));
        let dmg_24 = weapon_damage_mult(&s, "onehand");
        s.practices.insert("onehand".into(), 25.0);
        assert!(has_milestone(&s, "onehand", 25));
        assert!(!has_milestone(&s, "onehand", 50));
        assert!(weapon_damage_mult(&s, "onehand") > dmg_24 + 0.05);

        s.practices.insert("block".into(), 25.0);
        assert!(block_riposte_mult(&s) > 1.5);

        s.practices.insert("stealth".into(), 50.0);
        assert!(stealth_backstab_mult(&s) >= 1.55);

        s.practices.insert("barter".into(), 25.0);
        assert!(trade_price_for(&lib, &s, 100.0, false, "common:wolf_pelt") > trade_price_for(&lib, &s, 100.0, false, "minecraft:bread"));

        let rows = sheet_rows(&lib, &s);
        let one = rows.iter().find(|r| r["id"] == "onehand").unwrap();
        assert_eq!(one["grade"], 2);
        assert_eq!(one["grade_name"], "Умелец");
        let ms = one["milestones"].as_array().unwrap();
        assert_eq!(ms.len(), 3);
        assert_eq!((&ms[0]["at"], &ms[0]["unlocked"]), (&json!(25), &json!(true)));
        assert_eq!((&ms[1]["at"], &ms[1]["unlocked"]), (&json!(50), &json!(false)));
        assert_eq!((&ms[2]["at"], &ms[2]["unlocked"]), (&json!(75), &json!(false)));
    }

    #[test]
    fn combat_progression_starts_heavy_and_grows_smoothly_to_mastery() {
        let mut s = State::default();
        // Новичок на 0 ур.: заметно слабее и медленнее; Ржавый меч (база 4.75) сильным ударом (1.8×) не убивает свинью (10 HP).
        let d0 = weapon_damage_mult(&s, "onehand");
        let sp0 = weapon_speed_mult(&s, "onehand");
        assert!((d0 - 0.66).abs() < 1e-6, "d0={d0}");
        assert!((sp0 - 0.72).abs() < 1e-6, "sp0={sp0}");
        assert!(4.75 * d0 * 1.8 < 10.0, "heavy hit must not one-shot a 10 HP pig");
        assert!(4.75 * d0 * 1.8 * 1.4 < 10.0, "even heavy backstab must not one-shot a 10 HP pig");

        // Безоружный стиль не получает штрафа атрибутов (инвариант smoke.py).
        assert_eq!(weapon_damage_mult(&s, "unarmed"), 1.0);
        assert_eq!(weapon_speed_mult(&s, "unarmed"), 1.0);

        // Строгий плавный рост на каждом шаге от 0 до 100 для всех боевых стилей оружия.
        for style in ["onehand", "twohand", "dual", "polearm"] {
            let mut prev_d = 0.0;
            let mut prev_s = 0.0;
            for lvl in 0..=100 {
                s.practices.insert(style.into(), f64::from(lvl));
                let d = weapon_damage_mult(&s, style);
                let sp = weapon_speed_mult(&s, style);
                assert!(d > prev_d, "{style} dmg did not grow at {lvl}: {prev_d} -> {d}");
                assert!(sp > prev_s, "{style} spd did not grow at {lvl}: {prev_s} -> {sp}");
                prev_d = d;
                prev_s = sp;
            }
            // Около 36-40 ур. выходим на базовую единицу, к 100 ур. заметно выше 1.0.
            s.practices.insert(style.into(), 36.0);
            assert!(weapon_damage_mult(&s, style) >= 0.99);
            s.practices.insert(style.into(), 40.0);
            assert!((weapon_speed_mult(&s, style) - 1.0).abs() < 1e-6);
            s.practices.insert(style.into(), 100.0);
            assert!(weapon_damage_mult(&s, style) >= 1.50);
            assert!((weapon_speed_mult(&s, style) - 1.15).abs() < 1e-6);
        }

        // Текст бонуса в окне героя честно показывает и урон, и скорость.
        let txt0 = bonus_text("onehand", 0.0);
        assert!(txt0.contains("66%") && txt0.contains("72%"), "txt0={txt0}");
    }
}
