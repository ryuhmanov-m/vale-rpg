//! Подставные данные для разработки окон: `/saga_ui demo <что> <номер собеседника>` (только
//! с правами управляющего). `none` — будто движка нет, `off` возвращает настоящие.
use mod_api::serde_json::{Value, json};
use std::sync::atomic::{AtomicI64, Ordering};

pub fn view(what: &str) -> Value {
    if what == "none" {
        return Value::Null;
    }
    let mut v = json!({
        "quest": "Волки у опушки", "goal": "Убить трёх серых волков и вернуться к охотнику: 1 из 3",
        "mana": 46, "max": 80, "cost": 18, "chance": 85, "spell": "Огненный шар", "school": "Огонь", "color": "#e2571b",
        "rank": "Ученик", "strain": false, "chant": null, "level": 3, "xp": 210, "xp_next": 400, "gold": 1240, "points": 10,
        "wound": 0.0, "area": "Деревня", "sandbox": false,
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
            v["area"] = json!("Старая каменоломня");
        }
        "plain" => {
            for k in ["mana", "max", "cost", "chance", "spell", "school", "color", "rank", "quest"] {
                v.as_object_mut().unwrap().remove(k);
            }
            v["goal"] = json!("Поговорить с кузнецом");
        }
        _ => {}
    }
    v
}

pub fn window(what: &str, npc: i64) -> Value {
    static ID: AtomicI64 = AtomicI64::new(1);
    let mut v = match what {
        "talk" => json!({"kind": "talk", "title": "Борислав, кузнец", "npc": npc, "locked": false, "text": [
            "А, это ты. Заходи, только меха не задень: угли сегодня злые.",
            "Слышал, у опушки опять видели волков? Охотник второй день ходит мрачный. Говорит, стая пришлая, не наша, и людей она не боится. Если надумаешь идти туда, возьми что-нибудь потяжелее палки."],
            "answers": [
                {"n": 0, "text": "Покажи, что у тебя есть на продажу.", "mark": "trade"},
                {"n": 1, "text": "Научи меня обращаться с мечом.", "mark": "teach"},
                {"n": 2, "text": "Я слышал, тебе нужна помощь в кузнице. Что надо сделать и сколько ты за это заплатишь, если я управлюсь к вечеру?", "mark": "quest"},
                {"n": 3, "text": "Расскажи про волков.", "mark": null},
                {"n": 4, "text": "Кто живёт в доме у колодца?", "mark": null},
                {"n": 5, "text": "Мне пора.", "mark": "end"}]}),
        "short" => json!({"kind": "talk", "title": "Мила", "npc": npc, "locked": false, "text": ["Хлеб ещё горячий, бери осторожно."],
            "answers": [{"n": 0, "text": "Спасибо.", "mark": null}, {"n": 1, "text": "До встречи.", "mark": "end"}]}),
        "last" => {
            json!({"kind": "talk", "title": "Старик у ворот", "npc": npc, "locked": false, "text": ["Не до тебя сейчас. Приходи завтра."], "answers": []})
        }
        "trade" => json!({"kind": "trade", "title": "Борислав, кузнец", "gold": 124, "sell": [
                {"n": 0, "item": "minecraft:iron_sword", "name": "Железный меч", "count": 1, "price": 120, "can": true, "damage": 7, "slot": "mainhand",
                    "compare": {"now": "Ржавый меч", "diff": 2}},
                {"n": 1, "item": "minecraft:iron_axe", "name": "Топор дровосека", "count": 1, "price": 85, "can": true},
                {"n": 2, "item": "minecraft:bow", "name": "Охотничий лук из орешника", "count": 1, "price": 95, "can": true},
                {"n": 3, "item": "minecraft:arrow", "name": "Стрелы", "count": 16, "price": 12, "can": true},
                {"n": 4, "item": "minecraft:iron_chestplate", "name": "Кираса стражника", "count": 1, "price": 1450, "can": false, "armor": 6, "slot": "chest"},
                {"n": 5, "item": "minecraft:shield", "name": "Щит", "count": 1, "price": 60, "can": true},
                {"n": 6, "item": "minecraft:lantern", "name": "Фонарь", "count": 1, "price": 9, "can": true},
                {"n": 7, "item": "minecraft:shears", "name": "Ножницы", "count": 1, "price": 14, "can": true},
                {"n": 8, "item": "minecraft:iron_ingot", "name": "Железный слиток", "count": 1, "price": 10, "can": true}],
            "buy": [
                {"n": 0, "item": "common:wolf_pelt", "name": "Волчья шкура", "have": 7, "price": 6},
                {"n": 1, "item": "minecraft:raw_iron", "name": "Железная руда", "have": 23, "price": 4},
                {"n": 2, "item": "minecraft:coal", "name": "Уголь", "have": 64, "price": 1}]}),
        "teach" => json!({"kind": "teach", "title": "Ратмир, стражник", "gold": 124, "points": 10, "rows": [
                {"n": 0, "name": "Сила", "now": 25, "next": 30, "points": 5, "gold": 50, "can": true, "why": ""},
                {"n": 1, "name": "Ловкость", "now": 15, "next": 20, "points": 5, "gold": 50, "can": true, "why": ""},
                {"n": 2, "name": "Одноручный меч", "now": "Не обучен", "next": "Ученик", "points": 10, "gold": 200, "can": false, "why": "Не хватает золота: нужно ещё 76"},
                {"n": 3, "name": "Выносливость", "now": 40, "next": 40, "points": 5, "gold": 50, "can": false, "why": "Большему он не научит"}]}),
        "hero" | "wound" => {
            let k = if what == "wound" { 0.63 } else { 1.0 };
            let stat = |name: &str, n: f64| json!({"name": name, "value": (n * k).round(), "base": n});
            json!({"kind": "hero", "title": "Герой", "level": 3, "xp": 210, "xp_next": 400, "points": 10, "gold": 1240, "wound": if what == "wound" { 0.37 } else { 0.0 },
            "stats": [stat("Сила", 25.0), stat("Ловкость", 15.0), stat("Выносливость", 40.0), stat("Воля", 30.0)],
            "skills": [{"name": "Меч", "value": 2}, {"name": "Лук", "value": 1}, {"name": "Охота", "value": 0}, {"name": "Стрельба из лука", "value": 1}],
            "masteries": [{"id": "archery", "name": "Стрельба из лука", "value": 27, "base": 27, "progress": 0.4, "cap": 30, "slowed": false,
                "rank": "Потолок 30 — дальше с учителем", "effect": "+8% к урону стрел", "grade_name": "Ученик",
                "milestones": [{"at": 25, "text": "Тетива не режет пальцы", "unlocked": true}, {"at": 50, "text": "Выстрел с ходу", "unlocked": false},
                    {"at": 75, "text": "Две стрелы разом", "unlocked": false}]},
                {"id": "stealth", "name": "Скрытность", "value": 4, "base": 4, "progress": 0.7, "cap": 10, "slowed": false, "grade": 0}],
            "schools": [{"name": "Огонь", "color": "#e2571b", "rank": "Ученик", "value": 1}, {"name": "Вода", "color": "#2f7fd6", "rank": "Подмастерье", "value": 2},
                {"name": "Земля", "color": "#85704f", "rank": "Незнающий", "value": 0}, {"name": "Воздух", "color": "#b7d9de", "rank": "Незнающий", "value": 0},
                {"name": "Свет", "color": "#f2cf5b", "rank": "Ученик", "value": 1}, {"name": "Тьма", "color": "#54306e", "rank": "Незнающий", "value": 0}],
            "spells": [
                {"id": "common:fireball", "name": "Огненный шар", "about": "Сгусток пламени летит туда, куда смотришь, и поджигает всё сухое. В дождь слабеет.", "school": "Огонь", "color": "#e2571b", "mana": 18, "chosen": true},
                {"id": "common:stream", "name": "Струя воды", "about": "Гасит огонь и сбивает с ног.", "school": "Вода", "color": "#2f7fd6", "mana": 12, "chosen": false},
                {"id": "common:heal", "name": "Лечение", "about": "Затягивает раны. Чем тяжелее рана, тем больше уходит маны.", "school": "Свет", "color": "#f2cf5b", "mana": 25, "chosen": false},
                {"id": "common:decay", "name": "Прах", "about": "Мёртвое дерево и плоть рассыпаются.", "school": "Тьма", "color": "#54306e", "mana": 30, "chosen": false}],
            "quests": [{"title": "Волки у опушки", "goal": "Убить трёх серых волков и вернуться к охотнику: 1 из 3", "done": false, "when": "День 3, вечер"},
                {"title": "Травы для лечебницы", "goal": "Принести пять стеблей речной осоки", "done": false},
                {"title": "Письмо в город", "goal": "", "done": true, "when": "День 2, утро", "result": "Писарь принял письмо и заплатил десять монет"}],
            "heard": ["Говорят, у мельницы ночью видели волка крупнее обычного.", "Кузнец ищет, кто принесёт угля."],
            "notes": ["Кузнец говорит, что стая пришлая и людей не боится.", "У мельницы брод: в дождь его заливает.", "Лекарь принимает и ночью, только стучать надо громче."]})
        }
        "lockpick" => json!({"kind": "lockpick", "title": "Хитрый замок", "level": 2, "step": 2, "total": 5, "picks": 4, "last": "click"}),
        "pickpocket" => json!({"kind": "pickpocket", "title": "Карман · Эмиль", "watched": false, "note": "", "rows": [
                {"n": 0, "item": "common:coin", "name": "Кошель (9 з.)", "risk": "Легко", "tone": "good", "can": true},
                {"n": 1, "item": "common:key_emil", "name": "Ключ писаря", "risk": "Опасно", "tone": "risk", "can": true},
                {"n": 2, "item": "common:old_coin", "name": "Старая монета", "risk": "Нужен навык", "tone": "lock", "can": false}]}),
        "dice" => {
            json!({"kind": "dice", "title": "Кости · Шило", "gold": 92, "bets": [5, 15, 30], "bet": 15, "mine": [4, 2], "theirs": [5, 3], "phase": 1, "outcome": ""})
        }
        "map" => json!({"kind":"map", "tier":"vale", "title":"Карта Долины", "charted":["west"], "extent":340,
            "x":-124, "z":88, "yaw":30, "marks":[
                {"x":-149,"z":47,"name":"Подлужье","kind":"town"},
                {"x":152,"z":-6,"name":"Город","kind":"town"},
                {"x":-175,"z":-195,"name":"Чёрный лес","kind":"place"},
                {"x":104,"z":226,"name":"Рыбаки","kind":"place"}]}),
        "book" => {
            json!({"kind": "book", "title": "О мотыльках и тихом свете", "author": "Заметки хранительницы", "page": 0, "pages": 2, "gained": "", "text": "Лунный мотылёк тянется не к жару, а к спокойному свету. Положи ладонь рядом — сядет сам. Кто спешит, тот ловит одну пыльцу."})
        }
        _ => return Value::Null,
    };
    v["id"] = json!(ID.fetch_add(1, Ordering::Relaxed));
    v
}
