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

pub(super) const TEXTS: &[(&str, &str)] = &[
    ("no_spell", "Ты не знаешь ни одного заклинания"),
    ("too_hard", "Чары не даются: не хватает мастерства"),
    ("fizzle", "Чары сорвались"),
    ("strain_bleed", "Из носа идёт кровь"),
    ("strain_faint", "В глазах темнеет"),
    ("chant", "Не двигайся…"),
    ("chant_broken", "Чары прерваны"),
    ("need_items", "Не хватает нужных вещей"),
    ("need_near", "Здесь нет того, что нужно для чар"),
    ("cannot", "Сейчас это не получится"),
    ("learned", "Новое заклинание: {}"),
    ("rank_up", "{}: теперь ты {}"),
    ("goal", "Цель"),
    ("journal", "Дневник"),
    ("spells", "Заклинания"),
    ("close", "Закрыть"),
    ("mana", "Мана"),
    ("xp", "Опыт +{}"),
    ("gold", "Золото {}"),
    ("level_up", "Уровень {}"),
    ("points_up", "Очки обучения: +{}"),
    ("stat_up", "{}: {}"),
    ("no_gold", "Не хватает золота"),
    ("no_points", "Не хватает очков обучения"),
    ("no_item", "У тебя этого нет"),
    ("no_room", "В сумке нет места"),
    ("panel_full", "Панель занята. Нажми 1–9, чтобы выбрать место"),
    ("full", "Больше не помещается"),
    ("teach_max", "Большему здесь не научат"),
    ("teach_known", "Ты это уже умеешь"),
    ("hospital", "Теперь тебя лечат здесь: {}"),
    ("wound", "Ты едва стоишь на ногах. Силы вернутся за пару дней."),
    ("cured", "Слабость прошла"),
    ("slept", "Сон до утра вернул силы."),
    ("quest_new", "Новое поручение: {}"),
    ("quest_step", "{}"),
    ("quest_done", "Поручение исполнено: {}"),
    ("trade", "Торговля"),
    ("teach", "Обучение"),
    ("sell", "Продать: {}"),
    ("buy", "Купить: {}"),
    ("level", "Уровень"),
    ("points", "Очки обучения"),
    ("purse", "Золото"),
    ("weakness", "Слабость"),
    ("back", "Назад"),
    ("cook", "Костёр"),
    ("cook_what", "Что пожарить?"),
    ("cook_all", "Всё сразу"),
    ("cook_nothing", "Жарить нечего: нужна сырая еда"),
    ("cook_wait", "Жарится…"),
    ("cook_left", "Ты отошёл от огня: еда осталась сырой"),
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
        if !TEXTS.iter().any(|(n, _)| n == name) {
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
