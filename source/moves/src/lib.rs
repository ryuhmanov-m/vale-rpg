//! Ближний бой и движения. Правила — fight.json, движения — clips/*.json.
//! Экран показывает удар сразу по нажатию, а попадания и урон решает сервер.
mod ambient;
mod beast;
mod blast;
mod cast;
mod client;
mod clip;
mod crowd;
mod draw;
mod eyes;
mod fight;
mod first;
mod gear;
mod kinetic;
#[cfg(test)]
mod law;
mod legs;
mod lifetime;
mod parry;
mod rig;
mod server;
mod skin;
mod sound;
mod watch;

use client::CLIENT;
use mod_api::serde_json::{self, Value};
use mod_api::*;
use server::SERVER;
use std::sync::{Arc, OnceLock};

/// Просьба ударить. Байт бывшего номера удара теперь отличает щелчок от удержания.
#[derive(PayloadCodec)]
pub struct StrikeAsk {
    heavy: bool,
    side: u8,
    pressed: u8,
}

/// Поднять или опустить защиту.
#[derive(PayloadCodec)]
pub struct Guard {
    on: bool,
}

/// Точка встречи оружия с защитой. Одна для обеих камер и зрителей.
#[derive(PayloadCodec)]
pub struct Sparks {
    entity: i32,
    x: f64,
    y: f64,
    z: f64,
}

/// Сущность начала движение. `own` — показать и самому герою: свой удар он уже видит.
#[derive(PayloadCodec)]
pub struct Show {
    entity: i32,
    what: String,
    speed: f32,
    own: bool,
}

/// Сущность держит позу; пусто — отпустила.
#[derive(PayloadCodec)]
pub struct Hold {
    entity: i32,
    what: String,
}

/// Удар дошёл до цели или до воздуха.
#[derive(PayloadCodec)]
pub struct Contact {
    entity: i32,
    heavy: bool,
    pause: f32,
    targets: Vec<i32>,
}

/// Блоки, которые трогают по сюжету: правый щелчок по ним — дело, а не удар.
#[derive(PayloadCodec)]
pub struct UseBlocks {
    like: Vec<String>,
}

/// Картинка облика героя из истории: руке в первом лице нужна именно картинка из файла.
#[derive(PayloadCodec)]
pub struct Skin {
    entity: i32,
    picture: String,
}

/// Клиент Horizon не читает экипировку чужого существа через LivingRef.
#[derive(PayloadCodec)]
pub struct Equip {
    entity: i32,
    item: String,
}

/// Временная еда или питьё в руке (например, из сумки): какой предмет показать и сколько тактов.
#[derive(PayloadCodec)]
pub struct Meal {
    entity: i32,
    kind: String,
    item: String,
    ticks: u16,
}

pub struct Links {
    equip: ToClient<Equip>,
    meal: ToClient<Meal>,
    strike: ToServer<StrikeAsk>,
    guard: ToServer<Guard>,
    show: ToClient<Show>,
    sparks: ToClient<Sparks>,
    hold: ToClient<Hold>,
    contact: ToClient<Contact>,
    blocks: ToClient<UseBlocks>,
    skin: ToClient<Skin>,
}

pub static LINKS: OnceLock<Links> = OnceLock::new();

fn current(cx: &mut dyn IPayloadContext, entity: i32) -> bool {
    cx.client_host().is_ok_and(|host| lifetime::watch(host, entity as u32))
}

fn local(cx: &mut dyn IPayloadContext) -> Option<u32> {
    cx.client_host().ok()?.local_player().map(|p| p.entity().id())
}

fn flinch(host: &dyn ClientHost, victim: EntityRef, from: EntityRef, power: f32) {
    if let (Some(a), Some(b)) = (victim.position(host), from.position(host))
        && lifetime::watch(host, victim.id())
    {
        let yaw = (-(b[0] - a[0])).atan2(b[2] - a[2]).to_degrees() as f32;
        draw::order(victim.id(), draw::Order::Flinch { yaw, power });
    }
}

/// Читает, какие блоки трогают по сюжету (`trigger` с `"on": "touch"`).
struct Touch;

impl ServerReloadListener for Touch {
    fn prepare(&self, context: &ServerReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let blocks = context
            .list()
            .filter_map(|id| serde_json::from_slice::<Value>(context.read(id)?).ok())
            .filter(|t| t["on"] == "touch")
            .filter_map(|t| t["block"].as_str().map(|b| b.trim_start_matches("minecraft:").to_string()))
            .filter(|b| !b.is_empty())
            .collect();
        Ok(<dyn ReloadApply>::new(move || SERVER.set_touch(blocks)))
    }
}

/// Облик героя: движок одевает только третье лицо, а руки перед глазами рисуем мы.
struct Story;

impl ServerReloadListener for Story {
    fn prepare(&self, context: &ServerReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let skin = context
            .list()
            .filter_map(|id| serde_json::from_slice::<Value>(context.read(id)?).ok()?["hero_skin"].as_str().map(str::to_string))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        Ok(<dyn ReloadApply>::new(move || SERVER.set_skin(skin)))
    }
}

/// Читает, как держат вещи: `assets/<мод>/moves/held/<вещь>.json`.
struct Held;

impl ClientReloadListener for Held {
    fn prepare(&self, context: &ClientReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let grips = context
            .list()
            .filter_map(|id| Some((id.to_string(), draw::HeldArt::read(&serde_json::from_slice(context.read(id)?).ok()?)?)))
            .collect();
        Ok(<dyn ReloadApply>::new(move || draw::set_grips(grips)))
    }
}

/// Скелеты зверей: `optifine/cem/<модель>.jem` из набора картинок, какой бы он ни был.
struct Skeletons;

impl ClientReloadListener for Skeletons {
    fn prepare(&self, context: &ClientReloadContext) -> Result<Box<dyn ReloadApply>, ReloadResourceError> {
        let all = context.list().filter_map(|id| beast::Bones::read(std::str::from_utf8(context.read(id)?).ok()?)).collect();
        Ok(<dyn ReloadApply>::new(move || beast::learn(all)))
    }
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, ctx: &RegistrationContext) {
        blast::register(r);
        ambient::register(r, ctx);
        let _ = server::CRIT.set(r.particle_key("minecraft:crit"));
        if fight::RULES.guard_key {
            r.register_key_mapping(
                KeyRegistration::new("guard", "key.keyboard.f").label("key.saga_moves.guard").category("key.category.saga_moves"),
            );
        }
        // Мастерство: ступень стиля. Свойство видно всем экранам, а меняет его тот, кто ведёт историю.
        for skill in fight::skills() {
            if let Err(e) = r.declare_attribute(skill, 0.0, 0.0, 3.0, true, Sentiment::Positive, AttributeTooltip::default()) {
                eprintln!("saga_moves: свойство {skill}: {e:?}");
            }
        }
        if let Err(e) =
            r.modify_entity_attributes("minecraft:player", fight::skills().into_iter().map(|s| (format!("saga_moves:{s}"), None)).collect())
        {
            eprintln!("saga_moves: свойства героя: {e:?}");
        }
        let mut p = r.payload_handlers();
        let mut p = p.registrar("1");
        let name = |n: &str| PayloadId(format!("saga_moves:{n}"));
        let _ = LINKS.set(Links {
            strike: p.play_to_server_typed::<StrikeAsk>(name("strike"), |v, cx| {
                if let (Ok(player), Ok(host)) = (cx.player(), cx.server_host()) {
                    SERVER.ask(host, player, &v);
                }
                Ok(())
            }),
            guard: p.play_to_server_typed::<Guard>(name("guard"), |v, cx| {
                if let (Ok(player), Ok(host)) = (cx.player(), cx.server_host()) {
                    SERVER.ask_guard(host, player, &v);
                }
                Ok(())
            }),
            equip: p.play_to_client_typed::<Equip>(name("equip"), |v, cx| {
                if current(cx, v.entity) {
                    crowd::equip(v.entity as u32, v.item);
                }
                Ok(())
            }),
            meal: p.play_to_client_typed::<Meal>(name("meal"), |v, cx| {
                if current(cx, v.entity) {
                    let kind = match v.kind.as_str() {
                        "eat" => Some("eat"),
                        "drink" => Some("drink"),
                        _ => None,
                    };
                    let ticks = if kind.is_some() { v.ticks } else { 0 };
                    draw::meal(v.entity as u32, kind, v.item.clone(), ticks);
                    first::meal(v.entity as u32, kind, v.item, ticks);
                }
                Ok(())
            }),
            sparks: p.play_to_client_typed::<Sparks>(name("sparks"), |v, cx| {
                if current(cx, v.entity) {
                    draw::sparks(v);
                }
                Ok(())
            }),
            show: p.play_to_client_typed::<Show>(name("show"), |v, cx| {
                if (v.own || local(cx) != Some(v.entity as u32))
                    && current(cx, v.entity)
                    && let Some(clip) = draw::known(&v.what)
                {
                    if local(cx) == Some(v.entity as u32) && matches!(clip, "parry_weapon" | "parry_shield" | "stagger") {
                        CLIENT.lock().unwrap().react(clip);
                    }
                    draw::order(v.entity as u32, draw::Order::Play { clip, speed: v.speed });
                }
                Ok(())
            }),
            hold: p.play_to_client_typed::<Hold>(name("hold"), |v, cx| {
                if current(cx, v.entity) {
                    draw::order(v.entity as u32, draw::Order::Hold(draw::known(&v.what)));
                }
                Ok(())
            }),
            contact: p.play_to_client_typed::<Contact>(name("contact"), |v, cx| {
                if v.pause > 0. && current(cx, v.entity) {
                    draw::order(v.entity as u32, draw::Order::Bite(v.pause));
                    // Клинок и задетые им тела получают один и тот же ответ сервера.
                    if local(cx) == Some(v.entity as u32)
                        && let Ok(host) = cx.client_host()
                        && let Some(from) = host.entity(v.entity as u32)
                    {
                        for target in v.targets {
                            if let Some(victim) = host.entity(target as u32) {
                                flinch(host, victim, from, if v.heavy { 1. } else { 0.78 });
                            }
                        }
                    }
                }
                Ok(())
            }),
            blocks: p.play_to_client_typed::<UseBlocks>(name("use_blocks"), |v, _| {
                CLIENT.lock().unwrap().touch = v.like;
                Ok(())
            }),
            skin: p.play_to_client_typed::<Skin>(name("skin"), |v, cx| {
                if local(cx) == Some(v.entity as u32) {
                    first::wear(&v.picture);
                    skin::set_local(&v.picture);
                } else if current(cx, v.entity) {
                    skin::set(v.entity as u32, &v.picture);
                }
                Ok(())
            }),
        });
    }

    // ---------- Сервер ----------

    fn add_server_reload_listeners(&self, _: &dyn Host, event: &mut AddServerReloadListenersEvent<'_>) {
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_moves:touch"), FileToIdConverter::json("saga/trigger")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Touch));
        }
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_moves:story"), FileToIdConverter::json("saga/story")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Story));
        }
    }

    // Сначала движок проводит отложенное попадание, затем показываем отбой в том же такте.
    #[listener(priority = -10)]
    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if let ServerTickPhase::ServerTickEnd { world_running: true } = event.phase {
            blast::tick(host);
            SERVER.tick(host);
        }
    }

    fn server_stopped(&self, _: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        blast::clear();
        SERVER.reset();
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            SERVER.join(host, player);
        }
    }

    fn explosion_positions(&self, host: &mut dyn ServerHost, event: &mut ExplosionPositionsEvent<'_>) -> Flow {
        // Игра сама считает урон, видимость и толчок. У взрыва крипера нет списка разрушаемых блоков.
        if blast::creeper(host, event.explosion) {
            event.blocks.clear();
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn explosion_start(&self, host: &mut dyn ServerHost, event: &mut ExplosionStartEvent<'_>) -> Flow {
        blast::burst(host, event.explosion);
        Flow::Continue
    }

    fn projectile_launch(&self, host: &mut dyn ServerHost, event: &mut ProjectileLaunchEvent<'_>) {
        if event.player.is_none() && event.kind == "minecraft:arrow" {
            server::loose(host, event.entity);
        }
    }

    fn living_equipment_change(&self, host: &mut dyn ServerHost, event: &mut LivingEquipmentChangeEvent<'_>) {
        if event.slot == "mainhand"
            && gear::holds(host, event.kind)
            && let Some(e) = host.entity(event.entity)
        {
            let item = server::item_id(host, event.to.cloned());
            if let Some(l) = LINKS.get() {
                let _ = l.equip.send_tracking_entity(host, e, &Equip { entity: event.entity as i32, item });
            }
        }
    }

    /// Кто подошёл позже, тоже видит, чем занят житель.
    fn player_start_tracking(&self, host: &mut dyn ServerHost, event: &mut PlayerStartTrackingEvent<'_>) {
        if event.kind == "minecraft:creeper" {
            blast::watch(host, event.entity);
        }
        SERVER.greet(host, event.player, event.entity);
    }

    fn player_logged_out(&self, _: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        SERVER.leave(event.player);
    }

    fn player_respawned(&self, _: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        SERVER.leave(event.player);
    }

    fn player_changed_dimension(&self, _: &mut dyn ServerHost, event: &mut PlayerChangedDimensionEvent<'_>) {
        SERVER.leave(event.player);
    }

    // Движок с обычным приоритетом первым заменяет ванильный удар замахом.
    #[listener(priority = -10)]
    fn living_incoming_damage(&self, _: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        SERVER.incoming(event)
    }

    fn living_knockback(&self, _: &mut dyn LevelRandomHost, event: &mut LivingKnockbackEvent<'_>) -> Flow {
        if SERVER.retreating_hit(event.entity) { Flow::Cancel } else { Flow::Continue }
    }

    /// Кто укусил, тот и бросился вперёд.
    fn living_damage_post(&self, _: &mut dyn LevelRandomHost, event: &mut LivingDamagePostEvent<'_>) {
        SERVER.landed(event);
        if event.source.damage_type.contains("mob_attack") && event.source.causing > 0 {
            SERVER.bit(event.source.causing);
        }
    }

    /// Широкий удар у нас свой, и случайных «критов» от прыжка нет: множители — в fight.json.
    fn sweep_attack(&self, _: HostSide<'_>, event: &mut SweepAttackEvent<'_>) -> Flow {
        if SERVER.ours() {
            event.sweeping = false;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn critical_hit(&self, _: &mut dyn ServerHost, event: &mut CriticalHitEvent<'_>) {
        if SERVER.ours() {
            event.critical = false;
        }
    }

    /// Ванильный удар оружием в руке не проходит: иначе им можно было бы обойти время нашего.
    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        if SERVER.ours() {
            return Flow::Continue;
        }
        let armed = host
            .players()
            .acting_player()
            .and_then(|p| host.living(p.entity()))
            .is_some_and(|l| fight::RULES.class(&server::item_id(host, l.hand_item(host, Hand::Main))).is_some());
        if armed {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    /// F — защита; руками вещи не меняются.
    fn player_swap_hands(&self, _: &mut dyn ServerHost, event: &mut PlayerSwapHandsEvent<'_>) -> Flow {
        if !fight::RULES.guard_key {
            return Flow::Continue;
        }
        event.cancelled = true;
        Flow::Cancel
    }

    fn register_commands(&self, _: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::op("saga_moves play <move:word>", 2));
        event.commands.push(Command::op("saga_moves hold <move:word>", 2));
        event.commands.push(Command::op("saga_moves swing <row:text>", 2));
        event.commands.push(Command::op("saga_moves meal <who:entity> <kind:word> [item:id] [ticks:integer]", 2));
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        if event.command.literals.first().map(String::as_str) != Some("saga_moves") {
            return Flow::Continue;
        }
        SERVER.command(host, event.command);
        Flow::Cancel
    }

    // ---------- Экран ----------

    fn add_client_reload_listeners(&self, _: &dyn ClientHost, event: &mut AddClientReloadListenersEvent<'_>) {
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_moves:held"), FileToIdConverter::json("moves/held")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Held));
        }
        if let (Ok(id), Ok(files)) = (Identifier::parse("saga_moves:skeletons"), FileToIdConverter::new("optifine/cem", ".jem")) {
            let _ = event.listeners.add_listener(id, files, Arc::new(Skeletons));
        }
    }

    fn standalone_models(&self, _: &RegistrationContext, event: &mut StandaloneModelsEvent<'_>) {
        kinetic::register_models(event);
    }

    fn model_baking_completed(&self, host: &mut dyn ClientHost, _: &mut ModelBakingCompletedEvent) {
        kinetic::on_models_baked(host);
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        CLIENT.lock().unwrap().tick(host);
        let paused = host.is_paused();
        kinetic::advance_tick(paused);
        if !paused {
            sound::SWINGS.lock().unwrap().tick();
            first::tick(host);
            draw::tick();
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if host.is_paused() {
            return;
        }
        lifetime::tick(host);
        watch::tick(host);
        kinetic::tick(host);
        ambient::tick(host);
    }

    fn block_animate_tick(&self, host: &mut dyn ClientHost, event: &mut BlockAnimateTickEvent<'_>) {
        ambient::block_animate_tick(host, event);
    }

    fn play_sound(&self, _: &dyn LoopContext, event: &mut PlaySoundEvent<'_>) {
        let s = event.original;
        if event.starting && !s.relative && s.identifier.starts_with("minecraft:entity.player.attack.") {
            let mute = sound::SWINGS.lock().unwrap().duplicate(&s.identifier, s.position, s.volume, s.pitch);
            if mute {
                *event.sound = None;
            }
        }
    }

    /// Чары удались: их звук `spell.<школа>.cast` слышен от самого колдуна, по нему и жест.
    fn play_level_sound_at_position(&self, side: HostSide<'_>, event: &mut PlayLevelSoundAtPositionEvent<'_>) -> Flow {
        let HostSide::Client(host) = side else { return Flow::Continue };
        let id = event.sound.to_string();
        let school = id.split_once(':').and_then(|(_, n)| n.strip_prefix("spell.")?.strip_suffix(".cast"));
        if let Some(clip) = school.and_then(|s| draw::known(&format!("cast_{s}"))) {
            let at = event.position;
            let near = event.level.entities_in(host, at.map(|x| x - 0.6), at.map(|x| x + 0.6)).unwrap_or_default();
            let who = near.into_iter().find(|e| e.kind(host).is_some_and(|k| k.id(host) == "minecraft:player"));
            // Замах уже показан по записи сервера: звук приходит вместе со срывом и жеста не повторяет.
            if let Some(who) = who.filter(|e| !cast::shown(e.id())) {
                lifetime::watch(host, who.id());
                draw::order(who.id(), draw::Order::Play { clip, speed: 1.0 });
            }
        }
        Flow::Continue
    }

    #[listener(priority = -10)]
    fn movement_input(&self, _: &dyn ClientHost, event: &mut MovementInputEvent) {
        // После разворота камеры остаётся только настоящий шаг спиной вперёд.
        if event.forward < 0. && event.backward_key {
            event.forward *= 0.42;
            event.sprint = false;
        }
        if CLIENT.lock().unwrap().stunned() {
            event.forward = 0.;
            event.strafe = 0.;
            event.jump = false;
            event.sprint = false;
            event.forward_key = false;
            event.backward_key = false;
            event.right_key = false;
            event.left_key = false;
        }
    }

    // Удар по противнику забираем до того, как движок рассмотрит разговор.
    #[listener(priority = 10)]
    fn client_click_input(&self, host: &mut dyn ClientHost, event: &mut ClientClickInputEvent) -> Option<ClickInput> {
        CLIENT.lock().unwrap().click(host, event)
    }

    fn client_living_hurt(&self, host: &mut dyn ClientHost, event: &mut ClientLivingHurtEvent) {
        let Some(from) = event.direct_entity.or(event.causing_entity) else { return };
        if event.causing_entity.unwrap_or(from) != event.entity && host.local_player().is_some_and(|p| p.entity() == event.entity) {
            CLIENT.lock().unwrap().threatened();
        }
        // У своей рукопашной есть точный список попавших под удар. Обычное
        // извещение о боли не отличает поглощённый удар и приходит отдельно.
        if host.local_player().is_some_and(|p| p.entity() == from)
            && fight::RULES.class(&server::item_id(host, host.local_held_stack(Hand::Main))).is_some()
        {
            return;
        }
        flinch(host, event.entity, from, 1.);
    }

    fn client_local_hurt(&self, _: &mut dyn ClientHost, event: &mut ClientLocalHurtEvent) {
        // Пока пришло здоровье, попавшая стрела уже могла исчезнуть.
        // Потерю здоровья замечаем и без ссылки на того, кто выстрелил.
        if event.damage > 0. {
            CLIENT.lock().unwrap().threatened();
        }
    }

    fn client_player_logging_out(&self, _: &mut dyn ClientHost, _: &mut ClientPlayerLoggingOutEvent) {
        *CLIENT.lock().unwrap() = Default::default();
        lifetime::forget();
        draw::forget();
        sound::SWINGS.lock().unwrap().clear();
        skin::forget();
        crowd::forget();
        cast::forget();
        first::forget();
        kinetic::forget();
        ambient::forget();
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, _: &mut ClientLevelUnloadEvent<'_>) {
        let mut client = CLIENT.lock().unwrap();
        let touch = std::mem::take(&mut client.touch);
        *client = Default::default();
        client.touch = touch;
        lifetime::forget();
        draw::forget();
        sound::SWINGS.lock().unwrap().clear();
        skin::forget();
        crowd::forget();
        cast::forget();
        first::forget();
        kinetic::forget();
        ambient::forget();
    }

    fn set_player_pose(&self, host: &dyn ClientHost, event: &mut SetPlayerPoseEvent<'_>) {
        draw::pose(host, event);
    }

    fn render_name_tag(&self, _: &dyn ClientHost, event: &mut RenderNameTagEvent<'_>) {
        if event.visible && crowd::hide_name(event.entity_id, event.kind) {
            event.visible = false;
        }
    }

    fn living_model_posed(&self, _: &dyn LoopContext, event: &mut LivingModelPosedEvent<'_>) {
        crowd::posed(event);
    }

    fn render_player_pre(&self, host: &dyn ClientHost, event: &mut RenderPlayerPreEvent<'_>) -> Flow {
        if let Some(body) = draw::player_body(event.player.id) {
            if event.who.local {
                skin::draw_local_limbs(host, event, &body);
            } else {
                skin::draw(host, event, &body);
            }
        }
        Flow::Continue
    }

    fn render_worn_equipment(&self, host: &dyn ClientHost, event: &mut RenderWornEquipmentEvent<'_>) {
        if event.entity.kind == "minecraft:player" {
            draw::worn(event);
        } else {
            crowd::worn(host, event);
        }
    }

    fn render_living_post(&self, _: &dyn ClientHost, event: &mut RenderLivingPostEvent<'_>) {
        if event.entity.kind == "minecraft:player" {
            draw::weapon(event);
        } else {
            crowd::weapon(event);
        }
    }

    fn render_hand(&self, host: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
        first::hand(host, event)
    }

    fn render_level_stage(&self, host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
        kinetic::render(host, event);
        draw::trails(event);
    }
}

#[test]
fn every_combat_attribute_has_a_localized_tooltip() {
    for language in [include_str!("../assets/saga_moves/lang/en_us.json"), include_str!("../assets/saga_moves/lang/ru_ru.json")] {
        let names: Value = serde_json::from_str(language).unwrap();
        for skill in fight::skills() {
            let key = format!("attribute.name.saga_moves.{skill}");
            assert!(names[&key].as_str().is_some_and(|name| !name.trim().is_empty()), "{key}");
        }
    }
}

#[test]
fn the_engine_decides_about_windup_before_defence() {
    let listener = Mod.listeners().iter().find(|l| matches!(l.hook, Some(HookId::LivingIncomingDamage))).unwrap();
    assert_eq!(listener.priority, -10);
    assert!(!listener.receive_cancelled);
    let tick = Mod.listeners().iter().find(|l| matches!(l.hook, Some(HookId::ServerTick))).unwrap();
    assert_eq!(tick.priority, -10);
}
