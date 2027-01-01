//! Герой проснулся, но всё ещё лежит. По просьбе игрока даём ему сесть,
//! затем игра сама освобождает кровать и выбирает место рядом.
use crate::play::Engine;
use mod_api::*;

#[derive(Clone, Copy)]
pub struct Infirmary {
    level: LevelRef,
    beds: [[i32; 3]; 3],
    arrival: u64,
}

#[derive(Clone, Copy)]
pub struct Morning {
    level: LevelRef,
    head: [i32; 3],
    pending: bool,
    rise_at: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct Night {
    head: [i32; 3],
    start: u64,
    from: i64,
}

impl Night {
    fn time(self, now: u64) -> i64 {
        // Плавная S-кривая ускорения ночи (~9 секунд, 180 тактов), последние 10 тактов — штатному рассвету.
        let left = (24000 - self.from.rem_euclid(24000) - 10).max(0) as f64;
        let t = ((now.saturating_sub(self.start)) as f64 / 180.0).clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        self.from + (left * ease).round() as i64
    }
}

impl Engine {
    /// После дальней переброски ни комната, ни сам герой ещё не обязательно
    /// загружены на первом такте. Ждём только пока герой остаётся у койки.
    pub fn arrive_at_infirmary(&self, host: &dyn ServerHost, player: PlayerRef, at: [f64; 4]) {
        let Some(level) = player.level(host) else { return };
        let ward = Infirmary { level, beds: bed_line(at), arrival: self.now() };
        self.live(player.uuid(), |l| l.infirmary = Some(ward));
    }

    /// Точка лечебницы стоит в проходе у ног. Ложимся только на свободную
    /// койку прямо перед ней. Занятая или отсутствующая койка оставляет
    /// прежнее безопасное появление в проходе, не занимая соседнюю кровать.
    pub fn infirmary_rest(&self, host: &mut dyn ServerHost, player: PlayerRef, ward: Infirmary, now: u64) {
        let level = ward.level;
        if player.level(host) != Some(level)
            || player.entity().is_alive(host) != Some(true)
            || player.entity().position(host).map(|p| p.map(|x| x.floor() as i32)) != Some(ward.beds[0])
        {
            return;
        }
        if now < ward.arrival + 3 || !ward.beds.iter().all(|&b| level.is_loaded(host, b)) {
            if now < ward.arrival + 60 {
                self.live(player.uuid(), |l| l.infirmary = Some(ward));
            }
            return;
        }
        let Some(body) = host.living(player.entity()) else { return };
        if !self.plain_for(host, player) || body.sleeping_pos(host).is_some() {
            return;
        }
        for head in ward.beds {
            if level.block_property(host, head, "part").as_deref() != Some("head")
                || !level.block(host, head).is_some_and(|b| b.id(host).ends_with("_bed"))
                || level.block_property(host, head, "occupied").as_deref() != Some("false")
            {
                continue;
            }
            // Лежим в сознании. Обычная ночь не начинается, лечение и
            // ускорение времени не срабатывают даже при смерти вечером.
            if body.start_sleeping(host, head) {
                self.live(player.uuid(), |l| l.morning = Some(Morning { level, head, pending: false, rise_at: None }));
            }
            break;
        }
    }

    // Одни часы на всех. Пока хотя бы один живой участник бодрствует, ночь идёт как обычно.
    pub fn pass_night(&self, host: &mut dyn ServerHost, players: &[PlayerRef], now: u64) {
        if !self.plain() {
            return;
        }
        let Some(level) = host.level("minecraft:overworld") else { return };
        let mut sleepers = Vec::new();
        let mut all = true;
        for &p in players {
            if p.level(host) != Some(level) || p.is_spectator(host) == Some(true) || p.entity().is_alive(host) != Some(true) {
                continue;
            }
            if let Some(head) = host.living(p.entity()).and_then(|b| b.sleeping_pos(host))
                && self.live(p.uuid(), |l| l.morning.is_none())
            {
                sleepers.push((p, head));
            } else {
                all = false;
                self.live(p.uuid(), |l| l.night = None);
            }
        }
        let Some(&(first, _)) = sleepers.first() else { return };
        let Some(clock) = level.day_time(host) else { return };
        let night = self.live(first.uuid(), |l| l.night);
        let start = night.map_or(now, |n| n.start);
        let from = night.map_or(clock, |n| n.from);
        let finish = all && (now - start >= 180 || clock.rem_euclid(24000) >= 23990);
        for &(p, head) in &sleepers {
            let just_lay_down = self.live(p.uuid(), |l| {
                let first_tick = l.night.is_none();
                l.night = all.then_some(Night { head, start, from });
                first_tick
            });
            if just_lay_down {
                // Снимаем старую надпись action_bar (например, «кровать слишком далеко» от предыдущего клика).
                let _ = p.action_bar(host, Text::literal(""));
            }
            if finish {
                p.set_sleep_timer(host, 99);
            } else if p.sleep_timer(host).is_some_and(|t| t >= 50) {
                p.set_sleep_timer(host, 0);
            }
        }
        if all && let Some(n) = night {
            let time = n.time(now);
            if time > clock {
                level.set_clock_time(host, time);
            }
        }
    }

    pub fn dawn(&self, host: &mut dyn ServerHost, dimension: &str) {
        let Some(level) = host.level(dimension) else { return };
        for player in host.players().server_players() {
            if player.level(host) != Some(level) {
                continue;
            }
            let Some(body) = host.living(player.entity()) else { continue };
            let Some(head) = body.sleeping_pos(host) else { continue };
            if self.live(player.uuid(), |l| l.morning.is_none()) {
                self.live(player.uuid(), |l| l.night = None);
                self.slept(host, player);
                // После ускоренной ночи жители просыпаются и идут пешком, без мгновенной телепортации.
                for p in self.people.lock().unwrap().values_mut() {
                    p.tries = 0;
                }
            }
            // После sleep_finished_time Horizon безусловно поднимает всех спящих.
            // На время этого обхода отделяем позу от кровати, не двигая героя.
            // В конце того же такта возвращаем её без нового использования блока.
            if self.plain_for(host, player)
                && body.sleeping_pos(host) == Some(head)
                && level.block(host, head).is_some_and(|b| b.id(host).ends_with("_bed") && !b.id(host).contains("straw"))
                && body.clear_sleeping_pos(host)
            {
                self.live(player.uuid(), |l| l.morning = Some(Morning { level, head, pending: true, rise_at: None }));
            }
        }
    }

    /// Проверка возможности сна:
    /// - если герой уже лежит в кровати, повторный клик тихо отклоняется без ложного сообщения;
    /// - люди (`common:people`) не считаются чудовищами у кровати;
    /// - при клике по изножью кровати в пределах руки не ругаемся «кровать слишком далеко».
    pub fn can_player_sleep(&self, host: &mut dyn ServerHost, event: &mut CanPlayerSleepEvent<'_>) {
        let Some(player) = host.player(event.player) else { return };
        if host.living(player.entity()).and_then(|b| b.sleeping_pos(host)).is_some() {
            *event.problem = Some("other_problem".into());
            return;
        }
        let Some(level) = player.entity().level(host) else { return };
        match event.problem.as_deref() {
            Some("not_safe") => {
                if !bed_in_danger(host, level, event.pos) {
                    *event.problem = None;
                }
            }
            Some("too_far_away") if self.plain_for(host, player) => {
                let Some(here) = player.entity().position(host) else { return };
                let head = event.pos.map(|n| f64::from(n) + 0.5);
                let flat = (here[0] - head[0]).hypot(here[2] - head[2]);
                let dy = (here[1] - f64::from(event.pos[1])).abs();
                if flat > 4.8 || dy > 2.5 {
                    return;
                }
                if level.block_property(host, event.pos, "occupied").as_deref() == Some("true") {
                    *event.problem = Some("other_problem".into());
                    return;
                }
                let day_time = level.day_time(host).unwrap_or(0);
                let raining = level.is_raining(host) == Some(true);
                let thundering = level.is_thundering(host) == Some(true);
                if !sleep_time_allowed(day_time, raining, thundering) {
                    *event.problem = Some("not_possible_now".into());
                } else if bed_in_danger(host, level, event.pos) {
                    *event.problem = Some("not_safe".into());
                } else {
                    *event.problem = None;
                }
            }
            _ => {}
        }
    }

    pub fn keep_resting(&self, event: &CanContinueSleepingEvent<'_>) -> Option<bool> {
        if event.kind == "minecraft:player"
            && event.problem == Some(SleepProblem::NotPossibleNow)
            && self.live(event.entity, |l| l.morning.is_some_and(|m| m.head == event.pos) || l.night.is_some_and(|n| n.head == event.pos))
        {
            return Some(true);
        }
        None
    }

    pub fn get_out_of_bed(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(head) = host.living(player.entity()).and_then(|b| b.sleeping_pos(host)) else { return };
        let now = self.now();
        let start = self.live(player.uuid(), |l| {
            let Some(bed) = &mut l.morning else { return false };
            if bed.head != head || bed.pending || bed.rise_at.is_some() {
                return false;
            }
            bed.rise_at = Some(now + 9);
            true
        });
        if start {
            player.entity().run_command_silent(host, "saga_moves play bed_rise", PermissionLevel::Gamemasters);
        }
    }

    pub fn rest_in_bed(&self, host: &mut dyn ServerHost, player: PlayerRef, bed: Morning) {
        let mut stay = || -> Option<bool> {
            let body = host.living(player.entity())?;
            if player.level(host)? != bed.level || !player.entity().is_alive(host)? {
                return None;
            }
            if bed.pending {
                // Не возвращать в кровать после переноса, разрушения или чужого заселения.
                let at = player.entity().position(host)?;
                if at.map(|x| x.floor() as i32) != bed.head
                    || bed.level.block_property(host, bed.head, "occupied").as_deref() != Some("false")
                {
                    return None;
                }
                return Some(body.start_sleeping(host, bed.head));
            }
            if body.sleeping_pos(host) != Some(bed.head) {
                return None;
            }
            if bed.rise_at.is_some_and(|at| self.now() >= at) {
                body.stop_sleeping(host);
                return None;
            }
            // Отдых получен один раз. До вставания не засчитываем ещё одну ночь.
            if player.sleep_timer(host)? >= 90 && !player.set_sleep_timer(host, 0) {
                body.stop_sleeping(host);
                return None;
            }
            Some(true)
        };
        let held = stay() == Some(true);
        if !held || bed.pending {
            self.live(player.uuid(), |l| l.morning = held.then_some(Morning { pending: false, ..bed }));
        }
    }
}

fn bed_line([x, y, z, yaw]: [f64; 4]) -> [[i32; 3]; 3] {
    let (sin, cos) = yaw.to_radians().sin_cos();
    [0, 1, 2].map(|i| [x.floor() as i32 - i * sin.round() as i32, y.floor() as i32, z.floor() as i32 + i * cos.round() as i32])
}

#[test]
fn infirmary_heads_are_two_steps_ahead_on_opposite_sides() {
    assert_eq!(bed_line([-172.5, 71., 29.5, 90.])[2], [-175, 71, 29]);
    assert_eq!(bed_line([180.5, 73., 0.5, -90.])[2], [182, 73, 0]);
}

fn bed_in_danger(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    let [x, y, z] = pos.map(|n| f64::from(n) + 0.5);
    let near = level.entities_in(host, [x - 8.0, y - 5.5, z - 8.0], [x + 8.0, y + 4.5, z + 8.0]).unwrap_or_default();
    near.into_iter().any(|e| {
        e.is_alive(host) == Some(true)
            && e.classification(host) == Some(MobCategory::Monster)
            && !e.kind(host).is_some_and(|k| crate::people::is_person(host, &k.id(host)))
    })
}

/// Ванильные часы сна в обычном мире: ночью (или раньше в дождь), либо в любое время в грозу.
fn sleep_time_allowed(day_time: i64, raining: bool, thundering: bool) -> bool {
    if thundering {
        return true;
    }
    let tod = day_time.rem_euclid(24000);
    if raining { (12010..=23991).contains(&tod) } else { (12542..=23458).contains(&tod) }
}

#[test]
fn sleep_hours_match_vanilla_night_rain_and_thunder() {
    assert!(!sleep_time_allowed(6000, false, false));
    assert!(!sleep_time_allowed(6000, true, false));
    assert!(sleep_time_allowed(6000, true, true));
    assert!(sleep_time_allowed(12200, true, false));
    assert!(!sleep_time_allowed(12200, false, false));
    assert!(sleep_time_allowed(14000, false, false));
    assert!(!sleep_time_allowed(23600, false, false));
    assert!(sleep_time_allowed(23600, true, false));
}

#[test]
fn dawn_only_defers_the_daytime_check_for_that_sleeper_and_bed() {
    let engine = Engine::default();
    let host = mod_api::testing::FakeHost::new();
    let bed = Morning { level: host.level.level(), head: [3, 70, 6], pending: false, rise_at: None };
    let allowed = |entity, pos, problem| {
        engine.keep_resting(&CanContinueSleepingEvent { entity, name: "test", kind: "minecraft:player", pos, problem })
    };
    let day = Some(SleepProblem::NotPossibleNow);
    assert_eq!(allowed(7, bed.head, day), None);
    engine.live(7, |l| l.morning = Some(bed));
    assert_eq!(allowed(7, bed.head, day), Some(true));
    assert_eq!(allowed(7, bed.head, None), None);
    assert_eq!(allowed(7, bed.head, Some(SleepProblem::NotPossibleHere)), None);
    assert_eq!(allowed(8, bed.head, day), None);
    assert_eq!(allowed(7, [3, 70, 8], day), None);
    engine.leave(7);
    assert_eq!(allowed(7, bed.head, day), None);
}

#[test]
fn accelerated_clock_stops_before_one_dawn() {
    for from in [14000, 39900, 71000] {
        let n = Night { head: [0; 3], start: 42, from };
        assert_eq!(n.time(42), from);
        assert!(n.time(132) > from && n.time(132) < n.time(222));
        assert_eq!(n.time(222), (from / 24000 + 1) * 24000 - 10);
        assert_eq!(n.time(223), n.time(222));
    }
}
