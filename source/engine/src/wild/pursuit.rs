//! Зверь проверяет и расстояние до добычи, и пройденный путь от собственного
//! укрытия. Короткий обрыв прямой видимости ещё не прекращает погоню.
use super::*;

#[derive(Default)]
pub(super) struct Pursuit {
    lost_since: Option<u64>,
    defend_until: u64,
    separated: bool,
    pub returning: Option<u64>,
}

impl Pursuit {
    pub fn hit(&mut self, now: u64) {
        self.lost_since = None;
        self.defend_until = now + 60;
    }

    pub fn approached_again(&mut self, far: f64) -> bool {
        self.separated |= far > 5.;
        self.separated && far < 3.5
    }

    pub fn escape(&mut self, now: u64, far: f64, home: f64, den: &Den, seen: bool, shadow: bool) -> bool {
        let reach = den.notice.clamp(10., 19.);
        let range = reach * 1.65;
        let outside = home > den.radius + reach * 2.15;
        // Быстрый зверь способен держаться в двух шагах всю дорогу.
        // Вдали от норы он устаёт и от такой погони. Дадим ему ответить,
        // если сам герой продолжает драться на месте.
        let tired = home > den.radius + reach * 3. && now >= self.defend_until;
        let lost = far > range || (!seen && far > reach * 0.6) || (outside && far > 5.) || tired || shadow;
        if !lost {
            self.lost_since = None;
            return false;
        }
        let since = *self.lost_since.get_or_insert(now);
        let patience = if shadow {
            10
        } else if tired && far <= 5. {
            44
        } else if far > range + 8. || outside {
            22
        } else {
            42
        };
        now.saturating_sub(since) >= patience
    }

    pub fn recall(&mut self, host: &mut dyn ServerHost, mob: MobRef, now: u64) {
        self.lost_since = None;
        self.separated = false;
        self.returning = Some(now);
        mob.set_target(host, None);
        mob.stop(host);
        mob.set_no_ai(host, true);
        mob.set_navigation_ticks(host, true);
    }

    /// Возвращаемся пешком. Удар или второй подход вплотную возобновят
    /// схватку, случайный окрик другой стаи не развернёт погоню обратно.
    pub fn walk_back(&mut self, host: &mut dyn ServerHost, mob: MobRef, home: [f64; 3], now: u64, interrupted: bool) -> bool {
        let Some(start) = self.returning else { return false };
        let age = now.saturating_sub(start);
        let near = mob.living().entity().position(host).is_none_or(|at| distance(at, home) < 3.);
        if interrupted || near || age > 360 {
            self.returning = None;
            mob.stop(host);
            return false;
        }
        if age % 20 < 4 {
            mob.move_to(host, home, 0.95);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn breaking_sight_needs_time_and_touching_distance_remains_dangerous() {
        let den = Den {
            beast: "wolf".into(),
            at: Spot::Named("edge".into()),
            radius: 5.,
            count: 2,
            night: None,
            days: 1.,
            notice: 12.,
            startle: 1.,
            alarm: 6.,
            mood: String::new(),
            life: vec![],
            conds: vec![],
        };
        let mut p = Pursuit::default();
        assert!(!p.escape(1, 13., 11., &den, false, false));
        assert!(!p.escape(18, 12., 11., &den, true, false));
        assert!(!p.escape(100, 13., 11., &den, false, false));
        assert!(p.escape(145, 13., 11., &den, false, false));
        assert!(!p.escape(150, 2., 40., &den, true, false));
        assert!(!p.escape(154, 7., 40., &den, true, false));
        assert!(p.escape(180, 7., 40., &den, true, false));
        assert!(!p.escape(190, 4., 7., &den, true, false));
        assert!(!p.escape(192, 32., 7., &den, true, false));
        assert!(p.escape(220, 32., 7., &den, true, false));
        let mut chase = Pursuit::default();
        assert!(!chase.escape(1, 2., 43., &den, true, false));
        chase.hit(20);
        assert!(!chase.escape(74, 2., 44., &den, true, false));
        assert!(!chase.escape(84, 2., 46., &den, true, false));
        assert!(chase.escape(130, 2., 55., &den, true, false));
        assert!(!chase.approached_again(2.));
        assert!(!chase.approached_again(5.5));
        assert!(chase.approached_again(3.));
    }
}
