use super::*;
use crate::rules::Rules;

fn lib(files: &[(&str, &str)]) -> Library {
    Library::read(files.iter().map(|(n, t)| (n.to_string(), t.as_bytes())))
}

#[test]
fn a_negative_limit_cannot_reach_clamp() {
    let l = lib(&[("a:stat/test", r#"{"name":"Проверка","max":-1}"#)]);
    assert!(!l.stats.contains_key("test"));
    assert!(l.problems.iter().any(|e| e.contains("max")));
}

#[test]
fn goals_check_their_conditions_and_references() {
    for (path, source, expected) in [
        ("story/main", r#"{"title":"Test","leads":[{"goal":"X"}]}"#, "if"),
        ("story/main", r#"{"title":"Test","leads":[{"if":"!done:gone","goal":"X"}]}"#, "a:gone"),
        ("story/main", r#"{"title":"Test","leads":[{"if":"after_dawn:missing","goal":"X"}]}"#, "a:missing"),
        ("quest/a", r#"{"title":"A","steps":[{"if":"ready","goal":"X","updates":[{"if":"kills:missing","goal":"Y"}]}]}"#, "a:missing"),
        ("quest/a", r#"{"title":"A","steps":[{"if":"den_kills:missing>=4","goal":"X"}]}"#, "a:missing"),
        ("quest/a", r#"{"title":"A","steps":[{"if":"ready","goal":"X","updates":[{"if":"ready","wrong":"Y"}]}]}"#, "wrong"),
    ] {
        let lib = Library::read([(format!("a:{path}"), source.as_bytes())]);
        assert!(lib.problems.iter().any(|message| message.contains(expected)), "{:?}", lib.problems);
    }
}

#[test]
fn reads_a_small_story() {
    let l = lib(&[
        ("a:school/fire", r##"{"name":"Огонь","color":"#ff0000"}"##),
        (
            "a:spell/spark",
            r#"{"name":"Искра","school":"fire","mana":5,"difficulty":1,"do":[{"bolt":{"range":[10,2],"on_entity":[{"damage":[2,1]}]}}]}"#,
        ),
        ("b:scene/hi", r#"{"speaker":"Кто-то","nodes":{"start":{"text":"Привет","answers":[{"text":"Пока"}]}}}"#),
        ("b:npc/man", r#"{"name":"Кто-то","scene":"hi"}"#),
        (
            "b:story/main",
            r#"{"title":"Т","rules":{"mana_max":50},"ranks":["новичок","мастер"],"start":[{"learn":"a:spark"},{"npc":"man","at":[0,64,0]}]}"#,
        ),
    ]);
    assert_eq!(l.problems, Vec::<String>::new());
    assert_eq!(l.rules.mana_max, 50.0);
    assert_eq!(l.npcs["b:man"].scenes[0].1, "b:hi");
    assert_eq!(l.rank(0.9), "новичок");
    assert_eq!(l.rank(4.0), "мастер");
}

#[test]
fn one_broken_file_does_not_hide_the_rest() {
    let l = lib(&[
        ("a:school/fire", r#"{"name":"Огонь"}"#),
        ("a:spell/typo", r#"{"name":"X","school":"fire","mana":5,"difficulty":1,"do":[{"dmage":2}]}"#),
        ("a:spell/lost", r#"{"name":"X","school":"ice","mana":5,"difficulty":1}"#),
        ("a:scene/s", r#"{"nodes":{"start":{"text":"?","answers":[{"text":"!","to":"nowhere"}]}}}"#),
    ]);
    assert!(l.schools.contains_key("fire") && l.spells.contains_key("a:lost"));
    assert_eq!(l.problems.len(), 3, "{:?}", l.problems);
    assert!(l.problems[0].contains("dmage"));
}

#[test]
fn reads_the_new_kinds_and_named_spots() {
    let l = lib(&[
        ("a:school/fire", r#"{"name":"Огонь"}"#),
        ("a:spell/spark", r#"{"name":"Искра","school":"fire","mana":5,"difficulty":1}"#),
        ("a:stat/strength", r#"{"name":"Сила","start":10,"attributes":{"minecraft:attack_damage":0.1}}"#),
        ("a:stat/hunting", r#"{"name":"Охота","kind":"skill"}"#),
        ("b:spots/all", r#"{"village/smithy":[10,64,-3,90],"den":[1.0,64,2.5]}"#),
        ("b:hospital/village", r#"{"name":"Лечебница","at":"village/smithy"}"#),
        (
            "b:beast/wolf",
            r#"{"name":"Волк","entity":"minecraft:wolf","health":20,"damage":4,"xp":30,"gold":[0,3],"loot":[["minecraft:bone",1,0.8,"hunting>=1"]]}"#,
        ),
        ("b:beast/undead", r#"{"match":["zombie","skeleton"],"xp":10}"#),
        ("b:den/wolves", r#"{"beast":"wolf","at":"den","time":"night"}"#),
        ("b:quest/hunt", r#"{"title":"Волки","steps":[{"goal":"Убей волка","if":"kills:wolf>=1","do":[{"gold":10}]}]}"#),
        ("b:area/village", r#"{"name":"Деревня","at":"village/smithy","radius":60,"safe":true}"#),
        (
            "b:npc/smith",
            r#"{"name":"Кузнец","day":[{"from":20,"at":[0,64,0]},{"from":6,"at":"village/smithy","do":"hammer"}],"barks":["Жарко."],
            "trade":{"sell":[{"item":"minecraft:bread","price":5}]},"skin":"common:smith",
            "teach":[{"what":"stat:strength","by":5,"points":5,"gold":50,"max":40},{"what":"spell:a:spark","points":5}]}"#,
        ),
        (
            "b:story/main",
            r#"{"title":"Т","hospital":"village","spawn":"village/smithy","map":{"center":[0,0],"radius":100},"start":[{"quest":"hunt"},{"npc":"smith","at":"den"}]}"#,
        ),
    ]);
    assert_eq!(l.problems, Vec::<String>::new());
    assert_eq!(l.spots["village/smithy"], [10.5, 64.0, -2.5, 90.0]);
    assert_eq!(l.spots["den"], [1.0, 64.0, 2.5, 0.0]);
    assert_eq!(l.quests["b:hunt"].steps[0].conds[0].name, "kills:b:wolf");
    assert_eq!(l.npcs["b:smith"].day[0].from, 6.0);
    assert_eq!(l.npcs["b:smith"].day[0].job, "hammer");
    assert!(l.npcs["b:smith"].nbt.contains("common:smith"));
    assert_eq!(l.beast_of("minecraft:zombie").unwrap().0, "b:undead");
    assert!(l.beasts["b:wolf"].hostile && !l.beasts["b:undead"].hostile);
}

#[test]
fn broken_links_in_the_new_kinds_are_named() {
    let l = lib(&[
        ("b:den/wolves", r#"{"beast":"wolf","at":"nowhere"}"#),
        ("b:npc/man", r#"{"name":"К","at":"lost","teach":[{"what":"stat:luck"}]}"#),
        ("b:quest/q", r#"{"title":"Т","steps":[{"goal":"Ц","if":["done:other","stat.luck>1"]}]}"#),
        ("b:quest/empty", r#"{"title":"Т","steps":[{"goal":"Ц"}]}"#),
    ]);
    let all = l.problems.join("\n");
    for part in ["«nowhere»", "«b:wolf»", "«lost»", "«b:other»", "стата «luck»", "нужно условие if"] {
        assert!(all.contains(part), "нет {part} в:\n{all}");
    }
    assert_eq!(l.problems.len(), 7, "{all}");
}

#[test]
fn living_links_reach_nested_actions_and_activities() {
    let l = lib(&[
        ("t:school/f", r#"{"name":"F","gather":"minecraft:flame"}"#),
        (
            "t:spell/one",
            r#"{"name":"S","school":"f","mana":2,"difficulty":0,"hold":{"every":0.2,"max":2,"mana":1,"do":[{"after":1,"if":"lit:near","do":{"cast":"missing"},"else":{"join":"beast:pet"}}]}}"#,
        ),
        (
            "t:beast/cook",
            r#"{"entity":"minecraft:husk","cast":[{"spell":"lost","range":[1,4],"every":[1,2]}],"throw":{"item":"minecraft:bowl","damage":1,"range":[1,2],"every":[1,2],"do":{"learn":"unknown"}}}"#,
        ),
        (
            "t:den/camp",
            r#"{"beast":"cook","at":[1,1,1],"life":[{"do":"dice","seconds":[2,3],"then":{"do":"sit","at":["a","b"],"seconds":[2,4]}}]}"#,
        ),
        (
            "t:npc/man",
            r#"{"name":"M","day":[{"from":0,"at":[1,1,1],"school":"cold","do":"cast"}],"ally":{"cast":[{"spell":"nada","range":[1,2],"every":[1,2]}]}}"#,
        ),
        ("t:trigger/hit", r#"{"on":"struck","at":"bog","spell":"absent","beast":"bad","if":"with:other","do":{"leave":"friend"}}"#),
        ("t:props/lamps", r#"{"blocks":[{"at":"hill","offset":[1,0,2],"block":"minecraft:candle[lit=false]"}]}"#),
    ]);
    let out = l.problems.join(" ");
    for key in
        ["near", "missing", "pet", "lost", "unknown", "«a»", "«b»", "cold", "nada", "bog", "absent", "bad", "other", "friend", "hill"]
    {
        assert!(out.contains(key), "{key}: {out}");
    }
}

#[test]
fn delayed_condition_is_inside_wait() {
    let l = lib(&[("a:spots/map", r#"{"x":[1,2,3]}"#)]);
    let steps = l.steps(r#"[{"after":2,"if":"lit:x=3","do":{"douse":1},"else":{"light":2}}]"#).unwrap();
    let Step::Wait { seconds, steps } = &steps[0] else { panic!() };
    assert_eq!(*seconds, 2.);
    let Step::If { conds, yes, no } = &steps[0] else { panic!() };
    assert!(conds[0].test(3.) && !conds[0].test(0.));
    assert!(matches!(yes[0], Step::Light { lit: false, .. }) && matches!(no[0], Step::Light { lit: true, .. }));
}

#[test]
fn living_bounds_are_checked() {
    for value in [r#"{"practice":-1}"#, r#"{"practice_cap":1}"#, r#"{"practice":"1"}"#] {
        assert!(!lib(&[("x:rules/a", value)]).problems.is_empty());
    }
    let base = Library::default();
    for src in [
        r#"{"light":1.2}"#,
        r#"{"douse":-1}"#,
        r#"{"ward":2,"seconds":1}"#,
        r#"{"ward":0,"seconds":0}"#,
        r#"{"after":-1,"do":{"light":1}}"#,
    ] {
        assert!(base.steps(src).is_err(), "{src}");
    }
    for field in [r#""heft":3"#, r#""flee":1.1"#, r#""cast":{}"#, r#""throw":{"item":"x","damage":1,"range":[4,2],"every":[1,2]}"#] {
        let src = format!(r#"{{"entity":"a:b",{field}}}"#);
        assert!(!lib(&[("x:beast/f", &src)]).problems.is_empty(), "{src}");
    }
    for field in [
        r#""windup":-1"#,
        r#""master":1.2"#,
        r#""hold":{"every":0,"mana":1,"max":2,"do":{"light":1}}"#,
        r#""hold":{"every":2,"mana":1,"max":1,"do":{"light":1}}"#,
    ] {
        let src = format!(r#"{{"name":"x","school":"f","mana":2,"difficulty":0,{field}}}"#);
        assert!(!lib(&[("x:school/f", r#"{"name":"f"}"#), ("x:spell/q", &src)]).problems.is_empty(), "{src}");
    }
    for field in [
        r#""notice":-1"#,
        r#""alarm":"3""#,
        r#""startle":-2"#,
        r#""mood":"typo""#,
        r#""life":[{"do":"gone","seconds":[1,2]}]"#,
        r#""life":[{"do":"sit","count":0,"seconds":[1,2]}]"#,
    ] {
        let src = format!(r#"{{"beast":"b","at":[1,2,3],{field}}}"#);
        assert!(!lib(&[("x:beast/b", r#"{"entity":"x:b"}"#), ("x:den/q", &src)]).problems.is_empty(), "{src}");
    }
}

#[test]
fn patterns() {
    let p = vec!["*_log".to_string(), "minecraft:oak_*".to_string(), "hay_block".to_string()];
    assert!(matches(&p, "minecraft:birch_log"));
    assert!(matches(&p, "minecraft:oak_planks"));
    assert!(matches(&p, "minecraft:hay_block"));
    assert!(!matches(&p, "minecraft:stone"));
}

#[test]
fn optional_fields_reject_wrong_types_without_losing_other_files() {
    for (kind, key, src) in [
        ("school", "color", r#"{"name":"X","color":4}"#),
        ("rules", "wrong", r#"{"mana_max":1,"wrong":3}"#),
        ("story", "rules", r#"{"title":"X","rules":[]}"#),
        ("story", "rules", r#"{"title":"X","rules":{"pause":"нет"}}"#),
        ("story", "sandbox", r#"{"title":"X","sandbox":"нет"}"#),
        ("story", "magic", r#"{"title":"X","magic":null}"#),
        ("story", "texts", r#"{"title":"X","texts":[]}"#),
        ("story", "center", r#"{"title":"X","map":{"center":[1,"?",2],"radius":1}}"#),
        ("story", "yaw", r#"{"title":"X","start":{"npc":"man","yaw":"0"}}"#),
        ("story", "swap", r#"{"title":"X","start":{"column":1,"swap":{"a":1}}}"#),
        ("npc", "scenes", r#"{"name":"X","scenes":{}}"#),
        ("scene", "answers", r#"{"nodes":{"start":{"answers":false}}}"#),
        ("trigger", "radius", r#"{"on":"check","radius":2}"#),
        ("trigger", "item", r#"{"on":"touch","item":"stick"}"#),
        ("trigger", "once", r#"{"on":"sleep","once":1}"#),
        ("beast", "loot", r#"{"entity":"a:x","loot":{}}"#),
        ("spell", "near", r#"{"name":"X","school":"x","mana":1,"difficulty":1,"near":[]}"#),
        ("focus", "cost", r#"{"item":"x","school":"x","own":{"cost":"0"}}"#),
        ("npc", "count", r#"{"name":"X","trade":{"buy":[{"item":"x","price":3,"count":1.5}]}}"#),
    ] {
        let path = format!("{kind}/bad");
        let lib = Library::read([(format!("a:{path}"), src.as_bytes()), ("a:school/x".into(), br#"{"name":"X"}"#)]);
        assert!(lib.schools.contains_key("x"));
        assert_eq!(lib.rules, Rules::default());
        assert!(lib.problems.iter().any(|e| e.contains(&path) && e.contains(key)), "{src}: {:?}", lib.problems);
    }
}
