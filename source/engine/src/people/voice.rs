//! Сначала собираем все попадания такта. Раненый вскрикивает от боли, остальные — от испуга.
use super::*;

#[derive(Default)]
pub struct Calls {
    ready: [u64; 2],
    pending: Vec<(String, EntityRef, f64)>,
}

fn choose<T>(ready: &mut [u64; 2], now: u64, mut near: Vec<(T, f64)>) -> Vec<T> {
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    ready
        .iter_mut()
        .filter(|at| **at <= now)
        .zip(near)
        .map(|(at, (who, _))| {
            *at = now + 10;
            who
        })
        .collect()
}

impl Engine {
    pub(super) fn call_for_help(&self, id: &str, e: EntityRef, far: f64) {
        self.calls.lock().unwrap().pending.push((id.into(), e, far));
    }

    pub fn voices(&self, host: &mut dyn ServerHost, now: u64) {
        let pending = std::mem::take(&mut self.calls.lock().unwrap().pending);
        if pending.is_empty() {
            return;
        }
        let near = pending
            .into_iter()
            .filter_map(|(id, e, d)| {
                let can = self.person(&id, |m| {
                    m.entity == Some(e) && m.down == 0 && m.hurt_at != Some(now) && m.fright.is_some_and(|f| f.active(now))
                });
                (can && e.is_alive(host) == Some(true)).then_some((e, d))
            })
            .collect();
        let speakers = choose(&mut self.calls.lock().unwrap().ready, now, near);
        for e in speakers {
            crate::sound::world(host, e, "common:voice.fear", 0.8);
        }
    }

    pub(super) fn hurt_voice(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef) {
        let now = self.now();
        if self.person(id, |m| {
            m.hurt_at = Some(now);
            if now < m.hurt_ready {
                return false;
            }
            m.hurt_ready = now + 6;
            true
        }) {
            crate::sound::world(host, e, "common:voice.hurt", 1.0);
        }
    }

    pub(super) fn windup_voice(&self, host: &mut dyn ServerHost, id: &str, e: EntityRef) {
        let first = self.person(id, |m| {
            m.wind_bit = !m.wind_bit;
            m.wind_bit
        });
        let sound = if first { "common:windup.human.a" } else { "common:windup.human.b" };
        crate::sound::world(host, e, sound, 0.9);
    }
}

#[test]
fn at_most_two_nearest_witnesses_in_ten_ticks() {
    let mut ready = [0; 2];
    let all = || vec![(3, 9.), (2, 2.), (1, 1.)];
    assert_eq!(choose(&mut ready, 3, all()), [1, 2]);
    assert!(choose(&mut ready, 12, all()).is_empty());
    assert_eq!(choose(&mut ready, 13, vec![(3, 9.)]), [3]);
    assert_eq!(choose(&mut ready, 14, all()), [1]);
    assert_eq!(choose(&mut ready, 23, all()), [1]);
}
