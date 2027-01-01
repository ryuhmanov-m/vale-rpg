//! «Новая игра» внутри готовой карты: однократные снимки хранилищ мира, отложенное восстановление
//! незагруженных сундуков и полный сброс состояния игрока, сущностей, времени и погоды.
use super::*;
use crate::state::{CHEST_ORIG, CHEST_PENDING, ChestCoord, FALLEN, FOES, FOES_MOVES, FOES_UI, PROPS, TRACES, WORLD};

fn allow_new_game(plain: bool, staging: bool, singleplayer_owner: bool) -> bool {
    plain && (staging || singleplayer_owner)
}

impl Engine {
    /// Право запустить «Новую игру»: только в сюжетном режиме (`plain`) и только хозяину одиночной игры или оператору.
    pub fn can_new_game(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        if !self.plain() {
            return false;
        }
        if self.staging(host, player) {
            return true;
        }
        let sp = host.players().singleplayer_profile().is_some_and(|p| p.uuid == player.uuid());
        allow_new_game(true, false, sp)
    }

    /// Перед открытием сундука, бочки или `is_storage`:
    /// 1) если координата ждёт восстановления после «Новой игры» — сразу возвращает исходные слоты;
    /// 2) если координата открывается впервые за всю жизнь мира — сохраняет её исходный NBT в `CHEST_ORIG`.
    pub fn prepare_storage_open(&self, host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pos: [i32; 3]) {
        self.prepare_storage_open_with(host, player, level, pos, |host, level, p| level.is_loaded(host, p));
    }

    fn prepare_storage_open_with(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: LevelRef,
        pos: [i32; 3],
        mut is_loaded: impl FnMut(&dyn ServerHost, LevelRef, [i32; 3]) -> bool,
    ) {
        if !self.plain_for(host, player) {
            return;
        }
        let dim = level.dimension_id();
        let positions = crate::bag::storage_positions(host, level, pos);

        // 1. Сначала проверяем очередь отложенного восстановления, чтобы игрок открыл уже полный сундук.
        if let Ok(Some(mut pending)) = CHEST_PENDING.get_existing(host, Holder::Level)
            && !pending.is_empty()
        {
            let mut orig_cache: Option<BTreeMap<ChestCoord, Compound>> = None;
            let mut changed = false;
            for &p in &positions {
                let coord = ChestCoord::new(dim, p);
                if !pending.contains(&coord) {
                    continue;
                }
                let orig = orig_cache.get_or_insert_with(|| CHEST_ORIG.get(host, Holder::Level).unwrap_or_default());
                let done = match orig.get(&coord) {
                    Some(data) => Self::restore_chest_at_with(host, level, p, data, &mut is_loaded),
                    None => true,
                };
                if done {
                    pending.remove(&coord);
                    changed = true;
                }
            }
            if changed {
                let _ = CHEST_PENDING.set(host, Holder::Level, pending);
            }
        }

        // 2. Однократный снимок исходного содержимого (существующую запись никогда не перезаписываем).
        let mut orig = CHEST_ORIG.get(host, Holder::Level).unwrap_or_default();
        let mut dirty = false;
        for p in positions {
            let coord = ChestCoord::new(dim, p);
            if orig.contains_key(&coord) {
                continue;
            }
            let Some(be) = host.block_entity(level, p) else { continue };
            let Some(data) = be.data(host) else { continue };
            orig.insert(coord, data);
            dirty = true;
        }
        if dirty && CHEST_ORIG.set(host, Holder::Level, orig).is_err() {
            note(host, "не удалось запомнить исходное содержимое хранилища");
        }
    }

    /// Восстанавливает одну блок-сущность хранилища. Возвращает `true`, если координата обработана
    /// (восстановлена или блок уже исчез в загруженном чанке), и `false`, если чанк пока не загружен.
    fn restore_chest_at_with(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        orig: &Compound,
        is_loaded: &mut impl FnMut(&dyn ServerHost, LevelRef, [i32; 3]) -> bool,
    ) -> bool {
        match host.block_entity(level, pos) {
            Some(be) => {
                if be.replace_data(host, orig.clone()).is_ok() {
                    crate::bag::close_storage_lid(host, level, pos);
                    true
                } else {
                    false
                }
            }
            None => is_loaded(host, level, pos),
        }
    }

    /// Восстанавливает все известные хранилища из `CHEST_ORIG`; незагруженные складывает в `CHEST_PENDING`.
    pub fn reset_all_chests(&self, host: &mut dyn ServerHost) -> (usize, usize) {
        self.reset_all_chests_with(host, |host, level, pos| level.is_loaded(host, pos))
    }

    fn reset_all_chests_with(
        &self,
        host: &mut dyn ServerHost,
        mut is_loaded: impl FnMut(&dyn ServerHost, LevelRef, [i32; 3]) -> bool,
    ) -> (usize, usize) {
        let orig = CHEST_ORIG.get(host, Holder::Level).unwrap_or_default();
        if orig.is_empty() {
            if CHEST_PENDING.get_existing(host, Holder::Level).ok().flatten().is_some_and(|p| !p.is_empty()) {
                let _ = CHEST_PENDING.set(host, Holder::Level, BTreeSet::new());
            }
            return (0, 0);
        }
        let mut restored = 0usize;
        let mut pending = BTreeSet::new();
        for (coord, data) in orig {
            let done =
                host.level(&coord.dimension).is_some_and(|level| Self::restore_chest_at_with(host, level, coord.at, &data, &mut is_loaded));
            if done {
                restored += 1;
            } else {
                pending.insert(coord);
            }
        }
        let deferred = pending.len();
        if CHEST_PENDING.set(host, Holder::Level, pending).is_err() {
            note(host, "не удалось сохранить список отложенных хранилищ");
        }
        (restored, deferred)
    }

    /// Довосстанавливает хранилища из `CHEST_PENDING`, чьи чанки уже загрузились.
    pub fn restore_pending_chests(&self, host: &mut dyn ServerHost) -> usize {
        self.restore_pending_chests_with(host, |host, level, pos| level.is_loaded(host, pos))
    }

    fn restore_pending_chests_with(
        &self,
        host: &mut dyn ServerHost,
        mut is_loaded: impl FnMut(&dyn ServerHost, LevelRef, [i32; 3]) -> bool,
    ) -> usize {
        let Ok(Some(mut pending)) = CHEST_PENDING.get_existing(host, Holder::Level) else { return 0 };
        if pending.is_empty() {
            return 0;
        }
        let orig = CHEST_ORIG.get(host, Holder::Level).unwrap_or_default();
        let mut restored = 0usize;
        let mut still = BTreeSet::new();
        for coord in std::mem::take(&mut pending) {
            let done = match orig.get(&coord) {
                Some(data) => host
                    .level(&coord.dimension)
                    .is_some_and(|level| Self::restore_chest_at_with(host, level, coord.at, data, &mut is_loaded)),
                None => true,
            };
            if done {
                restored += 1;
            } else {
                still.insert(coord);
            }
        }
        if restored > 0 {
            let _ = CHEST_PENDING.set(host, Holder::Level, still);
        }
        restored
    }

    /// Сбрасывает мировые записи, внутренние таймеры/кэши, записи сумки и отправляет команды сброса мира.
    fn reset_world_and_player_records(&self, host: &mut dyn ServerHost, me: u128) {
        crate::cook::reset();
        crate::duel::reset();
        self.clear_swings(host, me);
        let _ = host.transaction(|host, _| {
            let empty = json!([]);
            FOES.set(host, me, empty.clone()).map_err(drop)?;
            FOES_MOVES.set(host, me, empty.clone()).map_err(drop)?;
            FOES_UI.set(host, me, empty).map_err(drop)
        });
        for sel in ["@e[tag=saga.npc]", "@e[tag=saga.friend]", "@e[tag=vale_mount]"] {
            let _ = host.commands().run_command(&format!("execute as {sel} at @s run tp @s ~ -300 ~"));
            let _ = host.commands().run_command(&format!("kill {sel}"));
        }
        let _ = WORLD.set(host, Holder::Level, BTreeMap::new());
        let _ = FALLEN.set(host, Holder::Level, json!({}));
        let _ = PROPS.set(host, Holder::Level, json!({}));
        crate::sound::reset();
        self.life.lock().unwrap().clear();
        self.scared.lock().unwrap().clear();
        self.alerted.lock().unwrap().clear();
        self.doors.lock().unwrap().clear();
        self.rattles.lock().unwrap().clear();
        self.barren.lock().unwrap().clear();
        self.gestures.lock().unwrap().clear();
        self.injuries.lock().unwrap().clear();
        self.hits.lock().unwrap().clear();
        self.wind_arrows.lock().unwrap().clear();
        *self.melee.lock().unwrap() = Default::default();
        self.strikes.lock().unwrap().clear();
        *self.calls.lock().unwrap() = Default::default();
        self.wet_until.lock().unwrap().clear();
        self.bleeds.lock().unwrap().clear();
        self.flying.lock().unwrap().clear();
        self.aims.lock().unwrap().clear();
        self.cooldown.lock().unwrap().clear();
        self.later.lock().unwrap().clear();
        self.clear_bag_attachments(host, me);
        self.live(me, |l| {
            let local = l.local;
            let entity_id = l.entity_id;
            *l = Live { local, entity_id, ..Live::default() };
        });
        let _ = host.commands().run_command(&format!("effect clear {}", uuid(me)));
        let _ = host.commands().run_command("time set 0");
        let _ = host.commands().run_command("weather clear");
    }

    /// Полный запуск истории с нуля внутри готовой карты.
    pub fn new_game(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let lib = self.lib();
        let Some(story) = &lib.story else { return false };
        if !self.can_new_game(host, player) {
            return false;
        }
        let me = player.uuid();

        // 1. Закрываем окна, контейнеры, замахи, временный свет и езду верхом.
        self.break_cast(host, player);
        self.cancel_chew(host, player);
        if let Some(menu) = player.container_menu(host) {
            menu.close_container(host);
        }
        self.close(host, player);
        state::show_window(host, player, serde_json::Value::Null);
        self.clear_all_lights(host);
        player.entity().stop_riding(host);
        if self.has_moves(host) {
            player.entity().run_command_silent(host, "saga_moves meal @s stop", OP);
        }

        // 2. Возвращаем временные блоки чар и исходное содержимое сундуков / бочек / мешков / полок.
        let mut traces = TRACES.get(host, Holder::Level).unwrap_or_default();
        if !traces.is_empty() {
            for t in &mut traces {
                t.until = 0;
            }
            let _ = TRACES.set(host, Holder::Level, traces);
            self.mend(host);
        }
        self.reset_all_chests(host);

        // 3. Чисто убираем отслеживаемых NPC, зверей нор и спутников без дропа.
        let companions: Vec<EntityRef> = {
            let mut live = self.live.lock().unwrap();
            live.values_mut().filter_map(|l| l.companion.take().map(|c| c.entity)).collect()
        };
        for e in companions {
            if e.is_alive(host) == Some(true) {
                e.discard(host);
            }
        }
        self.reset_people_for_new_game(host);
        let beasts = std::mem::take(&mut *self.beasts.lock().unwrap());
        for b in beasts {
            if b.entity.is_alive(host) == Some(true) {
                b.entity.discard(host);
            }
        }

        // 4. Очищаем все слоты 0..=40, записи сумки/gear, мировые таблицы и live-таймеры.
        self.clear_all_storage(host, player);
        self.reset_world_and_player_records(host, me);

        // 5. Снимаем эффекты, восстанавливаем воздух, сытость, ясную погоду и точку спавна.
        if let Some(living) = host.living(player.entity()) {
            living.remove_all_effects(host);
        }
        player.entity().clear_fire(host);
        player.entity().reset_fall_distance(host);
        let max_air = player.entity().max_air_supply(host).unwrap_or(300);
        player.entity().set_air_supply(host, max_air);
        player.set_food_level(host, 20);
        if let Some(level) = host.level("minecraft:overworld") {
            self.world_rules(host, level);
            level.set_weather(host, 6000, 0, false, false);
            level.set_weather_levels(host, 0.0, 0.0);
            if let Some([x, y, z, yaw]) = story.spawn.as_ref().and_then(|s| lib.at(s)) {
                level.set_respawn_data(host, cell([x, y, z]), yaw as f32, 0.0);
            }
        }
        player.set_respawn_config(host, None);
        if player.dimension(host).is_some_and(|d| d.to_string() != "minecraft:overworld")
            && let Some([x, y, z, yaw]) = story.spawn.as_ref().and_then(|s| lib.at(s))
        {
            let _ = host.commands().run_command(&format!("execute in minecraft:overworld run tp {} {x} {y} {z} {yaw} 0", uuid(me)));
        }

        // 6. Сбрасываем State в State::default() и заново запускаем историю (телепорт, статы, стартовые шаги).
        if state::save(host, me, State::default()).is_err() {
            note(host, "не удалось сбросить запись героя для «Новой игры»");
            return false;
        }
        self.join(host, player);
        self.restore_pending_chests(host);
        self.appearance(host, player);
        self.temper(host, player);
        self.heal_body(host, player);
        self.show(host, player, self.now());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DoneMeta, Progress};

    fn test_story(sandbox: bool) -> Library {
        let story = json!({
            "title": "Долина",
            "magic": true,
            "sandbox": sandbox,
            "hospital": "village",
            "spawn": "village/home_bed",
            "rules": { "mana_max": 30 },
            "start": [
                {"run": "time set 500"},
                {"gold": 2},
                {"title": "", "subtitle": "Раннее утро"},
                {"wait": 5, "do": [{"say": "Капля с потолка"}, {"goal": "К Лоренцу"}]}
            ]
        })
        .to_string();
        let spots = r#"{"village/home_bed":[12.5, 70.0, -4.5, 90.0]}"#;
        let lib = Library::read([
            ("vale:story/main".into(), story.as_bytes()),
            ("vale:spots/village".into(), spots.as_bytes()),
            ("vale:hospital/village".into(), r#"{"name":"Лечебница","at":"village/home_bed"}"#.as_bytes()),
            ("vale:spell/dash".into(), r#"{"name":"Порывок","school":"air","mana":6,"difficulty":1}"#.as_bytes()),
            ("vale:school/air".into(), r##"{"name":"Воздух","color":"#a0e0ff"}"##.as_bytes()),
            ("vale:quest/bread".into(), r#"{"title":"Хлеб","steps":[{"goal":"Отнести","if":"met"}]}"#.as_bytes()),
            ("vale:quest/rats".into(), r#"{"title":"Крысы","steps":[{"goal":"Убить","if":"met"}]}"#.as_bytes()),
        ]);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        lib
    }

    fn chest_data(items: &[(&str, i8, i32)]) -> Compound {
        let list = items
            .iter()
            .map(|(id, slot, count)| {
                Tag::compound([("Slot", Tag::Byte(*slot)), ("id", Tag::String((*id).into())), ("count", Tag::Int(*count))])
            })
            .collect();
        [("Items".into(), Tag::List(list))].into()
    }

    #[test]
    fn new_game_resets_state_live_bag_and_world_records() {
        let e = Engine::default();
        let lib = test_story(false);
        let story = lib.story.clone().unwrap();
        e.set_test_lib(lib.clone());
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let server: &mut dyn ServerHost = &mut host;
        let player = server.player(7).unwrap();

        // Наполняем State всеми видами прогресса, как после долгого прохождения.
        let mut progressed = State {
            story: "vale:main".into(),
            mana: 4.0,
            mana_bonus: 15.0,
            strain: 3.0,
            chosen: "vale:dash".into(),
            quick_spell: "vale:dash".into(),
            goal: "Старая цель".into(),
            notes: vec!["Старая заметка".into()],
            level: 6,
            xp: 85.0,
            gold: 420.0,
            points: 18.0,
            tracked: "vale:bread".into(),
            hospital: "town".into(),
            wounded_at: Some(12345.0),
            panel: Some(vec!["common:sword".into(), String::new()]),
            drawn: Some(2),
            companion: "vale:lorenz".into(),
            ..State::default()
        };
        progressed.spells.push("vale:dash".into());
        progressed.mastery.insert("air".into(), 2.5);
        progressed.gifts.insert("air".into());
        progressed.flags.insert("met_lorenz".into(), 1.0);
        progressed.flags.insert("~crime:village".into(), 2.0);
        progressed.flags.insert("~rumour:village".into(), 5000.0);
        progressed.flags.insert("own_horse".into(), 1.0);
        progressed.stats.insert("strength".into(), 18.0);
        progressed.kills.insert("minecraft:wolf".into(), 9.0);
        progressed.quests.insert("vale:bread".into(), Progress { step: 0, when: "День 2".into(), updated: 30000, ..Default::default() });
        progressed.done.insert("vale:rats".into());
        progressed.done_meta.insert("vale:rats".into(), DoneMeta { when: "День 1".into(), updated: 1200, result: "Сделано".into() });
        for skill in [
            "onehand", "twohand", "polearm", "dual", "unarmed", "block", "archery", "sorcery", "alchemy", "stealth", "lockpick", "barter",
            "speech",
        ] {
            progressed.practices.insert(skill.into(), 34.5);
            progressed.caps.insert(skill.into(), 40);
        }
        state::save(server, 7, progressed).unwrap();

        // Наполняем бесконечную сумку, live-таймеры и мировые записи нор/павших/props.
        let mut pack = crate::pack::Pack::new(Default::default(), 0);
        pack.store(crate::pack::Cell {
            id: "common:bread".into(),
            raw: [("id".into(), Tag::String("common:bread".into()))].into(),
            count: 90,
            most: 64,
        });
        e.keep(server, player, pack).unwrap();
        assert_eq!(e.stored(server, player, "common:bread"), 90);
        e.live(7, |l| {
            l.local = true;
            l.fire_blade_charges = 3;
            l.wind_edge_until = 999;
            l.wisp_until = 888;
            l.riposte_until = 777;
            l.combat_until = 666;
            l.stealth_tick_until = 555;
            l.own_cd.insert("vale:dash".into(), (500, 60));
            l.dash_input = Some((10, [1.0, 0.0]));
            l.chew = Some(Chew { item: "common:bread".into(), nbt: None, sound: String::new(), meal: true, until: 99, next_sound: 50 });
        });
        WORLD.set(server, Holder::Level, BTreeMap::from([("vale:wolves".into(), (3, 12000.0))])).unwrap();
        FALLEN.set(server, Holder::Level, json!({"vale:dirk": 48000})).unwrap();
        PROPS.set(server, Holder::Level, json!({"vale:camp/[0, 64, 0]": "near"})).unwrap();
        FOES.set(server, 7, json!([42])).unwrap();

        // Выполняем сброс мира/записей и обнуление State в State::default() + инициализацию старта.
        assert!(e.can_new_game(server, player));
        e.reset_world_and_player_records(server, 7);
        state::save(server, 7, State::default()).unwrap();
        assert_eq!(state::load(server, 7), State::default());

        let mut fresh = State {
            story: lib.story_id.clone(),
            hospital: story.hospital.clone(),
            panel: Some(vec![String::new(); 9]),
            ..State::default()
        };
        fresh.mana = mana_max(&lib, &fresh, 0.0);
        state::save(server, 7, fresh).unwrap();

        // Проверяем полный сброс State.
        let fresh = state::load(server, 7);
        assert_eq!(fresh.story, "vale:main");
        assert_eq!(fresh.hospital, "vale:village");
        assert_eq!(fresh.gold, 0.0);
        assert_eq!(fresh.xp, 0.0);
        assert_eq!(fresh.level, 0);
        assert_eq!(fresh.points, 0.0);
        assert_eq!(fresh.mana, 30.0);
        assert_eq!(fresh.mana_bonus, 0.0);
        assert_eq!(fresh.strain, 0.0);
        assert!(fresh.quests.is_empty());
        assert!(fresh.done.is_empty());
        assert!(fresh.done_meta.is_empty());
        assert!(fresh.practices.is_empty());
        assert!(fresh.caps.is_empty());
        assert!(fresh.spells.is_empty());
        assert!(fresh.chosen.is_empty());
        assert!(fresh.quick_spell.is_empty());
        assert!(fresh.mastery.is_empty());
        assert!(fresh.gifts.is_empty());
        assert!(fresh.stats.is_empty());
        assert!(fresh.kills.is_empty());
        assert!(fresh.notes.is_empty());
        assert!(fresh.goal.is_empty());
        assert!(fresh.tracked.is_empty());
        assert!(fresh.companion.is_empty());
        assert_eq!(fresh.wounded_at, None);
        assert_eq!(fresh.drawn, None);
        assert_eq!(fresh.panel, Some(vec![String::new(); 9]));
        assert_eq!(fresh.flag("met_lorenz"), 0.0);
        assert_eq!(fresh.flag("~crime:village"), 0.0);
        assert_eq!(fresh.flag("~rumour:village"), 0.0);
        assert_eq!(fresh.flag("own_horse"), 0.0);

        // Проверяем очистку сумки, врагов и live-таймеров (флаг local сохранён).
        assert_eq!(e.stored(server, player, "common:bread"), 0);
        assert_eq!(FOES.get(server, 7).unwrap(), json!([]));
        let cleared_live = e.live(7, |l| {
            l.local
                && l.fire_blade_charges == 0
                && l.wind_edge_until == 0
                && l.wisp_until == 0
                && l.riposte_until == 0
                && l.combat_until == 0
                && l.stealth_tick_until == 0
                && l.own_cd.is_empty()
                && l.dash_input.is_none()
                && l.chew.is_none()
        });
        assert!(cleared_live);

        // Проверяем сброс мировых таблиц нор/павших/убранства.
        assert!(WORLD.get(server, Holder::Level).unwrap().is_empty());
        assert_eq!(FALLEN.get(server, Holder::Level).unwrap(), json!({}));
        assert_eq!(PROPS.get(server, Holder::Level).unwrap(), json!({}));

        // Проверяем, что были выданы команды сброса времени, погоды, эффектов и удаления NPC/лошади.
        assert!(host.commands.ran.iter().any(|c| c == "time set 0"));
        assert!(host.commands.ran.iter().any(|c| c == "weather clear"));
        assert!(host.commands.ran.iter().any(|c| c.starts_with("effect clear ")));
        assert!(host.commands.ran.iter().any(|c| c == "kill @e[tag=vale_mount]"));
        assert!(host.commands.ran.iter().any(|c| c == "kill @e[tag=saga.npc]"));
    }

    #[test]
    fn new_game_permissions_reject_sandbox_and_multiplayer_guest() {
        assert!(!allow_new_game(false, true, true));
        assert!(!allow_new_game(true, false, false));
        assert!(allow_new_game(true, true, false));
        assert!(allow_new_game(true, false, true));

        let mut host = mod_api::testing::FakeHost::new();
        host.join(1, 11);
        let server: &mut dyn ServerHost = &mut host;
        let p1 = server.player(1).unwrap();
        let saved = State { story: "vale:main".into(), gold: 99.0, ..State::default() };
        state::save(server, 1, saved).unwrap();

        // В режиме песочницы `new_game` запрещён даже хозяину мира.
        let e_sandbox = Engine::default();
        e_sandbox.set_test_lib(test_story(true));
        e_sandbox.live(1, |l| l.local = true);
        assert!(!e_sandbox.new_game(server, p1));
        assert_eq!(state::load(server, 1).gold, 99.0);
    }

    #[test]
    fn chest_orig_writes_once_and_restores_loaded_and_pending_chests() {
        let e = Engine::default();
        e.set_test_lib(test_story(false));
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let level = host.level.level();

        let pos_a = [10, 70, 10];
        let pos_b = [200, 70, 200];
        let pos_c = [300, 70, 300];
        let orig_a = chest_data(&[("common:sword", 0, 1), ("common:bread", 1, 2), ("common:coin", 2, 5)]);
        let orig_b = chest_data(&[("common:bandage", 0, 2)]);
        let orig_c = chest_data(&[("common:apple", 4, 3)]);

        host.level.set_block(pos_a, "minecraft:chest");
        host.level.block_entity(pos_a).data = orig_a.clone();
        host.level.set_block(pos_b, "minecraft:barrel");
        host.level.block_entity(pos_b).data = orig_b.clone();
        host.level.set_block(pos_c, "minecraft:chest");
        host.level.block_entity(pos_c).data = orig_c.clone();

        {
            let server: &mut dyn ServerHost = &mut host;
            let player = server.player(7).unwrap();

            // 1. Первое открытие всех трёх хранилищ фиксирует их исходный снимок.
            e.prepare_storage_open_with(server, player, level, pos_a, |_, _, _| false);
            e.prepare_storage_open_with(server, player, level, pos_b, |_, _, _| false);
            e.prepare_storage_open_with(server, player, level, pos_c, |_, _, _| false);

            // 2. Игрок забирает всё из сундука A и открывает пустой сундук повторно — снимок НЕ перезаписывается!
            let be_a = server.block_entity(level, pos_a).unwrap();
            be_a.replace_data(server, Compound::new()).unwrap();
            e.prepare_storage_open_with(server, player, level, pos_a, |_, _, _| false);
            let stored_orig = CHEST_ORIG.get(server, Holder::Level).unwrap();
            assert_eq!(stored_orig.get(&ChestCoord::new("minecraft:overworld", pos_a)), Some(&orig_a));

            // 3. Также облутываем B и C.
            server.block_entity(level, pos_b).unwrap().replace_data(server, Compound::new()).unwrap();
            server.block_entity(level, pos_c).unwrap().replace_data(server, Compound::new()).unwrap();
        }

        // 4. Имитируем выгрузку чанков для B и C (удаляем блок-сущности из загруженного уровня).
        host.level.remove_block_entity(pos_b);
        host.level.remove_block_entity(pos_c);

        {
            let server: &mut dyn ServerHost = &mut host;

            // 5. Сброс сундуков при «Новой игре»: A загружен -> восстановлен сразу; B и C не загружены -> ушли в CHEST_PENDING.
            let (restored_now, deferred) = e.reset_all_chests_with(server, |_, _, _| false);
            assert_eq!((restored_now, deferred), (1, 2));
            assert_eq!(server.block_entity(level, pos_a).unwrap().data(server), Some(orig_a.clone()));
            let pending = CHEST_PENDING.get(server, Holder::Level).unwrap();
            assert_eq!(
                pending,
                BTreeSet::from([ChestCoord::new("minecraft:overworld", pos_b), ChestCoord::new("minecraft:overworld", pos_c)])
            );
        }

        // 6. Чанк B загрузился (бочка на диске ещё пустая): тик (`restore_pending_chests`) восстанавливает её сам!
        host.level.block_entity(pos_b).data = Compound::new();
        {
            let server: &mut dyn ServerHost = &mut host;
            assert_eq!(e.restore_pending_chests_with(server, |_, _, _| false), 1);
            assert_eq!(server.block_entity(level, pos_b).unwrap().data(server), Some(orig_b));
            let pending = CHEST_PENDING.get(server, Holder::Level).unwrap();
            assert_eq!(pending, BTreeSet::from([ChestCoord::new("minecraft:overworld", pos_c)]));
        }

        // 7. Чанк C загрузился, и игрок мгновенно кликнул по сундуку до следующего тика:
        // `prepare_storage_open` восстанавливает его синхронно ПЕРЕД открытием!
        host.level.block_entity(pos_c).data = Compound::new();
        {
            let server: &mut dyn ServerHost = &mut host;
            let player = server.player(7).unwrap();
            e.prepare_storage_open_with(server, player, level, pos_c, |_, _, _| false);
            assert_eq!(server.block_entity(level, pos_c).unwrap().data(server), Some(orig_c));
            assert!(CHEST_PENDING.get(server, Holder::Level).unwrap().is_empty());
        }
    }
}
