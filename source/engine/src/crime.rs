//! Скрытность, краденое, отмычки и карманная кража.
use crate::data::{Npc, Pocket};
use crate::hero::{hour, stat};
use crate::law::{self, Offence, visible};
use crate::play::{Engine, colored, distance, look};
use crate::rules::DAY;
use crate::state::{self, State};
use crate::windows::Window;
use mod_api::serde_json::json;
use mod_api::*;
use saga_protocol::locale::{is_ru, tr};

pub const STOLEN: &str = "saga_stolen";
const DATA: &str = "minecraft:custom_data";

// ---------- Краденое ----------

/// Помечает NBT-запись вещи как краденую в округе `area` в момент `clock`.
pub fn mark_stolen(raw: &mut Compound, area: &str, area_name: &str, clock: f64) {
    let tag = Tag::compound([
        ("area", Tag::String(area.into())),
        ("name", Tag::String(area_name.into())),
        ("at", Tag::Long(clock.round() as i64)),
    ]);
    let components = match raw.get_mut(&"components".into()) {
        Some(Tag::Compound(c)) => c,
        _ => {
            raw.insert("components".into(), Tag::Compound(Compound::new()));
            let Some(Tag::Compound(c)) = raw.get_mut(&"components".into()) else { return };
            c
        }
    };
    match components.get_mut(&DATA.into()) {
        Some(Tag::Compound(c)) => {
            c.insert(STOLEN.into(), tag);
        }
        _ => {
            components.insert(DATA.into(), Tag::compound([(STOLEN, tag)]));
        }
    }
}

/// Читает пометку краденого из NBT-записи вещи: `(округ, название, время)`.
pub fn stolen_info(raw: &Compound) -> Option<(String, String, f64)> {
    let Tag::Compound(components) = raw.get(&"components".into())? else { return None };
    let Tag::Compound(data) = components.get(&DATA.into())? else { return None };
    let Tag::Compound(s) = data.get(&STOLEN.into())? else { return None };
    let area = match s.get(&"area".into()) {
        Some(Tag::String(t)) => t.to_string().ok()?,
        _ => return None,
    };
    let name = match s.get(&"name".into()) {
        Some(Tag::String(t)) => t.to_string().unwrap_or_default(),
        _ => String::new(),
    };
    let at = match s.get(&"at".into()) {
        Some(Tag::Long(n)) => *n as f64,
        Some(Tag::Int(n)) => f64::from(*n),
        Some(Tag::Double(bits)) => f64::from_bits(*bits),
        _ => 0.0,
    };
    Some((area, name, at))
}

/// Считается ли вещь ещё «горячей» в момент `clock`.
pub fn is_hot(raw: &Compound, clock: f64, hot_ticks: f64) -> bool {
    hot_ticks > 0.0 && stolen_info(raw).is_some_and(|(_, _, at)| (clock - at) < hot_ticks)
}

/// Стирает пометку `saga_stolen` с NBT-записи вещи. Возвращает `true`, если она была.
pub fn clear_stolen(raw: &mut Compound) -> bool {
    let Some(Tag::Compound(components)) = raw.get_mut(&"components".into()) else { return false };
    let Some(Tag::Compound(data)) = components.get_mut(&DATA.into()) else { return false };
    data.remove(&STOLEN.into()).is_some()
}

/// Цена скупщика за краденую вещь: половина обычной скупки, округлённая вверх, не меньше 1.
pub fn fence_price(price: f64) -> f64 {
    (price * 0.5).ceil().max(1.0)
}

// ---------- Скрытность ----------

/// Смотрит ли свидетель `witness` в сторону точки `target` (в пределах конуса `cos >= max_cos`).
pub fn sees_front(host: &dyn ServerHost, witness: EntityRef, target: [f64; 3], max_cos: f64) -> bool {
    let (Some(at), Some(rot)) = (witness.position(host), witness.rotation(host)) else { return false };
    let dir = look(rot);
    front_cone(at, [dir[0], dir[2]], target, max_cos)
}

pub fn front_cone(at: [f64; 3], dir_xz: [f64; 2], target: [f64; 3], max_cos: f64) -> bool {
    let (dx, dz) = (target[0] - at[0], target[2] - at[2]);
    let len = dx.hypot(dz);
    if len < 0.01 {
        return true;
    }
    let dlen = dir_xz[0].hypot(dir_xz[1]).max(0.001);
    (dx * dir_xz[0] + dz * dir_xz[1]) / (len * dlen) >= max_cos
}

/// Дальность, с которой человек замечает тихое дело.
pub fn stealth_range(front: bool, sneak: bool, night: bool, asleep: bool) -> f64 {
    if asleep {
        return 0.0;
    }
    if !front {
        return if sneak { 1.1 } else { 3.0 };
    }
    let base = if night { 8.0 } else { 12.0 };
    if sneak { base / 1.6 } else { base }
}

/// Итоговая дальность, с которой свидетель замечает игрока с учётом навыка «Скрытность» и вех.
pub fn spot_reach(s: &State, front: bool, sneak: bool, night: bool, asleep: bool) -> f64 {
    let mut reach = stealth_range(front, sneak, night, asleep);
    reach *= crate::mastery::stealth_notice_mult(s);
    if !sneak && crate::mastery::has_milestone(s, "stealth", 25) {
        reach *= 0.80;
    }
    if night && crate::mastery::has_milestone(s, "stealth", 75) {
        reach *= 0.75;
    }
    reach
}

/// Короткие естественные реплики настороженного жителя при скрытности в зоне `alert == 2`.
pub fn stealth_alert_lines() -> &'static [&'static str] {
    if is_ru() {
        &["Кто там?", "Показалось…", "Шорох какой-то.", "Хм… кто-то прошёл?"]
    } else {
        &["Who's there?", "Must've imagined it…", "Something's rustling.", "Hm… did someone just go by?"]
    }
}

/// Кулдаун настороженной реплики одного жителя (16–20 секунд в тиках).
pub const STEALTH_REMARK_MIN_COOLDOWN: u64 = 320;
pub const STEALTH_REMARK_MAX_COOLDOWN: u64 = 400;
/// Кулдаун настороженного поворота головы одного жителя (4 секунды).
pub const STEALTH_LOOK_COOLDOWN: u64 = 80;
/// Сколько тиков житель удерживает настороженный взгляд (~2.25 секунды).
pub const STEALTH_LOOK_HOLD: u64 = 45;
/// Пауза между настороженными репликами от разных жителей для одного игрока (7 секунд).
pub const STEALTH_PLAYER_REMARK_COOLDOWN: u64 = 140;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StealthReactionCheck {
    pub alert: u8,
    pub is_crouching: bool,
    pub resident_awake: bool,
    pub resident_talking: bool,
    pub resident_in_combat: bool,
    pub player_in_combat: bool,
    pub now: u64,
    pub look_ready_at: u64,
    pub remark_ready_at: u64,
    pub player_remark_ready_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StealthReaction {
    pub should_look: bool,
    pub should_remark: bool,
}

/// Проверяет, должен ли житель повернуть голову и обронить короткую настороженную реплику.
pub fn evaluate_stealth_reaction(c: StealthReactionCheck) -> StealthReaction {
    if !c.is_crouching || c.alert != 2 || !c.resident_awake || c.resident_talking || c.resident_in_combat || c.player_in_combat {
        return StealthReaction { should_look: false, should_remark: false };
    }
    StealthReaction {
        should_look: c.now >= c.look_ready_at,
        should_remark: c.now >= c.remark_ready_at && c.now >= c.player_remark_ready_at,
    }
}

/// Уровень заметности в приседе относительно одного свидетеля/врага:
/// - `1` — в тени (вне видимости/слуха);
/// - `2` — настороже / близко (на краю видимости или в радиусе слуха за спиной);
/// - `3` — прямо на виду (совпадает с реальной проверкой `spots`).
pub fn witness_stealth_alert(far: f64, reach: f64, front: bool, has_los: bool, asleep: bool) -> u8 {
    if asleep || !has_los || reach <= 0.0 {
        return 1;
    }
    if far <= reach {
        return 3;
    }
    let caution = if front { reach * 1.6 } else { (reach * 2.5).max(3.5) };
    if far <= caution { 2 } else { 1 }
}

/// Замечает ли житель `witness` проступок игрока в точке `at`.
pub fn spots(host: &mut dyn ServerHost, witness: EntityRef, player: PlayerRef, at: [f64; 3], night: bool, loud: bool) -> bool {
    let Some(pos) = witness.position(host) else { return false };
    let far = distance(pos, at);
    if loud {
        return far <= 14.0 && visible(host, witness, at);
    }
    let asleep = witness.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping"));
    let sneak = player.entity().is_shift_key_down(host).unwrap_or(false);
    let front = sees_front(host, witness, at, 0.42);
    let s = state::load(host, player.uuid());
    let reach = spot_reach(&s, front, sneak, night, asleep);
    reach > 0.0 && far <= reach && visible(host, witness, at)
}

// ---------- Замки и отмычки ----------

/// Детерминированная последовательность поворотов замка: `false` — влево, `true` — вправо.
pub fn lock_code(pos: [i32; 3], level: u8) -> Vec<bool> {
    let len = match level {
        1 => 3,
        2 => 5,
        _ => 7,
    };
    let mut h = 2166136261u32;
    for v in [pos[0], pos[1], pos[2], i32::from(level) * 31] {
        for b in v.to_le_bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(16777619);
        }
    }
    let mut code = Vec::with_capacity(len);
    for i in 0..len {
        h = h.wrapping_mul(1664525).wrapping_add(1013904223 ^ i as u32);
        code.push((h >> 24) & 1 == 1);
    }
    // Не все повороты в одну сторону.
    if code.iter().all(|&b| b == code[0]) {
        code[len / 2] = !code[0];
    }
    code
}

/// Вероятность сломать отмычку при ошибке.
pub fn break_chance(level: u8, sleight: f64, agility: f64) -> f64 {
    let base = match level {
        1 => 0.70,
        2 => 0.82,
        _ => 0.92,
    };
    (base - 0.15 * sleight - 0.006 * agility).clamp(0.15, 0.95)
}

pub fn lock_title(level: u8, door: bool) -> &'static str {
    match (level, door) {
        (1, true) => tr("Простой замок", "Simple lock"),
        (2, true) => tr("Хитрый замок", "Tricky lock"),
        (_, true) => tr("Крепкий замок", "Sturdy lock"),
        (1, false) => tr("Простой запор", "Simple latch"),
        (2, false) => tr("Хитрый запор", "Tricky latch"),
        (_, false) => tr("Крепкий запор", "Sturdy latch"),
    }
}

fn lock_xp(level: u8) -> f64 {
    match level {
        1 => 15.0,
        2 => 30.0,
        _ => 50.0,
    }
}

// ---------- Карманная кража ----------

/// Доступна ли попытка залезть в карман данной сложности.
pub fn can_attempt_pocket(diff: u8, sleight: f64, agility: f64) -> bool {
    match diff {
        0 | 1 => true,
        2 => sleight >= 1.0 || agility >= 20.0,
        _ => sleight >= 2.0 || agility >= 35.0,
    }
}

/// Шанс тихо вытянуть вещь из кармана (базовая формула).
pub fn pocket_chance(diff: u8, sleight: f64, agility: f64, distracted: bool, watched: bool) -> f64 {
    let base = match diff {
        1 => 0.45,
        2 => 0.25,
        _ => 0.10,
    };
    let bonus = if distracted { 0.15 } else { 0.0 } - if watched { 0.25 } else { 0.0 };
    (base + 0.14 * sleight + 0.012 * agility + bonus).clamp(0.05, 0.95)
}

/// Итоговый честный шанс кражи с учётом `pickpocket_bonus` и `perception` —
/// используется одинаково в подсказке окна кражи и при самой попытке!
pub fn effective_pocket_chance(
    lib: &crate::data::Library,
    s: &State,
    diff: u8,
    sleight: f64,
    agility: f64,
    distracted: bool,
    watched: bool,
) -> f64 {
    let perc = ((stat(lib, s, "perception") - 5.0).max(0.0) * 0.004).min(0.18);
    (pocket_chance(diff, sleight, agility, distracted, watched) + crate::mastery::pickpocket_bonus(s) + perc).clamp(0.05, 0.96)
}

/// Словесная оценка риска без процентов.
pub fn chance_label(chance: f64) -> (&'static str, &'static str) {
    if chance >= 0.80 {
        (tr("Легко", "Easy"), "good")
    } else if chance >= 0.55 {
        (tr("Можно рискнуть", "Worth a try"), "warn")
    } else if chance >= 0.30 {
        (tr("Опасно", "Risky"), "risk")
    } else {
        (tr("Почти наверняка заметит", "Almost certain to be caught"), "bad")
    }
}

fn lock_key(prefix: &str, pos: [i32; 3]) -> String {
    format!("{prefix}:{},{},{}", pos[0], pos[1], pos[2])
}

fn pocket_flag(npc: &str, idx: usize) -> String {
    format!("~pocket:{npc}:{idx}")
}

fn pocket_available(s: &State, npc: &str, idx: usize, p: &Pocket, clock: f64) -> bool {
    let flag = pocket_flag(npc, idx);
    let Some(&at) = s.flags.get(&flag) else { return true };
    if p.once || at < 0.0 {
        return false;
    }
    clock - at >= 3.0 * DAY
}

impl Engine {
    /// Честное состояние скрытности для `saga:view` (`0`..=`3`), переиспользующее те же формулы, что и `spots`:
    /// - `0` — герой не крадётся;
    /// - `1` — крадётся в тени (никто не видит);
    /// - `2` — крадётся, но кто-то близко / на краю видимости;
    /// - `3` — крадётся прямо на виду у жителя, стражи или врага.
    pub fn stealth_state(&self, host: &mut dyn ServerHost, player: PlayerRef, s: &State, now: u64) -> u8 {
        if player.entity().is_shift_key_down(host) != Some(true) {
            self.live(player.uuid(), |l| {
                l.stealth = 0;
                l.stealth_at = 0;
            });
            return 0;
        }
        if let Some(cached) = self.live(player.uuid(), |l| (l.stealth > 0 && now < l.stealth_at).then_some(l.stealth)) {
            return cached;
        }
        let Some(here) = player.entity().position(host) else { return 1 };
        let eye = player.entity().eye_position(host).unwrap_or(here);
        let night = self.is_night(host, player);
        let foes = self.live(player.uuid(), |l| l.foes.clone().unwrap_or_default());
        let mut level = 1u8;
        let mut cautious: Vec<(String, EntityRef)> = Vec::new();

        for (id, e, pos) in self.nearby_people(host, here, 16.0) {
            if self.down(e) || self.is_follower(e.id()) {
                continue;
            }
            let far = distance(pos, eye);
            if foes.contains(&e.id()) && far <= 16.0 && visible(host, e, eye) {
                level = 3;
                break;
            }
            let asleep = e.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping"));
            if asleep {
                continue;
            }
            let front = sees_front(host, e, eye, 0.42);
            let reach = spot_reach(s, front, true, night, false);
            let max_check = if front { reach * 1.6 } else { (reach * 2.5).max(3.5) };
            if far <= max_check {
                let has_los = visible(host, e, eye);
                let alert = witness_stealth_alert(far, reach, front, has_los, false);
                if alert == 2 {
                    cautious.push((id, e));
                }
                level = level.max(alert);
                if level == 3 {
                    break;
                }
            }
        }

        if level < 3
            && let Some(lvl) = player.level(host)
        {
            let lib = self.lib();
            let notice_mult = self.beast_notice_mult(host, player);
            for e in lvl.entities_in(host, here.map(|x| x - 16.0), here.map(|x| x + 16.0)).unwrap_or_default() {
                if e == player.entity() || e.is_alive(host) != Some(true) || self.is_follower(e.id()) {
                    continue;
                }
                let hostile = e.kind(host).is_some_and(|k| {
                    let id = k.id(host);
                    !crate::people::is_person(host, &id)
                        && lib.beast_of(&id).map_or_else(|| k.category(host) == Some(MobCategory::Monster), |(_, b)| b.hostile)
                });
                if !hostile {
                    continue;
                }
                if host.mob(e).and_then(|m| m.target(host)).is_some_and(|t| t.entity() == player.entity()) {
                    level = 3;
                    break;
                }
                let Some(pos) = e.position(host) else { continue };
                let far = distance(pos, eye);
                let ahead = sees_front(host, e, eye, 0.0);
                let base_notice = 10.0 * notice_mult;
                let reach = if ahead { base_notice / 2.0 } else { base_notice / 6.0 };
                let max_check = if ahead { reach * 1.6 } else { (reach * 2.5).max(3.5) };
                if far <= max_check {
                    let has_los = visible(host, e, eye);
                    level = level.max(witness_stealth_alert(far, reach, ahead, has_los, false));
                    if level == 3 {
                        break;
                    }
                }
            }
        }

        if level == 2 && !cautious.is_empty() && player.entity().is_alive(host) == Some(true) && player.is_spectator(host) == Some(false) {
            let player_in_combat = !foes.is_empty()
                || self.live(player.uuid(), |l| {
                    now < l.combat_until
                        || l.window.as_ref().is_some_and(|(_, w)| !matches!(w, Window::Lockpick { .. } | Window::Pickpocket { .. }))
                });
            for (id, e) in cautious {
                self.stealth_react_resident(host, player, &id, e, eye, now, player_in_combat);
            }
        }

        self.live(player.uuid(), |l| {
            l.stealth = level;
            l.stealth_at = now + 4;
        });
        level
    }

    /// Есть ли в сумке героя хотя бы одна ещё «горячая» краденая вещь.
    pub fn has_hot_items(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let Some(pack) = self.pack(host, player) else { return false };
        pack.count_any_hot(self.clock(host, player), self.hot_ticks()) > 0
    }

    /// Состаривает / очищает пометку «краденое» со всех вещей в сумке за плату `fee`.
    pub fn launder_stolen(&self, host: &mut dyn ServerHost, player: PlayerRef, fee: f64) {
        let clock = self.clock(host, player);
        let hot_ticks = self.hot_ticks();
        let Some(mut pack) = self.pack(host, player) else { return };
        let count = pack.cleanse_all_stolen(clock, hot_ticks);
        if count == 0 {
            let _ = player
                .action_bar(host, colored(tr("В сумке нет ничего с чужим клеймом", "Nothing in your bag bears a stolen mark"), "#b0a695"));
            return;
        }
        let Some(mut s) = state::restore(host, player) else { return };
        if s.gold < fee {
            let _ = player.action_bar(host, colored(tr("Не хватает золота", "Not enough gold"), "#d04040"));
            return;
        }
        s.gold -= fee;
        if host
            .transaction(|host, _| {
                self.keep(host, player, pack)?;
                state::save(host, player.uuid(), s)
            })
            .is_err()
        {
            return;
        }
        self.tidy(host, player);
        player.play_sound(host, "minecraft:block.grindstone.use", SoundSource::Players, 0.6, 0.85);
        let _ = player.action_bar(
            host,
            colored(&if is_ru() { format!("Клеймо сошло (вещей: {count})") } else { format!("Stolen marks removed: {count}") }, "#e8c872"),
        );
    }

    /// Бросок комка земли (`common:mud_clod`) вперёд: отвлекает ближайших людей в точку удара.
    pub fn toss_distraction(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let (Some(eye), Some(rot)) = (player.entity().eye_position(host), player.entity().rotation(host)) else { return false };
        let dir = look(rot);
        let target = [eye[0] + dir[0] * 7.5, (eye[1] + dir[1] * 7.5).max(eye[1] - 2.0), eye[2] + dir[2] * 7.5];
        let ctx = self.story_ctx(host, player);
        if self.take(host, &ctx, "common:mud_clod", Some(1)) == 0 {
            return false;
        }
        if let Some(lvl) = player.level(host) {
            lvl.play_sound(host, "minecraft:block.gravel.hit", target, SoundSource::Blocks, 0.9, 0.85);
        }
        let mut turned = 0u32;
        for (id, e, _) in self.nearby_people(host, target, 9.0) {
            if !e.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping")) {
                self.distract_person(host, &id, e, target, 110);
                turned += 1;
            }
        }
        if turned > 0 {
            self.practice(host, player, "stealth", 0.30);
            let _ = player.action_bar(host, colored(tr("Кто-то обернулся на звук", "Someone turned at the sound"), "#c8b890"));
        }
        true
    }

    /// Игра на лютне (`common:lute`): короткая мелодия отвлекает слушателей, а в людных местах раз в день бросают монетку.
    pub fn play_lute(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let Some(here) = player.entity().position(host) else { return false };
        let now = self.now();
        let last = self.live(player.uuid(), |l| l.greetings.get("lute").copied().unwrap_or(0));
        if now < last + 40 {
            return true;
        }
        self.live(player.uuid(), |l| l.greetings.insert("lute".into(), now));
        // Живой перебор из 4 нот.
        let motif: [f32; 4] = if self.roll() < 0.5 { [0.89, 1.0, 1.12, 1.33] } else { [1.0, 1.19, 1.06, 0.89] };
        if let Some(lvl) = player.level(host) {
            lvl.play_sound(host, "minecraft:block.note_block.guitar", here, SoundSource::Players, 0.9, motif[0]);
            for (i, &p) in motif[1..].iter().enumerate() {
                let mut ctx = self.story_ctx(host, player);
                ctx.pos = here;
                self.schedule_sound(player.uuid(), now + (i as u64 + 1) * 5, ctx, "minecraft:block.note_block.guitar", 0.8, f64::from(p));
            }
        }
        let listeners: Vec<_> = self
            .nearby_people(host, here, 8.0)
            .into_iter()
            .filter(|(_, e, _)| !e.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping")))
            .collect();
        for (id, e, _) in &listeners {
            self.distract_person(host, id, *e, here, 100);
        }
        if listeners.len() >= 2 {
            let clock = self.clock(host, player);
            let s_lute = state::load(host, player.uuid());
            let ready = s_lute.flags.get("~lute_tip").is_none_or(|&t| clock - t >= DAY);
            if ready {
                let speech_bonus = ((stat(&self.lib(), &s_lute, "speech") - 5.0).max(0.0) / 15.0).floor();
                let tip = (2 + (listeners.len().min(5) as i64 - 2)) as f64 + speech_bonus;
                state::change(host, player.uuid(), |s| {
                    s.flags.insert("~lute_tip".into(), clock);
                    s.gold += tip;
                });
                let who = self.lib().npcs.get(&listeners[0].0).map_or(tr("Слушатель", "Listener"), |n| n.name.as_str()).to_string();
                let _ = player.tell(
                    host,
                    colored(&format!("{who}: {}", tr("Славно наиграл! Держи на кружку.", "Fine playing! Have a drink on me.")), "#edcb90"),
                );
                let _ = player.action_bar(
                    host,
                    colored(&format!("{}: +{} {}", tr("За игру на лютне", "Lute tips"), tip as i64, tr("з.", "gold")), "#e8c872"),
                );
            }
        }
        true
    }

    pub fn is_night(&self, host: &dyn ServerHost, p: PlayerRef) -> bool {
        let h = hour(self.clock(host, p));
        !(5.0..21.0).contains(&h)
    }

    pub fn hot_ticks(&self) -> f64 {
        self.lib().rules.stolen_days * DAY
    }

    /// Проверяет, принадлежит ли блок `pos` округу (для пометки краденого и виры).
    /// Сундуки внутри дома, которым владеет сам герой (`house.own`), чужими не считаются.
    pub fn owner_area(&self, host: &mut dyn ServerHost, p: PlayerRef, pos: [i32; 3]) -> Option<(String, String)> {
        let lib = self.lib();
        let (id, a) = lib
            .areas
            .iter()
            .find(|(_, a)| a.owner.iter().any(|spot| lib.point(spot).is_some_and(|pt| pt.map(|x| x.floor() as i32) == pos)))?;
        let owned_by_hero = a
            .houses
            .iter()
            .any(|h| !h.own.is_empty() && (0..3).all(|i| (h.min[i]..=h.max[i]).contains(&pos[i])) && self.check(host, p, &h.own));
        (!owned_by_hero).then(|| (id.clone(), a.name.clone()))
    }

    /// Дверь уже взломана в эти сутки, открыта ключом, или начинается взлом отмычкой.
    /// `Some(false)` — дверь открыта (пропускаем), `Some(true)` — перехватили (открыли окно взлома), `None` — нет ключа/отмычки.
    pub fn try_pick_door(&self, host: &mut dyn ServerHost, p: PlayerRef, area: &str, door: [i32; 3], level: u8, key: &str) -> Option<bool> {
        let clock = self.clock(host, p);
        let s = state::load(host, p.uuid());
        let picked = lock_key("~picked_door", door);
        if s.flags.get(&picked).is_some_and(|&t| clock - t < DAY) {
            return Some(false);
        }
        if !key.is_empty() && self.count_item(host, p, key) > 0 {
            state::change(host, p.uuid(), |s| s.flags.insert(picked, clock));
            if let Some(lvl) = p.level(host) {
                lvl.play_sound(host, "minecraft:block.iron_door.open", door.map(|x| f64::from(x) + 0.5), SoundSource::Blocks, 0.8, 1.1);
            }
            let _ = p.action_bar(host, colored(tr("Открыто ключом", "Unlocked with a key"), "#e8c872"));
            return Some(false);
        }
        if level == 0 {
            return None;
        }
        let pick_item = self.lib().rules.lockpick_item.clone();
        if pick_item.is_empty() || self.count_item(host, p, &pick_item) == 0 {
            return None;
        }
        self.open_lockpick(host, p, area.to_string(), door, level, true, 0, "");
        Some(true)
    }

    /// Запертое хранилище из `area.locks`. `true` — не пускать в контейнер (открыто окно взлома или «Заперто»).
    pub fn locked_storage(&self, host: &mut dyn ServerHost, p: PlayerRef, pos: [i32; 3]) -> bool {
        if !self.plain_for(host, p) || p.dimension(host).is_none_or(|d| d.to_string() != "minecraft:overworld") {
            return false;
        }
        let found = {
            let lib = self.lib();
            lib.areas.iter().find_map(|(area_id, a)| {
                a.locks.iter().find_map(|l| {
                    lib.point(&l.at)
                        .is_some_and(|pt| pt.map(|x| x.floor() as i32) == pos)
                        .then(|| (area_id.clone(), l.level, l.key.clone()))
                })
            })
        };
        let Some((area, level, key)) = found else { return false };
        let flag = lock_key("~unlocked", pos);
        if state::load(host, p.uuid()).flag(&flag) > 0.0 {
            return false;
        }
        if !key.is_empty() && self.count_item(host, p, &key) > 0 {
            state::change(host, p.uuid(), |s| s.flags.insert(flag, 1.0));
            if let Some(lvl) = p.level(host) {
                lvl.play_sound(host, "minecraft:block.iron_door.open", pos.map(|x| f64::from(x) + 0.5), SoundSource::Blocks, 0.8, 1.15);
            }
            let _ = p.action_bar(host, colored(tr("Открыто ключом", "Unlocked with a key"), "#e8c872"));
            return false;
        }
        let pick_item = self.lib().rules.lockpick_item.clone();
        if !pick_item.is_empty() && self.count_item(host, p, &pick_item) > 0 {
            self.open_lockpick(host, p, area, pos, level, false, 0, "");
            return true;
        }
        if let Some(lvl) = p.level(host) {
            lvl.play_sound(host, "minecraft:block.chain.hit", pos.map(|x| f64::from(x) + 0.5), SoundSource::Blocks, 0.75, 0.72);
        }
        let _ = p.action_bar(host, colored(tr("Заперто — нужен ключ или отмычка", "Locked. Requires a key or a lockpick."), "#edcb90"));
        true
    }

    fn open_lockpick(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        area: String,
        pos: [i32; 3],
        level: u8,
        door: bool,
        step: usize,
        last: &str,
    ) {
        let pick_item = self.lib().rules.lockpick_item.clone();
        let picks = self.count_item(host, p, &pick_item);
        let total = lock_code(pos, level).len();
        let title = lock_title(level, door);
        let token = self.open(host, p, Window::Lockpick { area, pos, level, door, step });
        self.publish_window(
            host,
            p,
            json!({
                "id": token,
                "kind": "lockpick",
                "title": title,
                "level": level,
                "step": step,
                "total": total,
                "picks": picks,
                "last": last,
            }),
        );
    }

    /// Поворот отмычки: `dir == 0` — влево, `dir == 1` — вправо.
    pub fn lockpick_turn(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        area: String,
        pos: [i32; 3],
        level: u8,
        door: bool,
        step: usize,
        dir: i64,
    ) {
        if dir != 0 && dir != 1 {
            return;
        }
        let center = pos.map(|x| f64::from(x) + 0.5);
        let Some(here) = p.entity().position(host) else { return self.close(host, p) };
        if distance(here, center) > 5.0 {
            return self.close(host, p);
        }
        let pick_item = self.lib().rules.lockpick_item.clone();
        if pick_item.is_empty() || self.count_item(host, p, &pick_item) == 0 {
            let _ = p.action_bar(host, colored(tr("Отмычки кончились", "Out of lockpicks"), "#e08048"));
            return self.close(host, p);
        }
        // Поймали прямо за взломом.
        let night = self.is_night(host, p);
        let eye = p.entity().eye_position(host).unwrap_or(here);
        let lib = self.lib();
        let caught = self.nearby_people(host, here, 14.0).into_iter().find(|(id, e, at)| {
            lib.npcs.get(id).is_some_and(|n| law::district(&lib, n, *at) == Some(area.as_str())) && spots(host, *e, p, eye, night, false)
        });
        if let Some((who, _, _)) = caught {
            self.close(host, p);
            let kind = if door { Offence::Entry } else { Offence::Theft };
            self.offence(host, p, &area, &who, kind);
            return;
        }
        let code = lock_code(pos, level);
        let right = dir == 1;
        let lvl = p.level(host);
        let s = state::load(host, p.uuid());
        // Веха взлома 50: шире окно успеха (20% шанс, что штифт всё равно поддастся).
        let caught_pin = code.get(step) == Some(&right) || (crate::mastery::has_milestone(&s, "lockpick", 50) && self.roll() < 0.20);
        if caught_pin {
            let next = step + 1;
            if let Some(l) = lvl {
                l.play_sound(host, "minecraft:block.lever.click", center, SoundSource::Blocks, 0.7, 0.85 + 0.08 * next as f32);
            }
            if next >= code.len() {
                let clock = self.clock(host, p);
                let flag = if door { lock_key("~picked_door", pos) } else { lock_key("~unlocked", pos) };
                let xp_flag = lock_key("~xp_lock", pos);
                let first_time = state::change(host, p.uuid(), |s| {
                    s.flags.insert(flag, if door { clock } else { 1.0 });
                    if s.flag(&xp_flag) <= 0.0 {
                        s.flags.insert(xp_flag, 1.0);
                        true
                    } else {
                        false
                    }
                });
                self.live(p.uuid(), |l| {
                    l.lock_grace.remove(&pos);
                });
                if first_time {
                    let ctx = self.story_ctx(host, p);
                    self.run(host, &ctx, &[crate::data::Step::Xp(lock_xp(level))]);
                }
                self.practice(host, p, "lockpick", 0.65 * f64::from(level));
                if let Some(l) = lvl {
                    let snd = if door { "minecraft:block.wooden_door.open" } else { "minecraft:block.chest.open" };
                    l.play_sound(host, snd, center, SoundSource::Blocks, 0.8, 1.0);
                    if door {
                        self.swing(host, l, pos, true);
                    }
                }
                self.close(host, p);
                let _ = p.action_bar(host, colored(tr("Замок подался", "The lock gives way"), "#e8c872"));
                return;
            }
            self.open_lockpick(host, p, area, pos, level, door, next, "click");
            return;
        }
        // Ошибка: замок сбрасывается, проверяем поломку отмычки (с учётом вех 25/50/75).
        let sleight = stat(&lib, &s, "sleight") + f64::from(self.quiet_kit(host, p).1);
        let agility = stat(&lib, &s, "agility");
        let perc = ((stat(&lib, &s, "perception") - 5.0).max(0.0) * 0.004).min(0.18);
        let mut chance = (break_chance(level, sleight, agility) - crate::mastery::lockpick_bonus(&s) - perc).max(0.05);
        if crate::mastery::has_milestone(&s, "lockpick", 50) {
            chance = (chance - 0.10).max(0.05);
        }
        if crate::mastery::has_milestone(&s, "lockpick", 75) {
            chance = chance.min(0.05);
        }
        let graced = crate::mastery::has_milestone(&s, "lockpick", 25) && self.live(p.uuid(), |l| l.lock_grace.insert(pos));
        let snapped = !graced && self.roll() < chance;
        self.practice(host, p, "lockpick", 0.14);
        if snapped {
            let ctx = self.story_ctx(host, p);
            self.take(host, &ctx, &pick_item, Some(1));
            if let Some(l) = lvl {
                l.play_sound(host, "minecraft:entity.item.break", center, SoundSource::Blocks, 0.7, 1.1);
            }
            // Тихий щелчок: рядом стоящий бодрствующий житель повернётся.
            for (id, e, _) in self.nearby_people(host, here, 5.0) {
                if !e.pose(host).is_some_and(|pose| pose.eq_ignore_ascii_case("sleeping")) {
                    self.hear_blow(host, &id, e, center);
                }
            }
            if self.count_item(host, p, &pick_item) == 0 {
                self.close(host, p);
                let _ = p.action_bar(host, colored(tr("Отмычка сломалась", "Your lockpick broke"), "#e08048"));
                return;
            }
            self.open_lockpick(host, p, area, pos, level, door, 0, "snap");
        } else {
            if let Some(l) = lvl {
                l.play_sound(host, "minecraft:block.wood.hit", center, SoundSource::Blocks, 0.6, 0.6);
            }
            self.open_lockpick(host, p, area, pos, level, door, 0, "jam");
        }
    }

    // ---------- Карманная кража ----------

    /// Попытка залезть в карман при ПКМ в приседе со спины.
    pub fn try_pickpocket(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, entity: EntityRef) -> bool {
        if !self.plain_for(host, player) || player.entity().is_shift_key_down(host) != Some(true) {
            return false;
        }
        let lib = self.lib();
        let Some(npc) = lib.npcs.get(id) else { return false };
        if npc.child {
            return false;
        }
        let (Some(a), Some(b)) = (entity.position(host), player.entity().position(host)) else { return false };
        if distance(a, b) > 2.5 {
            return false;
        }
        let asleep = entity.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping"));
        if !asleep && sees_front(host, entity, b, 0.25) {
            // Стоим перед лицом: это обычный разговор, а не карман.
            return false;
        }
        let s = state::load(host, player.uuid());
        let clock = self.clock(host, player);
        let any = npc.pockets.iter().enumerate().any(|(i, pk)| pocket_available(&s, id, i, pk, clock));
        if !any {
            let _ = player.action_bar(host, colored(tr("В карманах пусто", "Empty pockets"), "#b0a695"));
            return true;
        }
        self.show_pockets(host, player, id, entity, npc, "");
        true
    }

    fn pocket_row_name(&self, host: &dyn ServerHost, pk: &Pocket) -> String {
        if !pk.name.is_empty() {
            return pk.name.clone();
        }
        if pk.item.is_empty() {
            return format!("{} ({} {})", tr("Кошель", "Purse"), pk.gold.round() as i64, tr("з.", "gold"));
        }
        let base = self.translate_item(host, &pk.item);
        if pk.count > 1 { format!("{base} ×{}", pk.count) } else { base }
    }

    fn show_pockets(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, entity: EntityRef, npc: &Npc, note_msg: &str) {
        let lib = self.lib();
        let s = state::load(host, player.uuid());
        let clock = self.clock(host, player);
        let sleight = stat(&lib, &s, "sleight") + f64::from(self.quiet_kit(host, player).1);
        let agility = stat(&lib, &s, "agility");
        let distracted = entity.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping")) || self.is_seated(entity);
        let night = self.is_night(host, player);
        let eye = player.entity().eye_position(host).unwrap_or_default();
        let here = player.entity().position(host).unwrap_or_default();
        let (quiet_mult, _) = self.quiet_kit(host, player);
        let watched = self
            .nearby_people(host, here, 12.0 * quiet_mult)
            .into_iter()
            .any(|(other, e, _)| other != id && spots(host, e, player, eye, night, false));
        let appraise = crate::mastery::has_milestone(&s, "pickpocket", 75);
        let mut rows = Vec::new();
        for (i, pk) in npc.pockets.iter().enumerate() {
            if !pocket_available(&s, id, i, pk, clock) {
                continue;
            }
            let can = can_attempt_pocket(pk.diff, sleight, agility);
            let chance = effective_pocket_chance(&lib, &s, pk.diff, sleight, agility, distracted, watched);
            let (risk, tone) = if can { chance_label(chance) } else { (tr("Нужен навык", "Skill required"), "lock") };
            let mut label = self.pocket_row_name(host, pk);
            let mut est_val: Option<i64> = None;
            if appraise {
                let v = if pk.gold > 0.0 {
                    pk.gold.round() as i64
                } else if !pk.item.is_empty() {
                    let best = lib
                        .npcs
                        .values()
                        .flat_map(|n| &n.buy)
                        .filter(|w| w.item == pk.item)
                        .map(|w| (w.price / f64::from(w.count.max(1))) * f64::from(pk.count.max(1)))
                        .fold(0.0_f64, f64::max)
                        .round() as i64;
                    best
                } else {
                    0
                };
                if v > 0 {
                    est_val = Some(v);
                    if !pk.item.is_empty() {
                        label = format!("{label} (~{v} {})", tr("з.", "gold"));
                    }
                }
            }
            let mut row = json!({
                "n": i,
                "name": label,
                "item": if pk.item.is_empty() { "common:coin" } else { &pk.item },
                "risk": risk,
                "tone": tone,
                "can": can,
            });
            if let Some(v) = est_val {
                row["value"] = json!(v);
            }
            rows.push(row);
        }
        if rows.is_empty() {
            self.close(host, player);
            return;
        }
        let token = self.open(host, player, Window::Pickpocket { npc: id.to_string(), entity: entity.id() });
        self.publish_window(
            host,
            player,
            json!({
                "id": token,
                "kind": "pickpocket",
                "title": format!("{} · {}", tr("Карман", "Pockets"), npc.name),
                "watched": watched,
                "note": note_msg,
                "rows": rows,
            }),
        );
    }

    pub fn steal_pocket(&self, host: &mut dyn ServerHost, player: PlayerRef, npc_id: &str, entity_id: u32, idx: usize) {
        let lib = self.lib();
        let Some(npc) = lib.npcs.get(npc_id) else { return self.close(host, player) };
        let Some(pk) = npc.pockets.get(idx) else { return };
        let Some(entity) = host.entity(entity_id) else { return self.close(host, player) };
        let (Some(a), Some(b)) = (entity.position(host), player.entity().position(host)) else { return self.close(host, player) };
        if distance(a, b) > 3.2 || self.down(entity) {
            return self.close(host, player);
        }
        let s = state::load(host, player.uuid());
        let clock = self.clock(host, player);
        if !pocket_available(&s, npc_id, idx, pk, clock) {
            return self.show_pockets(host, player, npc_id, entity, npc, "");
        }
        let (quiet_mult, sleight_bonus) = self.quiet_kit(host, player);
        let sleight = stat(&lib, &s, "sleight") + f64::from(sleight_bonus);
        let agility = stat(&lib, &s, "agility");
        if !can_attempt_pocket(pk.diff, sleight, agility) {
            return;
        }
        let asleep = entity.pose(host).is_some_and(|p| p.eq_ignore_ascii_case("sleeping"));
        let distracted = asleep || self.is_seated(entity);
        let night = self.is_night(host, player);
        let eye = player.entity().eye_position(host).unwrap_or(b);
        let watched = self
            .nearby_people(host, b, 12.0 * quiet_mult)
            .into_iter()
            .any(|(other, e, _)| other != npc_id && spots(host, e, player, eye, night, false));
        let turned = !asleep && sees_front(host, entity, b, 0.35);
        let chance = if turned { 0.0 } else { effective_pocket_chance(&lib, &s, pk.diff, sleight, agility, distracted, watched) };
        let area = law::district(&lib, npc, a).unwrap_or("").to_string();
        let area_name = lib.areas.get(&area).map(|x| x.name.clone()).unwrap_or_default();

        if self.roll() < chance {
            // Успех: сначала гарантированно выдаём предмет и сохраняем сумку + отметку кармана,
            // и только после успеха начисляем практику и опыт.
            let flag = pocket_flag(npc_id, idx);
            let value = if pk.once { -1.0 } else { clock };
            let got = self.pocket_row_name(host, pk);
            let coin_mult = if crate::mastery::has_milestone(&s, "pickpocket", 50) { 1.20 } else { 1.0 };
            let gained_gold = if pk.gold > 0.0 { (pk.gold * coin_mult).round().max(1.0) } else { 0.0 };
            if !self.commit_pocket_loot(host, player, pk, &flag, value, gained_gold, &area, &area_name, clock, || Ok(())) {
                self.show_pockets(host, player, npc_id, entity, npc, tr("Не удалось забрать вещь", "Couldn't take the item"));
                return;
            }
            self.practice(host, player, "pickpocket", 0.65);
            let xp_flag = format!("~xp_pk:{npc_id}:{idx}");
            if state::change(host, player.uuid(), |st| {
                if st.flag(&xp_flag) <= 0.0 {
                    st.flags.insert(xp_flag, 1.0);
                    true
                } else {
                    false
                }
            }) {
                let ctx = self.story_ctx(host, player);
                self.run(host, &ctx, &[crate::data::Step::Xp(lock_xp(pk.diff))]);
            }
            player.play_sound(host, "minecraft:item.armor.equip_leather", SoundSource::Players, 0.5, 1.25);
            self.show_pockets(host, player, npc_id, entity, npc, &format!("{}: {got}", tr("Вытянул", "Stole")));
        } else {
            // Провал: цель замечает и зовёт стражу!
            let yaw = (-(b[0] - a[0])).atan2(b[2] - a[2]).to_degrees() as f32;
            if !self.is_seated(entity) {
                entity.set_rotation(host, yaw, 0.0);
            }
            entity.set_head_yaw(host, yaw);
            self.close(host, player);
            // Веха карманной кражи 25: меньше подозрения при неудаче (50% шанс отделаться окриком без стражи).
            let slipped_suspicion = crate::mastery::has_milestone(&s, "pickpocket", 25) && self.roll() < 0.50;
            if !area.is_empty() && !slipped_suspicion {
                self.offence(host, player, &area, npc_id, Offence::Theft);
            } else {
                self.say_line(host, player, npc, "warn", tr("Руки прочь от моих карманов!", "Keep your hands out of my pockets!"));
            }
        }
    }

    /// Атомарно выдаёт добычу из кармана и сохраняет отметку о краже + золото.
    /// Если выдача предмета или запись сумки не удалась, отметка не сохраняется.
    #[allow(clippy::too_many_arguments)]
    fn commit_pocket_loot(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        pk: &crate::data::Pocket,
        flag: &str,
        value: f64,
        gained_gold: f64,
        area: &str,
        area_name: &str,
        clock: f64,
        written: impl FnMut() -> Result<(), ()>,
    ) -> bool {
        let Some(mut st) = state::restore(host, player) else {
            return false;
        };
        st.flags.insert(flag.to_string(), value);
        if gained_gold > 0.0 {
            st.gold += gained_gold;
        }
        if !pk.item.is_empty() {
            if self.plain_for(host, player) && !pk.item.contains('[') {
                let Some(pack) = self.pack(host, player) else {
                    return false;
                };
                let Some(c) = self.goods(host, player, &pk.item, pk.count) else {
                    return false;
                };
                let is_key = pk.item.contains("key_") || pk.item == "common:coin" || self.keepsake(host, &pk.item);
                if !self.commit_pocket_pack(host, player, pack, c, is_key, area, area_name, clock, st, written) {
                    return false;
                }
                self.tidy(host, player);
                return true;
            }
            let ctx = self.story_ctx(host, player);
            if !self.give(host, &ctx, &pk.item, pk.count) {
                return false;
            }
            return self.write_reward(host, player, None, Some(st), written).is_ok();
        }
        self.write_reward(host, player, None, Some(st), written).is_ok()
    }

    /// Сохраняет украденный предмет (в `pack`) вместе с отметкой кармана и золотом в одной сделке.
    /// При сбое любой записи откатывает и сумку, и отметку кармана.
    #[allow(clippy::too_many_arguments)]
    fn commit_pocket_pack(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mut pack: crate::pack::Pack,
        mut cell: crate::pack::Cell,
        is_key: bool,
        area: &str,
        area_name: &str,
        clock: f64,
        st: State,
        written: impl FnMut() -> Result<(), ()>,
    ) -> bool {
        if !is_key && !area.is_empty() {
            mark_stolen(&mut cell.raw, area, area_name, clock);
        }
        pack.stow(cell);
        self.write_reward(host, player, Some(pack), Some(st), written).is_ok()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_changes_only_display_labels() {
        use saga_protocol::locale::set_russian;
        set_russian(false);
        assert_eq!(super::lock_title(1, true), "Simple lock");
        assert_eq!(super::chance_label(0.6), ("Worth a try", "warn"));
        assert_eq!(super::stealth_alert_lines()[0], "Who's there?");
        set_russian(true);
        assert_eq!(super::lock_title(1, true), "Простой замок");
        assert_eq!(super::chance_label(0.6), ("Можно рискнуть", "warn"));
        assert_eq!(super::stealth_alert_lines()[0], "Кто там?");
    }

    use super::*;

    #[test]
    fn stolen_tag_roundtrips_and_cools_down() {
        let mut raw = Compound::new();
        raw.insert("id".into(), Tag::String("common:dagger".into()));
        assert!(!is_hot(&raw, 100.0, 5.0 * DAY));
        mark_stolen(&mut raw, "vale:town", "Высокий Брод", 1000.0);
        let (area, name, at) = stolen_info(&raw).unwrap();
        assert_eq!((area.as_str(), name.as_str(), at), ("vale:town", "Высокий Брод", 1000.0));
        assert!(is_hot(&raw, 1000.0 + 4.9 * DAY, 5.0 * DAY));
        assert!(!is_hot(&raw, 1000.0 + 5.0 * DAY, 5.0 * DAY));
        assert_eq!(fence_price(7.0), 4.0);
        assert_eq!(fence_price(1.0), 1.0);
    }

    #[test]
    fn lock_code_is_deterministic_and_varied() {
        for level in 1..=3 {
            let a = lock_code([12, 70, -45], level);
            let b = lock_code([12, 70, -45], level);
            assert_eq!(a, b);
            assert_eq!(
                a.len(),
                match level {
                    1 => 3,
                    2 => 5,
                    _ => 7,
                }
            );
            assert!(a.iter().any(|&x| x) && a.iter().any(|&x| !x));
        }
    }

    #[test]
    fn pocket_chance_includes_pickpocket_bonus_and_perception() {
        let mut lib = crate::data::Library::default();
        lib.stats.insert(
            "perception".into(),
            crate::data::Stat {
                name: "Зоркость".into(),
                about: String::new(),
                skill: false,
                start: 5.0,
                max: 100.0,
                attributes: Default::default(),
                mana: 0.0,
                health: 0.0,
                arrow: 0.0,
            },
        );
        let base_s = State::default();
        let base = effective_pocket_chance(&lib, &base_s, 2, 0.0, 5.0, false, false);
        assert!((base - pocket_chance(2, 0.0, 5.0, false, false)).abs() < 1e-6);

        let mut skilled = State::default();
        skilled.practices.insert("pickpocket".into(), 20.0); // +0.10
        skilled.stats.insert("perception".into(), 30.0); // +25 * 0.004 = +0.10
        let boosted = effective_pocket_chance(&lib, &skilled, 2, 0.0, 5.0, false, false);
        assert!((boosted - (base + 0.20)).abs() < 1e-6, "base={base} boosted={boosted}");
    }

    #[test]
    fn stealth_and_chances_respond_to_posture_and_skill() {
        assert!(front_cone([0.0; 3], [0.0, 1.0], [0.0, 0.0, 5.0], 0.42));
        assert!(!front_cone([0.0; 3], [0.0, 1.0], [0.0, 0.0, -5.0], 0.42));
        assert_eq!(stealth_range(true, false, false, false), 12.0);
        assert!(stealth_range(true, true, false, false) < 8.0);
        assert!(stealth_range(false, true, false, false) < 1.5);
        assert_eq!(stealth_range(true, false, false, true), 0.0);

        assert!(break_chance(2, 2.0, 30.0) < break_chance(2, 0.0, 5.0));
        assert!(pocket_chance(2, 2.0, 30.0, true, false) > pocket_chance(2, 0.0, 10.0, false, true));
        assert!(can_attempt_pocket(1, 0.0, 5.0));
        assert!(!can_attempt_pocket(2, 0.0, 5.0));
        assert!(can_attempt_pocket(2, 1.0, 5.0));
        assert!(can_attempt_pocket(3, 2.0, 5.0));
    }

    #[test]
    fn stealth_indicator_matches_spot_reach_and_caution_zones() {
        let mut s = State::default();
        // Днём в приседе спереди: reach = 12.0 / 1.6 = 7.5
        let front_day = spot_reach(&s, true, true, false, false);
        assert!((front_day - 7.5).abs() < 1e-6);
        assert_eq!(witness_stealth_alert(5.0, front_day, true, true, false), 3); // прямо на виду
        assert_eq!(witness_stealth_alert(10.0, front_day, true, true, false), 2); // на краю видимости
        assert_eq!(witness_stealth_alert(14.0, front_day, true, true, false), 1); // далеко — в тени
        assert_eq!(witness_stealth_alert(3.0, front_day, true, false, false), 1); // за стеной — в тени
        assert_eq!(witness_stealth_alert(1.0, front_day, true, true, true), 1); // спящий не видит

        // Со спины в приседе: reach = 1.1
        let back_day = spot_reach(&s, false, true, false, false);
        assert!((back_day - 1.1).abs() < 1e-6);
        assert_eq!(witness_stealth_alert(0.9, back_day, false, true, false), 3); // впритык за спиной
        assert_eq!(witness_stealth_alert(2.5, back_day, false, true, false), 2); // в радиусе слуха
        assert_eq!(witness_stealth_alert(4.5, back_day, false, true, false), 1); // безопасно далеко

        // Навык скрытности и веха 75 ночью уменьшают дальность обнаружения.
        s.practices.insert("stealth".into(), 75.0);
        let front_night = spot_reach(&s, true, true, true, false);
        assert!(front_night < 3.0, "front_night={front_night}");
    }

    #[test]
    fn diegetic_stealth_reaction_respects_state_and_cooldowns() {
        let base = StealthReactionCheck {
            alert: 2,
            is_crouching: true,
            resident_awake: true,
            resident_talking: false,
            resident_in_combat: false,
            player_in_combat: false,
            now: 500,
            look_ready_at: 0,
            remark_ready_at: 0,
            player_remark_ready_at: 0,
        };

        // Бодрствующий свободный житель при alert == 2 и истёкшем кулдауне и поворачивает голову, и роняет реплику.
        assert_eq!(evaluate_stealth_reaction(base), StealthReaction { should_look: true, should_remark: true });

        // Пока идёт кулдаун реплики жителя (16–20с), но кулдаун взгляда (4с) прошёл — только поворачивает голову.
        assert_eq!(
            evaluate_stealth_reaction(StealthReactionCheck {
                look_ready_at: 500,
                remark_ready_at: 500 + STEALTH_REMARK_MIN_COOLDOWN,
                ..base
            }),
            StealthReaction { should_look: true, should_remark: false }
        );

        // Пока идёт общий кулдаун реплик для игрока — второй житель только смотрит, не спамит чат.
        assert_eq!(
            evaluate_stealth_reaction(StealthReactionCheck { player_remark_ready_at: 500 + STEALTH_PLAYER_REMARK_COOLDOWN, ..base }),
            StealthReaction { should_look: true, should_remark: false }
        );

        // Сразу после реакции (до истечения обоих кулдаунов) — ни взгляда, ни реплики.
        assert_eq!(
            evaluate_stealth_reaction(StealthReactionCheck {
                now: 520,
                look_ready_at: 500 + STEALTH_LOOK_COOLDOWN,
                remark_ready_at: 500 + STEALTH_REMARK_MIN_COOLDOWN,
                player_remark_ready_at: 500 + STEALTH_PLAYER_REMARK_COOLDOWN,
                ..base
            }),
            StealthReaction { should_look: false, should_remark: false }
        );

        // Только alert == 2 и только в приседе; спящий, говорящий или дерущийся житель не реагирует.
        for blocked in [
            StealthReactionCheck { alert: 1, ..base },
            StealthReactionCheck { alert: 3, ..base },
            StealthReactionCheck { is_crouching: false, ..base },
            StealthReactionCheck { resident_awake: false, ..base },
            StealthReactionCheck { resident_talking: true, ..base },
            StealthReactionCheck { resident_in_combat: true, ..base },
            StealthReactionCheck { player_in_combat: true, ..base },
        ] {
            assert_eq!(evaluate_stealth_reaction(blocked), StealthReaction { should_look: false, should_remark: false });
        }
    }

    #[test]
    fn failed_pack_write_does_not_mark_unique_pocket_as_stolen() {
        use mod_api::testing::FakeHost;

        let e = Engine::default();
        let mut h = FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        state::change(host, 1, |s| s.story = "common:main".into());

        let pk = crate::data::Pocket {
            item: "common:key_cellar".into(),
            name: "Ключ от погреба".into(),
            count: 1,
            gold: 5.0,
            diff: 2,
            once: true,
        };
        let flag = pocket_flag("vale:guard", 0);
        let make_cell = || crate::pack::Cell {
            id: "common:key_cellar".into(),
            raw: [("id".into(), Tag::String("common:key_cellar".into())), ("count".into(), Tag::Int(1))].into(),
            count: 1,
            most: 1,
        };
        let make_pack = || {
            let mut pack = crate::pack::Pack::new(std::array::from_fn(|_| Default::default()), 1);
            // Заполняем видимые ячейки сумки (без touched), чтобы stow клал ключ в шарды записи.
            for slot in 9..36 {
                pack.cells[slot] = Some(crate::pack::Cell {
                    id: "minecraft:stone".into(),
                    raw: [("id".into(), Tag::String("minecraft:stone".into())), ("count".into(), Tag::Int(1))].into(),
                    count: 1,
                    most: 64,
                });
            }
            pack
        };
        let make_state = |host: &mut dyn ServerHost| {
            let mut st = state::load(host, 1);
            st.flags.insert(flag.clone(), -1.0);
            st.gold += 5.0;
            st
        };

        // При сбое записи на любом шаге сделки отметка о краже, золото и предмет откатываются.
        for fail_at in 0..3 {
            let mut step = 0usize;
            let st = make_state(host);
            let ok =
                e.commit_pocket_pack(host, p, make_pack(), make_cell(), true, "vale:town", "Высокий Брод", 100.0, st, || {
                    let res = if step == fail_at { Err(()) } else { Ok(()) };
                    step += 1;
                    res
                });
            assert!(!ok, "fail_at={fail_at}");
            let saved = state::load(host, 1);
            assert!(pocket_available(&saved, "vale:guard", 0, &pk, 100.0), "карман остался доступен при сбое fail_at={fail_at}");
            assert_eq!(saved.gold, 0.0);
            assert_eq!(e.stored(host, p, "common:key_cellar"), 0);
        }

        // Успешная запись сохраняет ключ в сумке, ставит отметку кармана и начисляет золото.
        let st = make_state(host);
        let ok = e.commit_pocket_pack(host, p, make_pack(), make_cell(), true, "vale:town", "Высокий Брод", 100.0, st, || Ok(()));
        assert!(ok);
        let saved = state::load(host, 1);
        assert!(!pocket_available(&saved, "vale:guard", 0, &pk, 100.0));
        assert_eq!(saved.gold, 5.0);
        assert_eq!(e.stored(host, p, "common:key_cellar"), 1);
    }
}
