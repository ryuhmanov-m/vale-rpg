//! Главный файл истории (`saga/story/*.json`) и стандартные надписи интерфейса.
use super::fields::{Fields, R};
use super::quest::GoalLine;
use super::step::{Spot, Steps};
use crate::rules::Rules;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub title: String,
    pub magic: bool,
    /// Ванильная песочница: ломать, строить, мастерить, голодать.
    pub sandbox: bool,
    /// Картинка облика героя вместо облика учётной записи; пусто — облик игрока.
    pub hero_skin: String,
    pub ranks: Vec<String>,
    pub texts: BTreeMap<String, String>,
    pub start: Steps,
    /// Зацепки на случай, когда у героя нет открытых поручений.
    pub leads: Vec<GoalLine>,
    pub hospital: String,
    /// Граница мира: середина и расстояние до края.
    pub map: Option<([f64; 2], f64)>,
    pub spawn: Option<Spot>,
}

pub(super) const TEXTS: &[(&str, &str, &str)] = &[
    ("no_spell", "Ты не знаешь ни одного заклинания", "You don’t know any spells yet"),
    ("too_hard", "Чары не даются: не хватает мастерства", "You need more practice to cast that spell"),
    ("fizzle", "Чары сорвались", "The spell fizzled out"),
    ("strain_bleed", "Из носа идёт кровь", "Your nose is bleeding"),
    ("strain_faint", "В глазах темнеет", "Your vision is fading"),
    ("chant", "Не двигайся…", "Hold still…"),
    ("chant_broken", "Чары прерваны", "Spell interrupted"),
    ("need_items", "Не хватает нужных вещей", "You’re missing something"),
    ("need_near", "Здесь нет того, что нужно для чар", "You can’t cast that spell here"),
    ("cannot", "Сейчас это не получится", "You can’t do that right now"),
    ("learned", "Новое заклинание: {}", "New spell: {}"),
    ("rank_up", "{}: теперь ты {}", "{}: you are now {}"),
    ("goal", "Цель", "Objective"),
    ("journal", "Дневник", "Journal"),
    ("spells", "Заклинания", "Spells"),
    ("close", "Закрыть", "Close"),
    ("mana", "Мана", "Mana"),
    ("xp", "Опыт +{}", "XP +{}"),
    ("gold", "Золото {}", "Gold {}"),
    ("level_up", "Уровень {}", "Level {}"),
    ("points_up", "Очки обучения: +{}", "Learning points: +{}"),
    ("stat_up", "{}: {}", "{}: {}"),
    ("no_gold", "Не хватает золота", "Not enough gold"),
    ("no_points", "Не хватает очков обучения", "Not enough learning points"),
    ("no_item", "У тебя этого нет", "You don’t have that"),
    ("no_room", "В сумке нет места", "Your bag is full"),
    ("panel_full", "Панель занята. Нажми 1–9, чтобы выбрать место", "Hotbar full. Press 1–9 to choose a slot"),
    ("full", "Больше не помещается", "No more room"),
    ("teach_max", "Большему здесь не научат", "You’ve learnt all you can here"),
    ("teach_known", "Ты это уже умеешь", "You already know that"),
    ("hospital", "Теперь тебя лечат здесь: {}", "You’ll be treated here now: {}"),
    (
        "wound",
        "Ты едва стоишь на ногах. Силы вернутся за пару дней.",
        "You can barely stand. Your strength will return in a couple of days.",
    ),
    ("cured", "Слабость прошла", "Your strength is back"),
    ("slept", "Сон до утра вернул силы.", "A night’s sleep restored your strength."),
    ("quest_new", "Новое поручение: {}", "New quest: {}"),
    ("quest_step", "{}", "{}"),
    ("quest_done", "Поручение исполнено: {}", "Quest complete: {}"),
    ("trade", "Торговля", "Trade"),
    ("teach", "Обучение", "Training"),
    ("sell", "Продать: {}", "Sell: {}"),
    ("buy", "Купить: {}", "Buy: {}"),
    ("level", "Уровень", "Level"),
    ("points", "Очки обучения", "Learning points"),
    ("purse", "Золото", "Gold"),
    ("weakness", "Слабость", "Weakness"),
    ("back", "Назад", "Back"),
    ("cook", "Костёр", "Campfire"),
    ("cook_what", "Что пожарить?", "What shall we cook?"),
    ("cook_all", "Всё сразу", "Cook everything"),
    ("cook_nothing", "Жарить нечего: нужна сырая еда", "Nothing to cook. You need raw food."),
    ("cook_wait", "Жарится…", "Cooking…"),
    ("cook_left", "Ты отошёл от огня: еда осталась сырой", "You left the fire. The food is still raw."),
];

pub(super) fn parse_story(f: &Fields) -> R<(Story, Value)> {
    let v = f.v;
    f.only(&["title", "magic", "sandbox", "hero_skin", "ranks", "texts", "rules", "start", "hospital", "map", "spawn", "leads"])?;
    if let Some(rules) = v.get("rules") {
        Rules::default().apply(rules).map_err(|e| format!("rules: {e}"))?;
    }
    let map = Fields { v: &v["map"], space: f.space };
    let map = if map.v.is_null() {
        None
    } else {
        map.only(&["center", "radius"]).map_err(|e| format!("map: {e}"))?;
        let c = map.v["center"].as_array().and_then(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<_>>>());
        let Some([x, z]) = c.as_deref() else { return Err("map: нужна середина center: [x, z]".into()) };
        Some(([*x, *z], map.num("radius")?))
    };
    let mut texts = BTreeMap::new();
    for (name, t) in f.object("texts")?.into_iter().flatten() {
        if !TEXTS.iter().any(|(n, ..)| n == name) {
            return Err(format!("нет надписи «{name}»"));
        }
        texts.insert(name.clone(), t.as_str().ok_or("texts: нужны строки")?.to_string());
    }
    Ok((
        Story {
            title: f.text("title")?,
            magic: f.flag("magic", true)?,
            sandbox: f.flag("sandbox", false)?,
            hero_skin: f.text_or("hero_skin", "")?,
            ranks: f.texts("ranks")?,
            texts,
            start: f.steps("start")?,
            leads: f.goals("leads")?,
            hospital: if v["hospital"].is_null() { String::new() } else { f.id("hospital")? },
            map,
            spawn: f.spot_or("spawn")?,
        },
        v["rules"].clone(),
    ))
}
