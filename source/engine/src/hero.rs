//! Герой: опыт и уровни, статы, слабость после смерти, поручения, области.
use crate::cond::Cond;
use crate::data::*;
use crate::play::{Engine, colored, distance};
use crate::state::{self, DoneMeta, Progress, State};
use mod_api::serde_json::{Value, json};
use mod_api::*;
use saga_domain::character as dom;
use std::collections::BTreeMap;

const GREY: &str = "#c0c0c0";
const GOLD: &str = "#e8c872";

/// Что уже наложено на тело, чтобы не трогать атрибуты без нужды.
pub use saga_domain::character::{
    BodyModifiers as Body, clean_number as clean, day_index, hour, is_fair_day, sleep_health_after, when_label,
};

/// Выученное значение, без слабости.
pub fn stat(lib: &Library, s: &State, name: &str) -> f64 {
    dom::stat_value(&lib.stats, &s.stats, name)
}

/// Единицы «Разума» сверх базового значения 5.
pub fn intellect_above_base(lib: &Library, s: &State) -> f64 {
    dom::intellect_above_base(&lib.stats, &s.stats)
}

/// Ускорение естественной регенерации маны от «Разума»: +4% за единицу сверх 5, до +120%.
pub fn intellect_mana_regen_mult(lib: &Library, s: &State) -> f64 {
    dom::intellect_mana_regen_mult(&lib.stats, &s.stats)
}

/// Усиление урона и силы чар от «Разума»: +1.5% за единицу сверх 5.
#[cfg(test)]
pub fn intellect_spell_power_mult(lib: &Library, s: &State) -> f64 {
    dom::intellect_spell_power_mult(&lib.stats, &s.stats)
}

/// Усиление зелий, бинтов и длительности/зарядов масел от «Разума»: +1.5% за единицу сверх 5.
pub fn intellect_alchemy_mult(lib: &Library, s: &State) -> f64 {
    dom::intellect_alchemy_mult(&lib.stats, &s.stats)
}

pub fn mana_max(lib: &Library, s: &State, wound: f64) -> f64 {
    dom::mana_max(&lib.stats, &lib.rules, &s.stats, &s.practices, s.mana_bonus, wound)
}

#[cfg(test)]
fn body(lib: &Library, s: &State, wound: f64) -> Body {
    dom::compute_base_body(&lib.stats, &lib.rules, s.level, &s.stats, wound)
}

/// Во сколько раз сильнее стрелы героя.
pub fn arrow(lib: &Library, s: &State, wound: f64) -> f64 {
    dom::arrow_mult(&lib.stats, &s.stats, &s.practices, wound)
}

/// Раненый прихрамывает только пока у него мало здоровья относительно
/// нынешнего максимума. Темп возвращается с лечением, не заменяя прочие эффекты.
pub(crate) fn adjust_pace(host: &mut dyn ServerHost, body: LivingRef, old: u8, active: bool) -> u8 {
    let next = if active { body.health(host).zip(body.max_health(host)).map_or(0, |(hp, max)| dom::injury_slowdown(hp, max)) } else { 0 };
    if next == old {
        return old;
    }
    let Ok(id) = Identifier::parse("saga:limp") else { return old };
    let speed = "minecraft:movement_speed";
    if next == 0 {
        body.remove_attribute_modifier(host, speed, &id);
    } else {
        let m = AttributeModifier::new(id, -f64::from(next) / 100., AttributeOperation::AddMultipliedTotal);
        if !body.replace_attribute_modifier(host, speed, m, ModifierLifetime::Transient) {
            return old;
        }
    }
    next
}

impl Engine {
    /// Время мира в тиках от первого дня.
    pub fn clock(&self, host: &dyn ServerHost, player: PlayerRef) -> f64 {
        host.level("minecraft:overworld").and_then(|l| l.day_time(host)).or_else(|| player.level(host)?.day_time(host)).unwrap_or(0) as f64
    }

    pub fn wound(&self, host: &dyn ServerHost, player: PlayerRef, s: &State) -> f64 {
        let Some(at) = s.wounded_at else { return 0.0 };
        self.lib().rules.wound_after(self.clock(host, player) - at)
    }

    /// Накладывает статы и слабость на тело, если что-то изменилось.
    pub fn temper(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        let s = state::load(host, player.uuid());
        let wound = self.wound(host, player, &s);
        if s.wounded_at.is_some() && wound <= 0.0 {
            crate::sound::recover(host, player, &s);
            let _ = player.action_bar(host, colored(lib.text("cured"), GOLD));
        }
        let main_stack = host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Main));
        let main_id = main_stack.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
        let off_stack = host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Off));
        let off_id = off_stack.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
        let hunter_full = self.worn_set(host, player, "common:hunter_") >= 4;
        let bow_mult = dom::bow_damage_gear_mult(&main_id, hunter_full);
        let bow = (player.entity().id(), arrow(&lib, &s, wound) * bow_mult);
        self.live(player.uuid(), |l| l.arrow = bow);

        let light_clothes_armor = crate::pack::clothes(host, player.uuid())
            .iter()
            .filter(|id| matches!(id.as_str(), "common:work_chest" | "common:robe_chest" | "common:robe_legs"))
            .count();
        let wears_cloak_mire = self.wears_item(host, player, "common:cloak_mire");
        let heavy_set_pieces = self.worn_set(host, player, "common:guard_") + self.worn_set(host, player, "common:plate_");
        let has_ring_ironhand = self.count_item(host, player, "common:ring_ironhand") > 0;
        let main_balance = main_stack.as_ref().map(|st| crate::gear::temper_info(host, st).balance).unwrap_or_default();
        let off_hand_is_melee = off_stack.is_some() && crate::gear::is_melee_weapon(&off_id);
        let off_balance = if off_hand_is_melee {
            off_stack.as_ref().map(|st| crate::gear::temper_info(host, st).balance).unwrap_or_default()
        } else {
            String::new()
        };
        let now = self.now();
        let wind_edge = self.live(player.uuid(), |l| l.wind_edge_until > now);
        let equip = dom::BodyEquipment {
            light_clothes_armor,
            wears_cloak_mire,
            heavy_set_pieces,
            hunter_full,
            has_ring_ironhand,
            main_hand_id: &main_id,
            main_balance: &main_balance,
            off_hand_id: &off_id,
            off_hand_is_melee,
            off_balance: &off_balance,
            wind_edge,
        };
        let new = dom::compute_body_modifiers(
            &lib.stats,
            &lib.rules,
            s.level,
            &s.stats,
            &s.practices,
            wound,
            &equip,
            &saga_domain::magic::InnatePolicy::empty(),
        );
        let old = self.live(player.uuid(), |l| l.body.clone());
        if old.as_ref() == Some(&new) {
            return;
        }
        let Some(me) = host.living(player.entity()) else { return };
        let (Ok(growth), Ok(weak)) = (Identifier::parse("saga:growth"), Identifier::parse("saga:wound")) else { return };
        for (name, n) in &new.attributes {
            if old.as_ref().and_then(|o| o.attributes.get(name)) != Some(n) {
                let m = AttributeModifier::new(growth.clone(), *n, AttributeOperation::AddValue);
                me.replace_attribute_modifier(host, name, m, ModifierLifetime::Permanent);
            }
        }
        if old.as_ref().map(|o| o.wound) != Some(new.wound) {
            let m = AttributeModifier::new(weak, f64::from(-new.wound) / 100.0, AttributeOperation::AddMultipliedTotal);
            me.replace_attribute_modifier(host, "minecraft:max_health", m, ModifierLifetime::Permanent);
        }
        if old.as_ref().map(|o| o.skill_damage) != Some(new.skill_damage)
            && let Ok(skill_dmg_id) = Identifier::parse("saga:skill_damage")
        {
            if new.skill_damage != 0 {
                let m = AttributeModifier::new(skill_dmg_id, f64::from(new.skill_damage) / 1000.0, AttributeOperation::AddMultipliedTotal);
                me.replace_attribute_modifier(host, "minecraft:attack_damage", m, ModifierLifetime::Transient);
            } else {
                me.remove_attribute_modifier(host, "minecraft:attack_damage", &skill_dmg_id);
            }
        }
        if old.as_ref().map(|o| o.skill_speed) != Some(new.skill_speed)
            && let Ok(skill_spd_id) = Identifier::parse("saga:skill_speed")
        {
            if new.skill_speed != 0 {
                let m = AttributeModifier::new(skill_spd_id, f64::from(new.skill_speed) / 1000.0, AttributeOperation::AddMultipliedTotal);
                me.replace_attribute_modifier(host, "minecraft:attack_speed", m, ModifierLifetime::Transient);
            } else {
                me.remove_attribute_modifier(host, "minecraft:attack_speed", &skill_spd_id);
            }
        }
        if old.as_ref().map(|o| o.wind_edge) != Some(new.wind_edge)
            && let Ok(wind_id) = Identifier::parse("saga:wind_edge")
        {
            if new.wind_edge {
                let m = AttributeModifier::new(wind_id, 0.20, AttributeOperation::AddMultipliedTotal);
                me.replace_attribute_modifier(host, "minecraft:attack_speed", m, ModifierLifetime::Transient);
            } else {
                me.remove_attribute_modifier(host, "minecraft:attack_speed", &wind_id);
            }
        }
        if let (Some(h), Some(max)) = (me.health(host), me.max_health(host))
            && h > max
        {
            me.set_health(host, max);
        }
        self.live(player.uuid(), |l| l.body = Some(new));
    }

    pub fn arrow_of(&self, entity: u32) -> f64 {
        self.live.lock().unwrap().values().find(|l| l.arrow.0 == entity).map_or(1.0, |l| l.arrow.1)
    }

    pub fn player_by_entity(&self, entity: u32) -> Option<u128> {
        self.live.lock().unwrap().iter().find(|(_, l)| l.arrow.0 == entity).map(|(&id, _)| id)
    }

    pub fn gain_xp(&self, host: &mut dyn ServerHost, player: PlayerRef, n: f64) {
        let lib = self.lib();
        let (level, up) = state::change(host, player.uuid(), |s| {
            let (level, xp, up, added_points) = dom::apply_xp_gain(&lib.rules, s.level, s.xp, n);
            (s.level, s.xp) = (level, xp);
            s.points += added_points;
            (level, up)
        });
        self.level_up(host, player, level, up);
    }

    pub fn level_up(&self, host: &mut dyn ServerHost, player: PlayerRef, level: u32, up: u32) {
        let lib = self.lib();
        if up > 0 {
            let title = lib.text("level_up").replace("{}", &level.to_string());
            let points = lib.text("points_up").replace("{}", &clean(f64::from(up) * lib.rules.points_per_level));
            if self.has_ui(host) {
                self.live(player.uuid(), |l| l.promotion = Some(([title, points], 60)));
            } else {
                let _ = player.tell(host, colored(&format!("{title}   {points}"), GOLD));
            }
            player.play_sound(host, "common:ui.level_up", SoundSource::Players, 0.65, 1.0);
            self.temper(host, player);
        }
    }

    pub fn heal_body(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        self.temper(host, player);
        if let Some(me) = host.living(player.entity())
            && let Some(max) = me.max_health(host)
        {
            me.set_health(host, max);
        }
        player.entity().clear_fire(host);
    }

    /// Сон восстанавливает ровно +50% от максимума здоровья (не выше max_health).
    pub fn heal_sleep(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        self.temper(host, player);
        if let Some(me) = host.living(player.entity())
            && let (Some(cur), Some(max)) = (me.health(host), me.max_health(host))
        {
            me.set_health(host, sleep_health_after(cur, max));
        }
        player.entity().clear_fire(host);
    }

    // ---------- Смерть ----------

    /// Где очнуться: у лечебницы, где записан герой, иначе у первой из истории.
    pub fn bed(&self, host: &mut dyn ServerHost, player: u128) -> Option<[f64; 4]> {
        let lib = self.lib();
        let s = state::load(host, player);
        let h = lib.hospitals.get(&s.hospital).or_else(|| lib.hospitals.get(&lib.story.as_ref()?.hospital))?;
        lib.at(&h.at)
    }

    pub fn wake(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        if lib.story.is_none() || lib.rules.wound <= 0.0 {
            return;
        }
        let now = self.clock(host, player);
        state::change(host, player.uuid(), |s| s.wounded_at = Some(now));
        self.temper(host, player);
        if let Some(me) = host.living(player.entity())
            && let Some(max) = me.max_health(host)
        {
            me.set_health(host, max);
        }
        let _ = player.tell(host, colored(lib.text("wound"), GREY));
    }

    // ---------- Поручения ----------

    pub fn quests(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        // Предыдущая награда может изменить условия следующего поручения.
        // Новые поручения начинаем проверять только на следующем такте.
        let mut s = state::load(host, player.uuid());
        let pending = s.quests.clone();
        for (id, p) in &pending {
            if s.quests.get(id) != Some(p) || s.done.contains(id) {
                continue;
            }
            let Some(q) = lib.quests.get(id) else { continue };
            let Some(step) = q.steps.get(p.step) else { continue };
            if !step.conds.iter().all(|c| c.test(since(p, &c.name, self.value(host, player, &s, &c.name)))) {
                continue;
            }
            let last = p.step + 1 >= q.steps.len();
            let clock = self.clock(host, player);
            let when = when_label(clock);
            let updated = clock.max(0.0).round() as u64;
            if last {
                let fill_ctx = self.story_ctx(host, player);
                let result = quest_result(step, |text| self.fill(host, &fill_ctx, text));
                s.quests.remove(id);
                s.done.insert(id.clone());
                s.done_meta.insert(id.clone(), DoneMeta { when, updated, result });
                if s.tracked == *id {
                    s.tracked = active(&lib, &s).unwrap_or_default().into();
                }
            } else {
                s.quests.insert(id.clone(), Progress { step: p.step + 1, kills: s.kills.clone(), when, updated, result: String::new() });
                // Прогресс соседнего дела не должен убирать выбранную в журнале цель.
                if !keeps_focus(&lib, &s) {
                    s.tracked = id.clone();
                }
            }
            let ctx = self.story_ctx(host, player);
            let done = self.batch(host, &ctx, &step.steps, Some(s));
            s = state::load(host, player.uuid());
            if !done {
                continue;
            }
            let line = if last {
                lib.text("quest_done").replace("{}", &q.title)
            } else {
                let Some(progress) = s.quests.get(id) else { continue };
                let goal = objective(&q.steps[p.step + 1], progress, |name| self.value(host, player, &s, name));
                lib.text("quest_step").replace("{}", goal)
            };
            let _ = player.tell(host, colored(&line, GOLD));
            crate::sound::quest(host, player, last);
        }
    }

    /// Название поручения и цель, которые видны на экране.
    pub fn aim(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State) -> (String, String) {
        let lib = self.lib();
        let (quest, goal) = aim(&lib, s, |name| self.value(host, player, s, name));
        (quest.to_owned(), if !goal.is_empty() && goal == s.goal { crate::locale::saved(goal) } else { goal.to_owned() })
    }

    /// Та же цель, что на экране, с подробностями из разговора. Начинаем с текущего дела, остальные — новые сверху.
    pub fn journal(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State) -> Vec<Value> {
        let lib = self.lib();
        let first = active(&lib, s);
        let mut rest_open: Vec<&str> = s.quests.keys().map(String::as_str).filter(|&id| Some(id) != first).collect();
        rest_open.sort_by(|&a, &b| {
            let ua = s.quests.get(a).map_or(0, |p| p.updated);
            let ub = s.quests.get(b).map_or(0, |p| p.updated);
            ub.cmp(&ua).then_with(|| a.cmp(b))
        });
        let order = first.into_iter().chain(rest_open);
        let current = order.filter_map(|id| {
            let q = lib.quests.get(id)?;
            let p = s.quests.get(id)?;
            let step = q.steps.get(p.step)?;
            let goal = objective(step, p, |name| self.value(host, player, s, name));
            let mut item = json!({
                "id": id,
                "title": q.title,
                "goal": goal,
                "journal": step.journal,
                "done": false,
                "current": Some(id) == first,
                "when": journal_date(&p.when, p.updated),
                "updated": p.updated,
                "result": crate::locale::saved(&p.result),
            });
            if !q.from.is_empty() {
                item["from"] = json!(q.from);
            }
            Some(item)
        });
        let mut done_ids: Vec<&str> = s.done.iter().map(String::as_str).collect();
        done_ids.sort_by(|&a, &b| {
            let ua = s.done_meta.get(a).map_or(0, |m| m.updated);
            let ub = s.done_meta.get(b).map_or(0, |m| m.updated);
            ub.cmp(&ua).then_with(|| a.cmp(b))
        });
        let past = done_ids.into_iter().filter_map(|id| {
            let q = lib.quests.get(id)?;
            let meta = s.done_meta.get(id);
            let mut item = json!({
                "id": id,
                "title": q.title,
                "goal": "",
                "done": true,
                "when": meta.map(|m| journal_date(&m.when, m.updated)).unwrap_or_default(),
                "updated": meta.map_or(0, |m| m.updated),
                "result": meta.map(|m| crate::locale::saved(&m.result)).unwrap_or_default(),
            });
            if !q.from.is_empty() {
                item["from"] = json!(q.from);
            }
            Some(item)
        });
        current.chain(past).collect()
    }

    /// До `max` свежих наводок/слухов «На заметку», подходящих по условиям прямо сейчас.
    pub fn heard_leads(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State, max: usize) -> Vec<String> {
        let lib = self.lib();
        collect_heard(&lib, |name| self.value(host, player, s, name), max)
    }

    // ---------- Области ----------

    pub fn areas(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let lib = self.lib();
        if lib.areas.is_empty() {
            return;
        }
        let here = player.entity().position(host).unwrap_or_default();
        // Если области вложены, важнее меньшая.
        let inside = lib
            .areas
            .iter()
            .filter(|(_, a)| lib.point(&a.at).is_some_and(|p| distance(p, here) <= a.radius))
            .min_by(|a, b| a.1.radius.total_cmp(&b.1.radius));
        let id = inside.map_or("", |(id, _)| id.as_str());
        let old = self.live(player.uuid(), |l| std::mem::replace(&mut l.area, id.to_string()));
        // Из дома на площадь той же деревни надпись не повторяем.
        let around = |id: &str| lib.areas.get(id).and_then(|a| Some((lib.point(&a.at)?, a.radius)));
        let nested = matches!((around(&old), around(id)), (Some((p, r)), Some((q, big))) if r < big && distance(p, q) < big);
        if let Some((id, a)) = inside
            && *id != old
            && !nested
            && !self.has_ui(host)
        {
            player.title_times(host, 15, 50, 25);
            let _ = player.subtitle(host, Text::literal(&a.name));
            let _ = player.title(host, Text::literal(""));
        }
    }

    /// Обычные чудовища в безопасных областях не появляются.
    pub fn is_safe(&self, at: [f64; 3]) -> bool {
        let lib = self.lib();
        lib.areas.values().any(|a| a.safe && lib.point(&a.at).is_some_and(|p| distance(p, at) <= a.radius))
    }

    /// Верны ли условия для такого состояния.
    pub fn holds(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State, conds: &[Cond]) -> bool {
        conds.iter().all(|c| {
            let v = self.value(host, player, s, &c.name);
            c.test(v)
        })
    }
}

/// Метка времени в сохранении могла быть записана на другом языке.
/// Дату не придумываем для старых поручений, где её ещё не было.
fn journal_date(saved: &str, updated: u64) -> String {
    if saved.is_empty() {
        return String::new();
    }
    if (saved.starts_with("День ") && !saga_protocol::locale::is_ru()) || (saved.starts_with("Day ") && saga_protocol::locale::is_ru())
    {
        return when_label(updated as f64);
    }
    saved.to_owned()
}

fn quest_result(step: &QuestStep, mut fill: impl FnMut(&str) -> String) -> String {
    for s in step.steps.iter() {
        if let Step::Note(text) = s {
            let filled = fill(text);
            if !filled.is_empty() {
                return filled;
            }
        }
    }
    if !step.journal.is_empty() {
        return step.journal.clone();
    }
    step.goal.clone()
}

pub fn collect_heard(lib: &Library, mut value: impl FnMut(&str) -> f64, max: usize) -> Vec<String> {
    let leads = lib.story.as_ref().map_or(&[][..], |story| story.leads.as_slice());
    let mut seen = BTreeMap::new();
    let mut out = Vec::new();
    for choice in leads {
        if out.len() >= max {
            break;
        }
        if choice.goal.is_empty() {
            continue;
        }
        if choice.conds.iter().all(|c| c.test(*seen.entry(c.name.as_str()).or_insert_with(|| value(&c.name))))
            && !out.iter().any(|x| x == &choice.goal)
        {
            out.push(choice.goal.clone());
        }
    }
    out
}

/// Новость успела разойтись с первым рассветом после сдачи. Если в старом
/// дневнике дата не записана, уже знакомые разговоры остаются доступны.
pub(crate) fn after_dawn(s: &State, quest: &str, clock: f64) -> bool {
    s.done.contains(quest) && s.done_meta.get(quest).is_none_or(|m| day_index(clock) > day_index(m.updated as f64))
}

/// Убитые до начала шага не засчитываются ни при сдаче, ни в записях. Вещи можно собирать заранее.
fn since(p: &Progress, name: &str, value: f64) -> f64 {
    value - name.strip_prefix("kills:").and_then(|id| p.kills.get(id)).copied().unwrap_or_default()
}

fn wording<'a>(choices: &'a [GoalLine], default: &'a str, mut value: impl FnMut(&str) -> f64) -> &'a str {
    // Варианты могут проверять разные количества одной вещи. Сумку читаем один раз на вид.
    let mut seen = BTreeMap::new();
    for choice in choices {
        if choice.conds.iter().all(|c| c.test(*seen.entry(c.name.as_str()).or_insert_with(|| value(&c.name)))) {
            return &choice.goal;
        }
    }
    default
}

fn objective<'a>(step: &'a QuestStep, p: &Progress, mut value: impl FnMut(&str) -> f64) -> &'a str {
    wording(&step.updates, &step.goal, |name| since(p, name, value(name)))
}

fn aim<'a>(lib: &'a Library, s: &'a State, value: impl FnMut(&str) -> f64) -> (&'a str, &'a str) {
    let leads = lib.story.as_ref().map_or(&[][..], |story| story.leads.as_slice());
    // В старых историях явное действие goal могло прерывать показ поручения.
    // С наводками текущее поручение важнее даже в сохранении со сброшенным tracked.
    if (!leads.is_empty() || !s.tracked.is_empty())
        && let Some(id) = active(lib, s)
    {
        let q = &lib.quests[id];
        let p = &s.quests[id];
        return (&q.title, objective(&q.steps[p.step], p, value));
    }
    ("", wording(leads, &s.goal, value))
}

pub(crate) fn keeps_focus(lib: &Library, s: &State) -> bool {
    lib.story.as_ref().is_some_and(|story| !story.leads.is_empty()) && active(lib, s) == Some(s.tracked.as_str())
}

/// Поручение, которое ещё есть в истории. Пропущенные записи не удаляем.
fn active<'a>(lib: &Library, s: &'a State) -> Option<&'a str> {
    std::iter::once(&s.tracked).chain(s.quests.keys()).find_map(|id| {
        lib.quests.get(id)?.steps.get(s.quests.get(id)?.step)?;
        Some(id.as_str())
    })
}

#[test]
fn missing_quest_does_not_hide_the_next_one() {
    let lib = Library::read([("a:quest/live".into(), br#"{"title":"X","steps":[{"goal":"Y","if":"met"}]}"#.as_slice())]);
    let mut s = State { tracked: "a:old".into(), ..State::default() };
    s.quests.insert("a:old".into(), Progress::default());
    s.quests.insert("a:live".into(), Progress::default());
    assert_eq!(active(&lib, &s), Some("a:live"));
    s.quests.get_mut("a:live").unwrap().step = 1;
    assert_eq!(active(&lib, &s), None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::DAY;

    #[test]
    fn journal_timestamps_survive_language_changes() {
        let t = 2 * DAY as u64 + 13000;
        saga_protocol::locale::set_russian(false);
        assert_eq!(journal_date("День 3, вечер", t), "Day 3, evening");
        assert_eq!(journal_date("", 0), "");
        saga_protocol::locale::set_russian(true);
        assert_eq!(journal_date("Day 3, evening", t), "День 3, вечер");
        assert_eq!(journal_date("", 0), "");
    }

    #[test]
    fn news_waits_for_dawn_even_if_the_hero_does_not_sleep() {
        let mut s = State::default();
        let id = "a:shoes";
        assert!(!after_dawn(&s, id, 3. * DAY));
        s.done.insert(id.into());
        assert!(after_dawn(&s, id, 0.)); // старое сохранение без даты
        s.done_meta.insert(id.into(), DoneMeta { updated: 25_000, ..DoneMeta::default() });
        assert!(!after_dawn(&s, id, 25_000.));
        assert!(!after_dawn(&s, id, 2. * DAY - 1.));
        assert!(after_dawn(&s, id, 2. * DAY));
        assert!(after_dawn(&s, id, 4. * DAY));
        assert!(!after_dawn(&s, "a:tale", 4. * DAY));
    }

    #[test]
    fn unfinished_business_outlives_the_old_generic_goal() {
        let files = [
            ("a:story/main", r#"{"title":"Test","leads":[{"if":"!done:errand","goal":"Ask"},{"if":"done:errand","goal":""}]}"#),
            (
                "a:quest/errand",
                r#"{"title":"Bread","steps":[{"goal":"Both","if":["a","b"],"updates":[
                {"if":["a","b"],"goal":"Return"},{"if":"a","goal":"Only B"},{"if":"b","goal":"Only A"}]}]}"#,
            ),
        ];
        let mut lib = Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())));
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let mut s = State { goal: "old".into(), ..State::default() };
        assert_eq!(aim(&lib, &s, |_| 0.), ("", "Ask"));
        s.quests.insert("a:errand".into(), Progress::default());
        for (a, b, goal) in [(0., 0., "Both"), (1., 0., "Only B"), (0., 1., "Only A"), (1., 1., "Return")] {
            assert_eq!(aim(&lib, &s, |name| if name == "a" { a } else { b }), ("Bread", goal));
        }
        s.quests.clear();
        s.done.insert("a:errand".into());
        assert_eq!(aim(&lib, &s, |key| if key == "done:a:errand" { 1. } else { 0. }), ("", ""));
        // История без наводок сохраняет явную цель, даже если раньше брали поручение.
        lib.story.as_mut().unwrap().leads.clear();
        s.done.clear();
        s.quests.insert("a:errand".into(), Progress::default());
        assert_eq!(aim(&lib, &s, |_| 0.), ("", "old"));
    }

    #[test]
    fn goals_count_only_new_kills_but_all_herbs_and_read_each_kind_once() {
        let source = r#"{"title":"Test","steps":[{"goal":"Hunt","if":"done","journal":"At the river","updates":[
            {"if":["kills:minecraft:wolf>=2","has:grass>=3"],"goal":"Deliver"},
            {"if":["kills:minecraft:wolf>=2","has:grass>=1"],"goal":"More grass"},
            {"if":"kills:minecraft:wolf>=2","goal":"Gather"}
        ]}]}"#;
        let lib = Library::read([("a:quest/live".into(), source.as_bytes())]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let step = &lib.quests["a:live"].steps[0];
        assert_eq!(step.journal, "At the river");
        let p = Progress { step: 0, kills: [("minecraft:wolf".into(), 5.)].into(), ..Progress::default() };
        for (kills, herbs, expected) in [(6., 3., "Hunt"), (7., 0., "Gather"), (7., 1., "More grass"), (7., 3., "Deliver")] {
            let mut reads = 0;
            let goal = objective(step, &p, |name| match name {
                "kills:minecraft:wolf" => kills,
                "has:grass" => {
                    reads += 1;
                    herbs
                }
                _ => panic!("{name}"),
            });
            assert_eq!(goal, expected);
            assert_eq!(reads, i32::from(kills >= 7.));
        }
    }

    fn lib() -> Library {
        let files = [
            ("a:stat/strength", r#"{"name":"Сила","start":10,"attributes":{"minecraft:attack_damage":0.1},"health":1}"#),
            ("a:stat/will", r#"{"name":"Воля","mana":2}"#),
            ("a:stat/bow", r#"{"name":"Лук","kind":"skill","start":2}"#),
            ("a:stat/sword", r#"{"name":"Меч","kind":"skill","start":2,"attributes":{"minecraft:attack_speed":0.5}}"#),
        ];
        Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())))
    }

    #[test]
    fn stats_feed_the_body_and_weakness_halves_them() {
        let lib = lib();
        let mut s = State { level: 3, ..State::default() };
        s.stats.insert("will".into(), 10.0);
        let b = body(&lib, &s, 0.5);
        assert_eq!(b.attributes["minecraft:attack_damage"], 0.5);
        // Умение остаётся целым; здоровье: 3 уровня по 2 и сила 10, а режет его отдельная доля.
        assert_eq!(b.attributes["minecraft:attack_speed"], 1.0);
        assert_eq!(b.attributes["minecraft:max_health"], 16.0);
        assert_eq!(arrow(&lib, &s, 0.5), 1.5);
        assert_eq!(b.wound, 50);
        assert_eq!(mana_max(&lib, &s, 0.0), 120.0);
        assert_eq!(mana_max(&lib, &s, 0.5), 60.0);
    }

    #[test]
    fn hours_follow_the_sun() {
        assert_eq!(hour(0.0), 6.0);
        assert_eq!(hour(14000.0), 20.0);
        assert_eq!(hour(24000.0 * 3.0 + 18000.0), 0.0);
    }

    #[test]
    fn intellect_scales_mana_regen_spells_and_alchemy() {
        let mut lib = Library::default();
        lib.stats.insert(
            "intellect".into(),
            Stat {
                name: "Разум".into(),
                about: String::new(),
                skill: false,
                start: 5.0,
                max: 100.0,
                attributes: Default::default(),
                mana: 1.0,
                health: 0.0,
                arrow: 0.0,
            },
        );
        let mut s = State::default();
        assert_eq!(intellect_mana_regen_mult(&lib, &s), 1.0);
        assert_eq!(intellect_spell_power_mult(&lib, &s), 1.0);
        assert_eq!(intellect_alchemy_mult(&lib, &s), 1.0);

        s.stats.insert("intellect".into(), 15.0); // +10 above base 5
        assert!((intellect_mana_regen_mult(&lib, &s) - 1.40).abs() < 1e-6);
        assert!((intellect_spell_power_mult(&lib, &s) - 1.15).abs() < 1e-6);
        assert!((intellect_alchemy_mult(&lib, &s) - 1.15).abs() < 1e-6);

        s.stats.insert("intellect".into(), 60.0); // regen capped at +120% (2.20)
        assert!((intellect_mana_regen_mult(&lib, &s) - 2.20).abs() < 1e-6);
    }

    #[test]
    fn fair_day_and_when_label_and_heard_leads() {
        assert!(!is_fair_day(0.0)); // День 1 (day 0)
        assert!(!is_fair_day(2.0 * DAY)); // День 3 (day 2)
        assert!(is_fair_day(3.0 * DAY + 500.0)); // День 4 (day 3)
        assert!(!is_fair_day(4.0 * DAY)); // День 5 (day 4)
        assert!(is_fair_day(7.0 * DAY)); // День 8 (day 7)
        assert!(is_fair_day(11.0 * DAY)); // День 12 (day 11)

        assert_eq!(when_label(2.0 * DAY + 13000.0), "День 3, вечер");
        assert_eq!(when_label(500.0), "День 1, утро");

        let lib = Library::read([(
            "a:story/main".into(),
            r#"{"title":"T","leads":[
                {"if":"done:bread","goal":"Слух 1"},
                {"if":"done:bread","goal":"Слух 2"},
                {"if":"!done:bread","goal":"Не подходит"},
                {"if":"done:bread","goal":"Слух 3"},
                {"if":"done:bread","goal":"Слух 4"}
            ]}"#
            .as_bytes(),
        )]);
        let heard = collect_heard(&lib, |k| if k == "done:a:bread" { 1.0 } else { 0.0 }, 3);
        assert_eq!(heard, vec!["Слух 1", "Слух 2", "Слух 3"]);
    }

    #[test]
    fn journal_sorts_newest_first_and_keeps_when_and_result() {
        let lib = Library::read([
            ("a:quest/q1".into(), r#"{"title":"Старое","steps":[{"goal":"G1","if":"f"}]}"#.as_bytes()),
            ("a:quest/q2".into(), r#"{"title":"Новое","steps":[{"goal":"G2","if":"f"}]}"#.as_bytes()),
            ("a:quest/q3".into(), r#"{"title":"Текущее","steps":[{"goal":"G3","if":"f"}]}"#.as_bytes()),
            ("a:quest/d1".into(), r#"{"title":"Давно сдано","steps":[{"goal":"D1","if":"f"}]}"#.as_bytes()),
            ("a:quest/d2".into(), r#"{"title":"Только сдано","steps":[{"goal":"D2","if":"f"}]}"#.as_bytes()),
        ]);
        let e = Engine::default();
        let mut s = State { tracked: "a:q3".into(), ..State::default() };
        s.quests.insert("a:q1".into(), Progress { step: 0, when: "День 1, утро".into(), updated: 1000, ..Default::default() });
        s.quests.insert("a:q2".into(), Progress { step: 0, when: "День 2, вечер".into(), updated: 38000, ..Default::default() });
        s.quests.insert("a:q3".into(), Progress { step: 0, when: "День 1, день".into(), updated: 6000, ..Default::default() });
        s.done.insert("a:d1".into());
        s.done.insert("a:d2".into());
        s.done_meta.insert("a:d1".into(), DoneMeta { when: "День 1, утро".into(), updated: 500, result: "Итог 1".into() });
        s.done_meta.insert("a:d2".into(), DoneMeta { when: "День 3, вечер".into(), updated: 62000, result: "Итог 2".into() });

        let mut host = mod_api::testing::FakeHost::new();
        host.join(1, 11);
        let host: &mut dyn ServerHost = &mut host;
        let player = host.player(1).unwrap();
        // Подменяем библиотеку в движке через receive/digest невозможно напрямую; проверим через journal с установленной lib.
        e.set_test_lib(lib);
        let rows = e.journal(host, player, &s);
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        // Сначала tracked (q3), затем открытые по свежести (q2 > q1), затем завершённые по свежести (d2 > d1).
        assert_eq!(ids, vec!["a:q3", "a:q2", "a:q1", "a:d2", "a:d1"]);
        assert_eq!(rows[1]["when"], "День 2, вечер");
        assert_eq!(rows[3]["when"], "День 3, вечер");
        assert_eq!(rows[3]["result"], "Итог 2");
    }

    #[test]
    fn journal_includes_optional_from_for_active_and_done_quests() {
        let lib = Library::read([
            ("a:quest/with_from".into(), r#"{"title":"Куры","from":"Томас (трактир)","steps":[{"goal":"Найти","if":"f"}]}"#.as_bytes()),
            ("a:quest/no_from".into(), r#"{"title":"Трава","steps":[{"goal":"Собрать","if":"f"}]}"#.as_bytes()),
            ("a:quest/done_from".into(), r#"{"title":"Волки","from":"Охотник","steps":[{"goal":"Убить","if":"f"}]}"#.as_bytes()),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        assert_eq!(lib.quests["a:with_from"].from, "Томас (трактир)");
        assert_eq!(lib.quests["a:no_from"].from, "");

        let e = Engine::default();
        e.set_test_lib(lib);
        let mut s = State { tracked: "a:with_from".into(), ..State::default() };
        s.quests.insert("a:with_from".into(), Progress { step: 0, updated: 200, ..Default::default() });
        s.quests.insert("a:no_from".into(), Progress { step: 0, updated: 100, ..Default::default() });
        s.done.insert("a:done_from".into());
        s.done_meta.insert("a:done_from".into(), DoneMeta { when: "День 2".into(), updated: 300, result: "Сдано".into() });

        let mut host = mod_api::testing::FakeHost::new();
        host.join(1, 11);
        let host: &mut dyn ServerHost = &mut host;
        let player = host.player(1).unwrap();
        let rows = e.journal(host, player, &s);

        let by_id = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(by_id("a:with_from")["from"], "Томас (трактир)");
        assert!(by_id("a:no_from").get("from").is_none());
        assert_eq!(by_id("a:done_from")["done"], true);
        assert_eq!(by_id("a:done_from")["from"], "Охотник");
    }

    #[test]
    fn sleep_restores_exactly_half_of_max_health() {
        assert!((sleep_health_after(12.0, 20.0) - 20.0).abs() < 1e-6); // 60% -> 100%
        assert!((sleep_health_after(6.0, 20.0) - 16.0).abs() < 1e-6); // 30% -> 80%
        assert!((sleep_health_after(20.0, 20.0) - 20.0).abs() < 1e-6); // 100% -> 100%
        assert!((sleep_health_after(2.0, 24.0) - 14.0).abs() < 1e-6); // +12 из 24
    }
}
