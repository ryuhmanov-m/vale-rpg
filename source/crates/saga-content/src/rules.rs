//! Числа маны и мастерства. Только расчёты, без обращений к игре.
use crate::is_valid_resource_id;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub major_fine: f64,
    /// Тег вещей, которые занимают обе руки, без начального #.
    pub two_handed: String,
    /// Насколько чары могут быть выше мастерства, чтобы ещё был шанс.
    pub reach: f64,
    /// Насколько мастерство должно обогнать чары, чтобы они перестали учить.
    pub lesson_span: f64,
    pub practice: f64,
    pub practice_cap: f64,
    pub learn_rate: f64,
    pub mastery_max: f64,
    pub mana_max: f64,
    pub mana_per_minute: f64,
    /// Сколько маны остаётся не меньше после смерти.
    pub mana_after_death: f64,
    /// Доля цены, которую съедает сорвавшееся заклинание.
    pub fail_cost: f64,
    /// Пороги долга: обморок и смерть. Любой долг больше нуля — кровь из носа.
    pub faint_at: f64,
    pub death_at: f64,
    /// Помощь врождённого дара: насколько чары проще и во сколько раз быстрее учёба.
    pub gift_ease: f64,
    pub gift_lesson: f64,
    /// Пауза между чарами, секунды.
    pub pause: f64,
    /// Очки обучения и здоровье за уровень; до уровня n+1 нужно `xp_base * (n + 1)`.
    pub points_per_level: f64,
    pub health_per_level: f64,
    pub xp_base: f64,
    /// Слабость после смерти: доля и срок в сутках.
    pub wound: f64,
    pub wound_days: f64,
    /// Скорость бега, секунды испуга, путь до укрытия, дальность для свидетеля и замаха.
    pub fear_speed: f64,
    pub fear_seconds: f64,
    pub fear_distance: f64,
    pub fear_witness: f64,
    pub fear_threat: f64,
    /// Через сколько игровых суток краденая вещь «остывает».
    pub stolen_days: f64,
    /// Чем вскрывают замки.
    pub lockpick_item: String,
}

/// Игровые сутки в тиках.
pub const DAY: f64 = saga_ids::TICKS_PER_DAY;

impl Default for Rules {
    fn default() -> Self {
        Rules {
            major_fine: 60.,
            two_handed: String::new(),
            reach: 1.5,
            lesson_span: 1.5,
            practice: 0.0,
            practice_cap: 0.9,
            learn_rate: 0.06,
            mastery_max: 5.0,
            mana_max: 100.0,
            mana_per_minute: 5.0,
            mana_after_death: 30.0,
            fail_cost: 0.5,
            faint_at: 20.0,
            death_at: 60.0,
            gift_ease: 0.25,
            gift_lesson: 1.5,
            pause: 0.5,
            points_per_level: 10.0,
            health_per_level: 2.0,
            xp_base: 100.0,
            wound: 0.5,
            wound_days: 2.0,
            fear_speed: 0.85,
            fear_seconds: 60.0,
            fear_distance: 16.0,
            fear_witness: 10.0,
            fear_threat: 3.5,
            stolen_days: 5.0,
            lockpick_item: "common:lockpick".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backlash {
    None,
    Bleed,
    Faint,
    Death,
}

impl Rules {
    /// Накладывает числа из файла; незнакомое имя — ошибка, чтобы опечатка не терялась молча.
    pub fn apply(&mut self, value: &Value) -> Result<(), String> {
        for (key, v) in value.as_object().ok_or("правила должны быть объектом")? {
            if key == "two_handed" {
                let tag = v.as_str().ok_or("two_handed — тег вещей")?;
                self.two_handed = if tag.is_empty() {
                    String::new()
                } else {
                    tag.strip_prefix('#').filter(|s| is_valid_resource_id(s)).ok_or("two_handed — тег вида #мод:имя")?.to_owned()
                };
                continue;
            }
            if key == "lockpick_item" {
                let item = v.as_str().ok_or("lockpick_item — имя вещи")?;
                if !item.is_empty() && !is_valid_resource_id(item) {
                    return Err("lockpick_item — имя вида мод:вещь".into());
                }
                self.lockpick_item = item.to_owned();
                continue;
            }
            let n = v.as_f64().ok_or_else(|| format!("«{key}» должно быть числом"))?;
            *match key.as_str() {
                "stolen_days" if n >= 0. => &mut self.stolen_days,
                "stolen_days" => return Err("stolen_days не может быть отрицательным".into()),
                "major_fine" if n > 0. => &mut self.major_fine,
                "reach" => &mut self.reach,
                "lesson_span" => &mut self.lesson_span,
                "practice" if (0.0..=1.0).contains(&n) => &mut self.practice,
                "practice_cap" if (0.0..1.0).contains(&n) => &mut self.practice_cap,
                "practice" | "practice_cap" => return Err("нужны 0 ≤ practice ≤ 1 и 0 ≤ practice_cap < 1".into()),
                "learn_rate" => &mut self.learn_rate,
                "mastery_max" => &mut self.mastery_max,
                "mana_max" => &mut self.mana_max,
                "mana_per_minute" => &mut self.mana_per_minute,
                "mana_after_death" => &mut self.mana_after_death,
                "fail_cost" => &mut self.fail_cost,
                "faint_at" => &mut self.faint_at,
                "death_at" => &mut self.death_at,
                "gift_ease" => &mut self.gift_ease,
                "gift_lesson" => &mut self.gift_lesson,
                "pause" => &mut self.pause,
                "points_per_level" => &mut self.points_per_level,
                "health_per_level" => &mut self.health_per_level,
                "xp_base" => &mut self.xp_base,
                "wound" => &mut self.wound,
                "wound_days" => &mut self.wound_days,
                "fear_speed" if (0.5..=1.5).contains(&n) => &mut self.fear_speed,
                "fear_speed" => return Err("fear_speed — от 0.5 до 1.5".into()),
                "fear_seconds" if (1.0..=600.0).contains(&n) => &mut self.fear_seconds,
                "fear_seconds" => return Err("fear_seconds — от 1.0 до 600.0".into()),
                "fear_distance" if (4.0..=40.0).contains(&n) => &mut self.fear_distance,
                "fear_distance" => return Err("fear_distance — от 4.0 до 40.0".into()),
                "fear_witness" if (0.0..=32.0).contains(&n) => &mut self.fear_witness,
                "fear_witness" => return Err("fear_witness — от 0.0 до 32.0".into()),
                "fear_threat" if (0.0..=6.0).contains(&n) => &mut self.fear_threat,
                "fear_threat" => return Err("fear_threat — от 0.0 до 6.0".into()),
                _ => return Err(format!("нет правила «{key}»")),
            } = n;
        }
        Ok(())
    }

    /// 0 — чары не даются, сколько ни вложи маны; 1 — выходят всегда.
    pub fn chance(&self, mastery: f64, difficulty: f64) -> f64 {
        let gap = difficulty - mastery;
        if gap <= 0.0 {
            1.0
        } else if gap >= self.reach {
            0.0
        } else {
            1.0 - gap / self.reach
        }
    }

    /// Привычные чары обходятся дешевле, но не дешевле 60% цены.
    pub fn cost(&self, base: f64, mastery: f64, difficulty: f64, factor: f64) -> f64 {
        let habit = (1.0 - 0.15 * (mastery - difficulty)).clamp(0.6, 1.0);
        (base * habit * factor).round().max(1.0)
    }

    /// Сколько мастерства даёт попытка. Неудача учит вдвое меньше.
    pub fn lesson(&self, mastery: f64, difficulty: f64, success: bool) -> f64 {
        if self.chance(mastery, difficulty) <= 0.0 {
            return 0.0;
        }
        let novelty = (1.0 - (mastery - difficulty) / self.lesson_span).clamp(0.0, 1.0);
        self.learn_rate * novelty * if success { 1.0 } else { 0.5 }
    }

    /// Округление нужно для условий вроде mastery.fire>=1.6.
    pub fn practiced(&self, now: f64) -> f64 {
        if self.practice <= 0. || !now.is_finite() {
            return now;
        }
        let ceiling = (now.floor() + self.practice_cap).min((now.floor() + 1.).next_down()).min(self.mastery_max);
        (((now + self.practice) * 1e9).round() / 1e9).min(ceiling).max(now)
    }

    /// Опыт, которого надо набрать на этом уровне, чтобы вырасти.
    pub fn xp_next(&self, level: u32) -> f64 {
        (self.xp_base * f64::from(level + 1)).max(1.0)
    }

    /// Новый уровень и остаток опыта.
    pub fn grow(&self, mut level: u32, mut xp: f64) -> (u32, f64) {
        while xp >= self.xp_next(level) && level < 1000 {
            xp -= self.xp_next(level);
            level += 1;
        }
        (level, xp)
    }

    /// Слабость через `passed` тиков после смерти: убывает по прямой до нуля.
    pub fn wound_after(&self, passed: f64) -> f64 {
        let left = 1.0 - passed / (self.wound_days * DAY).max(1.0);
        self.wound.clamp(0.0, 1.0) * left.clamp(0.0, 1.0)
    }

    pub fn backlash(&self, strain: f64) -> Backlash {
        if strain <= 0.0 {
            Backlash::None
        } else if strain < self.faint_at {
            Backlash::Bleed
        } else if strain < self.death_at {
            Backlash::Faint
        } else {
            Backlash::Death
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mastery_decides_not_mana() {
        let r = Rules::default();
        assert_eq!(r.chance(0.0, 1.5), 0.0);
        assert_eq!(r.chance(1.0, 1.0), 1.0);
        assert!(r.chance(0.0, 1.0) > 0.3 && r.chance(0.0, 1.0) < 0.4);
    }

    #[test]
    fn habit_makes_cheaper_with_a_floor() {
        let r = Rules::default();
        assert_eq!(r.cost(20.0, 1.0, 1.0, 1.0), 20.0);
        assert_eq!(r.cost(20.0, 5.0, 1.0, 1.0), 12.0);
        assert_eq!(r.cost(20.0, 0.0, 1.0, 1.0), 20.0);
    }

    #[test]
    fn easy_spells_stop_teaching() {
        let r = Rules::default();
        assert_eq!(r.lesson(2.5, 1.0, true), 0.0);
        assert_eq!(r.lesson(0.0, 1.5, false), 0.0);
        assert_eq!(r.lesson(1.0, 1.0, false), 0.03);
    }

    #[test]
    fn practice_stays_in_the_grade() {
        let mut r = Rules { practice: 0.05, ..Default::default() };
        assert_eq!((0..12).fold(1., |x, _| r.practiced(x)), 1.6);
        assert_eq!(r.practiced(1.89), 1.9);
        assert_eq!(r.practiced(1.95), 1.95);
        r.practice_cap = 1.0_f64.next_down();
        assert!(r.practiced(3.99) < 4.);
        assert_eq!(r.practiced(5.), 5.);
    }

    #[test]
    fn practice_can_be_switched_off() {
        let r = Rules { learn_rate: 0.0, ..Rules::default() };
        assert_eq!(r.lesson(0.0, 1.0, true), 0.0);
    }

    #[test]
    fn debt_grows_from_blood_to_death() {
        let r = Rules::default();
        assert_eq!(r.backlash(0.0), Backlash::None);
        assert_eq!(r.backlash(1.0), Backlash::Bleed);
        assert_eq!(r.backlash(20.0), Backlash::Faint);
        assert_eq!(r.backlash(60.0), Backlash::Death);
    }

    #[test]
    fn levels_cost_more_and_keep_the_rest() {
        let r = Rules::default();
        assert_eq!(r.grow(0, 99.0), (0, 99.0));
        assert_eq!(r.grow(0, 100.0), (1, 0.0));
        // 100 до первого, 200 до второго, 50 в остатке.
        assert_eq!(r.grow(0, 350.0), (2, 50.0));
    }

    #[test]
    fn weakness_leaves_in_two_days() {
        let r = Rules::default();
        assert_eq!(r.wound_after(0.0), 0.5);
        assert_eq!(r.wound_after(DAY), 0.25);
        assert_eq!(r.wound_after(2.0 * DAY), 0.0);
        assert_eq!(r.wound_after(9.0 * DAY), 0.0);
    }

    #[test]
    fn weapons_use_an_optional_item_tag() {
        let mut r = Rules::default();
        assert!(r.two_handed.is_empty());
        assert!(r.apply(&serde_json::json!({"two_handed":"common:axe"})).is_err());
        r.apply(&serde_json::json!({"two_handed":"#common:two_handed"})).unwrap();
        assert_eq!(r.two_handed, "common:two_handed");
    }

    #[test]
    fn a_typo_in_rules_is_an_error() {
        let mut r = Rules::default();
        assert!(r.apply(&serde_json::json!({"mana_max": 50})).is_ok());
        assert_eq!(r.mana_max, 50.0);
        assert!(r.apply(&serde_json::json!({"mana_mux": 50})).is_err());
    }
}
