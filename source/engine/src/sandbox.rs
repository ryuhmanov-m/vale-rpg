//! Мир без песочницы: блоки, ремесло, голод и ванильный опыт выключены, следы чар исчезают сами.
use crate::play::{Ctx, Engine};
use crate::state::{PLAIN, TRACES, Trace};
use mod_api::*;
use std::sync::atomic::AtomicBool;

/// То же для экрана: он не читает файлы истории и узнаёт об этом из записи `saga:plain`.
pub static CLIENT_PLAIN: AtomicBool = AtomicBool::new(false);

/// Через сколько тактов блок, изменённый чарами, возвращается.
const FADE: i64 = 200;

/// Окна, в которых вещи создают, чинят и переделывают.
const WORKSHOPS: &[&str] = &[
    "crafting",
    "furnace",
    "blast_furnace",
    "smoker",
    "anvil",
    "enchantment",
    "brewing_stand",
    "loom",
    "cartography_table",
    "grindstone",
    "smithing",
    "stonecutter",
    "crafter_3x3",
    "beacon",
];

/// Ни окружение, ни сам блок не должны заметить подмены: иначе осыплются факелы, потечёт вода, разгорится огонь.
const QUIET: [BlockUpdateFlags; 5] = [
    BlockUpdateFlags::CLIENTS,
    BlockUpdateFlags::KNOWN_SHAPE,
    BlockUpdateFlags::SUPPRESS_DROPS,
    BlockUpdateFlags::SKIP_ON_PLACE,
    BlockUpdateFlags::SKIP_BLOCK_ENTITY_SIDE_EFFECTS,
];

pub fn is_workshop(menu: &str) -> bool {
    WORKSHOPS.contains(&menu.strip_prefix("minecraft:").unwrap_or(menu))
}

/// Блоки, которые щелчок пустой рукой переделывает или съедает (включая декоративные люки).
pub fn is_spoiled_by_hand(block: &str) -> bool {
    let name = block.strip_prefix("minecraft:").unwrap_or(block);
    name.starts_with("potted_")
        || name.ends_with("cake")
        || name.ends_with("_trapdoor")
        || matches!(name, "composter" | "flower_pot" | "chiseled_bookshelf" | "dragon_egg" | "respawn_anchor")
}

/// Украшения, которые в обычной игре снимают и ломают рукой.
pub fn is_decor(kind: &str) -> bool {
    matches!(
        kind,
        "minecraft:item_frame" | "minecraft:glow_item_frame" | "minecraft:painting" | "minecraft:armor_stand" | "minecraft:leash_knot"
    )
}

fn opens(block: &str) -> bool {
    ["_door", "_fence_gate", "_bed"].iter().any(|end| block.ends_with(end))
}

impl Engine {
    /// История идёт без песочницы.
    pub fn plain(&self) -> bool {
        self.lib().story.as_ref().is_some_and(|s| !s.sandbox)
    }

    /// То же для этого игрока: творческий режим живёт по обычным правилам.
    pub fn plain_for(&self, host: &dyn Host, player: PlayerRef) -> bool {
        self.plain() && player.is_creative(host) != Some(true)
    }

    pub fn world_rules(&self, host: &mut dyn ServerHost, level: LevelRef) {
        let plain = self.plain();
        for (rule, value) in [
            ("natural_health_regeneration", !plain),
            ("show_advancement_messages", !plain),
            ("show_death_messages", !plain),
            ("limited_crafting", plain),
            // Взрывы и твари не портят карту; герою от них так же больно.
            ("mob_griefing", !plain),
            // В сюжетном режиме враги приходят из нор и сцен, без ванильных зомби в грозу.
            ("spawn_mobs", !plain),
            ("spawn_monsters", !plain),
        ] {
            level.set_game_rule(host, &format!("minecraft:{rule}"), GameRuleValue::Bool(value));
        }
        level.set_game_rule(host, "minecraft:fire_spread_radius_around_player", GameRuleValue::Int(if plain { 0 } else { 128 }));
        if plain {
            self.purge_stray_vanilla_monsters(host, level);
        }
    }

    /// Бесхозное ванильное чудовище из естественного спавна: не из наших нор, не житель,
    /// не спутник, без сюжетных меток и имени.
    pub fn is_stray_vanilla_monster(&self, host: &dyn ServerHost, e: EntityRef) -> bool {
        if !self.plain() || e.is_alive(host) != Some(true) || e.classification(host) != Some(MobCategory::Monster) {
            return false;
        }
        let Some(kind) = e.kind(host).map(|k| k.id(host)) else { return false };
        let managed = self.is_resident_entity(e)
            || self.is_follower(e.id())
            || self.beasts.lock().unwrap().iter().any(|b| b.entity == e)
            || self.lib().beast_of(&kind).is_some();
        let has_name = e.custom_name(host).ok().flatten().is_some();
        let tags = e.tags(host).unwrap_or_default();
        is_stray_vanilla_monster_kind(true, &kind, crate::people::is_person(host, &kind), managed, has_name, &tags)
    }

    /// Убирает уже заспавнившихся в сохранении бесхозных ванильных чудовищ (без дропа).
    pub fn purge_stray_vanilla_monsters(&self, host: &mut dyn ServerHost, level: LevelRef) {
        if !self.plain() {
            return;
        }
        let Some(entities) = level.all_entities(host) else { return };
        for e in entities {
            if self.is_stray_vanilla_monster(host, e) {
                e.discard(host);
            }
        }
    }

    pub fn appearance(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let plain = self.plain();
        let mut skin = self.lib().story.as_ref().map_or(String::new(), |s| s.hero_skin.clone());
        if skin == "common:textures/entity/hero/hero.png" {
            let code = crate::pack::clothes(host, player.uuid())
                .map(|id| {
                    if id.starts_with("common:work_") {
                        "1"
                    } else if id.starts_with("common:robe_") {
                        "2"
                    } else {
                        "0"
                    }
                })
                .join("");
            if code != "000" {
                skin = format!("common:textures/entity/hero/hero_{code}.png");
            }
        }
        let mark = serde_json::json!({ "plain": plain, "skin": skin });
        if PLAIN.get_existing(host, player.uuid()).ok().flatten().as_ref() != Some(&mark) {
            let _ = PLAIN.set(host, player.uuid(), mark);
        }
    }

    /// Раз в секунду: режим игрока и полная сытость.
    pub fn conform(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        if self.lib().story.is_none() {
            return;
        }
        let plain = self.plain();
        self.appearance(host, player);
        self.temper(host, player);
        match player.game_mode(host) {
            Some(GameMode::Survival) if plain => drop(player.set_game_mode(host, GameMode::Adventure)),
            Some(GameMode::Adventure) if !plain => drop(player.set_game_mode(host, GameMode::Survival)),
            _ => {}
        }
        if plain && player.is_creative(host) != Some(true) {
            self.tidy(host, player);
        }
        if plain && player.food(host).is_some_and(|f| f.level < 20) {
            player.set_food_level(host, 20);
        }
    }

    // ---------- Следы чар ----------

    /// Ставит блок как `setblock`. Чары без песочницы — только на время и не трогая чужих вещей.
    pub fn put(&self, host: &mut dyn ServerHost, ctx: &Ctx, at: [i32; 3], id: &str, how: &str) -> bool {
        let Some(level) = ctx.player.entity().level(host) else { return false };
        let dimension = level.dimension().id(host).unwrap_or_default();
        let same = |t: &Trace| t.at == at && t.dimension == dimension;
        if !ctx.fleeting {
            let [x, y, z] = at;
            // История меняет блок насовсем: прежний след больше не нужен.
            let mut all = TRACES.get(host, Holder::Level).unwrap_or_default();
            if all.iter().any(same) {
                all.retain(|t| !same(t));
                let _ = TRACES.set(host, Holder::Level, all);
            }
            return self.command(host, ctx, &format!("setblock {x} {y} {z} {id} {how}"));
        }
        let (Some(old), Some(new)) = (level.block_state(host, at), host.block_state_id(id)) else { return false };
        if how == "keep" && host.block_states().is_air(old) != Some(true) {
            return false;
        }
        // Высокие цветы и двери стоят из двух половин, сундуки и печи хранят данные.
        let halves = level.block_property(host, at, "half").is_some_and(|h| h == "upper" || h == "lower");
        if halves || opens(&old.block().id(host)) || host.block_states().has_block_entity(old) != Some(false) {
            return false;
        }
        let Some(was) = host.block_state_string(old) else { return false };
        let mut all = TRACES.get(host, Holder::Level).unwrap_or_default();
        let until = level.game_time(host).unwrap_or(0) + FADE;
        match all.iter().position(same) {
            Some(i) if host.block_state_id(&all[i].was) == Some(new) => drop(all.remove(i)),
            Some(i) => all[i].until = until,
            None => all.push(Trace { dimension, at, was, until }),
        }
        // Сначала запись, потом блок: незаписанной подмены быть не может.
        if TRACES.set(host, Holder::Level, all).is_err() {
            return false;
        }
        level.set_block(host, at, new, quiet()).unwrap_or(false)
    }

    /// Возвращает блоки, срок которых вышел. Незагруженные места ждут, занятые живыми — тоже.
    pub fn mend(&self, host: &mut dyn ServerHost) {
        let all = TRACES.get(host, Holder::Level).unwrap_or_default();
        if all.is_empty() {
            return;
        }
        let (before, mut left) = (all.len(), Vec::new());
        for t in all {
            if !self.mended(host, &t) {
                left.push(t);
            }
        }
        if left.len() != before {
            let _ = TRACES.set(host, Holder::Level, left);
        }
    }

    fn mended(&self, host: &mut dyn ServerHost, t: &Trace) -> bool {
        let Some(level) = host.level(&t.dimension) else { return false };
        if level.game_time(host).unwrap_or(0) < t.until || !level.is_loaded(host, t.at) {
            return false;
        }
        // Такого блока больше нет в игре: возвращать нечего.
        let Some(was) = host.block_state_id(&t.was) else { return true };
        if host.block_states().is_air(was) != Some(true) {
            let min = t.at.map(f64::from);
            let inside = level.entities_in(host, min, min.map(|n| n + 1.0)).unwrap_or_default();
            if inside.into_iter().any(|e| host.living(e).is_some()) {
                return false;
            }
        }
        level.block_state(host, t.at) == Some(was) || level.set_block(host, t.at, was, quiet()).is_ok()
    }
}

fn is_stray_vanilla_monster_kind(
    is_monster: bool,
    kind: &str,
    is_person: bool,
    managed: bool,
    has_custom_name: bool,
    tags: &[String],
) -> bool {
    is_monster
        && kind.starts_with("minecraft:")
        && !is_person
        && !managed
        && !has_custom_name
        && !tags.iter().any(|t| t.starts_with("saga."))
}

fn quiet() -> BlockUpdateFlags {
    QUIET.into_iter().fold(BlockUpdateFlags::NONE, |a, b| a | b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workshops_are_closed_and_chests_are_not() {
        assert!(is_workshop("minecraft:crafting") && is_workshop("minecraft:anvil"));
        assert!(!is_workshop("minecraft:generic_9x3") && !is_workshop("minecraft:merchant"));
        assert!(is_spoiled_by_hand("minecraft:potted_fern") && !is_spoiled_by_hand("minecraft:lever"));
        assert!(opens("minecraft:oak_door") && opens("minecraft:red_bed") && !opens("minecraft:oak_log"));
    }

    #[test]
    fn stray_vanilla_monster_filter_spares_story_mobs_people_and_livestock() {
        let none: &[String] = &[];
        let saga = vec!["saga.npc".to_string()];
        // Обычный ванильный зомби/крипер/эндермен без тегов и имени — подлежит зачистке.
        assert!(is_stray_vanilla_monster_kind(true, "minecraft:zombie", false, false, false, none));
        assert!(is_stray_vanilla_monster_kind(true, "minecraft:creeper", false, false, false, none));
        assert!(is_stray_vanilla_monster_kind(true, "minecraft:enderman", false, false, false, none));
        // Домашний скот (не Monster), сюжетные common:*, управляемые норами/людьми, именные и с тегом saga.* — не трогаем.
        assert!(!is_stray_vanilla_monster_kind(false, "minecraft:cow", false, false, false, none));
        assert!(!is_stray_vanilla_monster_kind(true, "common:bandit", false, false, false, none));
        assert!(!is_stray_vanilla_monster_kind(true, "minecraft:zombie", true, false, false, none));
        assert!(!is_stray_vanilla_monster_kind(true, "minecraft:silverfish", false, true, false, none));
        assert!(!is_stray_vanilla_monster_kind(true, "minecraft:zombie", false, false, true, none));
        assert!(!is_stray_vanilla_monster_kind(true, "minecraft:zombie", false, false, false, &saga));
    }
}
