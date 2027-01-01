//! Подставные данные для разработки окон: `/saga_ui demo <что> <номер собеседника>` (только
//! с правами управляющего). `none` — будто движка нет, `off` возвращает настоящие.
use mod_api::serde_json::{Value, json};
use saga_protocol::locale::tr;
use std::sync::atomic::{AtomicI64, Ordering};

pub fn view(what: &str) -> Value {
    if what == "none" {
        return Value::Null;
    }
    let mut v = json!({
        "quest": tr("Волки у опушки", "Wolves at the Forest's Edge"), "goal": tr("Убить трёх серых волков и вернуться к охотнику: 1 из 3", "Kill three gray wolves and return to the hunter: 1 of 3"),
        "mana": 46, "max": 80, "cost": 18, "chance": 85, "spell": tr("Огненный шар", "Fireball"), "school": tr("Огонь", "Fire"), "color": "#e2571b",
        "rank": tr("Ученик", "Apprentice"), "strain": false, "chant": null, "level": 3, "xp": 210, "xp_next": 400, "gold": 1240, "points": 10,
        "wound": 0.0, "area": tr("Деревня", "Village"), "sandbox": false,
        "panel": [{"slot": 2, "id": "common:fireball", "rest": 0.3, "rest_of": 0.5, "enough": true}, {"slot": 3, "id": "common:stream", "rest": 0.0, "rest_of": 0.5, "enough": false}],
    });
    match what {
        "chant" => v["chant"] = json!(0.6),
        // Возрождение не приходит: проверка, что вернётся обычный экран смерти.
        "stuck" => v["stuck"] = json!(true),
        "wound" => {
            v["wound"] = json!(0.37);
            v["mana"] = json!(6);
            v["chance"] = json!(22);
            v["area"] = json!(tr("Старая каменоломня", "Old quarry"));
        }
        "plain" => {
            for k in ["mana", "max", "cost", "chance", "spell", "school", "color", "rank", "quest"] {
                v.as_object_mut().unwrap().remove(k);
            }
            v["goal"] = json!(tr("Поговорить с кузнецом", "Talk to the smith"));
        }
        _ => {}
    }
    v
}

pub fn window(what: &str, npc: i64) -> Value {
    static ID: AtomicI64 = AtomicI64::new(1);
    let mut v = match what {
        "talk" => json!({"kind": "talk", "title": tr("Борислав, кузнец", "Borislav, smith"), "npc": npc, "locked": false, "text": [
            tr("А, это ты. Заходи, только меха не задень: угли сегодня злые.", "Ah, it's you. Come in, but mind the bellows. The coals have a temper today."),
            tr("Слышал, у опушки опять видели волков? Охотник второй день ходит мрачный. Говорит, стая пришлая, не наша, и людей она не боится. Если надумаешь идти туда, возьми что-нибудь потяжелее палки.", "Heard about the wolves at the forest's edge? The hunter's had a face like thunder for two days now. Says it's a new pack, not ours, and they're not afraid of people. If you're going out there, take something heavier than a stick.")],
            "answers": [
                {"n": 0, "text": tr("Покажи, что у тебя есть на продажу.", "Show me what you've got for sale."), "mark": "trade"},
                {"n": 1, "text": tr("Научи меня обращаться с мечом.", "Teach me how to use a sword."), "mark": "teach"},
                {"n": 2, "text": tr("Я слышал, тебе нужна помощь в кузнице. Что надо сделать и сколько ты за это заплатишь, если я управлюсь к вечеру?", "I hear you need a hand at the forge. What needs doing, and how much will you pay if I finish by evening?"), "mark": "quest"},
                {"n": 3, "text": tr("Расскажи про волков.", "Tell me about the wolves."), "mark": null},
                {"n": 4, "text": tr("Кто живёт в доме у колодца?", "Who lives by the well?"), "mark": null},
                {"n": 5, "text": tr("Мне пора.", "I have to go."), "mark": "end"}]}),
        "short" => {
            json!({"kind": "talk", "title": tr("Мила", "Mila"), "npc": npc, "locked": false, "text": [tr("Хлеб ещё горячий, бери осторожно.", "The bread's still hot. Careful now.")],
            "answers": [{"n": 0, "text": tr("Спасибо.", "Thank you."), "mark": null}, {"n": 1, "text": tr("До встречи.", "See you around."), "mark": "end"}]})
        }
        "last" => {
            json!({"kind": "talk", "title": tr("Старик у ворот", "Old man at the gates"), "npc": npc, "locked": false, "text": [tr("Не до тебя сейчас. Приходи завтра.", "I've no time for you now. Come back tomorrow.")], "answers": []})
        }
        "trade" => json!({"kind": "trade", "title": tr("Борислав, кузнец", "Borislav, smith"), "gold": 124, "sell": [
                {"n": 0, "item": "minecraft:iron_sword", "name": tr("Железный меч", "Iron sword"), "count": 1, "price": 120, "can": true, "damage": 7, "slot": "mainhand",
                    "compare": {"now": tr("Ржавый меч", "Rusty sword"), "diff": 2}},
                {"n": 1, "item": "minecraft:iron_axe", "name": tr("Топор дровосека", "Woodcutter's axe"), "count": 1, "price": 85, "can": true},
                {"n": 2, "item": "minecraft:bow", "name": tr("Охотничий лук из орешника", "Hazel hunting bow"), "count": 1, "price": 95, "can": true},
                {"n": 3, "item": "minecraft:arrow", "name": tr("Стрелы", "Arrows"), "count": 16, "price": 12, "can": true},
                {"n": 4, "item": "minecraft:iron_chestplate", "name": tr("Кираса стражника", "Guard's cuirass"), "count": 1, "price": 1450, "can": false, "armor": 6, "slot": "chest"},
                {"n": 5, "item": "minecraft:shield", "name": tr("Щит", "Shield"), "count": 1, "price": 60, "can": true},
                {"n": 6, "item": "minecraft:lantern", "name": tr("Фонарь", "Lantern"), "count": 1, "price": 9, "can": true},
                {"n": 7, "item": "minecraft:shears", "name": tr("Ножницы", "Shears"), "count": 1, "price": 14, "can": true},
                {"n": 8, "item": "minecraft:iron_ingot", "name": tr("Железный слиток", "Iron ingot"), "count": 1, "price": 10, "can": true}],
            "buy": [
                {"n": 0, "item": "common:wolf_pelt", "name": tr("Волчья шкура", "Wolf pelt"), "have": 7, "price": 6},
                {"n": 1, "item": "minecraft:raw_iron", "name": tr("Железная руда", "Iron ore"), "have": 23, "price": 4},
                {"n": 2, "item": "minecraft:coal", "name": tr("Уголь", "Coal"), "have": 64, "price": 1}]}),
        "teach" => json!({"kind": "teach", "title": tr("Ратмир, стражник", "Ratmir, guard"), "gold": 124, "points": 10, "rows": [
                {"n": 0, "name": tr("Сила", "Strength"), "now": 25, "next": 30, "points": 5, "gold": 50, "can": true, "why": ""},
                {"n": 1, "name": tr("Ловкость", "Dexterity"), "now": 15, "next": 20, "points": 5, "gold": 50, "can": true, "why": ""},
                {"n": 2, "name": tr("Одноручный меч", "One-handed sword"), "now": tr("Не обучен", "Untrained"), "next": tr("Ученик", "Apprentice"), "points": 10, "gold": 200, "can": false, "why": tr("Не хватает золота: нужно ещё 76", "You need 76 more gold")},
                {"n": 3, "name": tr("Выносливость", "Endurance"), "now": 40, "next": 40, "points": 5, "gold": 50, "can": false, "why": tr("Большему он не научит", "He has nothing more to teach you")}]}),
        "hero" | "wound" => {
            let k = if what == "wound" { 0.63 } else { 1.0 };
            let stat = |name: &str, n: f64| json!({"name": name, "value": (n * k).round(), "base": n});
            json!({"kind": "hero", "title": tr("Герой", "Hero"), "level": 3, "xp": 210, "xp_next": 400, "points": 10, "gold": 1240, "wound": if what == "wound" { 0.37 } else { 0.0 },
            "stats": [stat(tr("Сила", "Strength"), 25.0), stat(tr("Ловкость", "Dexterity"), 15.0), stat(tr("Выносливость", "Endurance"), 40.0), stat(tr("Воля", "Willpower"), 30.0)],
            "skills": [{"name": tr("Меч", "Sword"), "value": 2}, {"name": tr("Лук", "Bow"), "value": 1}, {"name": tr("Охота", "Hunting"), "value": 0}, {"name": tr("Стрельба из лука", "Archery"), "value": 1}],
            "masteries": [{"id": "archery", "name": tr("Стрельба из лука", "Archery"), "value": 27, "base": 27, "progress": 0.4, "cap": 30, "slowed": false,
                "rank": tr("Потолок 30 — дальше с учителем", "Limit reached at 30. Find a teacher."), "effect": tr("+8% к урону стрел", "+8% arrow damage"), "grade_name": tr("Ученик", "Apprentice"),
                "milestones": [{"at": 25, "text": tr("Тетива не режет пальцы", "The string no longer cuts your fingers"), "unlocked": true}, {"at": 50, "text": tr("Выстрел с ходу", "Shoot on the move"), "unlocked": false},
                    {"at": 75, "text": tr("Две стрелы разом", "Two arrows at once"), "unlocked": false}]},
                {"id": "stealth", "name": tr("Скрытность", "Stealth"), "value": 4, "base": 4, "progress": 0.7, "cap": 10, "slowed": false, "grade": 0}],
            "schools": [{"name": tr("Огонь", "Fire"), "color": "#e2571b", "rank": tr("Ученик", "Apprentice"), "value": 1}, {"name": tr("Вода", "Water"), "color": "#2f7fd6", "rank": tr("Подмастерье", "Journeyman"), "value": 2},
                {"name": tr("Земля", "Earth"), "color": "#85704f", "rank": tr("Незнающий", "Uninitiated"), "value": 0}, {"name": tr("Воздух", "Air"), "color": "#b7d9de", "rank": tr("Незнающий", "Uninitiated"), "value": 0},
                {"name": tr("Свет", "Light"), "color": "#f2cf5b", "rank": tr("Ученик", "Apprentice"), "value": 1}, {"name": tr("Тьма", "Darkness"), "color": "#54306e", "rank": tr("Незнающий", "Uninitiated"), "value": 0}],
            "spells": [
                {"id": "common:fireball", "name": tr("Огненный шар", "Fireball"), "about": tr("Сгусток пламени летит туда, куда смотришь, и поджигает всё сухое. В дождь слабеет.", "Hurl a ball of fire where you look. Ignites anything dry. Weaker in rain."), "school": tr("Огонь", "Fire"), "color": "#e2571b", "mana": 18, "chosen": true},
                {"id": "common:stream", "name": tr("Струя воды", "Water Jet"), "about": tr("Гасит огонь и сбивает с ног.", "Puts out fires and knocks foes down."), "school": tr("Вода", "Water"), "color": "#2f7fd6", "mana": 12, "chosen": false},
                {"id": "common:heal", "name": tr("Лечение", "Healing"), "about": tr("Затягивает раны. Чем тяжелее рана, тем больше уходит маны.", "Closes wounds. Deeper wounds cost more mana."), "school": tr("Свет", "Light"), "color": "#f2cf5b", "mana": 25, "chosen": false},
                {"id": "common:decay", "name": tr("Прах", "Dust"), "about": tr("Мёртвое дерево и плоть рассыпаются.", "Dead wood and flesh crumble to dust."), "school": tr("Тьма", "Darkness"), "color": "#54306e", "mana": 30, "chosen": false}],
            "quests": [{"title": tr("Волки у опушки", "Wolves at the Forest's Edge"), "goal": tr("Убить трёх серых волков и вернуться к охотнику: 1 из 3", "Kill three gray wolves and return to the hunter: 1 of 3"), "done": false, "when": tr("День 3, вечер", "Day 3, evening")},
                {"title": tr("Травы для лечебницы", "Herbs for the Infirmary"), "goal": tr("Принести пять стеблей речной осоки", "Bring five stalks of river sedge"), "done": false},
                {"title": tr("Письмо в город", "A Letter to Town"), "goal": "", "done": true, "when": tr("День 2, утро", "Day 2, morning"), "result": tr("Писарь принял письмо и заплатил десять монет", "The scribe took the letter and paid ten coins.")}],
            "heard": [tr("Говорят, у мельницы ночью видели волка крупнее обычного.", "They say someone saw an unusually large wolf near the mill last night."), tr("Кузнец ищет, кто принесёт угля.", "The smith needs someone to bring him coal.")],
            "notes": [tr("Кузнец говорит, что стая пришлая и людей не боится.", "The smith says the pack is new here and isn't afraid of people."), tr("У мельницы брод: в дождь его заливает.", "There's a ford by the mill. It floods when it rains."), tr("Лекарь принимает и ночью, только стучать надо громче.", "The healer sees people at night, too. Just knock louder.")]})
        }
        "lockpick" => {
            json!({"kind": "lockpick", "title": tr("Хитрый замок", "Tricky lock"), "level": 2, "step": 2, "total": 5, "picks": 4, "last": "click"})
        }
        "pickpocket" => {
            json!({"kind": "pickpocket", "title": tr("Карман · Эмиль", "Pocket · Emil"), "watched": false, "note": "", "rows": [
                {"n": 0, "item": "common:coin", "name": tr("Кошель (9 з.)", "Purse (9 gold)"), "risk": tr("Легко", "Easy"), "tone": "good", "can": true},
                {"n": 1, "item": "common:key_emil", "name": tr("Ключ писаря", "Scribe's key"), "risk": tr("Опасно", "Risky"), "tone": "risk", "can": true},
                {"n": 2, "item": "common:old_coin", "name": tr("Старая монета", "Old coin"), "risk": tr("Нужен навык", "Skill required"), "tone": "lock", "can": false}]})
        }
        "dice" => {
            json!({"kind": "dice", "title": tr("Кости · Шило", "Dice · Awl"), "gold": 92, "bets": [5, 15, 30], "bet": 15, "mine": [4, 2], "theirs": [5, 3], "phase": 1, "outcome": ""})
        }
        "map" => json!({"kind":"map", "tier":"vale", "title":tr("Карта Долины", "Map of the Vale"), "charted":["west"], "extent":340,
            "x":-124, "z":88, "yaw":30, "marks":[
                {"x":-149,"z":47,"name":tr("Подлужье", "Podluzhye"),"kind":"town"},
                {"x":152,"z":-6,"name":tr("Город", "Town"),"kind":"town"},
                {"x":-175,"z":-195,"name":tr("Чёрный лес", "Black Forest"),"kind":"place"},
                {"x":104,"z":226,"name":tr("Рыбаки", "Fishermen"),"kind":"place"}]}),
        "book" => {
            json!({"kind": "book", "title": tr("О мотыльках и тихом свете", "On Moths and Quiet Light"), "author": tr("Заметки хранительницы", "The Keeper's Notes"), "page": 0, "pages": 2, "gained": "", "text": tr("Лунный мотылёк тянется не к жару, а к спокойному свету. Положи ладонь рядом — сядет сам. Кто спешит, тот ловит одну пыльцу.", "The moon moth seeks a steady light, not heat. Hold out your hand and it will land of its own accord. Rush, and all you'll catch is dust.")})
        }
        _ => return Value::Null,
    };
    v["id"] = json!(ID.fetch_add(1, Ordering::Relaxed));
    v
}

#[test]
fn english_samples_do_not_mix_languages() {
    use saga_protocol::locale::set_russian;

    set_russian(false);
    for sample in
        ["chant", "wound", "plain", "talk", "short", "last", "trade", "teach", "hero", "lockpick", "pickpocket", "dice", "map", "book"]
    {
        for data in [view(sample), window(sample, 1)] {
            assert!(!data.to_string().contains(|ch: char| ('\u{400}'..='\u{4ff}').contains(&ch)), "{sample}: {data}");
        }
    }
    assert_eq!(window("map", 1)["marks"][0]["name"], "Podluzhye");
    set_russian(true);
    assert_eq!(window("map", 1)["marks"][0]["name"], "Подлужье");
}
