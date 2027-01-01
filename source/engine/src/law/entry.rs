//! Двери и городские ворота. Решение о допуске принимает сервер по положению героя.
use super::*;
use crate::data::{Gate, House};
use crate::hero::hour;
use saga_protocol::locale::tr;

/// Кулдаун повтора `knock`-реплики от одного жителя одному игроку (5 секунд).
const KNOCK_LINE_COOLDOWN: u64 = 100;

#[derive(Default)]
pub struct Entry {
    // Поселение, дом, время окрика и сколько секунд уже назвали.
    trespass: Option<(String, usize, u64, u64)>,
    knock: u64,
    knock_lines: BTreeMap<String, u64>,
    blows: Option<([i32; 3], u64, u8)>,
    posts: BTreeMap<[u64; 3], Post>,
    asked: u64,
    blocked: u64,
    weapon: u64,
}

#[derive(Default)]
struct Post {
    exit_at: Option<f64>,
    warnings: u8,
    next: u64,
    until: u64,
}

impl Post {
    // Остановка на выходе не превращает путника во входящего. Отмеряем
    // поворот от самой дальней точки, чтобы заметить и медленный шаг назад.
    fn leaving(&self, along: f64) -> bool {
        self.exit_at.is_some_and(|at| along <= at + 0.35)
    }

    fn track(&mut self, along: f64, limit: f64) -> bool {
        self.exit_at = if along >= limit { Some(limit) } else { self.exit_at.filter(|_| self.leaving(along)).map(|at| at.min(along)) };
        self.exit_at.is_some()
    }

    fn warn(&mut self, now: u64) -> u8 {
        if now < self.next {
            return 0;
        }
        if now >= self.until {
            self.warnings = 0;
        }
        self.warnings = (self.warnings + 1).min(3);
        self.next = now + 40;
        self.until = now + 400;
        self.warnings
    }
}

impl Entry {
    fn allow_knock_line(&mut self, owner: &str, now: u64) -> bool {
        if self.knock_lines.get(owner).is_some_and(|&until| until > now) {
            return false;
        }
        self.knock_lines.insert(owner.to_string(), now + KNOCK_LINE_COOLDOWN);
        true
    }

    fn bash(&mut self, door: [i32; 3], now: u64) -> Option<bool> {
        let mut count = 0;
        if let Some((at, last, n)) = self.blows {
            if now < last + 16 {
                return None;
            }
            if at == door && now <= last + 100 {
                count = n;
            }
        }
        self.blows = Some((door, now, (count + 1) % 3));
        Some(count == 2)
    }
}

fn within(h: &House, p: [f64; 3]) -> bool {
    (0..3).all(|i| (h.min[i]..=h.max[i]).contains(&(p[i].floor() as i32)))
}

fn open(hours: Option<[f64; 2]>, now: f64) -> bool {
    hours.is_some_and(|[a, b]| if a > b { now >= a || now < b } else { (a..b).contains(&now) })
}

/// Вдоль проезда от внешней точки и поперёк, в шагах.
fn lane(a: [f64; 3], b: [f64; 3], p: [f64; 3]) -> (f64, f64, f64) {
    let (x, z) = (b[0] - a[0], b[2] - a[2]);
    let len = x.hypot(z).max(0.01);
    let (dx, dz) = (p[0] - a[0], p[2] - a[2]);
    ((dx * x + dz * z) / len, (dz * x - dx * z).abs() / len, len)
}

// Пост может принять сменщик. И у окрика, и у разговора с ним одна дальность.
const POST_RADIUS: f64 = 8.;
const CALL_RANGE: f64 = 7.5;

// Внешняя половина и ещё один шаг — пост. За ним начинается город.
fn threshold(len: f64) -> f64 {
    (len / 2. + 1.).min(len * 0.75)
}

fn at_entrance(a: [f64; 3], b: [f64; 3], width: f64, guard: [f64; 3], here: [f64; 3], leaving: bool) -> bool {
    let (along, across, len) = lane(a, b, here);
    // Вручную можно заговорить и с обочины. Изнутри и на выходе пропуск не нужен.
    !leaving
        && along < threshold(len)
        && along >= -CALL_RANGE
        && across <= width / 2. + 2.
        && (here[1] - a[1]).abs() <= 5.
        && distance(guard, a) <= POST_RADIUS
        && distance(guard, here) < CALL_RANGE
}

fn crosses(a: [f64; 3], b: [f64; 3], width: f64, from: [f64; 3], to: [f64; 3]) -> bool {
    let (before, _, len) = lane(a, b, from);
    let after = lane(a, b, to).0;
    if before >= threshold(len) || after < threshold(len) {
        return false;
    }
    let fraction = (threshold(len) - before) / (after - before);
    let at = std::array::from_fn(|i| from[i] + fraction * (to[i] - from[i]));
    lane(a, b, at).1 <= width / 2. && (at[1] - a[1]).abs() <= 5.
}

impl Engine {
    // Обычно хватает окрика и толчка. Сервер не принимает и сам шаг
    // сквозь караул, даже если игрок проскочил весь проезд за такт.
    pub fn denied_crossing(&self, host: &mut dyn ServerHost, event: &PlayerMoveEvent) -> bool {
        if event.from == event.to || !self.plain() {
            return false;
        }
        let lib = self.lib();
        // Мягкая граница долины: вместо синей сетки барьера не пускаем за край гор.
        if let Some(([cx, cz], radius)) = lib.story.as_ref().and_then(|s| s.map) {
            let limit = (radius - 2.0).max(16.0);
            let from_d = (event.from[0] - cx).abs().max((event.from[2] - cz).abs());
            let to_d = (event.to[0] - cx).abs().max((event.to[2] - cz).abs());
            if to_d > limit
                && to_d > from_d
                && let Some(p) = host.player(event.player)
                && p.is_spectator(host) == Some(false)
                && self.plain_for(host, p)
                && p.level(host) == host.level("minecraft:overworld")
            {
                let now = self.now();
                let show = self.live(p.uuid(), |l| {
                    if now < l.entry.blocked {
                        return false;
                    }
                    l.entry.blocked = now + 70;
                    true
                });
                if show {
                    let _ = p.action_bar(
                        host,
                        colored(tr("Дальше крутой склон — пути нет", "The slope ahead is too steep to cross"), "#edcb90"),
                    );
                }
                return true;
            }
        }
        for gate in lib.areas.values().flat_map(|area| &area.gates).filter(|g| g.strict) {
            let (Some(a), Some(b)) = (lib.point(&gate.outside), lib.point(&gate.inside)) else { continue };
            if !crosses(a, b, gate.width, event.from, event.to) {
                continue;
            }
            let Some(p) = host.player(event.player) else { return false };
            if p.is_spectator(host) != Some(false) || !self.plain_for(host, p) || p.level(host) != host.level("minecraft:overworld") {
                return false;
            }
            let s = state::load(host, p.uuid());
            if !self.admitted(host, p, gate, &s) {
                // Шаг с разворотом мог упереться в черту между двумя обходами.
                self.live(p.uuid(), |l| {
                    if let Some(post) = l.entry.posts.get_mut(&a.map(f64::to_bits)) {
                        post.exit_at = None;
                    }
                });
                return true;
            }
        }
        false
    }

    /// Условия разговора зависят от места встречи, даже если смена уже в пути.
    pub(crate) fn at_gate(&self, host: &dyn ServerHost, p: PlayerRef) -> bool {
        let Some((id, e)) = self.live(p.uuid(), |l| l.partner.clone()) else { return false };
        let lib = self.lib();
        let Some(guard) = lib.npcs.get(&id).and_then(|n| n.guard.as_ref()) else { return false };
        let Some(area) = lib.areas.get(&guard.area) else { return false };
        let (Some(pos), Some(here)) = (e.position(host), p.entity().position(host)) else { return false };
        area.gates.iter().any(|gate| {
            let (Some(a), Some(b)) = (lib.point(&gate.outside), lib.point(&gate.inside)) else { return false };
            let leaving = gate.strict
                && self.live(p.uuid(), |l| l.entry.posts.get(&a.map(f64::to_bits)).is_some_and(|post| post.leaving(lane(a, b, here).0)));
            at_entrance(a, b, gate.width, pos, here, leaving)
        })
    }

    fn admitted(&self, host: &mut dyn ServerHost, p: PlayerRef, gate: &Gate, s: &State) -> bool {
        [&gate.known, &gate.pass].iter().any(|c| !c.is_empty() && self.holds(host, p, s, c))
    }

    fn allowed(&self, host: &mut dyn ServerHost, p: PlayerRef, h: &House) -> bool {
        open(h.open, hour(self.clock(host, p)))
            || (!h.invited.is_empty() && self.check(host, p, &h.invited))
            || (!h.own.is_empty() && self.check(host, p, &h.own))
    }

    fn at_home(&self, host: &dyn ServerHost, h: &House) -> Option<String> {
        h.owners
            .iter()
            .find(|id| self.resident(host, id).is_some_and(|e| !self.down(e) && e.position(host).is_some_and(|pos| within(h, pos))))
            .cloned()
    }

    // Закрытая дверь остаётся неподвижной: стук и надпись «Заперто» без наложения дубликата поверх створки.
    fn rattle(&self, _host: &mut dyn ServerHost, _p: PlayerRef, _level: LevelRef, _here: [f64; 3], _door: [i32; 3]) {}

    pub fn end_rattle(&self, host: &mut dyn ServerHost, now: u64) {
        let due = {
            let mut list = self.rattles.lock().unwrap();
            if list.is_empty() {
                return;
            }
            let (due, rest): (Vec<_>, Vec<_>) = list.drain(..).partition(|(_, until)| *until <= now);
            *list = rest;
            due
        };
        for (e, _) in due {
            e.discard(host);
        }
    }

    pub fn locked_door(&self, host: &mut dyn ServerHost, p: PlayerRef, pos: [i32; 3], force: bool) -> bool {
        if !self.plain_for(host, p) || p.dimension(host).is_none_or(|d| d.to_string() != "minecraft:overworld") {
            return false;
        }
        let Some(level) = p.level(host) else { return false };
        if !level.block(host, pos).is_some_and(|b| b.id(host).ends_with("_door")) {
            return false;
        }
        let Some(here) = p.entity().position(host) else { return false };
        let mut door = pos;
        if level.block_property(host, door, "half").as_deref() == Some("upper") {
            door[1] -= 1;
        }
        let lib = self.lib();
        for (area, a) in &lib.areas {
            let Some(h) =
                a.houses.iter().find(|h| h.doors.iter().any(|s| lib.point(s).is_some_and(|v| v.map(|x| x.floor() as i32) == door)))
            else {
                continue;
            };
            // Изнутри всегда можно выйти. Открытую жителем дверь можно закрыть.
            if within(h, here) || self.allowed(host, p, h) || level.block_property(host, door, "open").as_deref() == Some("true") {
                return false;
            }
            let now = self.now();
            let force = force
                && self
                    .hand(host, p)
                    .split([':', '_'])
                    .any(|w| matches!(w, "sword" | "axe" | "staff" | "mace" | "club" | "spear" | "trident" | "pickaxe" | "dagger"));
            if !force {
                if let Some(handled) = self.try_pick_door(host, p, area, door, h.lock, &h.key) {
                    return handled;
                }
                if self.live(p.uuid(), |l| l.entry.knock > now) {
                    return true;
                }
            }
            self.live(p.uuid(), |l| l.entry.knock = now + 20);
            let owner = self.at_home(host, h);
            if force {
                let Some(broken) = self.live(p.uuid(), |l| l.entry.bash(door, now)) else {
                    return true;
                };
                if let Some(body) = host.living(p.entity()) {
                    body.swing(host, Hand::Main, true);
                }
                let target = door.map(|x| f64::from(x) + 0.5);
                level.play_sound(host, "minecraft:entity.zombie.attack_wooden_door", target, SoundSource::Blocks, 1.1, 0.9);
                for (id, e, _) in self.nearby_people(host, here, 14.) {
                    self.hear_blow(host, &id, e, target);
                }
                if !broken {
                    self.rattle(host, p, level, here, door);
                    return true;
                }
                level.play_sound(host, "minecraft:entity.zombie.break_wooden_door", target, SoundSource::Blocks, 1., 1.);

                self.swing(host, level, door, true);
                self.doors.lock().unwrap().push((door, now + 80));
                if owner.is_some() || self.nearby_people(host, here, 14.0).iter().any(|(_, e, _)| visible(host, *e, here)) {
                    self.offence(host, p, area, owner.as_deref().unwrap_or(""), Offence::Entry);
                }
            } else {
                self.rattle(host, p, level, here, door);
                let _ = p.action_bar(host, colored(tr("Заперто", "Locked"), "#edcb90"));
                level.play_sound(host, "common:world.door_locked", door.map(|x| f64::from(x) + 0.5), SoundSource::Blocks, 0.85, 1.0);
                if let Some(owner_id) = owner
                    && let Some(n) = lib.npcs.get(&owner_id)
                    && self.live(p.uuid(), |l| l.entry.allow_knock_line(&owner_id, now))
                {
                    self.say_line(
                        host,
                        p,
                        n,
                        "knock",
                        tr("Кто там? Нечего ломиться в чужой дом!", "Who's there? Stop trying to break in!"),
                    );
                }
            }
            return true;
        }
        false
    }

    fn intrusion(&self, host: &mut dyn ServerHost, p: PlayerRef, area: &str, index: usize, house: &House, here: [f64; 3]) {
        let now = self.now();
        let lib = self.lib();
        let witness = self.at_home(host, house).or_else(|| {
            self.nearby_people(host, here, 12.0)
                .into_iter()
                .find(|(_, e, _)| visible(host, *e, [here[0], here[1] + 1.2, here[2]]))
                .map(|w| w.0)
        });
        let Some(id) = witness else { return };
        let Some(n) = lib.npcs.get(&id) else { return };
        let elapsed = self.live(p.uuid(), |l| {
            let t = &mut l.entry.trespass;
            if t.as_ref().is_none_or(|v| v.0 != area || v.1 != index) {
                *t = Some((area.to_string(), index, now, u64::MAX));
            }
            let (_, _, start, last) = t.as_mut()?;
            let elapsed = ((now - *start) / 20).min(12);
            if *last == elapsed {
                return None;
            }
            *last = elapsed;
            Some(elapsed)
        });
        match elapsed {
            Some(0) => self.say_line(
                host,
                p,
                n,
                "inside",
                tr("Ты кто такой? Вон из дома, пока не позвал стражу!", "Who are you? Get out before I call the guards!"),
            ),
            Some(6) => self.say_line(host, p, n, "count", tr("Уходи, последний раз говорю!", "Get out! Last warning!")),
            Some(12) => self.offence(host, p, area, &id, Offence::Entry),
            _ => {}
        }
    }

    /// Пропуск из старого мира признаём только при самом первом знакомстве с воротами.
    pub fn old_pass(&self, host: &dyn ServerHost, p: PlayerRef, s: &mut State, old: bool) {
        let Some(here) = p.entity().position(host) else { return };
        let lib = self.lib();
        for (id, a) in lib.areas.iter().filter(|(_, a)| !a.gates.is_empty()) {
            let mark = format!("~gate:{id}");
            if !s.flags.contains_key(&mark) {
                let was_inside = old
                    && inside(&lib, a, here)
                    && a.gates.iter().all(|g| {
                        let (Some(x), Some(y)) = (lib.point(&g.outside), lib.point(&g.inside)) else { return false };
                        let (along, _, len) = lane(x, y, here);
                        along > len / 2.0
                    });
                s.flags.insert(mark, if was_inside { 1.0 } else { 0.0 });
            }
        }
    }

    fn gate(&self, host: &mut dyn ServerHost, p: PlayerRef, area: &str, gate: &Gate, here: [f64; 3]) {
        let lib = self.lib();
        let (Some(a), Some(b)) = (lib.point(&gate.outside), lib.point(&gate.inside)) else { return };
        let (along, across, len) = lane(a, b, here);
        let now = self.now();
        let post_key = a.map(f64::to_bits);
        if across > gate.width / 2. || along < -3. || along > len + 2. || (here[1] - a[1]).abs() > 5. {
            if gate.strict {
                self.live(p.uuid(), |l| {
                    let limit = threshold(len);
                    l.entry.posts.entry(post_key).or_default().exit_at = (along >= limit).then_some(limit);
                });
            }
            return;
        }
        // Не окликать и не отталкивать того, кто выходит из города.
        if gate.strict
            && self.live(p.uuid(), |l| {
                let limit = threshold(len);
                let leaving = l.entry.posts.entry(post_key).or_default().track(along, limit);
                if leaving && along < limit {
                    l.entry.asked = 0;
                }
                leaving
            })
        {
            return;
        }
        let mark = format!("~gate:{area}");
        let s = state::load(host, p.uuid());
        if !gate.strict && s.flag(&mark) > 0.0 {
            return;
        }
        if self.admitted(host, p, gate, &s) {
            if s.flag(&mark) <= 0. {
                state::change(host, p.uuid(), |s| s.flags.insert(mark, 1.0));
            }
            return;
        }
        if gate.strict && along >= (len / 2. - 1.5).max(0.5) {
            let up = p.entity().velocity(host).unwrap_or_default()[1];
            p.set_velocity(host, [(a[0] - b[0]) / len * 0.52, up, (a[2] - b[2]) / len * 0.52]);
            let warning = self.live(p.uuid(), |l| l.entry.posts.entry(post_key).or_default().warn(now));
            if warning == 0 || pursuit_stage(&s, area) == PursuitStage::Fight {
                return;
            }
            if let Some((id, e, _)) = self
                .nearby_people(host, a, 12.)
                .into_iter()
                .find(|(k, _, _)| lib.npcs.get(k).and_then(|n| n.guard.as_ref()).is_some_and(|g| g.area == area))
            {
                self.bar_way(host, &id, e, std::array::from_fn(|i| (a[i] + b[i]) / 2.), here);
            }
            if warning == 3 {
                self.offence(host, p, area, &gate.guard, Offence::Entry);
                state::change(host, p.uuid(), |s| escalate_fight(s, area));
            } else {
                let _ = p.tell(
                    host,
                    colored(
                        if warning == 1 {
                            tr("Стой! Без дозволения не пущу.", "Halt! You need permission to pass.")
                        } else {
                            tr("Назад! Ещё шаг — зову караул!", "Back! One more step and I'll call the watch!")
                        },
                        "#edcb90",
                    ),
                );
            }
            return;
        }
        if !gate.strict && along > len / 2.0 {
            self.clear_held_light(host, p.uuid());
            p.entity().teleport_to(host, a, None);
            let again = self.live(p.uuid(), |l| {
                let again = now < l.entry.blocked;
                l.entry.blocked = now + 240;
                again
            });
            if again || along > len * 0.85 {
                self.offence(host, p, area, &gate.guard, Offence::Entry);
            } else {
                let _ = p.tell(host, Text::literal(tr("Стой! Сперва назовись у ворот.", "Halt! Give your name at the gate first.")));
            }
            return;
        }
        if self.window_now(p.uuid()).is_some() || self.live(p.uuid(), |l| l.entry.asked > now) {
            return;
        }
        let guard = self.nearby_people(host, a, POST_RADIUS).into_iter().find(|(k, _, pos)| {
            lib.npcs.get(k).and_then(|n| n.guard.as_ref()).is_some_and(|g| g.area == area) && distance(here, *pos) < CALL_RANGE
        });
        let Some((id, e, _)) = guard else { return };
        if armed(&self.hand(host, p)) {
            if self.live(p.uuid(), |l| l.entry.weapon <= now) {
                self.say_line(
                    host,
                    p,
                    &lib.npcs[&id],
                    "armed",
                    tr("Оружие убери. Потом поговорим.", "Put that weapon away. Then we'll talk."),
                );
                self.live(p.uuid(), |l| l.entry.weapon = now + 100);
            }
            return;
        }
        if self.demand(host, p, &id, e, true) {
            return;
        }
        self.live(p.uuid(), |l| {
            l.entry.asked = now + 200;
            l.partner = Some((id, e));
        });
        let ctx = self.story_ctx(host, p);
        self.scene(host, &ctx, &gate.scene);
    }

    pub fn entrances(&self, host: &mut dyn ServerHost, p: PlayerRef, now: u64) {
        if !self.plain_for(host, p)
            || p.entity().is_alive(host) != Some(true)
            || p.is_spectator(host) != Some(false)
            || p.dimension(host).is_none_or(|d| d.to_string() != "minecraft:overworld")
        {
            return;
        }
        let Some(here) = p.entity().position(host) else { return };
        let lib = self.lib();
        for (id, a) in &lib.areas {
            for g in &a.gates {
                self.gate(host, p, id, g, here);
            }
            if now % 10 != 0 || a.houses.is_empty() || !inside(&lib, a, here) {
                continue;
            }
            for (i, h) in a.houses.iter().enumerate() {
                if within(h, here) && !self.allowed(host, p, h) {
                    return self.intrusion(host, p, id, i, h, here);
                }
            }
        }
        if now % 10 == 0 {
            self.live(p.uuid(), |l| l.entry.trespass = None);
        }
    }
}

#[test]
fn doors_and_road_have_two_sides() {
    assert!(!open(None, 12.0));
    assert!(open(Some([6.0, 20.0]), 6.0));
    assert!(!open(Some([6.0, 20.0]), 20.0));
    assert!(open(Some([20.0, 6.0]), 3.0));
    let road = |p| lane([0.0, 0.0, 8.0], [0.0; 3], p);
    assert_eq!(road([2.0, 0.0, 2.0]), (6.0, 2.0, 8.0));
    assert!(road([0.0, 0.0, 9.0]).0 < 0.0);
}

#[test]
fn three_separate_blows_on_the_same_door() {
    let mut e = Entry::default();
    assert_eq!(e.bash([0; 3], 1), Some(false));
    assert_eq!(e.bash([0; 3], 2), None);
    assert_eq!(e.bash([0; 3], 20), Some(false));
    assert_eq!(e.bash([1; 3], 40), Some(false));
    assert_eq!(e.bash([1; 3], 200), Some(false));
    assert_eq!(e.bash([1; 3], 220), Some(false));
    assert_eq!(e.bash([1; 3], 240), Some(true));
}
#[test]
fn two_warnings_before_pursuit() {
    let mut post = Post::default();
    assert_eq!([1, 5, 45, 90, 600].map(|t| post.warn(t)), [1, 0, 2, 3, 1]);
}

#[test]
fn knock_line_cooldown_suppresses_repeated_door_spam() {
    let mut e = Entry::default();
    assert!(e.allow_knock_line("vale:elsi", 100));
    assert!(!e.allow_knock_line("vale:elsi", 120));
    assert!(!e.allow_knock_line("vale:elsi", 160));
    assert!(!e.allow_knock_line("vale:elsi", 199));
    // Другой житель за другой дверью отвечает сразу.
    assert!(e.allow_knock_line("vale:torm", 130));
    assert!(!e.allow_knock_line("vale:torm", 180));
    // Через 5 секунд (100 тактов) реплика снова разрешена.
    assert!(e.allow_knock_line("vale:elsi", 200));
}

#[test]
fn gate_dialogue_needs_both_people_at_the_entrance() {
    let west = [0., 73., 0.];
    let inside = [10., 73., 0.];
    let guard = [0., 73., 2.];
    let shoulder = [-1., 73., 3.5];
    assert!(at_entrance(west, inside, 6., guard, shoulder, false));
    assert!(!at_entrance(west, inside, 6., guard, shoulder, true));
    assert!(!at_entrance(west, inside, 6., guard, [6., 73., 2.], false));
    assert!(!at_entrance(west, inside, 6., [9., 73., 0.], [3., 73., 0.], false));
    assert!(!at_entrance(west, inside, 6., [70., 73., -48.], [70., 73., -46.], false));
    assert!(at_entrance(west, [0., 73., -10.], 6., [-1., 73., -1.], [0., 73., 2.], false));
}

#[test]
fn outbound_stops_and_turns_inside_the_gate() {
    let mut post = Post::default();
    let mut leaving = |at| post.track(at, threshold(10.));
    assert!(!leaving(-1.));
    assert!(!leaving(2.));
    assert!(leaving(8.));
    assert!(leaving(2.));
    assert!(leaving(2.1));
    assert!(leaving(2.3));
    assert!(!leaving(2.5));
    assert!(!leaving(2.));
    assert!(leaving(6.));
    assert!(leaving(-1.));
    assert!(leaving(-1.));
    assert!(!leaving(0.));
}

#[test]
fn gate_vetoes_only_inbound_crossings() {
    let test = |x, z, u, v| crosses([0., 70., 0.], [10., 70., 0.], 6., [x, 70., z], [u, 70., v]);
    assert!(test(1., 0., 9., 0.));
    assert!(test(5.9, 1., 6., 1.));
    assert!(!test(9., 0., 1., 0.));
    assert!(!test(6., 0., 6.1, 0.));
    assert!(!test(1., 4., 8., 4.));
}
