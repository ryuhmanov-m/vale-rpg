//! Кнопки мыши и защита на экране игрока. Удар начинается здесь сразу, решает его сервер.
use crate::draw::{self, Order};
use crate::fight::{Buttons, Hands, RULES, any};
use crate::server::{FOES, item_id, kind_is, tier};
use crate::{Guard, LINKS, StrikeAsk};
use mod_api::*;
use std::sync::{LazyLock, Mutex};

pub static CLIENT: LazyLock<Mutex<Client>> = LazyLock::new(Mutex::default);

/// Прицел в траве между двумя ударами всё ещё означает защиту.
/// Двух с половиной секунд хватает и на передышку после выстрела.
const DEFENCE_TICKS: u64 = 50;

#[derive(Default)]
pub struct Client {
    ticks: u64,
    hands: Hands,
    /// Правая кнопка нажата ради дела, а не удара: до отпускания остаётся ванильной.
    using: bool,
    right_was: bool,
    guard: bool,
    slow: f32,
    guard_slow: f32,
    slow_until: u64,
    step: Option<(u64, [f32; 3])>,
    free_until: u64,
    /// Блоки, которые трогают по сюжету: присылает сервер.
    pub touch: Vec<String>,
    /// Что отдать игре вместо нажатий.
    attack: bool,
    usage: bool,
    /// Левая зажата ради ударов: блок, мелькнувший под прицелом, серию не прерывает.
    series: bool,
    weapon: Option<(String, String)>,
    /// После потери управления старая кнопка не начинает новый удар.
    released: [bool; 3],
    guard_was: bool,
    stagger_until: u64,
    /// Недавний замах на героя или удар, а не драка соседей.
    threatened_until: u64,
    foes: Option<Compound>,
}

fn down(host: &dyn ClientHost, key: &str) -> bool {
    host.mapping(key).ok().flatten().is_some_and(|k| k.down)
}

/// Куда идёт герой: сторона удара.
fn side(host: &dyn ClientHost) -> usize {
    let axis = |a: &str, b: &str| down(host, a) as i32 - down(host, b) as i32;
    match (axis("key.forward", "key.back"), axis("key.left", "key.right")) {
        (_, 1) => 2,
        (_, -1) => 3,
        (1, _) => 1,
        (-1, _) => 4,
        _ => 0,
    }
}

fn hostile(id: u32, data: Option<&Compound>) -> bool {
    crate::server::foe_ids(data).contains(&id)
}

impl Client {
    pub fn threatened(&mut self) {
        self.threatened_until = self.ticks + DEFENCE_TICKS;
    }

    pub fn react(&mut self, clip: &str) {
        self.hands = Hands::default();
        self.step = None;
        self.slow_until = 0;
        if clip == "stagger" {
            self.stagger_until = self.ticks + RULES.stagger;
        }
    }

    pub fn stunned(&self) -> bool {
        self.ticks < self.stagger_until
    }

    fn reset_buttons(&mut self, swap: bool) {
        // У F нет счётчика щелчков, как у мыши. Если до смены она была отпущена,
        // нажатие в том же такте уже относится к новой вещи.
        self.released = [false, false, swap && self.released[2] && !self.guard_was];
    }

    fn interrupt(&mut self, host: &mut dyn ClientHost, swap: bool) {
        self.hands.stop();
        self.using = false;
        self.series = false;
        self.right_was = false;
        self.attack = false;
        self.usage = false;
        self.step = None;
        self.slow_until = 0;
        self.free_until = 0;
        self.reset_buttons(swap);
        if std::mem::take(&mut self.guard)
            && let Some(l) = LINKS.get()
        {
            let _ = l.guard.send(host, &Guard { on: false });
        }
    }

    fn active(host: &dyn ClientHost) -> bool {
        host.playing()
            && host.window_focused()
            && !host.is_paused()
            && host.local_player().is_some_and(|p| p.is_spectator(host) != Some(true) && p.entity().is_alive(host) == Some(true))
    }

    /// В бою со щитом на ПКМ пропускаем только двери и калитки — декор, бочки и станки не срывают блок.
    fn use_block(&self, id: &str, defend: bool) -> bool {
        if defend { id.ends_with("_door") || id.ends_with("_fence_gate") } else { any(&RULES.use_blocks, id) || any(&self.touch, id) }
    }

    fn deed(&self, host: &dyn ClientHost, defend: bool) -> bool {
        match host.crosshair_target() {
            Some(CrosshairTarget::Entity { entity, .. }) => {
                !defend
                    && !hostile(entity.id(), self.foes.as_ref())
                    && entity.kind(host).is_some_and(|k| kind_is(host, &RULES.use_entities, &k.id(host)))
            }
            Some(CrosshairTarget::Block { state, .. }) => self.use_block(&state.block().id(host), defend),
            _ => false,
        }
    }

    pub fn fighting(&self) -> bool {
        self.guard || self.ticks < self.threatened_until || self.ticks < self.slow_until
    }

    fn defending(&self, shield: bool, guard_key: bool) -> bool {
        shield && (guard_key || self.fighting())
    }

    /// Новый запрос защиты отменяет только ещё не начатый удар. Для
    /// контрудара из-за щита нужно заново нажать левую кнопку.
    fn defend(&mut self, input: &ClickInput, shield: bool) {
        self.hands.cancel_pending();
        self.released[0] = !input.attack_down || input.attack_clicks > 0;
        if !shield {
            self.released[1] = !input.use_down || input.use_clicks > 0;
        }
    }

    pub fn click(&mut self, host: &mut dyn ClientHost, event: &ClientClickInputEvent) -> Option<ClickInput> {
        if !Self::active(host) {
            self.interrupt(host, false);
            return None;
        }
        let v = event.vanilla;
        if self.stunned() {
            self.interrupt(host, false);
            return Some(ClickInput { attack_clicks: 0, attack_down: false, use_clicks: 0, use_down: false, ..v });
        }
        if !event.held_repeat {
            self.decide(host, &v);
        }
        // Первый ответ закрывает событие для остальных модов. Мирный разговор
        // и применение вещи должны дойти до движка даже с мечом в руке.
        if !(self.attack && (v.attack_down || v.attack_clicks > 0) || self.usage && (v.use_down || v.use_clicks > 0)) {
            return None;
        }
        Some(ClickInput {
            attack_clicks: if self.attack { 0 } else { v.attack_clicks },
            attack_down: v.attack_down && !self.attack,
            use_clicks: if self.usage { 0 } else { v.use_clicks },
            use_down: v.use_down && !self.usage,
            ..v
        })
    }

    fn decide(&mut self, host: &mut dyn ClientHost, v: &ClickInput) {
        (self.attack, self.usage) = (false, false);
        let Some(player) = host.local_player() else { return };
        let me = player.entity();
        let Some(living) = host.living(me).filter(|_| player.is_spectator(host) != Some(true)) else { return };
        let item = item_id(host, host.local_held_stack(Hand::Main));
        let other = item_id(host, host.local_held_stack(Hand::Off));
        let shield = other.contains("shield");
        if self.weapon.as_ref().is_some_and(|(old, off)| old != &item || off != &other) {
            self.interrupt(host, true);
        }
        let class = RULES.class(&item);
        let off = class.and_then(|i| crate::fight::pair(&RULES.classes[i], &other));
        self.weapon = Some((item, other));
        let f = RULES.guard_key && host.is_down("saga_moves", "guard");
        self.released[0] |= !v.attack_down || v.attack_clicks > 0;
        self.released[1] |= !v.use_down || v.use_clicks > 0;
        self.released[2] |= !f;
        self.guard_was = f;
        let right = v.use_down || v.use_clicks > 0;
        if right && !self.right_was {
            self.using = self.deed(host, self.defending(shield, f));
        }
        self.right_was = v.use_down;
        let busy_item = host.local_item_use().is_some();
        let own_right = class.is_some_and(|c| !RULES.classes[c].right_is_use) && !self.using && !busy_item;

        // Строитель бьёт по блокам как раньше: своё только в воздух и по живому.
        let digs = player.may_build(host) == Some(true) && matches!(host.crosshair_target(), Some(CrosshairTarget::Block { .. }));
        self.attack = class.is_some() && (self.series || !digs) && !busy_item;
        self.series = self.attack && v.attack_down;
        self.usage = own_right;

        let can_guard = shield || class.is_some();
        let guard = can_guard && !busy_item && ((own_right && shield && v.use_down && self.released[1]) || (f && self.released[2]));
        self.guard_slow = RULES.guards[if shield {
            0
        } else if class.is_some_and(|c| RULES.classes[c].name == "fist") {
            2
        } else {
            1
        }]
        .slow;
        if guard != self.guard {
            if guard {
                self.defend(v, shield);
            }
            self.guard = guard;
            if let Some(l) = LINKS.get() {
                let _ = l.guard.send(host, &Guard { on: guard });
            }
        }

        let now = self.ticks as f64 * 0.05;
        if let Some(class) = class {
            // У посоха правая кнопка читает чары. Для выпада с ним пригибаемся перед ударом.
            let thrust = RULES.classes[class].right_is_use && !shield && me.is_shift_key_down(host) == Some(true);
            let click = self.attack && v.attack_clicks > 0;
            let held = self.attack && v.attack_down && self.released[0];
            let b = Buttons {
                off,
                light_click: click && !thrust,
                light_down: held && !thrust,
                heavy_click: (click && thrust) || own_right && !shield && v.use_clicks > 0,
                heavy_down: (held && thrust) || own_right && !shield && v.use_down && self.released[1],
            };
            let rate = living.attribute_value(host, "minecraft:attack_speed").unwrap_or(4.0) as f32;
            if let Some(s) = self.hands.start(now, b, class, tier(host, living, class), side(host), rate, || {
                crate::server::relative_damage(host, living, |hand| host.local_held_stack(hand))
            }) {
                let (blow, time) = (s.blow(), s.timing(rate));
                if let Some(l) = LINKS.get() {
                    let _ = l.strike.send(host, &StrikeAsk { heavy: s.heavy, side: s.side as u8, pressed: u8::from(self.hands.pressed) });
                }
                draw::order(me.id(), Order::Play { clip: s.clip_name(), speed: time.speed });
                self.slow = blow.slow;
                self.slow_until = self.ticks + (time.total / 0.05 * 0.8) as u64;
                if blow.step != 0.0
                    && let Some([yaw, _]) = host.local_rotation()
                {
                    // На земле толчок гаснет вдвое за такт: путь примерно 2.2 от скорости.
                    let (sin, cos) = yaw.to_radians().sin_cos();
                    let v = blow.step / 2.2;
                    self.step = Some((
                        self.ticks + (if blow.step < 0.0 { time.hit + 0.05 } else { time.hit - 0.12 } / 0.05).max(0.0) as u64,
                        [-sin * v, 0.0, cos * v],
                    ));
                }
            }
        } else {
            self.hands.stop();
        }
    }

    pub fn tick(&mut self, host: &mut dyn ClientHost) {
        if !host.is_paused() {
            self.ticks += 1;
        }
        if !Self::active(host) {
            self.interrupt(host, false);
            return;
        }
        self.foes = host.local_player().and_then(|p| FOES.get_existing(host, p.uuid()).ok().flatten());
        if self.step.is_some() && self.weapon.as_ref().is_some_and(|(old, _)| old != &item_id(host, host.local_held_stack(Hand::Main))) {
            self.interrupt(host, true);
        }
        if let Some((_, kick)) = self.step.take_if(|(at, _)| *at <= self.ticks)
            && host.local_is_on_ground()
        {
            host.push_player(kick);
            self.free_until = self.ticks + 4;
        }
        let guard = if self.guard { self.guard_slow } else { 1.0 };
        let slow = if self.ticks < self.slow_until { self.slow } else { guard };
        if slow < 1.0
            && self.ticks >= self.free_until
            && host.local_is_on_ground()
            && let Some([x, y, z]) = host.local_player().and_then(|p| p.entity().velocity(host))
        {
            let k = f64::from(slow);
            host.set_local_player_velocity([x * k, y, z * k]);
        }
    }
}

#[test]
fn raising_the_shield_breaks_attack_repeat_but_not_its_own_hold() {
    let mut c = Client { released: [true; 3], ..Default::default() };
    let held = ClickInput { attack_down: true, use_down: true, ..Default::default() };
    c.defend(&held, true);
    assert_eq!(c.released, [false, true, true]);
    c.defend(&held, false);
    assert_eq!(c.released, [false, false, true]);
    c.defend(&ClickInput { attack_clicks: 1, ..held }, true);
    assert!(c.released[0]);
}

#[test]
fn raising_the_shield_between_hits_never_harvests_the_field() {
    let mut c = Client { ticks: 100, touch: vec!["tall_grass".into()], ..Client::default() };
    let grass = |c: &Client| c.use_block("minecraft:tall_grass", c.defending(true, false));
    assert!(grass(&c));
    c.threatened();
    c.ticks += 33;
    assert!(!grass(&c));
    assert!(c.use_block("minecraft:tall_grass", c.defending(false, false)));
    assert!(c.use_block("minecraft:oak_door", c.defending(true, false)));
    c.ticks = 100 + DEFENCE_TICKS;
    assert!(grass(&c));
    assert!(!c.use_block("minecraft:tall_grass", c.defending(true, true)));
}

#[test]
fn a_new_guard_press_on_the_swap_tick_is_not_a_held_key() {
    for (swap, was, allow) in [(true, false, true), (true, true, false), (false, false, false)] {
        let mut c = Client { released: [true; 3], guard_was: was, ..Client::default() };
        c.reset_buttons(swap);
        assert_eq!(c.released, [false, false, allow]);
    }
}

#[test]
fn the_same_guard_can_be_a_speaker_or_a_foe() {
    let data = |s: &str| Compound::from([("json".into(), Tag::String(s.into()))]);
    assert!(hostile(15, Some(&data("[12,15]"))));
    assert!(!hostile(150, Some(&data("[12,15]"))));
    assert!(!hostile(15, Some(&data("[]"))) && !hostile(15, None));
    assert!(!hostile(15, Some(&data("[15, -1]"))) && !hostile(15, Some(&data("15"))));
}
