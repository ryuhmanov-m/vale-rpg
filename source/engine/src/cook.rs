//! Еда на костре и варка зелий/противоядий/масел у костра и котла.
//! Щелчок по горящему костру или котлу показывает доступную жарку и рецепты (`saga/recipe/*.json`).
//! Работает в историях без песочницы: в песочнице костёр ванильный.
use crate::data::Recipe;
use crate::play::{Engine, colored, distance};
use crate::state;
use crate::windows::Window;
use mod_api::serde_json::json;
use mod_api::*;
use saga_protocol::locale::tr;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Дальше от огня/котла ничего не сваришь.
const NEAR: f64 = 5.0;
/// Сколько тактов жарится первая вещь, каждая следующая и самое большее вся партия.
const FIRST: u64 = 40;
const MORE: u64 = 6;
const LONGEST: u64 = 120;

enum Batch {
    /// Обычная жарка сырого мяса: (сырое, готовое, сколько).
    Roast(Vec<(String, String, u32)>),
    /// Варка по рецепту из `saga/recipe/*.json`.
    Brew(Recipe),
}

struct Cooking {
    station: [i32; 3],
    cauldron: bool,
    batch: Batch,
    ready: u64,
}

/// Кто сейчас жарит или варит. Сырьё забирается, только когда всё готово: уйти можно без потерь.
static COOKS: LazyLock<Mutex<HashMap<u128, Cooking>>> = LazyLock::new(Mutex::default);

fn middle(at: [i32; 3]) -> [f64; 3] {
    [f64::from(at[0]) + 0.5, f64::from(at[1]) + 0.6, f64::from(at[2]) + 0.5]
}

fn time(count: u32) -> u64 {
    (FIRST + MORE * u64::from(count.saturating_sub(1))).min(LONGEST)
}

fn name(host: &dyn ServerHost, id: &str) -> String {
    let (space, path) = id.split_once(':').unwrap_or(("minecraft", id));
    ["item", "block"].iter().find_map(|k| host.translate(&format!("{k}.{space}.{path}"))).unwrap_or_else(|| id.to_string())
}

fn recipe_title(host: &dyn ServerHost, r: &Recipe) -> String {
    if !r.name.is_empty() { r.name.clone() } else { name(host, &r.result) }
}

pub fn cancel(me: u128) {
    COOKS.lock().unwrap().remove(&me);
}

pub fn reset() {
    COOKS.lock().unwrap().clear();
}

impl Engine {
    fn burning(&self, host: &dyn ServerHost, player: PlayerRef, at: [i32; 3]) -> bool {
        let Some(level) = player.level(host) else { return false };
        player.entity().is_alive(host) == Some(true)
            && !self.live(player.uuid(), |l| l.unreadable)
            && level.block(host, at).is_some_and(|b| b.id(host).ends_with("campfire"))
            && level.block_property(host, at, "lit").as_deref() == Some("true")
            && player.entity().position(host).is_some_and(|p| distance(p, middle(at)) <= NEAR)
    }

    fn cauldron_near(&self, host: &dyn ServerHost, player: PlayerRef, at: [i32; 3]) -> bool {
        let Some(level) = player.level(host) else { return false };
        player.entity().is_alive(host) == Some(true)
            && !self.live(player.uuid(), |l| l.unreadable)
            && level.block(host, at).is_some_and(|b| matches!(b.id(host).as_str(), "minecraft:cauldron" | "minecraft:water_cauldron"))
            && player.entity().position(host).is_some_and(|p| distance(p, middle(at)) <= NEAR)
    }

    /// Сырое из сумки, готовое и сколько его: по порядку рецептов.
    fn raw(&self, host: &mut dyn ServerHost, player: PlayerRef) -> Vec<(String, String, u32)> {
        let mut all: Vec<(String, String, u32)> = Vec::new();
        for r in host.recipes_of_type("minecraft:campfire_cooking").iter() {
            let (Some(from), Some(to)) = (r.ingredients.first(), r.results.first()) else { continue };
            let to = to.item().id(host);
            for id in &from.order {
                if all.iter().any(|a| a.0 == *id) {
                    continue;
                }
                let have = self.count_item(host, player, id);
                if have > 0 {
                    all.push((id.clone(), to.clone(), have));
                }
            }
        }
        all
    }

    /// Доступные сейчас рецепты варки для станции (`"fire"` или `"cauldron"`).
    fn brewable(&self, host: &mut dyn ServerHost, player: PlayerRef, station: &str) -> Vec<(String, Recipe)> {
        let lib = self.lib();
        let st = state::load(host, player.uuid());
        let alch = crate::mastery::level_f(&st, "alchemy") as u32;
        lib.recipes
            .iter()
            .filter(|(_, r)| (r.station == "any" || r.station == station) && alch >= r.alchemy)
            .filter(|(_, r)| r.ingredients.iter().all(|(item, &need)| self.count_item(host, player, item) >= need))
            .map(|(id, r)| (id.clone(), r.clone()))
            .collect()
    }

    fn warm_at_fire(&self, host: &mut dyn ServerHost, player: PlayerRef, at: [i32; 3]) {
        let lib = self.lib();
        let clock = self.clock(host, player);
        let st = state::load(host, player.uuid());
        let ready = st.flags.get("~fire_warm").is_none_or(|&t| clock - t >= 2000.0);
        let w = self.wound(host, player, &st);
        if ready {
            state::change(host, player.uuid(), |s| {
                s.flags.insert("~fire_warm".into(), clock);
                let max = crate::hero::mana_max(&lib, s, w);
                s.mana = (s.mana + 6.0).min(max);
            });
            if let Some(l) = host.living(player.entity())
                && let (Some(hp), Some(max_hp)) = (l.health(host), l.max_health(host))
            {
                l.set_health(host, (hp + 4.0).min(max_hp));
            }
            let mut ctx = self.story_ctx(host, player);
            ctx.pos = middle(at);
            self.command(host, &ctx, "playsound minecraft:block.campfire.crackle player @a ~ ~ ~ 0.6 1.0");
            let _ = player.action_bar(host, colored(tr("Тепло от огня согрело руки", "The fire warms your hands"), "#e8b060"));
        } else {
            let _ = player.action_bar(host, colored(tr("Ты уже недавно согрелся у огня", "You're still warm from the fire"), "#c8b890"));
        }
    }

    /// Щелчок по костру. Истина — открылось окно.
    pub fn at_fire(&self, host: &mut dyn ServerHost, player: PlayerRef, at: [i32; 3]) -> bool {
        if !self.burning(host, player, at) || COOKS.lock().unwrap().contains_key(&player.uuid()) {
            return false;
        }
        let raw = self.raw(host, player);
        let recipes = self.brewable(host, player, "fire");
        let lib = self.lib();
        let sneak = player.entity().is_shift_key_down(host).unwrap_or(false);
        if (raw.is_empty() && recipes.is_empty()) || sneak {
            self.warm_at_fire(host, player, at);
            return true;
        }
        let mut answers = Vec::new();
        for (n, (id, _, have)) in raw.iter().enumerate() {
            answers.push(json!({ "n": n, "text": format!("{} ×{have}", name(host, id)), "mark": null }));
        }
        if raw.len() > 1 {
            answers.push(json!({ "n": raw.len(), "text": lib.text("cook_all"), "mark": null }));
        }
        for (i, (_, r)) in recipes.iter().enumerate() {
            let label = recipe_title(host, r);
            let cnt = if r.count > 1 { format!(" ×{}", r.count) } else { String::new() };
            answers.push(json!({ "n": 1000 + i as i64, "text": format!("{}: {label}{cnt}", tr("Сварить", "Brew")), "mark": null }));
        }
        answers.push(json!({ "n": -2, "text": tr("Погреться у огня", "Warm up by the fire"), "mark": null }));
        answers.push(json!({ "n": -1, "text": lib.text("close"), "mark": "end" }));
        self.live(player.uuid(), |l| l.partner = None);
        let items = raw.into_iter().map(|r| (r.0, r.1)).collect();
        let recipe_ids = recipes.into_iter().map(|(id, _)| id).collect();
        let id = self.open(host, player, Window::Cook { fire: at, cauldron: false, items, recipes: recipe_ids });
        let v = json!({ "id": id, "kind": "talk", "title": lib.text("cook"), "npc": null, "text": [lib.text("cook_what")], "answers": answers, "locked": false });
        self.publish_window(host, player, v);
        true
    }

    /// Щелчок ПКМ по котлу (`minecraft:cauldron` / `minecraft:water_cauldron`).
    pub fn at_cauldron(&self, host: &mut dyn ServerHost, player: PlayerRef, at: [i32; 3]) -> bool {
        if !self.cauldron_near(host, player, at) || COOKS.lock().unwrap().contains_key(&player.uuid()) {
            return false;
        }
        let lib = self.lib();
        if lib.recipes.is_empty() {
            return false;
        }
        let recipes = self.brewable(host, player, "cauldron");
        if recipes.is_empty() {
            let _ = player.action_bar(
                host,
                colored(tr("Для варки в котле не хватает трав или выучки", "You lack the herbs or skill to brew anything"), "#c8b890"),
            );
            return true;
        }
        let mut answers = Vec::new();
        for (i, (_, r)) in recipes.iter().enumerate() {
            let label = recipe_title(host, r);
            let cnt = if r.count > 1 { format!(" ×{}", r.count) } else { String::new() };
            answers.push(json!({ "n": 1000 + i as i64, "text": format!("{}: {label}{cnt}", tr("Сварить", "Brew")), "mark": null }));
        }
        answers.push(json!({ "n": -1, "text": lib.text("close"), "mark": "end" }));
        self.live(player.uuid(), |l| l.partner = None);
        let recipe_ids = recipes.into_iter().map(|(id, _)| id).collect();
        let id = self.open(host, player, Window::Cook { fire: at, cauldron: true, items: Vec::new(), recipes: recipe_ids });
        let v = json!({ "id": id, "kind": "talk", "title": tr("Котёл", "Cauldron"), "npc": null, "text": [tr("Что сварить?", "What will you brew?")], "answers": answers, "locked": false });
        self.publish_window(host, player, v);
        true
    }

    /// Выбрано, что жарить/варить (или погреться у огня при `n == -2`).
    pub fn put_on_fire(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        fire: [i32; 3],
        cauldron: bool,
        items: &[(String, String)],
        recipes: &[String],
        n: i64,
    ) {
        self.close(host, player);
        if n == -2 && !cauldron {
            self.warm_at_fire(host, player, fire);
            return;
        }
        let station_ok = if cauldron { self.cauldron_near(host, player, fire) } else { self.burning(host, player, fire) };
        if !station_ok {
            return;
        }
        if n >= 1000 {
            let idx = (n - 1000) as usize;
            let Some(recipe_id) = recipes.get(idx) else { return };
            let lib = self.lib();
            let Some(recipe) = lib.recipes.get(recipe_id).cloned() else { return };
            let st = state::load(host, player.uuid());
            if (crate::mastery::level_f(&st, "alchemy") as u32) < recipe.alchemy
                || !recipe.ingredients.iter().all(|(item, &need)| self.count_item(host, player, item) >= need)
            {
                let _ = player.action_bar(host, colored(tr("Не хватает нужных ингредиентов", "Missing ingredients"), "#d04040"));
                return;
            }
            let ctx = self.story_ctx(host, player);
            self.command(host, &ctx, "saga_moves play gather");
            let _ = player.action_bar(host, colored(tr("Варится…", "Brewing…"), "#e8b060"));
            let ready = self.now() + recipe.time.max(10);
            COOKS.lock().unwrap().insert(player.uuid(), Cooking { station: fire, cauldron, batch: Batch::Brew(recipe), ready });
            return;
        }
        let picked = match usize::try_from(n) {
            Ok(n) if n < items.len() => &items[n..=n],
            Ok(n) if n == items.len() => items,
            _ => return,
        };
        let mut what = Vec::new();
        for (raw, done) in picked {
            let have = self.count_item(host, player, raw);
            if have > 0 {
                what.push((raw.clone(), done.clone(), have));
            }
        }
        let count = what.iter().map(|w| w.2).fold(0, u32::saturating_add);
        if count == 0 {
            return;
        }
        let ctx = self.story_ctx(host, player);
        self.command(host, &ctx, "saga_moves play gather");
        let _ = player.action_bar(host, colored(self.lib().text("cook_wait"), "#e8b060"));
        COOKS
            .lock()
            .unwrap()
            .insert(player.uuid(), Cooking { station: fire, cauldron: false, batch: Batch::Roast(what), ready: self.now() + time(count) });
    }

    /// Каждый такт: шипит, булькает, дымит и доходит до готовности.
    pub fn cooking(&self, host: &mut dyn ServerHost) {
        let all: Vec<(u128, [i32; 3], bool, u64)> =
            COOKS.lock().unwrap().iter().map(|(who, c)| (*who, c.station, c.cauldron, c.ready)).collect();
        let now = self.now();
        for (who, fire, cauldron, ready) in all {
            let player =
                host.player(who).filter(|p| if cauldron { self.cauldron_near(host, *p, fire) } else { self.burning(host, *p, fire) });
            let Some(player) = player else {
                COOKS.lock().unwrap().remove(&who);
                if let Some(p) = host.player(who) {
                    let _ = p.action_bar(host, colored(self.lib().text("cook_left"), "#d04040"));
                }
                continue;
            };
            let mut ctx = self.story_ctx(host, player);
            ctx.pos = middle(fire);
            if now < ready {
                if (ready - now) % 14 == 0 {
                    if cauldron {
                        self.command(host, &ctx, "playsound minecraft:block.brewing_stand.brew player @a ~ ~ ~ 0.25 1.15");
                        self.command(host, &ctx, "particle minecraft:bubble_pop ~ ~0.4 ~ 0.2 0.1 0.2 0.02 5");
                    } else {
                        self.command(host, &ctx, "playsound minecraft:block.fire.extinguish player @a ~ ~ ~ 0.16 1.7");
                        self.command(host, &ctx, "particle minecraft:smoke ~ ~ ~ 0.15 0.1 0.15 0.01 5");
                    }
                }
                continue;
            }
            let Some(done) = COOKS.lock().unwrap().remove(&who) else { continue };
            match done.batch {
                Batch::Roast(items) => {
                    let mut got = Vec::new();
                    for (raw, cooked, n) in items {
                        let Some(food) = self.goods(host, player, &cooked, n) else { continue };
                        if let Some(n) = self
                            .repack(host, player, |p| {
                                let count = p.remove(&raw, n);
                                if count > 0 {
                                    p.stow(crate::pack::Cell { count, ..food });
                                }
                                count
                            })
                            .filter(|n| *n > 0)
                        {
                            got.push(format!("{} ×{n}", name(host, &cooked)));
                        }
                    }
                    if !got.is_empty() {
                        self.tidy(host, player);
                        self.practice(host, player, "alchemy", 0.25);
                        let _ = player.action_bar(host, colored(&got.join(", "), "#a8d070"));
                        self.command(host, &ctx, "playsound minecraft:entity.item.pickup player @a ~ ~ ~ 0.3 0.8");
                    }
                }
                Batch::Brew(recipe) => {
                    let st_now = state::load(host, player.uuid());
                    let save_herb = crate::mastery::has_milestone(&st_now, "alchemy", 75) && self.roll() < 0.35;
                    let saved_herb =
                        if save_herb { recipe.ingredients.keys().find(|k| crate::gear::is_herb_item(k)).cloned() } else { None };
                    let Some(product) = self.goods(host, player, &recipe.result, recipe.count) else { continue };
                    let make = self.workshop_finish(&recipe.result);
                    let Some(product) = crate::workmanship::finish(host, product, make) else { continue };
                    let brewed = self.repack(host, player, |p| {
                        if !recipe.ingredients.iter().all(|(item, &need)| p.count(item) >= need) {
                            return false;
                        }
                        for (item, &need) in &recipe.ingredients {
                            let take = if saved_herb.as_deref() == Some(item.as_str()) { need.saturating_sub(1) } else { need };
                            if take > 0 {
                                p.remove(item, take);
                            }
                        }
                        p.stow(product);
                        true
                    });
                    if brewed == Some(true) {
                        self.tidy(host, player);
                        self.practice(host, player, "alchemy", 0.45);
                        let title = recipe_title(host, &recipe);
                        let suffix = if saved_herb.is_some() { tr(" (трава сбереглась!)", " (herb saved!)") } else { "" };
                        let msg = if recipe.count > 1 { format!("{title} ×{}{suffix}", recipe.count) } else { format!("{title}{suffix}") };
                        let _ = player.action_bar(host, colored(&msg, "#a8d070"));
                        self.command(host, &ctx, "playsound minecraft:block.brewing_stand.brew player @a ~ ~ ~ 0.55 1.1");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Library;

    #[test]
    fn a_big_batch_does_not_take_forever() {
        assert_eq!((time(1), time(2)), (FIRST, FIRST + MORE));
        assert_eq!(time(500), LONGEST);
    }

    #[test]
    fn recipe_json_deserializes_with_defaults_and_validates_station() {
        let lib = Library::read([
            (
                "vale:recipe/heal_brew".into(),
                r#"{"name":"Отвар лечения","ingredients":{"common:singing_grass":2,"common:river_sedge":1},"result":"common:potion_heal","station":"cauldron","alchemy":5}"#
                    .as_bytes(),
            ),
            (
                "vale:recipe/simple_oil".into(),
                r#"{"ingredients":{"common:swamp_mushroom":2},"result":"common:oil_swamp"}"#.as_bytes(),
            ),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let r1 = &lib.recipes["vale:heal_brew"];
        assert_eq!(r1.name, "Отвар лечения");
        assert_eq!(r1.count, 1);
        assert_eq!(r1.station, "cauldron");
        assert_eq!(r1.time, 25);
        assert_eq!(r1.alchemy, 5);
        assert_eq!(r1.ingredients["common:singing_grass"], 2);
        let r2 = &lib.recipes["vale:simple_oil"];
        assert_eq!((r2.station.as_str(), r2.count, r2.time, r2.alchemy), ("any", 1, 25, 0));
    }
}

#[test]
fn leaving_cancels_only_your_fire() {
    let e = Engine::default();
    for me in [21, 22] {
        COOKS.lock().unwrap().insert(me, Cooking { station: [0; 3], cauldron: false, batch: Batch::Roast(vec![]), ready: 99 });
    }
    e.leave(21);
    assert!(!COOKS.lock().unwrap().contains_key(&21));
    assert!(COOKS.lock().unwrap().remove(&22).is_some());
}
