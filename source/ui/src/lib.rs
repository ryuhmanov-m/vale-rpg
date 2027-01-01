//! Экран игрока. Правил игры здесь нет: сервер присылает готовые записи `saga:view`
//! и `saga:window`, а нажатия уходят движку командой `saga ui …`. Договор — docs/contract.md.
mod atlas;
mod bag;
mod crime;
mod demo;
mod fall;
mod hero;
mod hud;
mod look;
mod menu;
mod pack;
mod screen;
mod talk;
mod trade;

use look::{Pen, int, text};
use mod_api::serde_json::{self, Value, json};
use mod_api::*;
use saga_protocol::UiCommand;
use saga_protocol::attachments::{FOES_UI, VIEW as VIEW_KEY, WINDOW as WINDOW_KEY};
use saga_protocol::locale::{is_ru, set_russian, tr};
use screen::{PAGE, Screen, sound};
use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex, OnceLock};

const ID: &str = "saga_ui";

fn pack(v: &Value) -> Result<Compound, AttachmentError> {
    Ok([("json".into(), Tag::String(v.to_string().as_str().into()))].into())
}

fn unpack(c: &Compound) -> Result<Value, AttachmentError> {
    match c.get(&"json".into()) {
        Some(Tag::String(s)) => {
            let text = s.to_string().map_err(|_| AttachmentError::Decode)?;
            serde_json::from_str(&text).map_err(|_| AttachmentError::Decode)
        }
        _ => Err(AttachmentError::Decode),
    }
}

const fn record(space: &'static str, name: &'static str) -> OwnerAttachmentType<Value> {
    OwnerAttachmentType::new(space, name, || Value::Null, AttachmentCodec { encode: pack, decode: unpack })
}

/// Своя копия: запись на клиенте достаётся только первому прочитавшему моду.
static FOES: OwnerAttachmentType<Compound> = pack::raw(FOES_UI.name);
static VIEW: OwnerAttachmentType<Value> = record(VIEW_KEY.namespace, VIEW_KEY.name);
static WINDOW: OwnerAttachmentType<Value> = record(WINDOW_KEY.namespace, WINDOW_KEY.name);
/// Подставные данные для разработки (`/saga_ui demo …`): пока они есть, настоящие не видны.
static DEMO_VIEW: OwnerAttachmentType<Value> = record(ID, "demo_view");
static DEMO_WINDOW: OwnerAttachmentType<Value> = record(ID, "demo_window");

/// Нажатие игрока, как его ждёт движок.
#[derive(PayloadCodec)]
struct Press {
    json: String,
}

/// Герой лежит в темноте и ждёт возрождения.
#[derive(PayloadCodec)]
struct Rise {}

#[derive(Default)]
struct State {
    view: Value,
    screen: Option<Screen>,
    /// Наше окно действительно открыто игрой.
    open: bool,
    /// Игрок закрыл окно с этим номером: не открывать снова, пока сервер не ответит.
    closed: Option<(i64, u64)>,
    /// После закрытия окна клавишей инвентаря гасим дубль открытия героя на том же такте.
    suppress_hero_ticks: u8,
    say: Vec<Value>,
    /// Название сундука, который открывается.
    title: String,
    place: hud::Place,
    rewards: hud::Rewards,
    foes: hud::Foes,
    /// С какого времени игра идёт без записи движка.
    missing: Option<u64>,
    fall: fall::Fall,
    /// Пока не начали писать, у постели видна только кнопка вставания.
    in_bed: bool,
    sleep: SleepShade,
    standing: Option<u64>,
    writing: bool,
    /// Просили меню, пока герой лежит.
    pause: bool,
    camera: Camera,
    widths: HashMap<char, f32>,
    pack: pack::Pack,
    menu: menu::Menu,
    /// Подтверждено в главном меню. Ждём героя и первую запись Долины.
    pending_new_game: bool,
}

/// Взгляд на собеседника во время разговора. Сам игрок не поворачивается.
#[derive(Default)]
struct Camera {
    npc: u32,
    on: bool,
    /// 0 — обычный вид, 1 — на собеседника.
    k: f32,
    last: u64,
    fov: f32,
    ratio: f32,
}

#[derive(Default)]
struct Mod {
    press: OnceLock<ToServer<Press>>,
    rise: OnceLock<ToServer<Rise>>,
    state: Mutex<State>,
    redirect: Mutex<Option<menu::Redirect>>,
}

/// Сколько тактов правилу `immediate_respawn` ещё быть включённым. С единицы — чтобы на первом
/// такте мира выключить его, если прошлый раз игра оборвалась посреди смерти.
static RISE: Mutex<(u128, u8)> = Mutex::new((0, 1));
static WAITING: LazyLock<Mutex<BTreeSet<u128>>> = LazyLock::new(Mutex::default);

impl Mod {
    /// Отдаёт нажатие окну. Разговор с сервером — на ближайшем такте: здесь игру менять нельзя.
    fn input(&self, host: &dyn ClientHost, input: impl FnOnce(&mut Screen, u64) -> Option<Value>) -> Flow {
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        let state = &mut *self.state.lock().unwrap();
        if let Some(screen) = &mut state.screen {
            let said = input(screen, host.millis());
            state.say.extend(said);
        }
        Flow::Cancel
    }

    /// Выполняет отложенные действия меню вне блокировки `state`, чтобы `screen_opening` не упёрся в занятый мьютекс.
    fn run_menu_actions(&self, host: &mut dyn ClientHost) {
        let actions = {
            let mut state = self.state.lock().unwrap();
            if state.menu.settings_open && host.mod_screen() != Some(ID) && state.menu.pending.is_empty() {
                state.menu.settings_open = false;
                state.menu.settings_return = menu::ReturnTo::None;
            }
            std::mem::take(&mut state.menu.pending)
        };
        for action in actions {
            match action {
                menu::MenuAction::Language => {
                    self.state.lock().unwrap().menu.title_sel = 0;
                    let _ = host.request_title_options_page("language".into());
                }
                menu::MenuAction::Title(req) => {
                    let _ = host.request_title(req);
                }
                menu::MenuAction::WorldList { new_game } => {
                    let result = host.request_title(TitleRequest::WorldList);
                    let mut state = self.state.lock().unwrap();
                    state.pending_new_game = new_game && result == NativeTitleResult::Queued;
                    state.menu.missing_save = false;
                }
                menu::MenuAction::Restart => {
                    self.state.lock().unwrap().say.push(UiCommand::NewGame.to_value());
                    host.close_screen();
                }
                menu::MenuAction::CloseScreen => {
                    host.close_screen();
                }
                menu::MenuAction::Disconnect => {
                    let _ = host.disconnect(None);
                }
                menu::MenuAction::OpenOptionsFromPause => {
                    *self.redirect.lock().unwrap() = Some(menu::Redirect::Options);
                    host.close_screen();
                    *self.redirect.lock().unwrap() = None;
                }
                menu::MenuAction::OpenSettings(ret) => {
                    {
                        let mut s = self.state.lock().unwrap();
                        s.menu.settings_open = true;
                        s.menu.settings_return = ret;
                        s.menu.settings_sel = 0;
                        s.menu.settings_bottom = 0;
                    }
                    let opened = match ret {
                        menu::ReturnTo::Title | menu::ReturnTo::None => host.mod_screen_open(ID),
                        menu::ReturnTo::Pause | menu::ReturnTo::Options => {
                            *self.redirect.lock().unwrap() = Some(menu::Redirect::Settings);
                            host.close_screen();
                            *self.redirect.lock().unwrap() = None;
                            host.mod_screen() == Some(ID) || host.mod_screen_open(ID)
                        }
                    };
                    if !opened {
                        let mut s = self.state.lock().unwrap();
                        s.menu.settings_open = false;
                        s.menu.settings_return = menu::ReturnTo::None;
                    }
                }
                menu::MenuAction::CloseSettings => {
                    let ret = {
                        let mut s = self.state.lock().unwrap();
                        s.menu.settings_open = false;
                        std::mem::take(&mut s.menu.settings_return)
                    };
                    match ret {
                        menu::ReturnTo::Pause => {
                            if !host.open_pause_screen() {
                                host.mod_screen_close(ID);
                            }
                        }
                        menu::ReturnTo::Options => {
                            *self.redirect.lock().unwrap() = Some(menu::Redirect::Options);
                            host.mod_screen_close(ID);
                            *self.redirect.lock().unwrap() = None;
                            if host.current_screen().as_ref().map(|s| s.id.as_str()) == Some("title") {
                                let _ = host.request_title(TitleRequest::Options);
                            }
                        }
                        menu::ReturnTo::Title | menu::ReturnTo::None => {
                            host.mod_screen_close(ID);
                        }
                    }
                }
                menu::MenuAction::OpenCameraSettings => {
                    {
                        let mut s = self.state.lock().unwrap();
                        s.menu.settings_open = false;
                        s.menu.settings_return = menu::ReturnTo::None;
                    }
                    host.mod_screen_close(ID);
                    if !host.open_mod_settings("saga_camera") {
                        if host.local_player().is_none() {
                            let _ = host.request_title(TitleRequest::Mods);
                        } else {
                            *self.redirect.lock().unwrap() = Some(menu::Redirect::Options);
                            let _ = host.open_pause_screen();
                            *self.redirect.lock().unwrap() = None;
                        }
                    }
                }
                menu::MenuAction::SetOption(opt, val) => {
                    let _ = host.set_client_option(opt, val);
                }
                menu::MenuAction::SetVolume(channel, v) => {
                    for source in channel.sources() {
                        host.set_sound_source_scale(*source, v);
                    }
                    let mix = self.state.lock().unwrap().menu.mix;
                    let _ = host.data_files().write(&mix_file(), mix.save().as_bytes());
                }
            }
        }
    }

    /// Громкость групп звуков игра не сохраняет: при запуске читаем свой файл и ставим её снова.
    fn recall_mix(&self, host: &mut dyn ClientHost) {
        let mix = {
            let mut state = self.state.lock().unwrap();
            if state.menu.mix_loaded {
                return;
            }
            let text = host.data_files().read(&mix_file()).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
            state.menu.mix_loaded = true;
            // Игрок ещё не трогал ползунки: чужие множители не перебиваем.
            let Some(text) = text else { return };
            state.menu.mix = menu::Mix::parse(&text);
            state.menu.mix
        };
        for channel in menu::Channel::ALL {
            for source in channel.sources() {
                host.set_sound_source_scale(*source, mix.get(channel));
            }
        }
    }
}

fn mix_file() -> ConfigPath {
    ConfigPath::new("volume").unwrap()
}

/// Правит ли экраном наша игра без песочницы.
fn plain(state: &State) -> bool {
    !state.view.is_null() && state.view["sandbox"] != true
}

fn chat_screen(id: &str) -> bool {
    matches!(id, "chat" | "in_bed_chat")
}

/// Оттенок сна остаётся на экране и после закрытия чата, если сон прервали.
#[derive(Default)]
struct SleepShade {
    asleep: bool,
    since: u64,
    from: f32,
}

impl SleepShade {
    fn update(&mut self, in_bed: bool, rested: bool, now: u64) {
        let asleep = in_bed && !rested;
        if asleep != self.asleep {
            // При раннем подъёме или повторном засыпании начинаем с текущей яркости.
            self.from = self.level(now);
            self.since = now;
            self.asleep = asleep;
        }
    }

    fn level(&self, now: u64) -> f32 {
        let (target, duration) = if self.asleep { (1., 1800.) } else { (0., 1200.) };
        let t = (now.saturating_sub(self.since) as f32 / duration).min(1.);
        self.from + (target - self.from) * t * t * (3. - 2. * t)
    }

    fn draw(&self, draw: &mut dyn DrawContext, now: u64) {
        let level = self.level(now);
        if level > 0. {
            let [w, h] = draw.size();
            draw.fill([0., 0., w, h], look::fade(0xA81C_110D, level));
        }
    }
}

/// Границы Leave Bed задаёт сама игра, в пикселях интерфейса.
fn bed_button(w: f32, h: f32) -> look::Rect {
    [(w / 2.).floor() - 100., h.floor() - 40., 200., 20.]
}

impl State {
    fn wait_for_player(&mut self) {
        let widths = std::mem::take(&mut self.widths);
        let menu = std::mem::take(&mut self.menu);
        *self = Self { widths, menu, pending_new_game: self.pending_new_game, ..Default::default() };
    }

    fn start_if_ready(&mut self) {
        if self.pending_new_game && plain(self) && self.view.as_object().is_some_and(|view| !view.is_empty()) {
            self.pending_new_game = false;
            self.say.push(UiCommand::NewGame.to_value());
        }
    }

    /// В постели чат и кнопка сна делят один экран. Первое Esc убирает только ввод.
    fn bed_key(&mut self, key: &str, repeat: bool, now: u64) -> Flow {
        if !self.in_bed {
            return Flow::Continue;
        }
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        if key == "escape" && (self.writing || repeat) {
            self.writing = false;
            return Flow::Cancel;
        }
        if self.writing {
            return Flow::Continue;
        }
        match key {
            "escape" | "space" | "enter" | "keypad.enter" => self.stand(now),
            "t" | "slash" => {
                self.writing = true;
                Flow::Continue
            }
            _ => Flow::Cancel,
        }
    }

    /// До рассвета Esc сразу прерывает сон. Утром успеваем сесть.
    /// Если сервер не ответил, повторное нажатие идёт обычным путём.
    fn stand(&mut self, now: u64) -> Flow {
        if !self.in_bed || self.writing || self.view["rested"] != true {
            return Flow::Continue;
        }
        if let Some(at) = self.standing {
            return if now.saturating_sub(at) < 1000 { Flow::Cancel } else { Flow::Continue };
        }
        self.standing = Some(now);
        self.say.push(UiCommand::Stand.to_value());
        Flow::Cancel
    }
}

/// То же на сервере: мёртвого игрока он среди живых существ уже не находит.
fn lies(host: &dyn ServerHost, player: PlayerRef) -> bool {
    host.living(player.entity()).and_then(|l| l.alive(host)) != Some(true)
}

/// Герой мёртв и ещё не возродился.
fn down(host: &dyn ClientHost) -> bool {
    host.local_player().and_then(|p| host.living(p.entity())).and_then(|l| l.alive(host)) == Some(false)
}

/// Клавиша, на которой сейчас стоит обычное действие игры.
fn bound(host: &dyn ClientHost, action: &str, key: &str) -> bool {
    host.all_keybinds().iter().any(|b| b.owner.is_empty() && b.id == action && b.key == key)
}

/// Клавиша быстрых чар (`saga_ui.quick_cast`, обычно R).
const QUICK: &str = "quick_cast";

/// Нажатие быстрых чар с направлением хода: вперёд +1, назад −1, вправо +1, влево −1.
fn quick_cast(fwd: i32, strafe: i32) -> Value {
    UiCommand::QuickCast { fwd: fwd.signum() as f32, strafe: strafe.signum() as f32 }.to_value()
}

/// Сколько вещей за одно нажатие.
fn count(modifiers: u32) -> i64 {
    if modifiers & 1 != 0 { 5 } else { 1 }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn add_pack_finders(&self, _: HostSide<'_>, event: &mut AddPackFindersEvent<'_>) {
        if event.packs.pack_type() != PackType::ClientResources {
            return;
        }
        let Ok(place) = Identifier::parse("saga_ui:assets/saga_ui/resourcepacks/theme") else { return };
        let mut pack = PackRegistration::new(place, PackType::ClientResources, Text::translate("saga_ui.theme", vec![]));
        pack.always_active = true;
        pack.hidden = true;
        pack.position = PackPosition::Top;
        let _ = event.packs.add_pack_finders(pack);
    }

    fn client_setup(&self, host: &mut dyn ClientHost, _: &mut ClientSetupEvent) {
        if let Some(lang) = host.translate("saga_ui.locale") {
            set_russian(lang == "ru_ru");
        }
        host.set_window_title(Some(tr("Долина", "The Vale")));
    }

    fn menu_background(&self, _: &dyn ClientHost, event: &mut MenuBackgroundEvent<'_>) {
        // Без размытия фона: меню и интерфейс остаются кристально чёткими.
        *event.radius = None;
    }

    fn reload_overlay(&self, _: &dyn ClientHost, event: &mut ReloadOverlayEvent<'_>) -> Flow {
        let state = &mut *self.state.lock().unwrap();
        menu::draw_reload_overlay(&mut Pen::new(event.draw, [-1.0; 2], &mut state.widths), event.progress);
        Flow::Cancel
    }

    fn screen_init_post_v2(&self, _: &dyn ClientHost, event: &mut ScreenInitPostV2Event<'_>) {
        match event.screen.id {
            "title" | "paused" => event.children.clear(),
            // Список, поиск, play-selected-world и back остаются у Horizon.
            "world_select" => {
                event.children.retain(|child| !matches!(child.id.as_str(), "create-new-world" | "edit" | "delete" | "re-create"))
            }
            _ => {}
        }
    }

    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.register_key_mapping(KeyRegistration::new(QUICK, "key.keyboard.r").label("key.saga_ui.quick").category("key.category.saga_ui"));
        let mut payloads = r.payload_handlers();
        let token = payloads.registrar("1").play_to_server_typed::<Press>(PayloadId("saga_ui:press".into()), |press, cx| {
            let Ok(player) = cx.player() else { return Ok(()) };
            let Ok(host) = cx.server_host() else { return Ok(()) };
            // Чужая строка: пропускаем только небольшой разобранный UiCommand.
            if press.json.len() <= 512
                && let Ok(cmd) = UiCommand::from_json_str(&press.json)
            {
                let v = cmd.to_value();
                player.entity().run_command_silent(host, &format!("saga ui {v}"), PermissionLevel::All);
            }
            Ok(())
        });
        let _ = self.press.set(token);
        let token = payloads.registrar("1").play_to_server_typed::<Rise>(PayloadId("saga_ui:rise".into()), |_, cx| {
            let Ok(player) = cx.player() else { return Ok(()) };
            let Ok(host) = cx.server_host() else { return Ok(()) };
            let stuck = DEMO_VIEW.get_existing(host, player.uuid()).ok().flatten().is_some_and(|v| v["stuck"] == true);
            if !stuck && lies(host, player) {
                WAITING.lock().unwrap().insert(player.uuid());
            }
            Ok(())
        });
        let _ = self.rise.set(token);
    }

    fn player_logged_out(&self, _: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        WAITING.lock().unwrap().remove(&event.player);
    }

    fn server_stopped(&self, _: &mut dyn ServerHost, _: &mut ServerStoppedEvent) {
        WAITING.lock().unwrap().clear();
        *RISE.lock().unwrap() = (0, 1);
    }

    /// Гость возрождается своей кнопкой. Только у хозяина одиночного мира нет
    /// соединения, поэтому на несколько тактов приходится менять общее правило.
    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if !matches!(event.phase, ServerTickPhase::ServerTickEnd { world_running: true }) {
            return;
        }
        let waiting = std::mem::take(&mut *WAITING.lock().unwrap());
        for me in waiting {
            if let Some(p) = host.player(me).filter(|p| lies(host, *p))
                && p.respawn(host) == Err(RespawnRefusal::NoConnection)
                && p.is_fake(host) != Some(true)
            {
                *RISE.lock().unwrap() = (me, 30);
            }
        }
        let (me, left) = *RISE.lock().unwrap();
        if left == 0 {
            return;
        }
        let Some(level) = host.level("minecraft:overworld") else { return };
        let down = host.player(me).is_some_and(|p| lies(host, p));
        let on = left > 1 && down;
        *RISE.lock().unwrap() = (me, if on { left - 1 } else { 0 });
        level.set_game_rule(host, "minecraft:immediate_respawn", GameRuleValue::Bool(on));
    }

    fn register_dimension_transition_screen(&self, _: &RegistrationContext, event: &mut RegisterDimensionTransitionScreenEvent<'_>) {
        let world = || "minecraft:overworld".to_string();
        event.screens.push(DimensionTransitionScreen {
            screen: fall::DARK.into(),
            transition: DimensionTransition::Conditional { to: world(), from: world() },
        });
    }

    /// Место, где герой очнётся, ещё грузится: вместо полосы загрузки та же темнота.
    fn dimension_transition_screen_draw(&self, _: &dyn ClientHost, event: &mut DimensionTransitionScreenDrawEvent<'_>) {
        if event.screen != fall::DARK {
            return;
        }
        let [w, h] = event.draw.size();
        event.draw.fill([0.0, 0.0, w, h], 0xFF00_0000);
        self.state.lock().unwrap().fall.hold();
    }

    fn register_commands(&self, _: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::op("saga_ui demo <what:word> <npc:integer>", 2));
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        let c = event.command;
        if c.literals.first().map(String::as_str) != Some(ID) {
            return Flow::Continue;
        }
        let Some(player) = c.player() else { return Flow::Cancel };
        let what = match c.argument("what") {
            Some(CommandArgumentValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let npc = match c.argument("npc") {
            Some(CommandArgumentValue::Integer(n)) => i64::from(*n),
            _ => 0,
        };
        let me = player.uuid();
        if what == "off" {
            let _ = DEMO_VIEW.remove(host, me);
            let _ = DEMO_WINDOW.remove(host, me);
        } else {
            let _ = DEMO_VIEW.set(host, me, demo::view(&what));
            let _ = DEMO_WINDOW.set(host, me, demo::window(&what, npc));
        }
        let _ = host.commands().feedback(Text::literal("Готово"));
        Flow::Cancel
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if let Some(lang) = host.translate("saga_ui.locale") {
            let russian = lang == "ru_ru";
            if is_ru() != russian {
                set_russian(russian);
                host.set_window_title(Some(tr("Долина", "The Vale")));
                self.state.lock().unwrap().widths.clear();
            }
        }
        self.recall_mix(host);
        self.run_menu_actions(host);
        let state = &mut *self.state.lock().unwrap();
        let Some(player) = host.local_player() else {
            state.wait_for_player();
            return;
        };
        let (me, now) = (player.uuid(), host.millis());
        let dead = plain(state) && down(host);
        state.fall.step(dead, host.is_paused(), now);
        state.in_bed = !dead && plain(state) && host.living(player.entity()).and_then(|b| b.is_sleeping(host)) == Some(true);
        if !state.in_bed {
            state.standing = None;
            state.writing = false;
        }
        let falling = state.fall.falling();
        let mut read = |demo: &OwnerAttachmentType<Value>, real: &OwnerAttachmentType<Value>| {
            let demo = demo.get_existing(host, me).ok().flatten();
            demo.or_else(|| real.get_existing(host, me).ok().flatten()).unwrap_or(Value::Null)
        };
        let view = read(&DEMO_VIEW, &VIEW);
        let window = read(&DEMO_WINDOW, &WINDOW);
        state.foes.update(FOES.get_existing(host, me).ok().flatten());
        if state.view != view {
            state.view = view;
        }
        state.sleep.update(state.in_bed, state.view["rested"] == true, now);
        state.start_if_ready();
        if !state.view.is_null() {
            state.missing = None;
        } else if state.missing.is_none() && host.playing() {
            state.missing = Some(now);
        }
        if !state.fall.hides() {
            state.place.update(text(&state.view["area"]), now);
        }

        // Игра сменила наше окно своим (смерть, пауза): говорим движку, что закрыто.
        let shown = host.mod_screen() == Some(ID);
        if state.open && !shown && host.current_screen().is_some() {
            state.open = false;
            if let Some(screen) = state.screen.take() {
                let close_id = screen.window["id"].as_i64();
                state.closed = Some((int(&screen.window["id"]), now));
                state.say.push(UiCommand::Close { id: close_id }.to_value());
            }
        }
        // Сундук: окно наше, а меню под ним обычное. Серверные окна ждут, пока он закроется.
        let chest = shown && !falling && host.screen_menu().and_then(|m| m.kind(host)).flatten().is_some_and(|k| bag::is_chest(&k));
        let ours = state.screen.as_ref().is_some_and(|s| s.kind() == "chest");
        if chest {
            let id = &state.view["chest"];
            if !ours || state.screen.as_ref().is_some_and(|s| s.window["id"] != *id) {
                state.screen = Some(Screen::new(json!({"kind": "chest", "title": state.title, "id": id}), now));
            }
            if let Some(screen) = &mut state.screen {
                screen.window["theft"] = state.view["theft"].clone();
                screen.window["gold"] = state.view["gold"].clone();
            }
        } else if ours {
            state.screen = None;
        }
        if falling {
            state.menu.settings_open = false;
            state.menu.settings_return = menu::ReturnTo::None;
            if let Some(screen) = state.screen.take() {
                let close_id = screen.window["id"].as_i64();
                state.closed = Some((int(&screen.window["id"]), now));
                state.say.push(UiCommand::Close { id: close_id }.to_value());
            }
            state.open = false;
            if state.fall.asks()
                && let Some(rise) = self.rise.get()
            {
                let _ = rise.send(host, &Rise {});
            }
            if std::mem::take(&mut state.pause) {
                host.open_pause_screen();
            } else if shown && state.fall.lets_go() {
                host.mod_screen_close(ID);
            } else if shown {
                host.mod_screen_grab_pointer(ID, true);
            }
        } else if state.menu.settings_open {
        } else if chest {
        } else if window.is_null() {
            state.closed = None;
            state.screen = None;
            if shown {
                host.mod_screen_close(ID);
            }
            state.open = false;
        } else {
            let id = int(&window["id"]);
            // Ответ на закрытие ещё в пути: окно с сервера пока старое.
            let late = state.closed.is_some_and(|(old, at)| old == id || now.saturating_sub(at) < 700);
            if !late {
                state.closed = None;
                match &mut state.screen {
                    Some(screen) if screen.window != window => screen.update(window, now),
                    Some(_) => {}
                    None => {
                        if text(&window["kind"]) == "hero" {
                            sound(host, PAGE, 0.7, 0.9);
                        }
                        state.screen = Some(Screen::new(window, now));
                    }
                }
                if !shown {
                    state.open = host.mod_screen_open(ID);
                }
            }
        }

        for v in std::mem::take(&mut state.say) {
            if v["do"] == "close" && chest {
                if let Some(menu) = host.screen_menu() {
                    menu.close(host);
                }
                state.screen = None;
                continue;
            }
            // Из обычного инвентаря (песочница, творческий режим) к герою: сперва закрыть его.
            if v["do"] == "hero" && !shown && host.current_screen().is_some() {
                host.close_screen();
            }
            if v["do"] == "close"
                && state.screen.as_ref().is_some_and(|s| s.window["id"] == v["id"])
                && let Some(screen) = state.screen.take()
            {
                state.closed = Some((int(&screen.window["id"]), now));
                state.open = false;
                host.mod_screen_close(ID);
            }
            if let Some(press) = self.press.get() {
                let _ = press.send(host, &Press { json: v.to_string() });
            }
        }

        let full = state.screen.as_ref().is_some_and(|s| matches!(s.kind(), "hero" | "chest" | "trade"));
        if full {
            state.pack.read(host, me);
        }
        state.pack.panel(host, me, full);

        // Быстрые чары: нажатие считается только в игре, без открытого окна и без автоповтора.
        let mut cast = false;
        while host.consume_click(ID, QUICK) {
            cast = true;
        }
        if cast && !state.view.is_null() && !falling && !state.in_bed && host.current_screen().is_none() {
            let key = |k| i32::from(host.mapping(k).ok().flatten().is_some_and(|m| m.down));
            let (fwd, strafe) = (key("key.forward") - key("key.back"), key("key.right") - key("key.left"));
            if let Some(press) = self.press.get() {
                let _ = press.send(host, &Press { json: quick_cast(fwd, strafe).to_string() });
            }
        }

        let talking = state.screen.as_ref().map(|s| int(&s.window["npc"]));
        // Если есть мод камеры, он ведёт разговор в обоих видах. Второе
        // приближение поверх его кадра обрезало бы лицо собеседника.
        state.camera.on = talking.is_some_and(|n| n > 0)
            && host.camera_type().is_first_person()
            && !(host.mods().get("saga_camera").is_some() && host.on("saga_camera"));
        if state.camera.on {
            state.camera.npc = talking.unwrap_or(0) as u32;
        }
        state.suppress_hero_ticks = state.suppress_hero_ticks.saturating_sub(1);
    }

    fn register_gui_layers(&self, _: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        event.layers.push(GuiLayer { id: hud::STATUS.into(), placement: GuiLayerPlacement::Above("minecraft:contextual_info_bar".into()) });
        event.layers.push(GuiLayer { id: hud::PLACE.into(), placement: GuiLayerPlacement::Above("minecraft:overlay_message".into()) });
        event.layers.push(GuiLayer { id: fall::DARK.into(), placement: GuiLayerPlacement::AboveAll });
    }

    /// Обычные сердечки и опыт заменяет наша панель, а при открытом окне экран чист.
    fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        let state = self.state.lock().unwrap();
        if state.view.is_null() {
            return Flow::Continue;
        }
        if state.fall.hides() {
            return if event.layer == fall::DARK { Flow::Continue } else { Flow::Cancel };
        }
        if (event.layer == "minecraft:sleep_overlay" && plain(&state))
            || state.in_bed
                && matches!(
                    event.layer,
                    hud::STATUS | hud::PLACE | "minecraft:hotbar" | "minecraft:selected_item_name" | "minecraft:crosshair"
                )
        {
            return Flow::Cancel;
        }
        let jumping = host.current_contextual_bar() == ContextualBar::JumpableVehicle;
        let ours = match event.layer {
            "minecraft:player_health" => true,
            "minecraft:contextual_info_bar" => !jumping,
            _ => false,
        };
        let covered = host.mod_screen() == Some(ID) && !matches!(event.layer, "minecraft:subtitle_overlay" | "minecraft:title");
        if ours || covered { Flow::Cancel } else { Flow::Continue }
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        let state = &mut *self.state.lock().unwrap();
        if state.view.is_null() {
            // Полсекунды на разбор истории — обычное дело, десять секунд — сбой.
            if event.layer == hud::PLACE && state.missing.is_some_and(|at| host.millis().saturating_sub(at) > 10_000) {
                hud::broken(&mut Pen::new(event.draw, [-1.0; 2], &mut state.widths), host);
            }
            return;
        }
        if event.layer == fall::DARK {
            let dead = plain(state) && down(host);
            let now = host.millis();
            state.fall.step(dead, host.is_paused(), now);
            if !state.fall.hides() {
                state.sleep.draw(event.draw, now);
            }
            state.fall.draw(event.draw);
            return;
        }
        if host.mod_screen() == Some(ID) {
            return;
        }
        let mut pen = Pen::new(event.draw, [-1.0; 2], &mut state.widths);
        match event.layer {
            hud::STATUS => {
                let offhands = state.pack.hotbar_offhands();
                let [w, h] = pen.size();
                let at = [(w / 2.0).floor() - 91.0, h - 22.0];
                hud::hotbar(&mut pen, host, &state.view, offhands, state.pack.left_hand(), at);
                state.place.column_bottom = hud::status(&mut pen, host, &state.view, &mut state.rewards);
                if state.view["chant"].is_null() {
                    hud::prompt(&mut pen, host, &state.foes, state.place.column_bottom);
                }
            }
            hud::PLACE => state.place.draw(&mut pen, host, host.millis()),
            _ => {}
        }
    }

    fn screen_transparent_background(&self, host: &dyn ClientHost, event: &mut ScreenTransparentBackgroundEvent<'_>) -> Flow {
        if event.screen == "paused" || host.mod_screen() == Some(ID) {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    /// В постели Horizon открывает чат. Кнопка остаётся на своём месте.
    /// При вводе текста возвращаем весь чат, включая обычную кнопку.
    fn screen_render_pre(&self, host: &dyn ClientHost, event: &mut ScreenRenderPreEvent<'_>) -> Flow {
        if matches!(event.screen.id, "title" | "paused") {
            return Flow::Cancel;
        }
        if !chat_screen(event.screen.id) {
            return Flow::Continue;
        }
        let state = &mut *self.state.lock().unwrap();
        if !state.in_bed || state.writing {
            return Flow::Continue;
        }
        if state.standing.is_some_and(|at| host.millis().saturating_sub(at) < 1000) {
            return Flow::Cancel;
        }
        let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
        let [w, h] = pen.size();
        let x = (w / 2.).floor();
        let button = bed_button(w, h);
        let hover = look::inside(button, pen.mouse);
        if hover {
            pen.hand();
        }
        let awake = state.view["rested"] == true;
        pen.frame(if hover { "button_on" } else { "button" }, button);
        pen.center(if awake { tr("Встать", "Get up") } else { tr("Прервать сон", "Stop sleeping") }, [x, button[1] + 6.], look::TEXT);
        pen.right("Esc", [x + 92., button[1] + 6.], look::GOLD);
        Flow::Cancel
    }

    fn screen_char_typed_pre(&self, host: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
        if host.mod_screen() == Some(ID) {
            let mut state = self.state.lock().unwrap();
            if !state.menu.settings_open && state.screen.as_mut().is_some_and(|s| s.search_char(event.c)) {
                return Flow::Cancel;
            }
        }
        if chat_screen(event.screen.id) {
            let mut state = self.state.lock().unwrap();
            state.writing = state.in_bed;
        }
        Flow::Continue
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if event.screen.id == "world_select" {
            let state = &mut *self.state.lock().unwrap();
            if state.pending_new_game {
                // На месте трёх скрытых кнопок нижнего ряда, слева от «Назад».
                let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
                let [w, h] = pen.size();
                pen.center(
                    tr("Выбери «Долину», чтобы начать заново", "Select the save to start over"),
                    [(w / 2.).floor() - 40., h - 22.],
                    look::GOLD,
                );
            }
            return;
        }
        if event.screen.id == "title" {
            let state = &mut *self.state.lock().unwrap();
            let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
            state.menu.draw_title(&mut pen);
            return;
        }
        if event.screen.id == "paused" {
            let state = &mut *self.state.lock().unwrap();
            let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
            state.menu.draw_pause(&mut pen);
            return;
        }
        if host.mod_screen() != Some(ID) {
            return;
        }
        let state = &mut *self.state.lock().unwrap();
        if state.menu.settings_open {
            let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
            state.menu.draw_settings(&mut pen, host);
            return;
        }
        if let Some(screen) = &mut state.screen {
            let at_bag = matches!(screen.kind(), "hero" | "chest");
            if at_bag || screen.kind() == "trade" {
                // В лавке свои вещи нужны, чтобы сравнить товар с надетым.
                screen.goods = state.pack.all(host);
            }
            screen.health = host
                .local_player()
                .and_then(|p| host.living(p.entity()))
                .and_then(|l| hud::Health::read(host, l))
                .filter(|hp| at_bag || hp.now < hp.max);
            let mut pen = Pen::new(event.draw, event.screen.mouse, &mut state.widths);
            screen.draw(&mut pen, host, host.millis());
        }
    }

    fn screen_mouse_moved_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseMovedPreEvent<'_>) -> Flow {
        if event.screen.id == "title" {
            self.state.lock().unwrap().menu.title_hover(event.screen.mouse);
            return Flow::Cancel;
        }
        if event.screen.id == "paused" {
            self.state.lock().unwrap().menu.pause_hover(event.screen.mouse);
            return Flow::Cancel;
        }
        if host.mod_screen() == Some(ID) {
            let mut state = self.state.lock().unwrap();
            if state.menu.settings_open {
                state.menu.settings_hover(event.screen.mouse);
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        let (at, button, count) = (event.screen.mouse, event.button, count(event.modifiers));
        if event.screen.id == "title" {
            if button == 0 {
                self.state.lock().unwrap().menu.title_click(host, at);
            }
            return Flow::Cancel;
        }
        if event.screen.id == "paused" {
            if button == 0 {
                self.state.lock().unwrap().menu.pause_click(host, at);
            }
            return Flow::Cancel;
        }
        if host.mod_screen() == Some(ID) {
            let mut state = self.state.lock().unwrap();
            if state.menu.settings_open {
                if button == 0 {
                    state.menu.settings_click(host, at);
                }
                return Flow::Cancel;
            }
        }
        if chat_screen(event.screen.id) {
            // В скрытой истории чата могут быть ссылки. Не открывать их вслепую.
            let mut state = self.state.lock().unwrap();
            let [_, _, w, h] = event.screen.rect;
            if state.in_bed && !state.writing {
                if button != 0 || !look::inside(bed_button(w, h), at) {
                    return Flow::Cancel;
                }
                return state.stand(host.millis());
            }
        }
        self.input(host, |s, now| if button == 0 { s.press(host, at, count, now) } else { None })
    }

    fn screen_mouse_button_released_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
        let at = event.screen.mouse;
        self.input(host, |s, _| {
            s.release(at);
            None
        })
    }

    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        let (at, steps) = (event.screen.mouse, event.scroll[1]);
        self.input(host, |s, _| {
            s.wheel(at, steps);
            None
        })
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        let (key, count) = (event.key, count(event.modifiers));
        if event.screen.id == "title" {
            return if self.state.lock().unwrap().menu.title_key(host, key, event.repeat) { Flow::Cancel } else { Flow::Continue };
        }
        if event.screen.id == "paused" {
            return if self.state.lock().unwrap().menu.pause_key(host, key, event.repeat) { Flow::Cancel } else { Flow::Continue };
        }
        if host.mod_screen() == Some(ID) {
            let mut state = self.state.lock().unwrap();
            if state.menu.settings_open {
                return if state.menu.settings_key(host, key, event.repeat) { Flow::Cancel } else { Flow::Continue };
            }
        }
        if chat_screen(event.screen.id) {
            return self.state.lock().unwrap().bed_key(key, event.repeat, host.millis());
        }
        if host.mod_screen() != Some(ID) {
            return Flow::Continue;
        }
        {
            let state = &mut *self.state.lock().unwrap();
            if state.fall.falling() {
                state.pause |= key == "key.keyboard.escape";
                return Flow::Cancel;
            }
            if state.screen.as_mut().is_some_and(|s| s.search_key(key, event.repeat)) {
                return Flow::Cancel;
            }
        }
        let inventory = matches!(key, "key.keyboard.e" | "e") || bound(host, "key.inventory", key);
        if key == "key.keyboard.escape" || inventory {
            if inventory && !event.repeat {
                self.state.lock().unwrap().suppress_hero_ticks = 1;
            }
            return self.input(host, |s, _| if event.repeat { None } else { s.exit_key(inventory) });
        }
        let drop = bound(host, "key.drop", key);
        // Автоповтор листает список, но не покупает, не отвечает и не выбрасывает вещи.
        if event.repeat
            && (drop || !matches!(key.strip_prefix("key.keyboard.").unwrap_or(key), "up" | "down" | "w" | "s" | "page.up" | "page.down"))
        {
            return Flow::Cancel;
        }
        self.input(host, |s, now| if drop && s.kind() == "hero" { s.throw(host, now) } else { s.key(host, key, count, now) })
    }

    /// Вместо обычного инвентаря — окно героя, вместо обычного сундука — наш.
    fn screen_opening(&self, host: &dyn ClientHost, event: &mut ScreenOpeningEvent<'_>) -> Option<ScreenOpening> {
        // При пустой папке сохранений даже WorldList ведёт прямо к созданию мира.
        if event.new.id == "world_create" {
            if event.current.id == "title"
                && let Ok(mut state) = self.state.try_lock()
            {
                state.pending_new_game = false;
                state.menu.missing_save = true;
            }
            return Some(ScreenOpening::Cancel);
        }
        if let Some(redirect) = self.redirect.lock().unwrap().take() {
            return Some(match redirect {
                menu::Redirect::Options => ScreenOpening::Vanilla(ScreenTarget::Options),
                menu::Redirect::Settings => ScreenOpening::ModScreen,
            });
        }
        // Наши собственные открытия и закрытия идут сюда же посреди такта, когда состояние занято.
        let Ok(mut state) = self.state.try_lock() else { return None };
        let state = &mut *state;
        if event.new.id == "title" {
            state.pending_new_game = false;
        }
        if matches!(event.current.id, "title" | "paused") {
            state.menu.dismiss_confirmation();
        }
        if !plain(state) {
            return None;
        }
        match (event.new.id, event.new.menu) {
            // Обычного экрана смерти нет: пустое окно держит героя лежащим, пока не стемнеет.
            ("dead", _) => state.fall.early().then_some(ScreenOpening::ModScreen),
            ("inventory", None) => {
                if state.suppress_hero_ticks == 0 {
                    state.say.push(UiCommand::Hero { id: None }.to_value());
                }
                Some(ScreenOpening::Cancel)
            }
            ("inventory", Some(menu)) if bag::is_chest(menu) => {
                state.title = event.new.title.and_then(|t| host.text_string(t).ok()).unwrap_or_default();
                Some(ScreenOpening::ModScreen)
            }
            ("advancements", _) => Some(ScreenOpening::Cancel),
            _ => None,
        }
    }

    /// Рецепты, достижения и обучающие советы не всплывают.
    fn toast_add(&self, _: &dyn ClientHost, event: &mut ToastAddEvent<'_>) -> Flow {
        let ours = matches!(event.kind, ToastKind::Recipe | ToastKind::Advancement | ToastKind::Tutorial);
        if ours && self.state.try_lock().is_ok_and(|s| plain(&s)) { Flow::Cancel } else { Flow::Continue }
    }

    /// В обычном инвентаре (песочница, творческий режим) к герою ведёт кнопка,
    /// а на главной странице настроек — кнопка «Настройки Долины».
    fn screen_widgets(&self, host: &dyn ClientHost, event: &mut ScreenWidgetsEvent<'_>) {
        if event.screen.id == "options" && host.options_page().as_deref() == Some("main") {
            event.widgets.push(ScreenWidget::button(
                menu::SETTINGS_ID,
                Text::literal(tr("Настройки Долины", "Game Settings")),
                [6.0, 6.0, 118.0, 20.0],
            ));
        }
        let own = event.screen.id == "creative" || (event.screen.id == "inventory" && event.screen.menu.is_none());
        if own && !self.state.lock().unwrap().view.is_null() {
            event.widgets.push(ScreenWidget::button("hero", Text::literal(tr("Герой", "Character")), [6.0, 6.0, 60.0, 20.0]));
        }
    }

    fn screen_widget_click(&self, _: &dyn ClientHost, event: &mut ScreenWidgetClickEvent<'_>) -> Option<bool> {
        match event.id {
            "hero" => {
                self.state.lock().unwrap().say.push(UiCommand::Hero { id: None }.to_value());
                Some(true)
            }
            menu::SETTINGS_ID => {
                self.state.lock().unwrap().menu.pending.push(menu::MenuAction::OpenSettings(menu::ReturnTo::Options));
                Some(true)
            }
            _ => None,
        }
    }

    /// Во время разговора взгляд плавно переходит на лицо собеседника и чуть приближается.
    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        let c = &mut self.state.lock().unwrap().camera;
        let now = host.millis();
        let step = now.saturating_sub(c.last).min(100) as f32 / 380.0;
        c.last = now;
        c.k = if c.on { (c.k + step).min(1.0) } else { (c.k - step).max(0.0) };
        c.ratio = 1.0;
        if c.k <= 0.0 {
            return;
        }
        let Some(npc) = host.entity(c.npc) else { return };
        let (Some(at), Some(eye)) = (npc.position_at(host, event.partial), npc.eye_height(host)) else { return };
        let from = *event.position;
        let d = [at[0] - from[0], at[1] + eye - 0.12 - from[1], at[2] - from[2]];
        let far = d[0].hypot(d[2]);
        if !(0.4..12.0).contains(&far) {
            return;
        }
        let k = c.k * c.k * (3.0 - 2.0 * c.k);
        let base = if c.fov > 1.0 { c.fov } else { 70.0 };
        // Собеседник по пояс: в кадре около двух с половиной блоков по высоте.
        let fov = (2.0 * (1.25 / far).atan()).to_degrees().clamp(25.0, f64::from(base).max(25.0)) as f32;
        c.ratio = 1.0 + (fov / base - 1.0) * k;
        // Лицо — в верхней трети: ниже его закрыла бы рамка.
        let lift = (0.46 * (f64::from(fov).to_radians() / 2.0).tan()).atan();
        let yaw = (-d[0]).atan2(d[2]).to_degrees() as f32;
        let pitch = (-(d[1]).atan2(far) + lift).to_degrees() as f32;
        let turn = (yaw - event.yaw + 180.0).rem_euclid(360.0) - 180.0;
        event.yaw += turn * k;
        event.pitch += (pitch - event.pitch) * k;
    }

    fn compute_fov(&self, _: &dyn ClientHost, event: &mut ComputeFovEvent) {
        let c = &mut self.state.lock().unwrap().camera;
        c.fov = event.degrees;
        if c.k > 0.0 && c.ratio > 0.0 {
            event.degrees *= c.ratio;
        }
    }

    fn render_hand(&self, _: &dyn ClientHost, _: &mut RenderHandEvent<'_, '_>) -> Flow {
        if self.state.lock().unwrap().screen.is_some() { Flow::Cancel } else { Flow::Continue }
    }
}

#[cfg(test)]
mod layout;
