//! Движок сюжетных игр. Сам не знает ни одной истории: всё содержание лежит в файлах
//! `data/<пространство>/saga/…` других модов. Здесь только связь с событиями игры.
mod bag;
mod books;
mod cook;
mod crime;
mod dice;
mod duel;
mod gear;
mod hero;
mod law;
mod locale;
mod look;
mod mastery;
mod pack;
mod people;
mod play;
mod reach;
mod sandbox;
mod sleep;
mod sound;
mod state;
mod wild;
mod windows;
mod workmanship;

pub use saga_content::{cond, data, rules};

use data::On;
use mod_api::serde_json::Value;
use mod_api::*;
use play::ENGINE;
use saga_protocol::locale::tr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct Mod {
    press: OnceLock<ToServer<Press>>,
    talk: OnceLock<ToServer<Talk>>,
    /// Щелчок ушёл на разговор: пока кнопку не отпустят, она больше ничего не делает.
    spoke: AtomicBool,
    casting: AtomicBool,
    look: Mutex<look::Look>,
}

/// Левая кнопка с чарами в руке. Экран сообщает только о ней, остальное решает сервер.
#[derive(PayloadCodec)]
struct Press {
    /// Только что нажата, а не всё ещё зажата.
    fresh: bool,
    released: bool,
}

/// Щелчок по жителю, которого герой выбрал прицелом. Можно ли с ним говорить, решает сервер.
#[derive(PayloadCodec)]
struct Talk {
    entity: i32,
    /// Блок прямо под прицелом, если он ближе жителя: вдруг по нему щёлкает история.
    block: Option<Vec<i32>>,
}

/// Чары нельзя ни выбросить, ни спрятать в мешок.
struct Bound;

#[mod_api::horizon_part]
impl ItemPart for Bound {
    fn on_dropped_by_player(&self, _: &dyn Host, _: &mut OnDroppedByPlayerEvent<'_>) -> Flow {
        Flow::Cancel
    }

    fn can_fit_inside_container_items(&self, _: &dyn LoopContext, event: &mut CanFitInsideContainerItemsEvent<'_>) {
        event.fits = false;
    }
}

/// Ванильные окна, где вещи кладут в ячейки: чарам туда нельзя.
const MENUS: &[&str] = &[
    "generic_9x1",
    "generic_9x2",
    "generic_9x3",
    "generic_9x4",
    "generic_9x5",
    "generic_9x6",
    "generic_3x3",
    "crafter_3x3",
    "hopper",
    "shulker_box",
    "crafting",
    "merchant",
    "anvil",
    "grindstone",
    "furnace",
    "blast_furnace",
    "smoker",
];

#[mod_api::horizon_part]
impl MenuPart for Bound {
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container != MenuContainer::Player && bag::is_spell(host, Some(event.stack)) {
            event.may_place = false;
        }
    }
}

fn plain_client() -> bool {
    sandbox::CLIENT_PLAIN.load(Ordering::Relaxed)
}

struct Files;

impl ServerReloadListener for Files {
    fn prepare(&self, context: &ServerReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        // Здесь только забираем файлы: разбор идёт потом, порциями по тактам (`Engine::digest`).
        let files = context.list().filter_map(|id| Some((id.to_string(), context.read(id)?.to_vec()))).collect();
        Ok(<dyn ReloadApply>::new(move || ENGINE.receive(files)))
    }
}

/// Облики жителей. Игра принимает только заранее названные, поэтому список здесь. Картинка каждого — assets/common/textures/entity/villager/profession/<имя>.png.
const LOOKS: &[&str] = &[
    "alchemist",
    "baker",
    "beggar",
    "child",
    "elder",
    "farmer",
    "fisher",
    "guard",
    "guest",
    "healer",
    "hermit",
    "hunter",
    "innkeeper",
    "librarian",
    "mage",
    "merchant",
    "miller",
    "miner",
    "noble",
    "priest",
    "scout",
    "servant",
    "smith",
    "stablehand",
    "tailor",
    "woodcutter",
    // Люди «Долины»: имя картинки то же, что имя файла персонажа.
    "agna",
    "anton",
    "arno",
    "berta",
    "bruna",
    "dirk",
    "dora",
    "edvin",
    "emil",
    "erna",
    "frida",
    "grann",
    "greta",
    "guard1",
    "guard2",
    "gvido",
    "hanno",
    "helm",
    "holger",
    "ilza",
    "ingra",
    "ivar",
    "iza",
    "jakob",
    "johan",
    "kai",
    "karl",
    "karrak",
    "kim",
    "lena",
    "lio",
    "lorenz",
    "lotta",
    "marta",
    "matis",
    "mouse",
    "nila",
    "odo",
    "ole",
    "orsola",
    "peter",
    "pip",
    "renata",
    "rokka",
    "selma",
    "shilo",
    "tomas",
    "torm",
    "valter",
    "veda",
    "vera",
    "zara",
    "zolt",
];

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let mut payloads = r.payload_handlers();
        let token = payloads.registrar("1").play_to_server_typed::<Press>(PayloadId("saga:press".into()), |press, cx| {
            let Ok(player) = cx.player() else { return Ok(()) };
            let Ok(host) = cx.server_host() else { return Ok(()) };
            if player.entity().is_alive(host) == Some(true) {
                if press.released {
                    ENGINE.release_button(player);
                } else {
                    ENGINE.cast_held(host, player, press.fresh);
                }
            }
            Ok(())
        });
        let _ = self.press.set(token);
        let token = payloads.registrar("1").play_to_server_typed::<Talk>(PayloadId("saga:talk".into()), |talk, cx| {
            let Ok(player) = cx.player() else { return Ok(()) };
            let Ok(host) = cx.server_host() else { return Ok(()) };
            let Some(entity) = host.entity(talk.entity as u32) else { return Ok(()) };
            let block = talk.block.and_then(|b| <[i32; 3]>::try_from(b).ok());
            if player.entity().is_alive(host) == Some(true) && reach::allows(host, player, entity, block) {
                let touched = block.is_some_and(|b| ENGINE.touch(host, player, b));
                if !touched {
                    ENGINE.talk_to(host, player, entity);
                }
            }
            Ok(())
        });
        let _ = self.talk.set(token);
        let spell = r.item_key(bag::SPELL);
        r.item_part(spell, Bound);
        for menu in MENUS {
            r.menu_part(&format!("minecraft:{menu}"), Bound);
        }
    }

    // ---------- Экран ----------

    /// Житель, которого герой выбрал прицелом, считается целью и для подсказки, и для камеры.
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        let busy = host.mapping("key.attack").ok().flatten().is_some_and(|m| m.down);
        let entity = if busy { None } else { reach::aimed(host).map(|a| a.0) };
        let mut now = host.targeting();
        if now.entity != entity && (entity.is_some() || now.entity.is_some_and(|e| reach::is_person(host, e))) {
            (now.entity, now.hit_through_walls) = (entity, entity.is_some());
            host.set_targeting(now);
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let plain = host.local_player().and_then(|p| state::PLAIN.get_existing(host, p.uuid()).ok().flatten());
        let plain = plain.unwrap_or_default();
        sandbox::CLIENT_PLAIN.store(plain["plain"] == Value::Bool(true), Ordering::Relaxed);
        self.look.lock().unwrap().wear(host, plain["skin"].as_str().unwrap_or_default());
    }

    fn resolve_player_skin(&self, _: &dyn ClientHost, event: &mut ResolvePlayerSkinEvent<'_>) {
        if let Some(look) = self.look.lock().unwrap().current() {
            *event.selection = Some(look);
        }
    }

    /// Правая кнопка по жителю начинает разговор; с чарами в руке левая творит, а не бьёт.
    fn client_click_input(&self, host: &mut dyn ClientHost, event: &mut ClientClickInputEvent) -> Option<ClickInput> {
        let player = host.local_player()?;
        let mut input = event.vanilla;
        if input.use_clicks == 0 && !input.use_down {
            self.spoke.store(false, Ordering::Relaxed);
        }
        if !event.held_repeat
            && input.use_clicks > 0
            && host.local_item_use().is_none()
            && let (Some((entity, block)), Some(talk)) = (reach::aimed(host), self.talk.get())
            && !state::foe(host, entity.id())
        {
            let _ = talk.send(host, &Talk { entity: entity.id() as i32, block: block.map(Vec::from) });
            self.spoke.store(true, Ordering::Relaxed);
        }
        let spoke = self.spoke.load(Ordering::Relaxed);
        if spoke {
            (input.use_clicks, input.use_down) = (0, false);
        }
        let held = host.living(player.entity())?.hand_item(host, Hand::Main);
        let casting = bag::is_spell(host, held.as_ref()) && (input.attack_down || input.use_down);
        if !event.held_repeat
            && self.casting.swap(casting, Ordering::Relaxed)
            && !casting
            && let Some(press) = self.press.get()
        {
            let _ = press.send(host, &Press { fresh: false, released: true });
        }
        if !bag::is_spell(host, held.as_ref()) {
            return spoke.then_some(input);
        }
        let fresh = input.attack_clicks > 0;
        if !event.held_repeat
            && (fresh || (input.attack_down && host.millis() / 50 % 3 == 0))
            && let Some(press) = self.press.get()
        {
            let _ = press.send(host, &Press { fresh, released: false });
        }
        (input.attack_clicks, input.attack_down) = (0, false);
        Some(input)
    }

    /// Общий вид мира из мода `common`: всегда лежит поверх ванильных картинок. Спрашивать игру о списке
    /// модов здесь нельзя: наборы ищутся раньше, чем он готов, и движок бы не загрузился.
    fn add_pack_finders(&self, _: HostSide<'_>, event: &mut AddPackFindersEvent<'_>) {
        let Ok(place) = Identifier::parse("common:assets/common/resourcepacks/look") else { return };
        let mut pack = PackRegistration::new(place, PackType::ClientResources, Text::literal("Saga"));
        (pack.always_active, pack.hidden) = (true, true);
        // Мода или папки может не быть: тогда всё выглядит как обычно.
        let _ = event.packs.add_pack_finders(pack);
    }

    fn toast_add(&self, _: &dyn ClientHost, event: &mut ToastAddEvent<'_>) -> Flow {
        if plain_client() && matches!(event.kind, ToastKind::Advancement | ToastKind::Recipe) { Flow::Cancel } else { Flow::Continue }
    }

    // ---------- Без песочницы ----------

    fn container_opened(&self, host: &mut dyn ServerHost, event: &mut ContainerOpenedEvent<'_>) -> Flow {
        let Some(player) = host.player(event.player) else { return Flow::Continue };
        if sandbox::is_workshop(event.kind) && ENGINE.plain_for(host, player) { Flow::Cancel } else { Flow::Continue }
    }

    fn can_eat_with_player(&self, _: &dyn Host, _: &mut CanEatWithPlayerEvent<'_>) -> Option<bool> {
        (ENGINE.plain() || plain_client()).then_some(true)
    }

    fn living_entity_use_item_finish(&self, host: HostSide<'_>, event: &mut LivingEntityUseItemFinishEvent<'_>) {
        if let (HostSide::Server(host), None) = (host, event.entity)
            && let Some(player) = host.players().acting_player()
        {
            ENGINE.eaten(host, player, event.stack);
        }
    }

    fn food_level_changed(&self, _: &mut dyn ServerHost, event: &mut FoodLevelChangedEvent<'_>) -> Flow {
        if ENGINE.plain() {
            event.to = 20;
        }
        Flow::Continue
    }

    fn entity_join_level(&self, host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) -> Flow {
        // Даже если участок выгрузили между защитой и следующим тактом.
        if event.loaded_from_disk
            && let Some(e) = host.entity(event.entity)
        {
            e.remove_tag(host, "saga.stagger");
            if ENGINE.is_stray_vanilla_monster(host, e) {
                return Flow::Cancel;
            }
        }
        let stray = match event.kind {
            "minecraft:experience_orb" => ENGINE.plain(),
            "minecraft:item" => {
                let stack = host.entity(event.entity).and_then(|e| host.item_entity(e)).and_then(|i| i.stack(host));
                bag::is_spell(host, stack.as_ref())
            }
            kind => {
                // Игра называет mob_attack также вторую часть луча, укол иглобрюха и касание дракона.
                if matches!(kind, "minecraft:guardian" | "minecraft:elder_guardian" | "minecraft:pufferfish" | "minecraft:ender_dragon") {
                    ENGINE.melee.lock().unwrap().other.insert(event.entity);
                }
                ENGINE.recognize(host, kind, event.entity);
                false
            }
        };
        if stray { Flow::Cancel } else { Flow::Continue }
    }

    fn player_recipe_discovered(&self, _: &mut dyn ServerHost, _: &mut PlayerRecipeDiscoveredEvent<'_>) -> Flow {
        if ENGINE.plain() { Flow::Cancel } else { Flow::Continue }
    }

    fn farmland_trample(&self, _: &dyn LoopContext, _: &mut FarmlandTrampleEvent) -> Flow {
        if ENGINE.plain() { Flow::Cancel } else { Flow::Continue }
    }

    /// Пока вещь лежит у героя меньше секунды или надета на звере, она тоже не изнашивается.
    fn item_durability_cancel(&self, _: &mut dyn ServerHost, _: &mut ItemDurabilityCancelEvent<'_>) -> Flow {
        if ENGINE.plain() { Flow::Cancel } else { Flow::Continue }
    }

    fn hanging_break(&self, host: &mut dyn ServerHost, event: &mut HangingBreakEvent<'_>) -> Flow {
        let creative = event.player.and_then(|p| host.player(p)).is_some_and(|p| p.is_creative(host) == Some(true));
        if ENGINE.plain() && !creative { Flow::Cancel } else { Flow::Continue }
    }

    // moves посылает взмах из точки глаз и при промахе. Вира по-прежнему только за урон.
    fn play_level_sound_at_position(&self, side: HostSide<'_>, event: &mut PlayLevelSoundAtPositionEvent<'_>) -> Flow {
        let HostSide::Server(host) = side else { return Flow::Continue };
        if *event.source == SoundSource::Players
            && event.sound.to_string() == "minecraft:entity.player.attack.sweep"
            && let Some(p) = host.players().server_players().into_iter().find(|p| {
                p.level(host) == Some(event.level)
                    && p.entity().eye_position(host).is_some_and(|eye| play::distance(eye, event.position) < 0.1)
            })
        {
            ENGINE.threaten(host, p);
        }
        Flow::Continue
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        let Some(player) = host.players().acting_player() else { return Flow::Continue };
        let guarded = sandbox::is_decor(event.kind) && ENGINE.plain_for(host, player);
        if guarded || ENGINE.held_spell(host, player).is_some() { Flow::Cancel } else { Flow::Continue }
    }

    /// Вещью по блоку ничего не переделать: ни костёр, ни горшок, ни улей.
    fn use_item_on_block(&self, host: HostSide<'_>, event: &mut UseItemOnBlockEvent<'_>) -> Flow {
        if event.phase != UsePhase::Block || event.click.stack.is_none() {
            return Flow::Continue;
        }
        let stop = match host {
            HostSide::Server(host) => {
                bag::is_spell(host, event.click.stack) || host.player(event.click.player).is_some_and(|p| ENGINE.plain_for(host, p))
            }
            _ => false,
        };
        if stop { Flow::Cancel } else { Flow::Continue }
    }

    // ---------- Чары не покидают панели ----------

    fn player_container_open(&self, host: &mut dyn ServerHost, event: &mut PlayerContainerOpenEvent<'_>) {
        if let (Some(player), Some(at)) = (host.player(event.player), event.pos) {
            if let Some(level) = player.level(host)
                && bag::is_restorable_storage(host, level, at)
            {
                ENGINE.prepare_storage_open(host, player, level, at);
            }
            bag::turn(host, player, at, true);
        }
        ENGINE.live(event.player, |l| {
            l.chest = None;
            l.chest_id = Some(ENGINE.window_id());
            l.container = event.pos.map(|at| (event.dimension.to_string(), at));
        });
    }

    fn player_container_close(&self, host: &mut dyn ServerHost, event: &mut PlayerContainerCloseEvent<'_>) {
        if let (Some(player), Some(at)) = (host.player(event.player), event.pos) {
            bag::turn(host, player, at, false);
        }
        ENGINE.live(event.player, |l| {
            l.chest = None;
            l.chest_id = None;
            l.container = None;
        });
    }

    fn container_click(&self, host: &mut dyn ServerHost, event: &mut ContainerClickEvent<'_>) -> Flow {
        // Цифра над ячейкой меняет её с панелью.
        let panel = (event.mode == 2)
            .then(|| host.player(event.player))
            .flatten()
            .is_some_and(|p| ENGINE.panel(host, p).iter().any(|(slot, _)| i64::from(*slot) == i64::from(event.button)));
        if panel || bag::is_spell(host, event.carried) || bag::is_spell(host, event.clicked) { Flow::Cancel } else { Flow::Continue }
    }

    // ---------- Сумка ----------

    /// Вещи сменились: порядок наводим в конце такта, до того как их увидит экран.
    fn player_inventory_changed(&self, _: &mut dyn ServerHost, event: &mut PlayerInventoryChangedEvent<'_>) {
        ENGINE.live(event.player, |l| l.untidy = true);
    }

    /// Q и выброс из обычного меню обходят окно вещей. К этому моменту вещь уже снята с руки.
    fn item_toss(&self, host: &mut dyn ServerHost, event: &mut ItemTossEvent) -> Flow {
        let Some(stack) = event.item.stack(host) else { return Flow::Continue };
        let id = stack.item().id(host);
        let player = host.player(event.player);
        let plain = player.is_some_and(|p| ENGINE.plain_for(host, p));
        let is_keepsake = ENGINE.keepsake(host, &id);
        if should_block_toss(&id, is_keepsake, plain) && event.item.return_on_cancel(host) {
            if let (Some(player), Some(msg)) = (player, toss_block_message(&id, is_keepsake, plain)) {
                let _ = player.action_bar(host, play::colored(msg, "#edcb90"));
            }
            return Flow::Cancel;
        }
        // Защита от случайного нажатия Q в бою: оружие, броню, щит и редкие вещи выбрасываем двойным Q.
        let name = id.split_once(':').map_or(id.as_str(), |p| p.1);
        let valuable = law::armed(&id)
            || name.split('_').any(|p| {
                matches!(
                    p,
                    "helmet"
                        | "chest"
                        | "chestplate"
                        | "legs"
                        | "leggings"
                        | "boots"
                        | "shield"
                        | "cloak"
                        | "ring"
                        | "amulet"
                        | "lute"
                        | "lantern"
                        | "lockpick"
                        | "key"
                        | "book"
                        | "note"
                )
            });
        if valuable
            && let Some(player) = host.player(event.player)
            && ENGINE.plain_for(host, player)
        {
            let now = ENGINE.now();
            let confirmed = ENGINE.live(player.uuid(), |l| {
                if l.drop_confirm.as_ref().is_some_and(|(was, until)| was == &id && now <= *until) {
                    l.drop_confirm = None;
                    true
                } else {
                    l.drop_confirm = Some((id.clone(), now + 45));
                    false
                }
            });
            if !confirmed && event.item.return_on_cancel(host) {
                let _ = player
                    .action_bar(host, play::colored(tr("Нажми Q ещё раз, чтобы выбросить", "Press Q again to drop this item"), "#edcb90"));
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    /// Подобранное сразу уходит с панели в сумку, с коротким уведомлением и звуком материала.
    fn item_picked_up_post(&self, host: &mut dyn ServerHost, event: &mut ItemPickedUpPostEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            let left = event.remaining.as_ref().map_or(0, |r| r.count());
            let picked = event.original.count().saturating_sub(left);
            if picked > 0 && ENGINE.plain_for(host, player) {
                let id = event.original.item().id(host);
                let (space, path) = id.split_once(':').unwrap_or(("minecraft", &id));
                let name = host
                    .translate(&format!("item.{space}.{path}"))
                    .or_else(|| host.translate(&format!("block.{space}.{path}")))
                    .unwrap_or_else(|| path.to_string());
                let _ = player.action_bar(host, play::colored(&format!("+{picked} {name}"), "#e8c872"));
                let (snd, vol, pitch) = if id.contains("coin")
                    || id.contains("key_")
                    || id.contains("ring_")
                    || id.contains("amulet")
                    || id.contains("lockpick")
                    || id.contains("gold")
                    || id.contains("nugget")
                {
                    ("minecraft:item.armor.equip_chain", 0.36, 1.35)
                } else if id.contains("potion_") || id.contains("oil_") || id.contains("antidote") || id.contains("bottle") {
                    ("minecraft:item.bottle.fill", 0.32, 1.25)
                } else if id.contains("sword")
                    || id.contains("axe")
                    || id.contains("dagger")
                    || id.contains("mace")
                    || id.contains("shield")
                    || id.contains("iron")
                    || id.contains("ore")
                {
                    ("minecraft:item.armor.equip_iron", 0.35, 1.15)
                } else if id.contains("scroll_")
                    || id.contains("book_")
                    || id.contains("note_")
                    || id.contains("map")
                    || id.contains("paper")
                {
                    ("minecraft:item.book.page_turn", 0.52, 1.05)
                } else {
                    ("minecraft:item.armor.equip_leather", 0.28, 1.1)
                };
                player.play_sound(host, snd, SoundSource::Players, vol, pitch);
            }
            ENGINE.tidy(host, player);
        }
    }

    fn item_picked_up_partial(&self, host: &mut dyn ServerHost, event: &mut ItemPickedUpPartialEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            ENGINE.tidy(host, player);
        }
    }

    /// Команды постановщика: набранные хозяином мира видит только его игра, гостями — только сервер.
    fn command(&self, host: &mut dyn ClientHost, event: &mut CommandEvent<'_>) -> Flow {
        if let Some(me) = host.local_player() {
            ENGINE.live(me.uuid(), |l| l.local = true);
            ENGINE.heard(me.uuid(), event.command);
        }
        Flow::Continue
    }

    fn player_command(&self, _: &mut dyn ServerHost, event: &mut PlayerCommandEvent<'_>) -> Flow {
        // Список игроков сейчас занят: права проверяем при исполнении в конце такта.
        ENGINE.heard(event.player, event.command);
        Flow::Continue
    }

    fn player_swap_hands(&self, host: &mut dyn ServerHost, event: &mut PlayerSwapHandsEvent<'_>) -> Flow {
        let spell = bag::is_spell(host, event.to_main_hand.as_ref()) || bag::is_spell(host, event.to_off_hand.as_ref());
        let shield_right = event.to_main_hand.as_ref().is_some_and(|s| s.item().id(host).contains("shield"));
        if spell || shield_right {
            return Flow::Cancel;
        }
        // Обмен ещё может отменить другой мод (например, F держит защиту).
        // Выбор меняется только по итоговым рукам в конце такта.
        let name = |stack: Option<&ItemStack>| stack.map_or(String::new(), |s| s.item().id(host));
        let pair = (name(event.to_main_hand.as_ref()), name(event.to_off_hand.as_ref()));
        ENGINE.live(event.player, |l| {
            l.swap = Some(pair);
            l.untidy = true;
        });
        Flow::Continue
    }

    // ---------- История ----------

    fn add_server_reload_listeners(&self, _: &dyn Host, event: &mut AddServerReloadListenersEvent<'_>) {
        let (Ok(id), Ok(files)) = (Identifier::parse("saga:content"), FileToIdConverter::json("saga")) else { return };
        event.listeners.add_listener(id, files, Arc::new(Files)).expect("имя saga:content занято только нами");
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickStart { world_running: true } = event.phase {
            ENGINE.parries(host);
        }
        if let ServerTickPhase::ServerTickEnd { world_running: true } = event.phase {
            ENGINE.tick(host);
            ENGINE.cooking(host);
        }
    }

    fn world_save_start(&self, host: &mut dyn ServerHost, _: &mut WorldSaveStartEvent) {
        ENGINE.parries(host);
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _: &mut ServerStoppingEvent) {
        ENGINE.clear_all_lights(host);
    }

    fn server_stopped(&self, host: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        ENGINE.clear_all_lights(host);
        ENGINE.reset();
        cook::reset();
        duel::reset();
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            ENGINE.join(host, player);
        }
    }

    fn player_leaving(&self, host: &mut dyn ServerHost, event: &mut PlayerLeavingEvent<'_>) {
        ENGINE.pause_waits(host, event.player);
        ENGINE.clear_held_light(host, event.player);
        if let Some(p) = host.player(event.player) {
            ENGINE.cancel_chew(host, p);
            ENGINE.break_cast(host, p);
        }
        ENGINE.send_home(host, event.player);
        ENGINE.clear_swings(host, event.player);
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        ENGINE.clear_held_light(host, event.player);
        ENGINE.leave(event.player);
    }

    fn player_changed_dimension(&self, host: &mut dyn ServerHost, event: &mut PlayerChangedDimensionEvent<'_>) {
        ENGINE.clear_held_light(host, event.player);
    }

    fn player_teleported(&self, host: &mut dyn ServerHost, event: &mut PlayerTeleportedEvent<'_>) {
        ENGINE.clear_held_light(host, event.player);
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        ENGINE.clear_held_light(host, event.player);
        if let Some(player) = host.player(event.player) {
            ENGINE.respawn(host, player);
        }
    }

    fn player_move(&self, host: &mut dyn ServerHost, event: &mut PlayerMoveEvent) -> Flow {
        if ENGINE.denied_crossing(host, event) { Flow::Cancel } else { Flow::Continue }
    }

    fn sleep_finished_time(&self, host: &mut dyn ServerHost, event: &mut SleepFinishedTimeEvent<'_>) -> Flow {
        ENGINE.dawn(host, event.dimension);
        Flow::Continue
    }

    // Счётчик спящих нужен, только когда ночуют вместе.
    fn sleep_status_announce(&self, _: &mut dyn ServerHost, event: &mut SleepStatusAnnounceEvent<'_>) -> Flow {
        if event.active == 1 && ENGINE.plain() { Flow::Cancel } else { Flow::Continue }
    }

    fn can_continue_sleeping(&self, _: &mut dyn ServerHost, event: &mut CanContinueSleepingEvent<'_>) -> Option<bool> {
        ENGINE.keep_resting(event)
    }

    fn player_bed_leave(&self, _: &mut dyn ServerHost, event: &mut PlayerBedLeaveEvent<'_>) {
        ENGINE.live(event.player, |l| (l.morning, l.night) = (None, None));
    }

    fn right_click_item(&self, host: HostSide<'_>, event: &mut RightClickItemEvent<'_>) -> Flow {
        let spell = match &host {
            HostSide::Server(host) => bag::is_spell(*host, Some(event.click.stack)),
            HostSide::Client(host) => bag::is_spell(*host, Some(event.click.stack)),
        };
        if spell && event.click.hand == Hand::Main {
            // Щелчок потрачен на чары: щит и еда в другой руке не срабатывают.
            *event.cancellation_result = InteractionResult::Consume;
            if let HostSide::Server(host) = host
                && let Some(player) = host.player(event.click.player)
            {
                ENGINE.cast_held(host, player, false);
            }
            return Flow::Cancel;
        }
        let HostSide::Server(host) = host else { return Flow::Continue };
        let Some(player) = host.player(event.click.player) else { return Flow::Continue };
        let item = event.click.stack.item().id(host);
        if event.click.hand == Hand::Main {
            if item == "common:mud_clod" && ENGINE.toss_distraction(host, player) {
                *event.cancellation_result = InteractionResult::Consume;
                return Flow::Cancel;
            }
            if item == "common:lute" && ENGINE.play_lute(host, player) {
                *event.cancellation_result = InteractionResult::Consume;
                return Flow::Cancel;
            }
            if ENGINE.open_book_item(host, player, &item) || ENGINE.open_map_item(host, player, &item) {
                *event.cancellation_result = InteractionResult::Consume;
                return Flow::Cancel;
            }
            if ENGINE.apply_oil(host, player, None, &item) {
                *event.cancellation_result = InteractionResult::Consume;
                return Flow::Cancel;
            }
        }
        if ENGINE.use_event(host, player, &item) {
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        if event.click.hand == Hand::Main && ENGINE.lib().focuses.values().any(|f| f.item == item) {
            ENGINE.cast(host, player, &item);
        }
        Flow::Continue
    }

    fn left_click_block(&self, host: &mut dyn ServerHost, event: &mut LeftClickBlockEvent) -> Flow {
        if let Some(player) = host.players().acting_player()
            && ENGINE.locked_door(host, player, event.pos, true)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn right_click_block(&self, host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
        // Клиент посылает обычное нажатие, но до ответа сервера не меняет ни одну створку и не шевелит декоративные люки.
        if let HostSide::Client(host) = host {
            let block = host
                .local_player()
                .and_then(|p| p.level(host))
                .and_then(|l| l.block(host, event.click.pos))
                .map(|b| b.id(host))
                .unwrap_or_default();
            if plain_client() && (block.ends_with("_door") || block.ends_with("_trapdoor")) {
                *event.use_block = TriState::False;
                *event.use_item = TriState::False;
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let main_hand = host
                .local_player()
                .and_then(|p| host.living(p.entity()))
                .and_then(|l| l.hand_item(host, Hand::Main))
                .map(|s| s.item().id(host))
                .unwrap_or_default();
            if should_cancel_foliage_click(&block, &main_hand, false) {
                *event.use_block = TriState::False;
                *event.cancellation_result = InteractionResult::Pass;
                return Flow::Cancel;
            }
            return Flow::Continue;
        }
        let HostSide::Server(host) = host else { return Flow::Continue };
        let Some(player) = host.player(event.click.player) else { return Flow::Continue };
        // В боевой стойке взмах оружием забирает moves. Присесть и нажать
        // на дверь с оружием — намеренная попытка взлома и в этом режиме.
        let force = event.click.hand == Hand::Main && player.is_secondary_use_active(host) == Some(true);
        if ENGINE.locked_door(host, player, event.click.pos, force) {
            *event.use_block = TriState::False;
            *event.use_item = TriState::False;
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        let pos = event.click.pos;
        let block = player.level(host).and_then(|l| l.block(host, pos)).map(|b| b.id(host)).unwrap_or_default();
        let main_hand =
            host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Main)).map(|s| s.item().id(host)).unwrap_or_default();
        if event.click.hand != Hand::Main {
            if should_cancel_foliage_click(&block, &main_hand, false) {
                *event.use_block = TriState::False;
                *event.cancellation_result = InteractionResult::Pass;
                return Flow::Cancel;
            }
            return Flow::Continue;
        }
        if ENGINE.locked_storage(host, player, pos) {
            *event.use_block = TriState::False;
            *event.use_item = TriState::False;
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        if let Some(level) = player.level(host)
            && bag::is_restorable_storage(host, level, pos)
        {
            ENGINE.prepare_storage_open(host, player, level, pos);
        }
        // На клиенте нажатие на дверь отменено, чтобы запертая не мигала;
        // поэтому звук обычного открытия/закрытия играем напрямую самому игроку.
        if ENGINE.plain_for(host, player)
            && block.ends_with("_door")
            && block != "minecraft:iron_door"
            && let Some(level) = player.level(host)
        {
            let opened = level.block_property(host, pos, "open").as_deref() == Some("true");
            let sound = if opened { "minecraft:block.wooden_door.close" } else { "minecraft:block.wooden_door.open" };
            player.play_sound(host, sound, SoundSource::Blocks, 0.9, 0.95);
        }
        let story = ENGINE.touch(host, player, pos);
        if should_cancel_foliage_click(&block, &main_hand, story) {
            *event.use_block = TriState::False;
            *event.cancellation_result = InteractionResult::Pass;
            return Flow::Cancel;
        }
        if !story && block.ends_with("campfire") && ENGINE.plain_for(host, player) && ENGINE.at_fire(host, player, pos) {
            // Щелчок потрачен на готовку: то, что в руке, не срабатывает.
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        if !story
            && matches!(block.as_str(), "minecraft:cauldron" | "minecraft:water_cauldron")
            && ENGINE.plain_for(host, player)
            && ENGINE.at_cauldron(host, player, pos)
        {
            *event.cancellation_result = InteractionResult::Consume;
            return Flow::Cancel;
        }
        if sandbox::is_spoiled_by_hand(&block) && ENGINE.plain_for(host, player) {
            *event.use_block = TriState::False;
        }
        Flow::Continue
    }

    fn entity_interact(&self, host: HostSide<'_>, event: &mut EntityInteractEvent<'_>) -> Option<InteractionResult> {
        let host = match host {
            HostSide::Server(host) => host,
            // Щелчок по человеку — разговор. Иначе заодно сработает то, что в руке: чары, еда.
            HostSide::Client(host) => {
                return (event.hand == Hand::Main && people::is_person(host, event.kind) && !state::foe(host, event.entity as u32))
                    .then_some(InteractionResult::Consume);
            }
        };
        let player = host.players().acting_player()?;
        if sandbox::is_decor(event.kind) && (ENGINE.plain_for(host, player) || bag::is_spell(host, event.stack)) {
            return Some(InteractionResult::Fail);
        }
        if event.kind == "minecraft:horse" && ENGINE.plain_for(host, player) {
            let owned = host.entity(event.entity as u32).is_some_and(|e| {
                let tags = e.tags(host).unwrap_or_default();
                if !tags.iter().any(|t| t == "vale_mount" || t.starts_with("vale_mount_")) {
                    return false;
                }
                let pname = player.name(host).unwrap_or_default();
                let specific = tags.iter().find_map(|t| t.strip_prefix("vale_mount_"));
                let owner_match = specific.is_none_or(|who| who == pname);
                owner_match && state::load(host, player.uuid()).flag("own_horse") > 0.0
            });
            if !owned {
                if event.hand == Hand::Main {
                    let _ = player.action_bar(
                        host,
                        play::colored(tr("Чужая лошадь — хозяин не позволит", "The owner won’t let you ride this horse"), "#edcb90"),
                    );
                }
                return Some(InteractionResult::Fail);
            }
        }
        if event.hand != Hand::Main {
            return None;
        }
        let entity = host.entity(event.entity as u32)?;
        ENGINE.talk_to(host, player, entity).then_some(InteractionResult::Success)
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        let Some(dead) = event.entity_ref(host) else { return Flow::Continue };
        let credit = host.living(dead).and_then(|l| l.kill_credit(host));
        // Добыча спутника идёт герою.
        let credit = credit.map(|k| ENGINE.follows(k.id()).and_then(|hero| host.entity(hero)).unwrap_or(k));
        let mut killer = credit.and_then(|k| host.living(k)).and_then(|l| l.player(host));
        // Взрыв крипера, задевший других тварей рядом с героем, засчитываем игроку.
        if killer.is_none()
            && event.source.damage_type.contains("explosion")
            && event.kind != "minecraft:player"
            && !ENGINE.is_resident_entity(dead)
            && let (Some(at), Some(lvl)) = (dead.position(host), dead.level(host))
        {
            killer = host
                .players()
                .server_players()
                .into_iter()
                .filter(|p| p.level(host) == Some(lvl) && p.entity().is_alive(host) == Some(true) && p.is_spectator(host) == Some(false))
                .filter_map(|p| {
                    let pos = p.entity().position(host)?;
                    let d = ((pos[0] - at[0]).powi(2) + (pos[1] - at[1]).powi(2) + (pos[2] - at[2]).powi(2)).sqrt();
                    (d <= 20.0).then_some((p, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(p, _)| p);
        }
        let kind = event.kind.to_string();
        if ENGINE.duel_prevent_death(host, dead)
            || ENGINE.fallen_friend(host, dead)
            || ENGINE.fallen(host, dead, event.source.causing as u32)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        ENGINE.died(host, dead, &kind, killer);
        if let Some(player) = killer {
            ENGINE.happen(host, player, |on| matches!(on, On::Kill(k) if *k == kind));
        }
        Flow::Continue
    }

    fn entity_leave_level(&self, _: &mut dyn ServerHost, event: &mut EntityLeaveLevelEvent<'_>) {
        ENGINE.melee.lock().unwrap().forget(event.entity);
        ENGINE.cooldown.lock().unwrap().retain(|(id, _), _| *id != event.entity);
    }

    /// Прерываем попытку до урона и щита. Штатный ИИ уже выставил свой срок следующей атаки.
    fn living_incoming_damage(&self, _: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        if ENGINE.protects(event.entity as u32, event.source.causing as u32) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if !event.cancelled && ENGINE.melee.lock().unwrap().delay(event) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if halve_berry_bush_damage(event.kind, event.source.damage_type, event.container) {
            return Flow::Continue;
        }
        if event.source.damage_type.ends_with("arrow") {
            let mut factor = ENGINE.arrow_of(event.source.causing as u32);
            if let Some(pid) = ENGINE.player_by_entity(event.source.causing as u32) {
                let (sneaking, arch_lvl, unaware) = ENGINE.live(pid, |l| {
                    l.arrow_hits = l.arrow_hits.saturating_add(1);
                    let unaware = !l.targeting_me.contains(&(event.entity as u32));
                    l.arrow_targets.push((event.entity as u32, l.sneaking, event.source.direct as u32));
                    (l.sneaking, l.archery_lvl, unaware)
                });
                // Веха лука 50: натянутый выстрел пробивает 25% защиты.
                if arch_lvl >= 50 && event.container.original() >= 5.0 {
                    factor *= 1.25;
                }
                // Веха лука 75: скрытный выстрел +35% урона.
                if arch_lvl >= 75 && sneaking && unaware {
                    factor *= 1.35;
                }
            }
            let _ = event.container.scale_original(factor as f32);
        }
        Flow::Continue
    }

    fn living_fall(&self, _: &dyn LoopContext, event: &mut LivingFallEvent<'_>) -> Flow {
        if event.kind == "minecraft:player" && ENGINE.has_no_fall(event.entity) {
            event.distance = 0.0;
            event.multiplier = 0.0;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn arrow_loose(&self, host: &mut dyn ServerHost, event: &mut ArrowLooseEvent<'_>) -> Flow {
        if event.has_ammo
            && event.charge > 0
            && let Some(player) = host.players().acting_player()
        {
            ENGINE.on_arrow_loose(host, player, &mut event.charge);
        }
        Flow::Continue
    }

    fn entity_shoot_bow(&self, host: &mut dyn ServerHost, event: &mut EntityShootBowEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            ENGINE.on_shoot_bow(host, player, event.projectile, event.force);
        }
    }

    /// После настоящего урона возвращаем управление, даже если у огня или
    /// падения нет нападавшего. Отсюда нельзя ни закрывать окна, ни выполнять hit.
    fn living_damage_post(&self, _: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
        if event.container.inflicted() <= 0.0 {
            return;
        }
        if event.kind == "minecraft:player" {
            if event.container.health_damage() > 0. {
                ENGINE.hurt_player(event.entity as u32, event.source, event.container.health_damage());
            } else if event.source.causing > 0 {
                // Удар отражён щитом или парированием: открываем окно контрудара («Клинок дозорного»).
                if let Some(p) = ENGINE.player_by_entity(event.entity as u32) {
                    ENGINE.mark_parry_window(p);
                }
            }
        } else if event.source.causing > 0 {
            let is_arrow = event.source.damage_type.ends_with("arrow");
            let is_magic = event.source.damage_type.contains("magic") || event.source.damage_type.starts_with("saga:");
            ENGINE.hits.lock().unwrap().push((
                event.entity as u32,
                event.source.causing as u32,
                !is_arrow && !is_magic,
                event.container.health_damage(),
            ));
        }
    }

    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) -> Flow {
        if ENGINE.own_loot(event.kind) {
            event.drops.clear();
        }
        event.drops.retain(|d| !bag::is_spell(host, Some(&d.stack)));
        Flow::Continue
    }

    /// В безопасных областях обычные чудовища не появляются; звери нор ставятся движком и сюда не попадают.
    fn finalize_spawn(&self, host: &dyn Host, event: &mut FinalizeSpawnEvent<'_>) -> Flow {
        let natural =
            matches!(event.reason, SpawnReason::Natural | SpawnReason::ChunkGeneration | SpawnReason::Patrol | SpawnReason::Reinforcement);
        let monster = || {
            let kind = host.entity_type_keys().into_iter().find(|k| k.id(host) == event.kind);
            kind.is_some_and(|k| k.category(host) == Some(MobCategory::Monster)) && !people::is_person(host, event.kind)
        };
        if natural && (ENGINE.plain() || ENGINE.is_safe(event.pos)) && monster() {
            event.spawn_cancelled = true;
        }
        Flow::Continue
    }

    /// Звери могут отвечать защитнику, но не охотятся на мирных жителей.
    fn living_change_target(&self, host: &dyn Host, event: &mut LivingChangeTargetEvent<'_>) -> Flow {
        let person = event.new_target.and_then(|t| t.entity().kind(host)).is_some_and(|k| people::is_person(host, &k.id(host)));
        let guard =
            person && event.new_target.is_some_and(|t| t.entity().tags(host).is_some_and(|tags| tags.iter().any(|t| t == "saga.guard")));
        if person && !guard { Flow::Cancel } else { Flow::Continue }
    }

    /// Проверка возможности сна: без людей-«чудовищ», без ложного «слишком далеко» и повторного спама в кровати.
    fn can_player_sleep(&self, host: &mut dyn ServerHost, event: &mut CanPlayerSleepEvent<'_>) {
        ENGINE.can_player_sleep(host, event);
    }

    /// Просыпаются в лечебнице, поэтому кровать точки возрождения не ставит и не сообщает о ней.
    fn player_set_spawn(&self, host: &mut dyn ServerHost, event: &mut PlayerSetSpawnEvent<'_>) -> Flow {
        let bed = !event.forced && ENGINE.plain() && ENGINE.bed(host, event.player).is_some();
        if bed { Flow::Cancel } else { Flow::Continue }
    }

    fn player_respawn_position(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnPositionEvent<'_>) {
        if let Some([x, y, z, _]) = ENGINE.bed(host, event.player.uuid()) {
            *event.level = LevelDimension::Overworld;
            *event.position = [x, y, z];
        }
    }

    fn register_villager_professions(&self, _: &RegistrationContext, event: &mut RegisterVillagerProfessionsEvent<'_>) {
        for look in LOOKS {
            let Ok(key) = Identifier::from_parts("common", look) else { continue };
            event.professions.register(ProfessionDefinition {
                key: ProfessionKey(key),
                workstations: vec![],
                held_poi: vec![],
                acquirable_poi: vec![],
                requested_items: vec![],
                secondary_blocks: vec![],
                work_sound: None,
                trades: vec![],
            });
        }
    }

    /// Кнопки запасных окон Майнкрафта: внутри то же, что присылает мод экрана.
    fn custom_click_action(&self, host: &mut dyn ServerHost, event: &mut CustomClickActionEvent<'_>) -> Flow {
        if event.id != "saga:ui" {
            return Flow::Continue;
        }
        if let (Some(player), Some(Tag::String(press))) = (host.player(event.player), event.payload.and_then(|p| p.get("ui")))
            && let Ok(press) = press.to_string()
        {
            ENGINE.ui(host, player, &press);
        }
        Flow::Cancel
    }

    /// Команды для постановки и проверки истории, а ещё для функций и командных блоков.
    fn register_commands(&self, _: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        for usage in [
            "saga check",
            "saga status",
            "saga view",
            "saga window",
            "saga bag",
            "saga fine",
            "saga ticks",
            "saga dens",
            "saga sounds",
            "saga pardon <area:id>",
            "saga do <steps:text>",
            "saga restart",
            "saga scene <scene:id>",
            "saga npc <npc:id>",
            "saga learn <spell:id>",
            "saga learn_all",
            "saga mana <amount:number>",
            "saga mastery <school:word> <value:number>",
            "saga flag <flag:word> <value:number>",
        ] {
            event.commands.push(Command::op(usage, 2));
        }
        // Окна и клавиши: доступно всем, поэтому проверяется каждое слово.
        event.commands.push(Command::new("saga ui <press:text>"));
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        let c = event.command;
        if c.literals.first().map(String::as_str) != Some("saga") {
            return Flow::Continue;
        }
        let what = c.literals.get(1).map(String::as_str).unwrap_or_default();
        let lib = ENGINE.lib();
        if what == "check" {
            let line = if lib.problems.is_empty() {
                format!("История «{}»: ошибок нет", lib.story.as_ref().map_or("—", |s| &s.title))
            } else {
                lib.problems.join("\n")
            };
            let _ = host.commands().feedback(Text::literal(line));
            return Flow::Cancel;
        }
        if what == "ui" {
            if let (Some(player), Some(CommandArgumentValue::String(press))) = (c.player(), c.argument("press")) {
                ENGINE.ui(host, player, press);
            }
            return Flow::Cancel;
        }
        let by_entity = c.entity.and_then(|e| host.living(e)).and_then(|l| l.player(host));
        let Some(player) = by_entity.or(c.player()) else {
            let _ = host.commands().failure(Text::literal("Нужен игрок: execute as <игрок> run saga …"));
            return Flow::Cancel;
        };
        let word = |name: &str| match c.argument(name) {
            Some(CommandArgumentValue::String(s)) => s.clone(),
            Some(CommandArgumentValue::Id(i)) => i.to_string(),
            _ => String::new(),
        };
        let number = |name: &str| match c.argument(name) {
            Some(CommandArgumentValue::Number(n)) => *n,
            Some(CommandArgumentValue::Integer(n)) => f64::from(*n),
            _ => 0.0,
        };
        let me = player.uuid();
        let ctx = ENGINE.story_ctx(host, player);
        let mut found = true;
        match what {
            // Всё, что игра помнит об игроке: для отладки истории.
            "status" => {
                let s = state::load(host, me).to_json().to_string();
                let _ = host.commands().feedback(Text::literal(s));
                return Flow::Cancel;
            }
            "sounds" => return sound::report(host),
            "dens" => {
                let report = ENGINE.den_report(host);
                let _ = host.commands().feedback(Text::literal(report.to_string()));
                return Flow::Cancel;
            }
            "ticks" => {
                let afraid = lib.npcs.keys().filter(|id| ENGINE.afraid(id)).count();
                let times = host.tick_times();
                let swings = state::SWINGS.get_existing(host, me).ok().flatten();
                let foes = state::FOES.get_existing(host, me).ok().flatten();
                let data =
                    mod_api::serde_json::json!({"nanos": times, "afraid": afraid, "tick": ENGINE.now(), "swings":swings, "foes":foes});
                let _ = host.commands().feedback(Text::literal(data.to_string()));
                return Flow::Cancel;
            }
            "fine" => {
                let v = mod_api::serde_json::json!(ENGINE.fines(host, player));
                let _ = host.commands().feedback(Text::literal(v.to_string()));
                return Flow::Cancel;
            }
            "pardon" => {
                let area = word("area");
                found = lib.areas.contains_key(&area);
                if found {
                    ENGINE.pardon(host, player, &area);
                }
            }
            "bag" => {
                let v = ENGINE.list(host, player).to_string();
                let _ = host.commands().feedback(Text::literal(v));
                return Flow::Cancel;
            }
            "view" | "window" => {
                let record = if what == "view" { &state::VIEW } else { &state::WINDOW };
                let v = record.get_existing(host, me).ok().flatten().unwrap_or(Value::Null);
                let _ = host.commands().feedback(Text::literal(v.to_string()));
                return Flow::Cancel;
            }
            "do" => match lib.steps(&word("steps")) {
                Ok(steps) => ENGINE.run(host, &ctx, &steps),
                Err(e) => {
                    let _ = host.commands().failure(Text::literal(e));
                    return Flow::Cancel;
                }
            },
            "restart" => {
                state::change(host, me, |s| s.story.clear());
                ENGINE.join(host, player);
            }
            "scene" => {
                found = lib.scenes.contains_key(&word("scene"));
                ENGINE.scene(host, &ctx, &word("scene"));
            }
            "npc" => {
                found = lib.npcs.contains_key(&word("npc"));
                ENGINE.npc(host, &ctx, &word("npc"), c.position, f64::from(c.rotation[0]) + 180.0);
            }
            "learn" => {
                found = lib.spells.contains_key(&word("spell"));
                if found {
                    state::change(host, me, |s| s.learn(&word("spell")));
                }
            }
            "learn_all" => state::change(host, me, |s| lib.spells.keys().for_each(|id| s.learn(id))),
            "mana" => state::change(host, me, |s| s.mana = number("amount")),
            "mastery" => {
                found = lib.schools.contains_key(&word("school"));
                if found {
                    state::change(host, me, |s| {
                        s.mastery.insert(word("school"), number("value"));
                    });
                }
            }
            "flag" => state::change(host, me, |s| {
                s.flags.insert(word("flag"), number("value"));
            }),
            _ => return Flow::Continue,
        }
        let _ = if found {
            host.commands().feedback(Text::literal("Готово"))
        } else {
            host.commands().failure(Text::literal("Такого нет в файлах истории"))
        };
        Flow::Cancel
    }
}

fn is_sweet_berry_bush_damage(damage_type: &str) -> bool {
    let key = damage_type.split_once(':').map_or(damage_type, |(_, path)| path);
    key.eq_ignore_ascii_case("sweet_berry_bush") || key.eq_ignore_ascii_case("sweetBerryBush")
}

/// Режет входящий урон игроку от ягодных кустов ровно вдвое.
fn halve_berry_bush_damage(kind: &str, damage_type: &str, container: &mut DamageContainer) -> bool {
    if kind == "minecraft:player" && is_sweet_berry_bush_damage(damage_type) {
        let _ = container.scale_original(0.5);
        return true;
    }
    false
}

/// Оружие ближнего боя или лук/арбалет в активной руке, с которым кусты и трава не должны перехватывать ПКМ.
fn is_weapon_for_bush_bypass(item_id: &str) -> bool {
    gear::is_melee_weapon(item_id)
        || (law::armed(item_id)
            && item_id.split_once(':').map_or(item_id, |(_, name)| name).split('_').any(|p| matches!(p, "bow" | "crossbow")))
}

/// Кусты, трава, папоротники и цветы, не являющиеся интерактивными объектами боя.
fn is_combat_foliage(block_id: &str) -> bool {
    let name = block_id.strip_prefix("minecraft:").unwrap_or(block_id);
    name.ends_with("_bush")
        || name.ends_with("_grass")
        || name.ends_with("_fern")
        || name.ends_with("_tulip")
        || name.ends_with("_flower")
        || name.ends_with("_vines")
        || name.ends_with("_vines_plant")
        || matches!(
            name,
            "grass"
                | "fern"
                | "bush"
                | "vine"
                | "seagrass"
                | "tall_seagrass"
                | "glow_lichen"
                | "hanging_roots"
                | "sugar_cane"
                | "pink_petals"
                | "wildflowers"
                | "leaf_litter"
                | "dandelion"
                | "poppy"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "torchflower"
                | "closed_eyeblossom"
                | "open_eyeblossom"
                | "sunflower"
                | "lilac"
                | "peony"
                | "pitcher_plant"
        )
}

fn should_cancel_foliage_click(block_id: &str, main_hand_item: &str, has_story_trigger: bool) -> bool {
    !has_story_trigger && is_combat_foliage(block_id) && is_weapon_for_bush_bypass(main_hand_item)
}

/// Защита уникальных карт (`is_map_item`) и квестовых/сюжетных вещей (`keepsake`) от случайного выброса по Q.
fn should_block_toss(id: &str, is_keepsake: bool, plain: bool) -> bool {
    is_keepsake || (plain && windows::is_map_item(id))
}

fn toss_block_message(id: &str, is_keepsake: bool, plain: bool) -> Option<&'static str> {
    if !plain || id == bag::SPELL {
        return None;
    }
    if windows::is_map_item(id) {
        Some(tr("Карту нельзя выбросить", "You can’t drop the map"))
    } else if is_keepsake {
        Some(tr("Важную вещь нельзя выбросить", "You can’t drop a quest item"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toss_blocks_maps_and_quest_items_but_allows_bread() {
        // В plain уникальные карты защищены от случайного выброса по Q.
        for map in ["common:map", "common:map_village", "common:map_wilds"] {
            assert!(should_block_toss(map, false, true));
            assert_eq!(toss_block_message(map, false, true), Some("Карту нельзя выбросить"));
            assert!(!should_block_toss(map, false, false));
        }

        // Квестовые предметы (#common:quest / #saga:quest) защищены всегда.
        assert!(should_block_toss("common:shore_letter", true, true));
        assert_eq!(toss_block_message("common:shore_letter", true, true), Some("Важную вещь нельзя выбросить"));
        assert!(should_block_toss("common:tax_roll", true, false));
        assert_eq!(toss_block_message(bag::SPELL, true, true), None);

        // Обычные предметы вроде хлеба или кленового листа по-прежнему можно выбрасывать (smoke.py «выброшен один»).
        assert!(!should_block_toss("minecraft:bread", false, true));
        assert!(!should_block_toss("common:maple_leaf", false, true));
        assert_eq!(toss_block_message("minecraft:bread", false, true), None);
    }

    #[test]
    fn sweet_berry_bush_damage_is_halved_for_player_only() {
        let mut dmg = DamageContainer::new(1.0);
        assert!(halve_berry_bush_damage("minecraft:player", "minecraft:sweet_berry_bush", &mut dmg));
        assert!((dmg.original() - 0.5).abs() < 1e-6);

        let mut camel = DamageContainer::new(2.0);
        assert!(halve_berry_bush_damage("minecraft:player", "sweetBerryBush", &mut camel));
        assert!((camel.original() - 1.0).abs() < 1e-6);

        // Для других существ и других источников урона — без изменений.
        let mut mob = DamageContainer::new(1.0);
        assert!(!halve_berry_bush_damage("minecraft:wolf", "minecraft:sweet_berry_bush", &mut mob));
        assert!((mob.original() - 1.0).abs() < 1e-6);

        let mut arrow = DamageContainer::new(4.0);
        assert!(!halve_berry_bush_damage("minecraft:player", "minecraft:arrow", &mut arrow));
        assert!((arrow.original() - 4.0).abs() < 1e-6);
    }

    #[test]
    fn foliage_right_click_is_cancelled_with_weapon_but_allowed_barehanded_or_for_story() {
        // Оружие ближнего боя и лук не собирают ягоды и не цепляются за траву/папоротники/цветы.
        assert!(should_cancel_foliage_click("minecraft:sweet_berry_bush", "common:sword_iron", false));
        assert!(should_cancel_foliage_click("minecraft:sweet_berry_bush", "common:dagger", false));
        assert!(should_cancel_foliage_click("minecraft:sweet_berry_bush", "minecraft:bow", false));
        assert!(should_cancel_foliage_click("minecraft:sweet_berry_bush", "common:bow_hunter", false));
        assert!(should_cancel_foliage_click("minecraft:short_grass", "common:axe_iron", false));
        assert!(should_cancel_foliage_click("minecraft:fern", "common:spear", false));
        assert!(should_cancel_foliage_click("minecraft:poppy", "minecraft:crossbow", false));

        // Пустой рукой, едой или миской (не лук!) по-прежнему можно спокойно собирать ягоды.
        assert!(!should_cancel_foliage_click("minecraft:sweet_berry_bush", "", false));
        assert!(!should_cancel_foliage_click("minecraft:sweet_berry_bush", "common:bread", false));
        assert!(!should_cancel_foliage_click("minecraft:sweet_berry_bush", "minecraft:bowl", false));

        // Сюжетный триггер на цветке/кусте и обычные интерактивные блоки не затрагиваются.
        assert!(!should_cancel_foliage_click("minecraft:sweet_berry_bush", "common:sword_iron", true));
        assert!(!should_cancel_foliage_click("minecraft:oak_door", "common:sword_iron", false));
        assert!(!should_cancel_foliage_click("minecraft:chest", "minecraft:bow", false));
    }
}
