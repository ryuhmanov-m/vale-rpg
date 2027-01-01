//! Главный экран, экран паузы, «Настройки Долины» и оверлей перезагрузки в стиле «Тёмная бронза».
use crate::look::*;
use crate::screen::{CLICK, sound};
use mod_api::{ClientHost, ClientOption, ClientOptionValue, SoundSource, TitleRequest};
use saga_protocol::locale::{is_ru, tr};

pub const SETTINGS_ID: &str = "saga_ui:settings";

const LOGO_SRC: [f32; 2] = [384.0, 96.0];
/// Первая кнопка ведёт к выбору сохранения: wasm-мод не может сам открыть мир
/// (`request_world` есть только у нативных модов с `world_control`).
fn title_labels() -> [&'static str; 5] {
    if !is_ru() {
        return ["Continue", "New Game", "Game Settings", "All Settings", "Quit"];
    }
    ["Продолжить", "Новая игра", "Настройки Долины", "Все настройки", "Выход"]
}
fn pause_labels() -> [&'static str; 5] {
    if !is_ru() {
        return ["Resume", "Start Over", "Game Settings", "All Settings", "Quit to Title"];
    }
    ["Вернуться в игру", "Начать заново", "Настройки Долины", "Все настройки", "Выйти в меню"]
}

struct Confirmation {
    action: MenuAction,
    restart: bool,
    buttons: [Rect; 2],
}

impl Confirmation {
    fn new(action: MenuAction) -> Self {
        // По умолчанию Enter безопасен. До первой отрисовки обе области нажатия пусты.
        Self { action, restart: false, buttons: [[0.; 4]; 2] }
    }

    fn hit(&self, at: [f32; 2]) -> Option<bool> {
        self.buttons.iter().position(|&r| inside(r, at)).map(|i| i == 0)
    }

    fn draw(&mut self, p: &mut Pen) {
        let [w, h] = p.size();
        let width = (w - 20.).min(280.);
        let height = 118.;
        let x = ((w - width) / 2.).floor();
        let y = ((h - height) / 2.).floor();
        let cx = x + width / 2.;
        p.frame("frame", [x, y, width, height]);
        p.center(tr("Новая игра", "New Game"), [cx, y + 12.], GOLD);
        p.d.sprite("saga_ui:line", [0., 0., 120., 5.], [cx - 60., y + 24., 120., 5.], None);
        p.center(tr("Начать Долину с самого начала?", "Start The Vale from the beginning?"), [cx, y + 37.], BRIGHT);
        p.center(tr("Текущий герой, вещи, золото", "Your character, items, gold and"), [cx, y + 53.], TEXT);
        p.center(tr("и дела будут сброшены.", "quest progress will be reset."), [cx, y + 65.], TEXT);
        let bw = (width - 36.) / 2.;
        for (i, label) in [tr("Начать заново", "Start Over"), tr("Отмена", "Cancel")].iter().enumerate() {
            let bx = x + 14. + (bw + 8.) * i as f32;
            let by = y + height - 35.;
            let r = [bx, by, bw, 22.];
            self.buttons[i] = r;
            if inside(r, p.mouse) {
                p.hand();
            }
            let active = self.restart == (i == 0);
            p.frame(if active { "button_on" } else { "button" }, r);
            if active {
                p.d.fill([bx + 2., by + 4., 2., 14.], GOLD);
            }
            p.center(label, [bx + bw / 2., by + 7.], if active { BRIGHT } else { TEXT });
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReturnTo {
    #[default]
    None,
    Title,
    Pause,
    Options,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redirect {
    Options,
    Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    Title(TitleRequest),
    Language,
    WorldList {
        new_game: bool,
    },
    Restart,
    CloseScreen,
    Disconnect,
    OpenOptionsFromPause,
    OpenSettings(ReturnTo),
    CloseSettings,
    OpenCameraSettings,
    SetOption(ClientOption, ClientOptionValue),
    /// Громкость группы звуков: множитель поверх обычных ползунков игры, хранится в своём файле.
    SetVolume(Channel, f32),
}

/// Группы звуков «Настроек Долины». В `ClientOption` есть только общая громкость, остальные
/// ставим через `set_sound_source_scale`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Music,
    Ambient,
    Creatures,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Music, Channel::Ambient, Channel::Creatures];

    fn key(self) -> &'static str {
        match self {
            Channel::Music => "music",
            Channel::Ambient => "ambient",
            Channel::Creatures => "creatures",
        }
    }

    /// Источники звука игры, которые меняет ползунок.
    pub fn sources(self) -> &'static [SoundSource] {
        match self {
            Channel::Music => &[SoundSource::Music, SoundSource::Records],
            Channel::Ambient => &[SoundSource::Ambient, SoundSource::Weather, SoundSource::Blocks],
            Channel::Creatures => &[SoundSource::Hostile, SoundSource::Neutral, SoundSource::Players],
        }
    }
}

/// Громкость музыки, окружения и людей со зверями, от 0 до 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix(pub [f32; 3]);

impl Default for Mix {
    fn default() -> Self {
        Mix([1.0; 3])
    }
}

impl Mix {
    pub fn get(&self, c: Channel) -> f32 {
        self.0[c as usize]
    }

    pub fn set(&mut self, c: Channel, v: f32) {
        self.0[c as usize] = v.clamp(0.0, 1.0);
    }

    /// Строки `music=0.8`. Незнакомое и испорченное пропускаем.
    pub fn parse(text: &str) -> Self {
        let mut mix = Mix::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            if let Some(c) = Channel::ALL.into_iter().find(|c| c.key() == key.trim())
                && let Ok(v) = value.trim().parse::<f32>()
                && v.is_finite()
            {
                mix.set(c, v);
            }
        }
        mix
    }

    pub fn save(&self) -> String {
        Channel::ALL.iter().map(|c| format!("{}={:.2}\n", c.key(), self.get(*c))).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingKind {
    MasterVolume,
    Volume(Channel),
    Fov,
    RenderDistance,
    Brightness,
    Sensitivity,
    GuiScale,
    Vsync,
}

const SETTINGS: [(SettingKind, &str, &str); 10] = [
    (SettingKind::MasterVolume, "Общая громкость", "Master volume"),
    (SettingKind::Volume(Channel::Music), "Музыка", "Music"),
    (SettingKind::Volume(Channel::Ambient), "Окружение", "Ambience"),
    (SettingKind::Volume(Channel::Creatures), "Люди и звери", "People and wildlife"),
    (SettingKind::Fov, "Поле зрения", "Field of view"),
    (SettingKind::RenderDistance, "Дальность обзора", "Render distance"),
    (SettingKind::Brightness, "Яркость", "Brightness"),
    (SettingKind::Sensitivity, "Чувствительность мыши", "Mouse sensitivity"),
    (SettingKind::GuiScale, "Масштаб интерфейса", "Interface scale"),
    (SettingKind::Vsync, "Вертикальная синхронизация", "Vertical sync"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsHit {
    Row(usize),
    Step(usize, i32),
    /// Щелчок по дорожке громкости ставит значение под указателем.
    Slide(usize),
    Toggle(usize),
    Camera,
    Back,
}

/// Текущее состояние настроек, прочитанное из клиента.
#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub master_volume: f32,
    pub fov: f32,
    pub render_distance: i32,
    pub brightness: f32,
    pub sensitivity: f32,
    pub gui_scale: u32,
    pub vsync: bool,
}

impl Snapshot {
    pub fn read(host: &dyn ClientHost) -> Self {
        let audio = host.audio_options();
        let gfx = host.graphics_options();
        let gui = host.gui_options();
        let input = host.input_options();
        Self {
            master_volume: audio.master_volume,
            fov: gfx.fov,
            render_distance: gfx.render_distance,
            brightness: gfx.brightness,
            sensitivity: input.sensitivity,
            gui_scale: gui.gui_scale,
            vsync: gfx.vsync,
        }
    }
}

#[derive(Default)]
pub struct Menu {
    confirmation: Option<Confirmation>,
    pub missing_save: bool,
    pub title_sel: usize,
    pub pause_sel: usize,
    pub settings_open: bool,
    pub settings_return: ReturnTo,
    pub settings_sel: usize,
    pub settings_bottom: usize,
    pub pending: Vec<MenuAction>,
    /// Громкость групп звуков и прочитана ли она уже из файла.
    pub mix: Mix,
    pub mix_loaded: bool,
    title_hits: Vec<(Rect, usize)>,
    pause_hits: Vec<(Rect, usize)>,
    settings_hits: Vec<(Rect, SettingsHit)>,
}

impl Menu {
    pub fn dismiss_confirmation(&mut self) {
        self.confirmation = None;
    }

    fn finish_confirmation(&mut self, host: &dyn ClientHost, restart: bool) {
        if let Some(dialog) = self.confirmation.take() {
            sound(host, CLICK, 0.4, 1.0);
            if restart {
                self.pending.push(dialog.action);
            }
        }
    }

    fn confirmation_key(&mut self, host: &dyn ClientHost, key: &str, repeat: bool) {
        let Some(dialog) = &mut self.confirmation else { return };
        if repeat {
            return;
        }
        match key {
            "escape" => self.finish_confirmation(host, false),
            "left" | "up" | "a" => dialog.restart = true,
            "right" | "down" | "d" => dialog.restart = false,
            "tab" => dialog.restart = !dialog.restart,
            "enter" | "keypad.enter" | "space" => {
                let restart = dialog.restart;
                self.finish_confirmation(host, restart);
            }
            _ => {}
        }
    }

    fn confirmation_hover(&mut self, at: [f32; 2]) -> bool {
        let Some(dialog) = &mut self.confirmation else { return false };
        if let Some(restart) = dialog.hit(at) {
            dialog.restart = restart;
        }
        true
    }

    fn confirmation_click(&mut self, host: &dyn ClientHost, at: [f32; 2]) -> bool {
        let Some(dialog) = &self.confirmation else { return false };
        if let Some(restart) = dialog.hit(at) {
            self.finish_confirmation(host, restart);
        }
        true
    }

    // ── Главный экран («title») ──────────────────────────────────────────────

    pub fn draw_title(&mut self, p: &mut Pen) {
        self.title_hits.clear();
        let [w, h] = p.size();
        // Виньетка уже в panorama_overlay. Второй слой гасил огни на берегу.
        if let Some(dialog) = &mut self.confirmation {
            return dialog.draw(p);
        }

        let compact = h < 265.0;
        let cx = (w / 2.0).floor();
        let logo_w = (w * 0.56).clamp(152.0, 224.0).min(w - 20.0).floor();
        let logo_h = (logo_w * (LOGO_SRC[1] / LOGO_SRC[0])).round();
        let line_w = 120.0f32.min(w - 24.0);
        let btn_w = 176.0f32.min(w - 28.0).floor();
        let btn_h = if compact { 20.0 } else { 22.0 };
        let btn_gap = if compact { 5.0 } else { 6.0 };
        let head_gap = if compact { 12.0 } else { 18.0 };

        let header_h = logo_h + 4.0 + 5.0 + 5.0 + 8.0;
        let buttons_h = btn_h * title_labels().len() as f32 + btn_gap * (title_labels().len() - 1) as f32;
        let total_h = header_h + head_gap + buttons_h;
        let top = ((h - total_h) * 0.46).max(8.0).floor();

        let logo_x = (cx - logo_w / 2.0).floor();
        p.d.sprite(tr("saga_ui:logo", "saga_ui:logo_en"), [0.0, 0.0, LOGO_SRC[0], LOGO_SRC[1]], [logo_x, top, logo_w, logo_h], None);

        let line_y = top + logo_h + 4.0;
        p.d.sprite("saga_ui:line", [0.0, 0.0, 120.0, 5.0], [(cx - line_w / 2.0).floor(), line_y, line_w, 5.0], None);

        let sub_y = line_y + 10.0;
        if self.missing_save {
            p.center(tr("Сохранение Долины не найдено", "No saved game found"), [cx, sub_y], GOLD);
        } else {
            p.center(tr("Осенний край", "An Autumn Land"), [cx, sub_y], TEXT);
        }

        let mut y = top + header_h + head_gap;
        let bx = (cx - btn_w / 2.0).floor();
        for (i, label) in title_labels().iter().enumerate() {
            let r = [bx, y, btn_w, btn_h];
            let hover = inside(r, p.mouse);
            if hover {
                p.hand();
            }
            let active = hover || self.title_sel == i;
            p.frame(if active { "button_on" } else { "button" }, r);
            if active {
                p.d.fill([r[0] + 2.0, r[1] + 4.0, 2.0, r[3] - 8.0], GOLD);
            }
            let fit = p.fit(label, btn_w - 14.0);
            p.center(&fit, [cx, r[1] + ((r[3] - 8.0) / 2.0).ceil()], if active { BRIGHT } else { TEXT });
            self.title_hits.push((r, i));
            y += btn_h + btn_gap;
        }
        // К языкам можно попасть до выбора мира, даже не читая остальные кнопки.
        let lang = [w - 72., 8., 64., 18.];
        let i = title_labels().len();
        let over = inside(lang, p.mouse);
        if over {
            p.hand();
        }
        let active = over || self.title_sel == i;
        p.frame(if active { "button_on" } else { "button" }, lang);
        p.center(tr("Русский", "English"), [w - 40., 13.], if active { BRIGHT } else { TEXT });
        self.title_hits.push((lang, i));
    }

    pub fn title_hover(&mut self, at: [f32; 2]) {
        if self.confirmation_hover(at) {
            return;
        }
        if let Some((_, i)) = self.title_hits.iter().find(|(r, _)| inside(*r, at)) {
            self.title_sel = *i;
        }
    }

    pub fn title_click(&mut self, host: &dyn ClientHost, at: [f32; 2]) -> bool {
        if self.confirmation_click(host, at) {
            return true;
        }
        let Some(&(_, i)) = self.title_hits.iter().find(|(r, _)| inside(*r, at)) else { return false };
        self.title_sel = i;
        self.title_activate(host, i);
        true
    }

    pub fn title_key(&mut self, host: &dyn ClientHost, key: &str, repeat: bool) -> bool {
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        if self.confirmation.is_some() {
            self.confirmation_key(host, key, repeat);
            return true;
        }
        let n = title_labels().len();
        match key {
            "tab" | "right" | "left" if !repeat => {
                self.title_sel = if self.title_sel == n { 0 } else { n };
                true
            }
            "up" | "down" | "w" | "s" if self.title_sel == n => {
                self.title_sel = 0;
                true
            }
            "up" | "w" => {
                self.title_sel = (self.title_sel + n - 1) % n;
                true
            }
            "down" | "s" => {
                self.title_sel = (self.title_sel + 1) % n;
                true
            }
            "enter" | "keypad.enter" | "space" if !repeat => {
                self.title_activate(host, self.title_sel);
                true
            }
            "enter" | "keypad.enter" | "space" => true,
            _ => false,
        }
    }

    fn title_activate(&mut self, host: &dyn ClientHost, i: usize) {
        sound(host, CLICK, 0.4, 1.0);
        let action = match i {
            0 => MenuAction::WorldList { new_game: false },
            1 => {
                self.confirmation = Some(Confirmation::new(MenuAction::WorldList { new_game: true }));
                return;
            }
            2 => MenuAction::OpenSettings(ReturnTo::Title),
            3 => MenuAction::Title(TitleRequest::Options),
            4 => MenuAction::Title(TitleRequest::Quit),
            5 => MenuAction::Language,
            _ => return,
        };
        self.pending.push(action);
    }

    // ── Экран паузы («paused») ───────────────────────────────────────────────

    pub fn draw_pause(&mut self, p: &mut Pen) {
        self.pause_hits.clear();
        let [w, h] = p.size();
        p.d.fill_gradient([0.0, 0.0, w, h], 0x580D_0906, 0x980D_0906);
        if let Some(dialog) = &mut self.confirmation {
            return dialog.draw(p);
        }

        let compact = h < 250.0;
        let fw = 204.0f32.min(w - 16.0).floor();
        let btn_w = (fw - 28.0).max(100.0);
        let btn_h = if compact { 20.0 } else { 22.0 };
        let btn_gap = if compact { 5.0 } else { 6.0 };
        let buttons_h = btn_h * pause_labels().len() as f32 + btn_gap * (pause_labels().len() - 1) as f32;
        let fh = (36.0 + buttons_h + 24.0).min(h - 12.0).floor();
        let (x, y) = (((w - fw) / 2.0).floor(), ((h - fh) / 2.0).floor());
        let cx = (x + fw / 2.0).floor();

        p.frame("frame", [x, y, fw, fh]);
        p.center(tr("Пауза", "Paused"), [cx, y + 10.0], GOLD);
        let line_w = 120.0f32.min(fw - 24.0);
        p.d.sprite("saga_ui:line", [0.0, 0.0, 120.0, 5.0], [(cx - line_w / 2.0).floor(), y + 23.0, line_w, 5.0], None);

        let mut by = y + 34.0;
        let bx = (cx - btn_w / 2.0).floor();
        for (i, label) in pause_labels().iter().enumerate() {
            let r = [bx, by, btn_w, btn_h];
            let hover = inside(r, p.mouse);
            if hover {
                p.hand();
            }
            let active = hover || self.pause_sel == i;
            p.frame(if active { "button_on" } else { "button" }, r);
            if active {
                p.d.fill([r[0] + 2.0, r[1] + 4.0, 2.0, r[3] - 8.0], GOLD);
            }
            let fit = p.fit(label, btn_w - 14.0);
            p.center(&fit, [cx, r[1] + ((r[3] - 8.0) / 2.0).ceil()], if active { BRIGHT } else { TEXT });
            self.pause_hits.push((r, i));
            by += btn_h + btn_gap;
        }

        if y + fh - 15.0 >= by + 2.0 {
            let hint = p.fit(tr("Esc — вернуться", "Esc to resume"), fw - 20.0);
            p.center(&hint, [cx, y + fh - 15.0], DIM);
        }
    }

    pub fn pause_hover(&mut self, at: [f32; 2]) {
        if self.confirmation_hover(at) {
            return;
        }
        if let Some((_, i)) = self.pause_hits.iter().find(|(r, _)| inside(*r, at)) {
            self.pause_sel = *i;
        }
    }

    pub fn pause_click(&mut self, host: &dyn ClientHost, at: [f32; 2]) -> bool {
        if self.confirmation_click(host, at) {
            return true;
        }
        let Some(&(_, i)) = self.pause_hits.iter().find(|(r, _)| inside(*r, at)) else { return false };
        self.pause_sel = i;
        self.pause_activate(host, i);
        true
    }

    pub fn pause_key(&mut self, host: &dyn ClientHost, key: &str, repeat: bool) -> bool {
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        if self.confirmation.is_some() {
            self.confirmation_key(host, key, repeat);
            return true;
        }
        let n = pause_labels().len();
        match key {
            "up" | "w" => {
                self.pause_sel = (self.pause_sel + n - 1) % n;
                true
            }
            "down" | "s" => {
                self.pause_sel = (self.pause_sel + 1) % n;
                true
            }
            "enter" | "keypad.enter" | "space" if !repeat => {
                self.pause_activate(host, self.pause_sel);
                true
            }
            "enter" | "keypad.enter" | "space" => true,
            _ => false,
        }
    }

    fn pause_activate(&mut self, host: &dyn ClientHost, i: usize) {
        sound(host, CLICK, 0.4, 1.0);
        let action = match i {
            0 => MenuAction::CloseScreen,
            1 => {
                self.confirmation = Some(Confirmation::new(MenuAction::Restart));
                return;
            }
            2 => MenuAction::OpenSettings(ReturnTo::Pause),
            3 => MenuAction::OpenOptionsFromPause,
            4 => MenuAction::Disconnect,
            _ => return,
        };
        self.pending.push(action);
    }

    // ── Экран «Настройки Долины» (ModScreen: saga_ui:settings) ───────────────

    pub fn draw_settings(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        self.settings_hits.clear();
        let snap = Snapshot::read(host);
        let [w, h] = p.size();
        p.d.fill_gradient([0.0, 0.0, w, h], 0x600D_0906, 0xB00D_0906);

        let compact = h < 268.0;
        let header_h = 22.0;
        let footer_h = if compact { 26.0 } else { 32.0 };
        let gap = if compact { 7.0 } else { 13.0 };
        // Строки сжимаются, чтобы все настройки поместились и на самом низком экране.
        let room = h - 10.0 - header_h - 3.0 - gap - footer_h;
        let row_h = (room / SETTINGS.len() as f32).floor().clamp(14.0, 20.0);
        let body_h = row_h * SETTINGS.len() as f32;
        let fw = (w - 14.0).min(324.0).floor();
        let fh = (header_h + 3.0 + body_h + gap + footer_h).min(h - 10.0).floor();
        let (x, y) = (((w - fw) / 2.0).floor(), ((h - fh) / 2.0).floor());
        let left = x + 10.0;
        let right = x + fw - 10.0;
        let inner_w = right - left;
        let cx = (x + fw / 2.0).floor();

        p.frame("frame", [x, y, fw, fh]);
        let title = p.fit(tr("Настройки Долины", "Game Settings"), inner_w - 22.0);
        p.center(&title, [cx, y + 7.0], GOLD);

        let close_r = [right - 10.0, y + 6.0, 10.0, 10.0];
        let close_over = inside(close_r, p.mouse);
        if close_over {
            p.hand();
        }
        p.text("×", [close_r[0] + 2.0, close_r[1]], if close_over { BRIGHT } else { FAINT });
        self.settings_hits.push((close_r, SettingsHit::Back));

        p.d.fill([left, y + 19.0, inner_w, 1.0], RULE);

        let ctrl_w = 104.0f32.min((inner_w * 0.42).floor()).max(82.0);
        let ctrl_x = right - ctrl_w;
        let label_max = (ctrl_x - left - 8.0).max(40.0);
        let btn_side = if row_h < 18.0 { 16.0 } else { 18.0 };
        let ctrl_h = (row_h - 3.0).max(12.0);

        let mut ry = y + header_h + 3.0;
        for (i, &(kind, ru, en)) in SETTINGS.iter().enumerate() {
            let label = tr(ru, en);
            let row_r = [left, ry, inner_w, row_h];
            let selected = self.settings_sel == i;
            if selected {
                p.frame("row", row_r);
            }
            self.settings_hits.push((row_r, SettingsHit::Row(i)));

            let text_y = ry + ((row_h - 8.0) / 2.0).floor();
            let fit_label = p.fit(label, label_max);
            p.text(&fit_label, [left + 5.0, text_y], if selected { BRIGHT } else { TEXT });

            let cy = ry + ((row_h - ctrl_h) / 2.0).floor();
            match kind {
                SettingKind::Vsync => {
                    let on = snap.vsync;
                    let tog_r = [ctrl_x, cy, ctrl_w, ctrl_h];
                    let over = inside(tog_r, p.mouse);
                    if over {
                        p.hand();
                    }
                    p.frame(if over || selected { "button_on" } else { "button" }, tog_r);
                    let val_label = if on { tr("Вкл", "On") } else { tr("Выкл", "Off") };
                    let col = if on { GOLD } else { DIM };
                    p.center(val_label, [ctrl_x + ctrl_w / 2.0, cy + ((ctrl_h - 8.0) / 2.0).ceil()], if over { BRIGHT } else { col });
                    self.settings_hits.push((tog_r, SettingsHit::Toggle(i)));
                }
                _ => {
                    let (val_text, can_dec, can_inc) = format_numeric(kind, &snap, &self.mix);
                    let dec_r = [ctrl_x, cy, btn_side, ctrl_h];
                    let inc_r = [ctrl_x + ctrl_w - btn_side, cy, btn_side, ctrl_h];
                    let dec_over = can_dec && inside(dec_r, p.mouse);
                    let inc_over = can_inc && inside(inc_r, p.mouse);
                    if dec_over || inc_over {
                        p.hand();
                    }
                    p.frame(
                        if !can_dec {
                            "button_off"
                        } else if dec_over {
                            "button_on"
                        } else {
                            "button"
                        },
                        dec_r,
                    );
                    p.center(
                        "−",
                        [dec_r[0] + dec_r[2] / 2.0, cy + ((ctrl_h - 8.0) / 2.0).ceil()],
                        if !can_dec {
                            FAINT
                        } else if dec_over {
                            BRIGHT
                        } else {
                            TEXT
                        },
                    );
                    if can_dec {
                        self.settings_hits.push((dec_r, SettingsHit::Step(i, -1)));
                    }

                    let val_w = (ctrl_w - btn_side * 2.0 - 4.0).max(16.0);
                    let val_x = ctrl_x + btn_side + 2.0;
                    let mut val_y = text_y;
                    if let Some(part) = volume_of(kind, &snap, &self.mix) {
                        // Дорожка ползунка под числом: видно уровень, щелчок ставит значение.
                        let track = [val_x + 2.0, cy + ctrl_h - 3.0, val_w - 4.0, 2.0];
                        val_y = val_y.min(track[1] - 9.0).max(ry);
                        p.d.fill(track, 0xFF29_2218);
                        let long = (track[2] * part.clamp(0.0, 1.0)).round();
                        if long > 0.0 {
                            p.d.fill([track[0], track[1], long, track[3]], if selected { GOLD } else { BRONZE });
                        }
                        let slide = [val_x, cy, val_w, ctrl_h];
                        if inside(slide, p.mouse) {
                            p.hand();
                        }
                        self.settings_hits.push((slide, SettingsHit::Slide(i)));
                    }
                    let fit_val = p.fit(&val_text, val_w);
                    p.center(&fit_val, [ctrl_x + ctrl_w / 2.0, val_y], if selected { BRIGHT } else { GOLD });

                    p.frame(
                        if !can_inc {
                            "button_off"
                        } else if inc_over {
                            "button_on"
                        } else {
                            "button"
                        },
                        inc_r,
                    );
                    p.center(
                        "+",
                        [inc_r[0] + inc_r[2] / 2.0, cy + ((ctrl_h - 8.0) / 2.0).ceil()],
                        if !can_inc {
                            FAINT
                        } else if inc_over {
                            BRIGHT
                        } else {
                            TEXT
                        },
                    );
                    if can_inc {
                        self.settings_hits.push((inc_r, SettingsHit::Step(i, 1)));
                    }
                }
            }
            ry += row_h;
        }

        // Нижняя панель кнопок: «Настройки камеры» и «Назад»
        let foot_y = y + fh - footer_h + 4.0;
        p.d.fill([left, foot_y - 4.0, inner_w, 1.0], RULE);

        let gap = 8.0;
        let half_w = ((inner_w - gap) / 2.0).floor();
        let b_h = (footer_h - 10.0).clamp(18.0, 20.0);
        let cam_r = [left, foot_y, half_w, b_h];
        let back_r = [right - half_w, foot_y, half_w, b_h];

        let bottom_focused = self.settings_sel == SETTINGS.len();
        for (idx, (r, label, hit)) in
            [(cam_r, tr("Настройки камеры", "Camera Settings"), SettingsHit::Camera), (back_r, tr("Назад", "Back"), SettingsHit::Back)]
                .into_iter()
                .enumerate()
        {
            let over = inside(r, p.mouse);
            if over {
                p.hand();
            }
            let active = over || (bottom_focused && self.settings_bottom == idx);
            p.frame(if active { "button_on" } else { "button" }, r);
            let fit = p.fit(label, r[2] - 8.0);
            p.center(&fit, [r[0] + r[2] / 2.0, r[1] + ((r[3] - 8.0) / 2.0).ceil()], if active { BRIGHT } else { TEXT });
            self.settings_hits.push((r, hit));
        }
    }

    pub fn settings_hover(&mut self, at: [f32; 2]) {
        // Ищем с конца: кнопки поверх строк.
        for &(r, hit) in self.settings_hits.iter().rev() {
            if inside(r, at) {
                match hit {
                    SettingsHit::Row(i) | SettingsHit::Step(i, _) | SettingsHit::Slide(i) | SettingsHit::Toggle(i) => self.settings_sel = i,
                    SettingsHit::Camera => {
                        self.settings_sel = SETTINGS.len();
                        self.settings_bottom = 0;
                    }
                    SettingsHit::Back => {
                        // Крестик не переводит фокус строки в подвал, только кнопка «Назад».
                        if r[2] > 20.0 {
                            self.settings_sel = SETTINGS.len();
                            self.settings_bottom = 1;
                        }
                    }
                }
                break;
            }
        }
    }

    pub fn settings_click(&mut self, host: &dyn ClientHost, at: [f32; 2]) -> bool {
        let Some(&(r, hit)) = self.settings_hits.iter().rev().find(|(r, _)| inside(*r, at)) else { return false };
        match hit {
            SettingsHit::Slide(i) => {
                self.settings_sel = i;
                let part = ((at[0] - r[0] - 2.0) / (r[2] - 4.0).max(1.0)).clamp(0.0, 1.0);
                self.set_volume(host, i, (part * 20.0).round() / 20.0);
            }
            SettingsHit::Row(i) => {
                self.settings_sel = i;
                // Щелчок по строке переключателя сразу меняет его.
                if matches!(SETTINGS[i].0, SettingKind::Vsync) {
                    self.apply_setting(host, i, 1);
                }
            }
            SettingsHit::Step(i, dir) => {
                self.settings_sel = i;
                self.apply_setting(host, i, dir);
            }
            SettingsHit::Toggle(i) => {
                self.settings_sel = i;
                self.apply_setting(host, i, 1);
            }
            SettingsHit::Camera => {
                sound(host, CLICK, 0.4, 1.0);
                self.pending.push(MenuAction::OpenCameraSettings);
            }
            SettingsHit::Back => {
                sound(host, CLICK, 0.4, 1.0);
                self.pending.push(MenuAction::CloseSettings);
            }
        }
        true
    }

    pub fn settings_key(&mut self, host: &dyn ClientHost, key: &str, repeat: bool) -> bool {
        let key = key.strip_prefix("key.keyboard.").unwrap_or(key);
        let total = SETTINGS.len() + 1;
        match key {
            "escape" if !repeat => {
                sound(host, CLICK, 0.35, 0.9);
                self.pending.push(MenuAction::CloseSettings);
                true
            }
            "up" | "w" => {
                self.settings_sel = (self.settings_sel + total - 1) % total;
                true
            }
            "down" | "s" => {
                self.settings_sel = (self.settings_sel + 1) % total;
                true
            }
            "left" | "a" => {
                if self.settings_sel < SETTINGS.len() {
                    self.apply_setting(host, self.settings_sel, -1);
                } else {
                    self.settings_bottom = 1 - self.settings_bottom;
                }
                true
            }
            "right" | "d" => {
                if self.settings_sel < SETTINGS.len() {
                    self.apply_setting(host, self.settings_sel, 1);
                } else {
                    self.settings_bottom = 1 - self.settings_bottom;
                }
                true
            }
            "enter" | "keypad.enter" | "space" if !repeat => {
                if self.settings_sel < SETTINGS.len() {
                    self.apply_setting(host, self.settings_sel, 1);
                } else {
                    sound(host, CLICK, 0.4, 1.0);
                    self.pending.push(if self.settings_bottom == 0 { MenuAction::OpenCameraSettings } else { MenuAction::CloseSettings });
                }
                true
            }
            "enter" | "keypad.enter" | "space" | "escape" => true,
            _ => false,
        }
    }

    fn apply_setting(&mut self, host: &dyn ClientHost, idx: usize, dir: i32) {
        let snap = Snapshot::read(host);
        if let Some(action) = step_option(SETTINGS[idx].0, &snap, &self.mix, dir) {
            sound(host, CLICK, 0.3, if dir > 0 { 1.08 } else { 0.94 });
            if let MenuAction::SetVolume(c, v) = action {
                self.mix.set(c, v);
            }
            self.pending.push(action);
        }
    }

    /// Громкость строки `idx` сразу в `v` (щелчок по дорожке).
    fn set_volume(&mut self, host: &dyn ClientHost, idx: usize, v: f32) {
        let action = match SETTINGS[idx].0 {
            SettingKind::MasterVolume => {
                if (Snapshot::read(host).master_volume - v).abs() < 0.001 {
                    return;
                }
                MenuAction::SetOption(ClientOption::MasterVolume, ClientOptionValue::Float(f64::from(v)))
            }
            SettingKind::Volume(c) => {
                if (self.mix.get(c) - v).abs() < 0.001 {
                    return;
                }
                self.mix.set(c, v);
                MenuAction::SetVolume(c, v)
            }
            _ => return,
        };
        sound(host, CLICK, 0.3, 1.0);
        self.pending.push(action);
    }
}

/// Доля дорожки для строки громкости; у остальных строк дорожки нет.
fn volume_of(kind: SettingKind, s: &Snapshot, mix: &Mix) -> Option<f32> {
    match kind {
        SettingKind::MasterVolume => Some(s.master_volume),
        SettingKind::Volume(c) => Some(mix.get(c)),
        _ => None,
    }
}

fn percent(v: f32) -> (String, bool, bool) {
    let pct = (v * 100.0).round().clamp(0.0, 100.0) as i32;
    (format!("{pct}%"), pct > 0, pct < 100)
}

fn format_numeric(kind: SettingKind, s: &Snapshot, mix: &Mix) -> (String, bool, bool) {
    match kind {
        SettingKind::MasterVolume => percent(s.master_volume),
        SettingKind::Volume(c) => percent(mix.get(c)),
        SettingKind::Fov => {
            let deg = s.fov.round() as i32;
            (format!("{deg}°"), deg > 60, deg < 100)
        }
        SettingKind::RenderDistance => {
            (format!("{} {}", s.render_distance, tr("чанк.", "chunks")), s.render_distance > 6, s.render_distance < 24)
        }
        SettingKind::Brightness => {
            let pct = (s.brightness * 100.0).round().clamp(0.0, 100.0) as i32;
            (format!("{pct}%"), pct > 0, pct < 100)
        }
        SettingKind::Sensitivity => {
            let pct = (s.sensitivity * 100.0).round().clamp(0.0, 100.0) as i32;
            (format!("{pct}%"), pct > 0, pct < 100)
        }
        SettingKind::GuiScale => {
            let label = if s.gui_scale == 0 { tr("Авто", "Auto").to_string() } else { s.gui_scale.to_string() };
            (label, s.gui_scale > 0, s.gui_scale < 4)
        }
        SettingKind::Vsync => (String::new(), false, false),
    }
}

fn step_option(kind: SettingKind, s: &Snapshot, mix: &Mix, dir: i32) -> Option<MenuAction> {
    let option = |opt, val| Some(MenuAction::SetOption(opt, val));
    match kind {
        SettingKind::MasterVolume => {
            let cur = (s.master_volume * 10.0).round() as i32;
            let next = (cur + dir).clamp(0, 10);
            if next == cur { None } else { option(ClientOption::MasterVolume, ClientOptionValue::Float(f64::from(next) / 10.0)) }
        }
        SettingKind::Volume(c) => {
            let cur = (mix.get(c) * 10.0).round() as i32;
            let next = (cur + dir).clamp(0, 10);
            (next != cur).then_some(MenuAction::SetVolume(c, next as f32 / 10.0))
        }
        SettingKind::Fov => {
            let cur = s.fov.round() as i32;
            let next = if dir > 0 { ((cur / 5) + 1) * 5 } else { ((cur - 1).div_euclid(5)) * 5 }.clamp(60, 100);
            if next == cur { None } else { option(ClientOption::Fov, ClientOptionValue::Float(f64::from(next))) }
        }
        SettingKind::RenderDistance => {
            let cur = s.render_distance;
            let next = if dir > 0 { ((cur / 2) + 1) * 2 } else { ((cur - 1).div_euclid(2)) * 2 }.clamp(6, 24);
            if next == cur { None } else { option(ClientOption::RenderDistance, ClientOptionValue::Int(next)) }
        }
        SettingKind::Brightness => {
            let cur = (s.brightness * 10.0).round() as i32;
            let next = (cur + dir).clamp(0, 10);
            if next == cur { None } else { option(ClientOption::Brightness, ClientOptionValue::Float(f64::from(next) / 10.0)) }
        }
        SettingKind::Sensitivity => {
            let cur = (s.sensitivity * 20.0).round() as i32;
            let next = (cur + dir).clamp(0, 20);
            if next == cur { None } else { option(ClientOption::Sensitivity, ClientOptionValue::Float(f64::from(next) / 20.0)) }
        }
        SettingKind::GuiScale => {
            let cur = s.gui_scale as i32;
            let next = (cur + dir).clamp(0, 4);
            if next == cur { None } else { option(ClientOption::GuiScale, ClientOptionValue::Int(next)) }
        }
        SettingKind::Vsync => option(ClientOption::Vsync, ClientOptionValue::Bool(!s.vsync)),
    }
}

/// Тёмный оверлей перезагрузки ресурсов вместо стандартного красного экрана.
pub fn draw_reload_overlay(p: &mut Pen, progress: f32) {
    let [w, h] = p.size();
    p.d.fill([0.0, 0.0, w, h], 0xFF0D_0906);
    let cx = (w / 2.0).floor();
    let cy = (h / 2.0).floor();
    p.center(tr("Загрузка…", "Loading…"), [cx, cy - 12.0], GOLD);

    let bar_w = 180.0f32.min(w - 40.0).max(40.0).floor();
    let bar_h = 5.0;
    let bx = (cx - bar_w / 2.0).floor();
    let by = cy + 6.0;
    p.d.fill([bx - 1.0, by - 1.0, bar_w + 2.0, bar_h + 2.0], 0xFF4D_3718);
    p.d.fill([bx, by, bar_w, bar_h], 0xFF16_1411);
    let fill_w = (bar_w * progress.clamp(0.0, 1.0)).round();
    if fill_w > 0.0 {
        p.d.fill([bx, by, fill_w, bar_h], BRONZE);
        p.d.fill([bx, by, fill_w, 1.0], GOLD);
    }
}
