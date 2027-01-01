//! Расписание задаёт место назначения. Пока житель в мире, добраться до него можно только пешком.
use super::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

type Cell = [i32; 3];
type Point = [f64; 3];
const FAR: f64 = 42.;
const OUTSIDE: f64 = 10.;

fn cell(at: Point) -> Cell {
    at.map(|v| v.floor() as i32)
}

fn centre([x, y, z]: Cell) -> Point {
    [x as f64 + 0.5, y as f64, z as f64 + 0.5]
}

fn hidden(eyes: &[Point], at: Point, min: f64, mut blocked: impl FnMut(Point, Point) -> bool) -> bool {
    !eyes.is_empty()
        && eyes.iter().all(|&eye| {
            let [x, y, z] = at;
            (eye[0] - x).hypot(eye[2] - z) >= min
                && [
                    [x, y + 1.65, z],
                    [x, y + 0.25, z],
                    [x - 0.3, y + 1., z - 0.3],
                    [x + 0.3, y + 1., z + 0.3],
                    [x + 0.3, y + 1., z - 0.3],
                    [x - 0.3, y + 1., z + 0.3],
                ]
                .into_iter()
                .all(|to| blocked(eye, to))
        })
}

/// Стекло, щель в заборе и распахнутая дверь не скрывают появление человека.
fn concealed(host: &dyn ServerHost, level: LevelRef, eyes: &[Point], at: Point, min: f64) -> bool {
    hidden(eyes, at, min, |eye, to| {
        let Some(hit) = level.clip(host, eye, to, ClipBlock::Visual, ClipFluid::None) else {
            // Между далёкими игроками могут лежать незагруженные участки.
            return distance(eye, to) > VANISH;
        };
        !hit.miss && level.block_state(host, hit.block).is_some_and(|s| host.block_states().is_solid_render(s) == Some(true))
    })
}

fn observers(host: &dyn ServerHost, level: LevelRef) -> Option<Vec<Point>> {
    host.players().server_players().into_iter().filter(|p| p.level(host) == Some(level)).map(|p| p.entity().eye_position(host)).collect()
}

/// Дальний участок бывает загружен для картинки, но жители в нём не получают тактов.
/// Сохраняем фигуру, пока она видна или пока она ещё может идти к герою сама.
pub(super) fn can_unload(host: &dyn ServerHost, e: EntityRef, at: Point, goal: Point, far: f64, goal_near: bool, tries: u32) -> bool {
    if far <= FAR {
        return false;
    }
    let Some(level) = e.level(host) else { return false };
    let frozen = tries >= 30 && level.entity_ticking(host, cell(at)) == Some(false) && level.entity_ticking(host, cell(goal)) == Some(true);
    if !frozen && (far <= VANISH || goal_near) {
        return false;
    }
    observers(host, level).is_some_and(|eyes| concealed(host, level, &eyes, at, FAR))
}

fn entrance([x, y, z]: Cell, facing: &str) -> impl Iterator<Item = Cell> {
    // В домах Долины дверь направлена внутрь. Отходим от порога и в сторону от окна.
    let (dx, dz) = match facing {
        "north" => (0, 1),
        "south" => (0, -1),
        "west" => (1, 0),
        _ => (-1, 0),
    };
    [3, 5, 7]
        .into_iter()
        .flat_map(move |n| [0, -2, 2, -4, 4].into_iter().map(move |side| [x + n * dx + side * dz, y, z + n * dz - side * dx]))
}

/// После подтверждённого ухода старая точка уже не под наблюдением.
/// Это всё же возвращение, поэтому открытое место для первого заселения не подходит.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Departure {
    #[default]
    FirstVisit,
    OutOfSight,
    Check(Point),
}

impl Departure {
    pub(super) fn forget_if_distant(&mut self, observers: impl Iterator<Item = Point>) {
        if let Self::Check(at) = self
            && observers.map(|p| distance(*at, p)).reduce(f64::min).is_some_and(|nearest| nearest > VANISH)
        {
            *self = Self::OutOfSight;
        }
    }
}

fn arrival(
    goal: Point,
    previous: Departure,
    safe: impl Fn(Point) -> bool,
    direct: bool,
    outside: impl FnOnce() -> Option<Point>,
) -> Option<Point> {
    if matches!(previous, Departure::Check(at) if !safe(at)) {
        return None;
    }
    if direct && safe(goal) { Some(goal) } else { outside() }
}

/// При выборе двора не отправляем жителя к работе через враждебное логово.
/// Учитываем высоту, иначе нора под дорогой перекроет саму дорогу.
fn crosses_den(from: Point, goal: Point, den: Point, radius: f64) -> bool {
    let path: Point = std::array::from_fn(|i| goal[i] - from[i]);
    let length2 = path.iter().map(|x| x * x).sum::<f64>();
    let dot = (0..3).map(|i| path[i] * (den[i] - from[i])).sum::<f64>();
    let t = (dot / length2.max(0.001)).clamp(0., 1.);
    distance(std::array::from_fn(|i| from[i] + t * path[i]), den) < radius
}

impl Engine {
    pub(super) fn arrival_point(&self, host: &dyn ServerHost, level: LevelRef, goal: Point, previous: Departure) -> Option<Point> {
        let eyes = observers(host, level)?;
        if level.entity_ticking(host, cell(goal)) != Some(true) || eyes.is_empty() {
            return None;
        }
        // В выгруженном участке старой фигуры уже не видно. Вблизи всё равно ждём.
        let safe = |at| {
            if !level.is_loaded(host, cell(at)) {
                return eyes.iter().all(|&eye| distance(eye, at) > FAR);
            }
            concealed(host, level, &eyes, at, FAR)
        };
        let direct = self.standable(host, level, cell(goal));
        arrival(goal, previous, safe, direct, || {
            let lib = self.lib();
            let avoid: Vec<_> = lib
                .dens
                .values()
                .filter_map(|den| {
                    if !lib.beasts.get(&den.beast)?.hostile || den.count == 0 {
                        return None;
                    }
                    let at = lib.point(&den.at)?;
                    let gap = distance(at, goal);
                    let margin = den.radius + den.notice.min(8.) * 0.5;
                    // Расписание может требовать идти к самой норе.
                    (gap > margin && gap < 50. + margin).then_some((at, margin))
                })
                .collect();
            let street = |at: Cell| {
                let [x, y, z] = at;
                !avoid.iter().any(|&(den, radius)| crosses_den(centre(at), goal, den, radius))
                    && level.entity_ticking(host, at) == Some(true)
                    && level.can_see_sky(host, [x, y + 1, z]) == Some(true)
                    && self.standable(host, level, at)
                    && concealed(host, level, &eyes, centre(at), OUTSIDE)
                    && self.people.lock().unwrap().values().all(|p| p.entity.is_none() || distance(p.last, centre(at)) >= PERSONAL_SPACE)
            };
            let [x, y, z] = goal;
            if level.can_see_sky(host, cell(goal)) == Some(false) {
                for door in self.around(host, level, [x, y, z, 0.], 10, |b| b.ends_with("_door") && b != "minecraft:iron_door") {
                    let Some(dir) = level.block_property(host, door, "facing") else { continue };
                    if let Some(at) = entrance(door, &dir).find(|&at| street(at)) {
                        return Some(centre(at));
                    }
                }
            }
            // Открытая площадь, другой этаж или просматриваемый двор. Ищем улицу за поворотом.
            for radius in [12., 22., 36., 48.] {
                for i in 0..12 {
                    let (s, c) = (i as f64 * std::f64::consts::TAU / 12.).sin_cos();
                    let [u, v, w] = cell([x + radius * c, y, z + radius * s]);
                    if !level.is_loaded(host, [u, v, w]) {
                        continue;
                    }
                    let Some(hit) = level
                        .clip(
                            host,
                            [u as f64 + 0.5, y + 3., w as f64 + 0.5],
                            [u as f64 + 0.5, y - 7., w as f64 + 0.5],
                            ClipBlock::Collider,
                            ClipFluid::Any,
                        )
                        .filter(|h| !h.miss)
                    else {
                        continue;
                    };
                    let at = [u, hit.location[1].round() as i32, w];
                    if street(at) {
                        return Some(centre(at));
                    }
                }
            }
            // Первое заселение на совершенно открытой площадке без укрытий в радиусе 48 блоков
            // (например, плоский полигон): в помещениях и при повторном появлении не срабатывает.
            (previous == Departure::FirstVisit && direct && level.can_see_sky(host, cell(goal)) == Some(true)).then_some(goal)
        })
    }
}

/// Обход на одном этаже. Узлы передаём навигатору по порядку, без диагонального срезания углов.
/// Перепады высоты, лестницы и большие расстояния остаются штатному поиску пути.
fn floor_path(start: Cell, end: Cell, mut pass: impl FnMut(Cell) -> bool) -> Option<Vec<PathNode>> {
    let remaining = |[x, _, z]: Cell| (x - end[0]).abs() + (z - end[2]).abs();
    if start[1] != end[1] || remaining(start) > 24 {
        return None;
    }
    let mut queue = BinaryHeap::from([Reverse((remaining(start), remaining(start), start))]);
    let mut seen = HashMap::from([(start, (0, start))]);
    for _ in 0..128 {
        let Reverse((estimate, left, here)) = queue.pop()?;
        let cost = estimate - left;
        if cost > seen[&here].0 {
            continue;
        }
        if here == end {
            let mut path = vec![PathNode::new(centre(end))];
            let mut p = here;
            while p != start {
                p = seen[&p].1;
                if p != start {
                    path.push(PathNode::new(centre(p)));
                }
            }
            path.reverse();
            return Some(path);
        }
        let [x, y, z] = here;
        for next in [[x + 1, y, z], [x - 1, y, z], [x, y, z + 1], [x, y, z - 1]] {
            if let Some(&(best, _)) = seen.get(&next) {
                if best <= cost + 1 {
                    continue;
                }
            } else if !pass(next) {
                seen.insert(next, (-1, here));
                continue;
            }
            seen.insert(next, (cost + 1, here));
            queue.push(Reverse((cost + 1 + remaining(next), remaining(next), next)));
        }
    }
    None
}

pub(super) fn stalled(me: &Person, at: Point, goal: Point) -> u32 {
    if me.walking && me.destination == Some(goal) && distance(me.last, at) < 0.3 { me.tries.saturating_add(1) } else { 0 }
}

/// Если штатный путь упёрся в угол, сначала выходим на соседнюю клетку.
fn sidestep([x, y, z]: Cell, tries: u32, mut free: impl FnMut(Cell) -> bool) -> Option<Cell> {
    if tries % 6 != 3 {
        return None;
    }
    let steps = [[x + 1, y, z], [x, y, z + 1], [x - 1, y, z], [x, y, z - 1]];
    steps.into_iter().cycle().skip((tries / 6) as usize % 4).take(4).find(|&p| free(p))
}

fn waypoint(at: Point, goal: Point, mut free: impl FnMut(Cell) -> bool) -> Point {
    let d = distance(at, goal);
    // Путь лесоруба длиннее радиуса поиска. Следующую часть строим по окончании этой.
    if d > 44. {
        let mid = std::array::from_fn(|i| at[i] + (goal[i] - at[i]) * (28. / d));
        let [u, v, w] = cell(mid);
        if let Some(step) = [0, 1, -1, 2, -2, 3, -3].into_iter().map(|dy| [u, v + dy, w]).find(|&p| free(p)) {
            return centre(step);
        }
    }
    goal
}

impl Engine {
    pub(super) fn walk(&self, host: &mut dyn ServerHost, mob: MobRef, at: Point, goal: Point, tries: u32, speed: f64) {
        let Some(level) = mob.entity().level(host) else { return };
        let [x, y, z] = at;
        // На утоптанной дороге ноги на 1/16 ниже уровня пола.
        let start = cell([x, y + 0.1, z]);
        let free = |p| level.is_loaded(host, p) && self.standable(host, level, p);
        let pass = |p| {
            if !level.is_loaded(host, p) {
                return false;
            }
            if let Some(block) = level.block(host, p) {
                let name = block.id(host);
                if name.ends_with("_door") {
                    return name != "minecraft:iron_door" && level.block_property(host, p, "half").as_deref() == Some("lower");
                }
            }
            self.standable(host, level, p)
        };
        let path = sidestep(start, tries, free).map(|p| vec![PathNode::new(centre(p))]).or_else(|| floor_path(start, cell(goal), pass));
        if let Some(path) = path
            && mob.move_to_path(host, path, speed).is_ok()
        {
            return;
        }
        let next = waypoint(at, goal, |p| level.is_loaded(host, p) && self.standable(host, level, p));
        mob.move_to(host, next, speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approach_the_mill_from_the_road_without_crossing_the_rat_holes() {
        let door = [27.5, 66., 86.5];
        let den = [35.5, 66., 95.5];
        assert!(crosses_den([38.5, 63., 105.5], door, den, 6.));
        assert!(crosses_den([33.5, 66., 96.5], door, den, 6.));
        assert!(!crosses_den([15.5, 66., 81.5], door, den, 6.));
        assert!(!crosses_den([38.5, 66., 105.5], door, [35.5, 56., 95.5], 6.));
    }

    #[test]
    fn every_observer_must_lose_sight_of_both_ends() {
        let eyes = [[0., 73.6, 0.], [1., 73.6, 4.]];
        let goal = [60., 72., 0.];
        let old = [-80., 72., 0.];
        assert!(!hidden(&eyes, goal, FAR, |eye, _| eye == eyes[0]));
        assert!(!hidden(&eyes, goal, FAR, |_, to| to[1] < 73.6));
        assert!(!hidden(&eyes, [2., 72., 0.], FAR, |_, _| true));
        assert!(!hidden(&eyes, [2., 72., 0.], OUTSIDE, |_, _| true));
        assert!(hidden(&eyes, goal, FAR, |_, _| true));
        assert_eq!(arrival(goal, Departure::Check(old), |at| at == goal, true, || panic!("видно прежнее место")), None);
        assert_eq!(arrival(goal, Departure::Check(old), |at| at == old, true, || None), None);
        assert_eq!(arrival(goal, Departure::Check(old), |_| true, true, || None), Some(goal));
    }

    #[test]
    fn a_returning_patient_does_not_keep_the_healer_out_of_her_own_house() {
        let room = [-169.5, 71., 27.5];
        let yard = [-169.5, 71., 42.5];
        // Игрок уже вернулся в лечебницу. У старой койки житель не возникает,
        // но из скрытого двора может войти пешком.
        let return_to_room = |previous| arrival(room, previous, |_| false, true, || Some(yard));
        let town = [148.5, 73., -7.5];
        let mut departure = Departure::Check(room);
        departure.forget_if_distant([town, room].into_iter());
        assert_eq!(return_to_room(departure), None);
        departure.forget_if_distant([town].into_iter());
        departure.forget_if_distant([room].into_iter());
        assert_eq!(return_to_room(departure), Some(yard));
        assert_eq!(arrival(room, Departure::OutOfSight, |_| false, true, || None), None);
    }

    #[test]
    fn nils_approaches_the_inn_through_the_door_from_the_yard() {
        let hall = [-278.5, 72., 16.5];
        let door = [-282, 72, 23];
        let eyes = [[-279., 73.62, 16.]];
        let safe = |at, min| hidden(&eyes, at, min, |_, to| to[2] > 24. && to[0] < -282.);
        let at = arrival(
            hall,
            Departure::FirstVisit,
            |at| safe(at, FAR),
            true,
            || entrance(door, "north").map(centre).find(|&at| safe(at, OUTSIDE)),
        )
        .unwrap();
        assert!(at[2] > 23.);
        let path = floor_path(cell(at), cell(hall), |p| p[2] != 23 || p == door).unwrap();
        assert!(path.contains(&PathNode::new(centre(door))));
        assert_eq!(path.last(), Some(&PathNode::new(hall)));
        assert_eq!(arrival(hall, Departure::FirstVisit, |_| false, true, || None), None);
    }

    #[test]
    fn turn_around_a_counter_without_cutting_across_it() {
        let wall = |[x, _, z]: Cell| (1..=4).contains(&x) && (-1..=1).contains(&z);
        let mut last = [0, 70, 0];
        let end = [5, 70, 0];
        for p in floor_path(last, end, |p| !wall(p)).unwrap() {
            let next = cell([p.x, p.y, p.z]);
            assert!(!wall(next));
            assert_eq!(distance(centre(last), centre(next)), 1.);
            last = next;
        }
        assert_eq!(last, end);
        assert!(floor_path(last, [5, 74, 0], |_| true).is_none());
    }

    #[test]
    fn a_stalled_walker_can_only_step_onto_an_adjacent_free_cell() {
        let at = [-260.5, 74., -81.5];
        let hall = [-278.5, 72., 16.5];
        let mut me = Person { last: at, destination: Some(hall), walking: true, ..Default::default() };
        for _ in 0..120 {
            me.tries = stalled(&me, at, hall);
            if let Some(to) = sidestep(cell(at), me.tries, |p| p[0] < -261) {
                assert_eq!(distance(at, centre(to)), 1.);
                assert!(distance(hall, centre(to)) > 90.);
            }
            assert_eq!(sidestep(cell(at), me.tries, |_| false), None);
        }
        assert_eq!(me.tries, 120);
        assert_eq!(sidestep(cell(at), 15, |p| p[0] < -261), Some([-262, 74, -82]));
        // Обход в сторону от цели и смена места утром сбрасывают счётчик.
        assert_eq!(stalled(&me, [-260.5, 74., -82.5], hall), 0);
        assert_eq!(stalled(&me, at, [0., 74., -81.5]), 0);
        let via = waypoint(at, hall, |_| true);
        assert!((27.0..29.0).contains(&distance(at, via)));
        assert!(distance(via, hall) < distance(at, hall));
    }

    #[test]
    fn a_stale_bed_or_bench_cannot_pull_someone_back_across_the_room() {
        let bed = [3.5, 72.56, 6.5, 0.];
        assert!(beside_pose([4.5, 72., 6.5], bed));
        assert!(!beside_pose([10.5, 72., 6.5], bed));
        assert!(!beside_pose([3.5, 77., 6.5], bed));
    }

    #[test]
    fn rulf_keeps_his_work_during_a_break_and_stops_before_walking() {
        let mut me = Person::default();
        for job in ["hammer", "whittle"] {
            let mut pauses = 0;
            for second in 0..55 {
                me.set_job("vale:rulf", job, "common:axe_wood", false, second * 20);
                assert_eq!(me.job, job);
                pauses += usize::from(me.breather.is_some());
            }
            assert_eq!(pauses, 4);
        }
        me.walking = true;
        me.set_job("vale:rulf", "whittle", "common:axe_wood", false, 1200);
        assert!(me.job.is_empty() && me.breather.is_none());
    }
}
