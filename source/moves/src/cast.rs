//! Чары по записи сервера: замах, срыв в такт `hit`, удержание, возврат. Сбитый замах обрывается.
//! Одно и то же время берут тело, вид из глаз, жители и звери.
use crate::clip::clip;
use mod_api::serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub who: u32,
    pub school: String,
    pub start: i64,
    pub hit: i64,
    pub held: bool,
}

impl Row {
    pub fn read(row: &Value) -> Option<Self> {
        let dto = saga_protocol::SwingDto::from_value(row)?;
        if dto.kind != saga_protocol::SwingKind::Cast {
            return None;
        }
        let school = dto.school.as_deref().unwrap_or_default();
        Some(Self {
            who: dto.npc.raw(),
            // Школа зовётся коротко, но история могла написать её полностью.
            school: school.rsplit(':').next().unwrap_or_default().into(),
            start: dto.start,
            hit: (0..=1200).contains(&dto.hit.checked_sub(dto.start)?).then_some(dto.hit)?,
            held: dto.held == Some(true),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// Удержание кончилось, рука возвращается.
    Free(i64),
    /// Замах сбит до срыва.
    Broken(i64),
}

#[derive(Clone, Debug)]
struct Cast {
    row: Row,
    /// Чары хоть раз пришли удерживаемыми.
    held: bool,
    end: Option<End>,
    tick: i64,
}

/// Кадр чар: какое движение, его время и сколько силы собрано в ладони (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub clip: &'static str,
    pub t: f32,
    pub charge: f32,
    /// Отличает одинаковые чары, идущие подряд.
    pub start: i64,
}

/// Движение школы; у посоха своё, незнакомую школу показывает общий жест.
fn named(what: &str, school: &str, staff: bool) -> &'static str {
    let known = |name: String| crate::clip::CLIPS.get_key_value(name.as_str()).map(|(k, _)| *k);
    staff
        .then(|| known(format!("staff_{what}_{school}")).or_else(|| known(format!("staff_{what}"))))
        .flatten()
        .or_else(|| known(format!("{what}_{school}")))
        .unwrap_or(if what == "hold" { "hold_fire" } else { "cast_fire" })
}

impl Cast {
    /// Отсутствие записи до срыва — сбитый замах. Часы экрана могут отставать от сервера на такт.
    fn update(&mut self, now: i64, row: Option<&Row>) {
        self.tick = now;
        if self.end.is_some() {
            return;
        }
        match row {
            Some(r) if r.held => self.held = true,
            Some(_) if self.held && now > self.row.hit => self.end = Some(End::Free(now)),
            Some(_) => {}
            None if now < self.row.hit - 1 => self.end = Some(End::Broken(now)),
            None if self.held => self.end = Some(End::Free(now.max(self.row.hit))),
            None => {}
        }
    }

    fn moment(&self, partial: f32, staff: bool) -> Option<Moment> {
        let of = |clip: &'static str, t: f32, charge: f32| Some(Moment { clip, t, charge, start: self.row.start });
        let since = |tick: i64| ((self.tick - tick) as f32 + partial) / 20.;
        if let Some(End::Broken(at)) = self.end {
            let t = since(at);
            return (t < clip("cast_break")?.length).then(|| of("cast_break", t, (0.3 - t).max(0.) * 2.)).flatten();
        }
        let name = named("cast", &self.row.school, staff);
        let c = clip(name)?;
        let hit = c.mark("hit")?;
        let hold = c.mark("hold").unwrap_or(hit * 0.7).min(hit);
        let long = (self.row.hit - self.row.start) as f32 / 20.;
        let left = -since(self.row.hit);
        if left > 0. {
            // Срыв всегда резкий: растягивается только замах, а собрав силу, рука ждёт.
            let snap = (hit - hold).min(long * 0.4);
            if left <= snap {
                return of(name, hit - left * (hit - hold) / snap.max(1e-3), 1.);
            }
            let gather = long - snap;
            let done = long - left;
            let k = (done / gather.min(hold * 1.8).max(1e-3)).min(1.);
            return of(name, hold * k, done / gather.max(1e-3));
        }
        let t = -left;
        let rest = c.mark("rest").unwrap_or(hit);
        // Отдача первого срыва видна и у удерживаемых чар.
        let kick = (rest - hit) * 0.5;
        if let Some(End::Free(at)) = self.end {
            let t = rest + since(at);
            return (t < c.length).then(|| of(name, t, 0.)).flatten();
        }
        if self.held && t >= kick {
            return of(named("hold", &self.row.school, staff), t - kick, 1.);
        }
        (hit + t < c.length).then(|| of(name, hit + t, 0.)).flatten()
    }
}

impl Moment {
    /// Сгусток на ладони растёт с замахом, со срывом улетает и потом разгорается снова.
    pub fn glow(&self) -> f32 {
        if self.charge > 0. {
            return 0.75 + 0.75 * self.charge * self.charge;
        }
        let Some((c, hit)) = clip(self.clip).and_then(|c| Some((c, c.mark("hit")?))) else { return 0.5 };
        crate::rig::ease((self.t - hit - 0.12) / (c.length - hit - 0.12).max(0.1))
    }
}

/// Без записи о чарах говорит только звук, а он приходит со срывом: длинный замах уже некогда показывать.
pub fn late(name: &str) -> f32 {
    let hit = || clip(name)?.mark("hit");
    name.starts_with("cast_").then(hit).flatten().map_or(0., |h| h - 0.2)
}

/// Тот же миг в соседнем движении: замах к замаху, срыв к срыву. Удержание приходится на отдачу.
pub fn same(from: &crate::clip::Clip, to: &crate::clip::Clip, t: f32) -> f32 {
    let marks = |c: &crate::clip::Clip| Some([0., c.mark("hold")?, c.mark("hit")?, c.length]);
    let Some((a, b)) = marks(from).zip(marks(to)) else {
        return if from.looped { to.mark("rest").unwrap_or(0.) } else { 0. };
    };
    let i = (0..2).find(|&i| t < a[i + 1]).unwrap_or(2);
    b[i] + (b[i + 1] - b[i]) * ((t - a[i]) / (a[i + 1] - a[i]).max(1e-3)).clamp(0., 1.)
}

/// За каким плечом стоит камера: колдует та рука, что ближе к ней, иначе её закроет голова.
static LEFT: AtomicBool = AtomicBool::new(false);

pub fn camera(eye: [f64; 3], yaw: f32, camera: [f64; 3]) {
    let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
    let right = -cos * (camera[0] - eye[0]) - sin * (camera[2] - eye[2]);
    // Почти за затылком рука остаётся прежней.
    if right.abs() > 0.2 {
        LEFT.store(right < 0., Relaxed);
    }
}

pub fn left() -> bool {
    LEFT.load(Relaxed)
}

#[derive(Default)]
struct Casts(HashMap<u32, Cast>);

impl Casts {
    /// Каждый такт: одна запись на колдуна, самая поздняя. Законченные чары забываются.
    fn tick(&mut self, now: i64, rows: &[Row]) {
        for r in rows {
            let stale = self.0.get(&r.who).is_some_and(|c| r.start <= c.row.start);
            if !stale && (now <= r.hit + 2 || r.held) {
                self.0.insert(r.who, Cast { row: r.clone(), held: r.held, end: None, tick: now });
            }
        }
        self.0.retain(|who, c| {
            c.update(now, rows.iter().find(|r| r.who == *who && r.start == c.row.start));
            // Запись ещё две секунды помнит о чарах, чтобы запоздалый звук не начал жест заново.
            c.moment(0., false).is_some() || now < c.row.hit + 40
        });
    }

    fn moment(&self, who: u32, partial: f32, staff: bool) -> Option<Moment> {
        self.0.get(&who)?.moment(partial, staff)
    }
}

static CASTS: LazyLock<Mutex<Casts>> = LazyLock::new(Mutex::default);

pub fn tick(now: i64, rows: &[Row]) {
    CASTS.lock().unwrap().tick(now, rows);
}

pub fn moment(who: u32, partial: f32, staff: bool) -> Option<Moment> {
    CASTS.lock().unwrap().moment(who, partial, staff)
}

/// Чары уже показаны по записи: звук жеста не повторяет.
pub fn shown(who: u32) -> bool {
    CASTS.lock().unwrap().0.contains_key(&who)
}

pub fn forget_one(who: u32) {
    CASTS.lock().unwrap().0.remove(&who);
}

pub fn forget() {
    CASTS.lock().unwrap().0.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SCHOOLS: [&str; 6] = ["fire", "water", "earth", "air", "light", "dark"];

    fn row(who: u32, school: &str, ticks: i64) -> Row {
        Row { who, school: school.into(), start: 100, hit: 100 + ticks, held: false }
    }

    fn play(r: &Row, till: i64) -> Casts {
        let mut all = Casts::default();
        for now in r.start..till {
            all.tick(now, std::slice::from_ref(r));
        }
        all
    }

    #[test]
    fn a_record_of_a_spell_names_the_school_shortly() {
        let read = |v: &str| Row::read(&mod_api::serde_json::from_str(v).unwrap());
        let r = read(r#"{"npc":7,"kind":"cast","school":"common:fire","start":5,"hit":17,"held":true}"#).unwrap();
        assert_eq!(r, Row { who: 7, school: "fire".into(), start: 5, hit: 17, held: true });
        assert!(read(r#"{"npc":7,"kind":"beast","start":5,"hit":17}"#).is_none());
        assert!(read(r#"{"npc":7,"kind":"cast","school":"fire","start":17,"hit":5}"#).is_none());
    }

    #[test]
    fn the_release_falls_on_the_hit_whatever_the_windup() {
        for (n, school) in SCHOOLS.iter().enumerate() {
            for (m, ticks) in [4, 12, 24, 40].into_iter().enumerate() {
                for staff in [false, true] {
                    let who = 9000 + (n * 10 + m) as u32;
                    let r = row(who, school, ticks);
                    let c = clip(named("cast", school, staff)).unwrap();
                    let mut all = play(&r, r.hit);
                    let before = all.moment(who, 0.99, staff).unwrap();
                    assert!(before.t < c.mark("hit").unwrap() && before.charge > 0.98, "{school} {ticks}");
                    all.tick(r.hit, &[]);
                    let at = all.moment(who, 0., staff).unwrap();
                    assert!((at.t - c.mark("hit").unwrap()).abs() < 1e-3 && at.charge == 0., "{school} {ticks} {at:?}");
                    // Возврат идёт своим временем и кончается вместе с движением.
                    all.tick(r.hit + 40, &[]);
                    assert_eq!(all.moment(who, 0., staff), None);
                }
            }
        }
    }

    #[test]
    fn time_never_runs_back_during_the_windup() {
        for ticks in [6, 12, 30] {
            let r = row(9100 + ticks as u32, "earth", ticks);
            let (mut all, mut last) = (Casts::default(), -1.);
            for now in r.start..r.hit {
                all.tick(now, std::slice::from_ref(&r));
                for part in [0., 0.5, 0.95] {
                    let t = all.moment(r.who, part, false).unwrap().t;
                    assert!(t >= last, "{ticks}: {t} после {last}");
                    last = t;
                }
            }
        }
    }

    #[test]
    fn a_broken_windup_drops_the_hand_and_never_releases() {
        let r = row(9200, "fire", 20);
        let mut all = play(&r, r.start + 8);
        all.tick(r.start + 8, &[]);
        assert_eq!(all.moment(9200, 0., false).unwrap().clip, "cast_break");
        // Та же запись, пришедшая вдогонку, замах не возвращает.
        all.tick(r.start + 9, std::slice::from_ref(&r));
        assert_eq!(all.moment(9200, 0., false).unwrap().clip, "cast_break");
        for now in r.start + 10..=r.hit + 40 {
            all.tick(now, &[]);
            assert!(all.moment(9200, 0., false).is_none_or(|m| m.clip == "cast_break"));
        }
        assert!(all.0.is_empty());
    }

    #[test]
    fn a_record_gone_a_tick_early_is_still_a_release() {
        let r = row(9300, "air", 10);
        let mut all = play(&r, r.hit - 1);
        all.tick(r.hit - 1, &[]);
        assert_eq!(all.moment(9300, 0., false).unwrap().clip, "cast_air");
    }

    #[test]
    fn a_held_spell_keeps_its_pose_until_released() {
        for staff in [false, true] {
            let mut r = row(9400 + u32::from(staff), "fire", 10);
            r.held = true;
            let mut all = play(&r, r.hit + 60);
            let m = all.moment(r.who, 0., staff).unwrap();
            assert!(clip(m.clip).unwrap().looped, "{}", m.clip);
            all.tick(r.hit + 60, &[]);
            let m = all.moment(r.who, 0., staff).unwrap();
            let c = clip(m.clip).unwrap();
            assert!(!c.looped && m.t >= c.mark("rest").unwrap() - 1e-3);
        }
    }

    #[test]
    fn the_hand_nearer_to_the_camera_casts() {
        for (at, now) in [([-0.7, 1.7, -3.], false), ([0.7, 1.7, -3.], true), ([0.05, 1.7, -3.], true), ([-0.9, 1.7, -3.], false)] {
            camera([0., 1.62, 0.], 0., at);
            assert_eq!(left(), now, "{at:?}");
        }
    }

    #[test]
    fn the_clot_leaves_the_palm_at_the_release_and_grows_back() {
        let c = clip("cast_fire").unwrap();
        let hit = c.mark("hit").unwrap();
        let at = |t: f32, charge: f32| Moment { clip: "cast_fire", t, charge, start: 0 }.glow();
        assert!(at(0.1, 0.1) < at(hit - 0.01, 1.));
        assert_eq!(at(hit, 0.), 0.);
        assert!(at(c.length, 0.) > 0.99);
    }

    #[test]
    fn a_new_spell_replaces_the_return_of_the_old_one() {
        let r = row(9500, "water", 8);
        let mut all = play(&r, r.hit);
        all.tick(r.hit + 3, &[]);
        let next = Row { start: r.hit + 4, hit: r.hit + 12, ..r.clone() };
        all.tick(next.start, std::slice::from_ref(&next));
        assert_eq!(all.moment(9500, 0., false).unwrap().start, next.start);
    }

    /// Из-за своего плеча (camera::tune) голова не закрывает ладонь ни в конце замаха, ни на срыве.
    #[test]
    fn the_head_never_hides_the_casting_palm() {
        use crate::rig::{N, RIGHT_ARM};
        const POINTS: f32 = 16. / 0.9375;
        let eye = [-0.95 * POINTS, 24. - 1.72 * POINTS, 3.2 * POINTS];
        for school in SCHOOLS {
            for (name, marks) in [(format!("cast_{school}"), ["hold", "hit"]), (format!("hold_{school}"), ["", ""])] {
                let c = clip(&name).unwrap();
                for t in marks.map(|m| c.mark(m).unwrap_or(c.length * 0.5)) {
                    let mut p = [0.; N];
                    c.over(&mut p, t, 1.);
                    let body = crate::gear::body(p, [0.; 2], false, true, 0.);
                    let arm = body.parts[RIGHT_ARM];
                    let palm = std::array::from_fn(|i| body.hands[0].t[i] + body.shift[i]);
                    assert!(palm != arm.t);
                    // Луч от камеры до ладони мимо головы вместе с шапкой.
                    let (mut near, mut far) = (0f32, 1f32);
                    for (i, (lo, hi)) in [(-4.5, 4.5), (-8.5, 0.), (-4.5, 4.5)].into_iter().enumerate() {
                        let d: f32 = palm[i] - eye[i];
                        let (a, b) = ((lo - eye[i]) / d, (hi - eye[i]) / d);
                        (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
                    }
                    assert!(near > far, "{name} {t}: ладонь {palm:?} за головой");
                }
            }
        }
    }

    /// Звук приходит в миг срыва: запасной жест начинается перед самым ударом, прочие движения — сначала.
    #[test]
    fn a_gesture_by_sound_skips_the_long_windup() {
        for school in SCHOOLS {
            let name = format!("cast_{school}");
            let left = clip(&name).unwrap().mark("hit").unwrap() - late(&name);
            assert!((0.05..0.25).contains(&left), "{name}: {left}");
        }
        assert_eq!((late("sword_1"), late("throw"), late("cast_break")), (0., 0., 0.));
    }

    #[test]
    fn the_same_moment_is_found_in_the_neighbouring_movement() {
        let (a, b) = (clip("cast_fire").unwrap(), clip("cast_earth").unwrap());
        for m in ["hold", "hit"] {
            assert!((same(a, b, a.mark(m).unwrap()) - b.mark(m).unwrap()).abs() < 1e-3);
        }
        assert_eq!(same(a, b, 0.), 0.);
        assert!((same(a, b, a.length) - b.length).abs() < 1e-3);
        assert_eq!(same(clip("hold_fire").unwrap(), b, 5.), b.mark("rest").unwrap());
    }
}
