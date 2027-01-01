//! Смерть без экрана «Возродиться»: герой падает, темнеет, потом из темноты проступает место,
//! где он пришёл в себя. Возрождение игра запрашивает сама, когда сервер на миг включает
//! правило `immediate_respawn` (другого пути у мода в одиночной игре нет).
use crate::look::fade;
use mod_api::DrawContext;

pub const DARK: &str = "saga_ui:dark";
/// С этой секунды просим возрождение; чуть позже закрываем своё окно, иначе игра его не запросит.
const ASK: f32 = 2.7;
const AGAIN: f32 = 2.0;
const LET_GO: f32 = 2.9;
/// Возрождения всё нет: возвращаем обычный экран смерти.
const GIVE_UP: f32 = 10.0;
/// Чёрный после возрождения: место успевает дорисоваться.
const HOLD: f32 = 0.7;
const RISE: f32 = 2.8;

#[derive(Default)]
pub struct Fall {
    dead: bool,
    /// Секунды с начала падения и секунды после возрождения. На паузе стоят.
    time: f32,
    rest: f32,
    dark: f32,
    last: u64,
    /// Когда просить возрождение в следующий раз.
    ask: f32,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Fall {
    /// Зовётся и на такте, и на кадре: кадры дают плавность, такты идут и при скрытой панели.
    pub fn step(&mut self, dead: bool, paused: bool, now: u64) {
        let dt = if paused { 0.0 } else { now.saturating_sub(self.last).min(250) as f32 / 1000.0 };
        self.last = now;
        if dead {
            if !self.dead {
                *self = Fall { dead, last: now, ..Default::default() };
            }
            self.time += dt;
            self.dark = if self.waits() { smooth((self.time - 0.15) / 2.15) } else { 0.0 };
        } else if self.dark > 0.0 {
            // Возродился раньше, чем стемнело: проявляем с того же места.
            self.dead = false;
            self.rest += dt;
            self.dark = self.dark.min(1.0 - smooth((self.rest - HOLD) / RISE));
        } else {
            self.dead = false;
        }
    }

    fn waits(&self) -> bool {
        self.time < GIVE_UP
    }

    /// Обычный экран смерти показывать рано. Игра открывает его раньше нашего такта,
    /// поэтому время прошлой смерти в счёт не идёт.
    pub fn early(&self) -> bool {
        !self.dead || self.waits()
    }

    pub fn falling(&self) -> bool {
        self.dead && self.waits()
    }

    /// Пора просить возрождение. Запрос мог пропасть, поэтому повторяется.
    pub fn asks(&mut self) -> bool {
        let now = self.falling() && self.time >= self.ask.max(ASK);
        if now {
            self.ask = self.time + AGAIN;
        }
        now
    }

    pub fn lets_go(&self) -> bool {
        self.falling() && self.time >= LET_GO
    }

    /// Панель и чат не видны: при падении сразу, после — пока не посветлеет.
    pub fn hides(&self) -> bool {
        self.falling() || self.dark > 0.22
    }

    /// Место ещё грузится: чёрный держится.
    pub fn hold(&mut self) {
        self.rest = 0.0;
    }

    pub fn draw(&self, draw: &mut dyn DrawContext) {
        if self.dark <= 0.0 {
            return;
        }
        let [w, h] = draw.size();
        const BLACK: u32 = 0xFF00_0000;
        // Зрение гаснет от краёв к середине, в лечебнице сперва виден узкий просвет.
        // До переноса полностью скрыта вся сцена, в том числе при медленной загрузке.
        let edge = fade(BLACK, smooth(self.dark * 1.65));
        let center = fade(BLACK, smooth((self.dark - 0.35) / 0.65));
        let seam = (h * 0.54).floor();
        draw.fill_gradient([0., 0., w, seam], edge, center);
        draw.fill_gradient([0., seam, w, h - seam], center, edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: &mut Fall, dead: bool, paused: bool, from: &mut u64, ms: u64) {
        for _ in 0..ms / 50 {
            *from += 50;
            f.step(dead, paused, *from);
        }
    }

    #[test]
    fn falls_darkens_and_comes_round() {
        let (mut f, mut t) = (Fall::default(), 1000);
        run(&mut f, false, false, &mut t, 200);
        assert!(!f.hides());
        run(&mut f, true, false, &mut t, 700);
        assert!(f.falling() && f.hides() && f.dark > 0. && f.dark < 1. && !f.asks());
        let paused = f.dark;
        run(&mut f, true, true, &mut t, 60_000);
        assert_eq!(f.dark, paused, "на паузе время стоит");
        run(&mut f, true, false, &mut t, 2300);
        assert!(f.dark == 1.0 && f.lets_go() && f.asks() && !f.asks());
        for _ in 0..100 {
            run(&mut f, false, false, &mut t, 50);
            f.hold();
        }
        assert!(f.dark == 1.0, "пока место грузится, темно");
        run(&mut f, false, false, &mut t, 4000);
        assert!(f.dark == 0.0 && !f.hides());
    }

    #[test]
    fn gives_up_and_starts_anew() {
        let (mut f, mut t) = (Fall::default(), 1000);
        run(&mut f, true, false, &mut t, 11_000);
        assert!(!f.falling() && !f.waits() && f.dark == 0.0 && !f.hides());
        run(&mut f, false, false, &mut t, 100);
        run(&mut f, true, false, &mut t, 100);
        assert!(f.falling());
    }
}
