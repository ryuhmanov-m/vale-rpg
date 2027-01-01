//! Замахи дальнего боя. Цель фиксируем в начале, её положение — только при срыве.
use super::*;
use crate::people::{Shot, is_bow};

pub(crate) fn bow_attack(attack: &Attack) -> bool {
    matches!(&attack.kind, AttackKind::Throw { item, steps, .. } if item == "minecraft:arrow" && steps.is_empty())
}

pub(crate) struct Aim {
    by: EntityRef,
    target: EntityRef,
    player: PlayerRef,
    start: i64,
    hit: i64,
    kind: AttackKind,
    ally: bool,
    health: f32,
    resume: bool,
    bow: Option<String>,
}

impl Aim {
    pub(crate) fn is_by(&self, entity_id: u32) -> bool {
        self.by.id() == entity_id
    }
}

fn velocity(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    let t = (distance(from, to) / 0.82).max(1.).ceil();
    let mut v = std::array::from_fn(|i| (to[i] - from[i]) / t);
    v[1] += 0.025 * (t - 1.);
    v
}

impl Engine {
    pub(crate) fn cancel_aim(&self, e: EntityRef) {
        self.aims.lock().unwrap().retain(|a| a.by != e);
    }

    pub(crate) fn aiming(&self, e: EntityRef) -> bool {
        self.aims.lock().unwrap().iter().any(|a| a.by == e)
    }

    pub(crate) fn try_ranged(
        &self,
        host: &mut dyn ServerHost,
        p: PlayerRef,
        by: EntityRef,
        target: EntityRef,
        attacks: &[Attack],
        ally: bool,
    ) -> bool {
        if self.aiming(by) {
            return true;
        }
        if attacks.is_empty() || self.strikes.lock().unwrap().iter().any(|s| s.attacker == by) {
            return false;
        }
        let (Some(at), Some(to), Some(mob)) = (by.position(host), target.position(host), host.mob(by)) else { return false };
        if !ally && !self.is_resident(target) && !self.is_follower(target.id()) && target != p.entity() {
            return false;
        }
        let now = self.now();
        let d = distance(at, to);
        for (i, a) in attacks.iter().enumerate() {
            if d < a.range[0]
                || d > a.range[1]
                || self.cooldown.lock().unwrap().get(&(by.id(), i)).is_some_and(|t| *t > now)
                || !self.check(host, p, &a.conds)
                || !target.eye_position(host).is_some_and(|eye| crate::law::visible(host, by, eye))
            {
                continue;
            }
            let bow = if bow_attack(a) {
                let Some(item) = mob.living().hand_item(host, Hand::Main).map(|s| s.item().id(host)).filter(|id| is_bow(id)) else {
                    continue;
                };
                if Shot::clear(host, by, target).is_none() {
                    continue;
                }
                Some(item)
            } else {
                None
            };
            let Some(start) = by.level(host).and_then(|l| l.game_time(host)) else { return false };
            let hit = start + magic::ticks(a.windup) as i64;
            let [lo, hi] = a.every;
            self.cooldown.lock().unwrap().insert((by.id(), i), now + magic::ticks(lo + (hi - lo) * self.roll()));
            if let AttackKind::Cast { spell, .. } = &a.kind
                && let Some(sp) = self.lib().spells.get(spell)
            {
                self.hum(host, by, &sp.school);
            }
            mob.stop(host);
            let resume = mob.no_ai(host) == Some(false);
            if resume {
                mob.set_no_ai(host, true);
            }
            let health = mob.living().health(host).unwrap_or_default();
            self.aims.lock().unwrap().push(Aim { by, target, player: p, start, hit, kind: a.kind.clone(), ally, health, resume, bow });
            return true;
        }
        false
    }

    pub(crate) fn ranged(&self, host: &mut dyn ServerHost, shown: &mut Vec<([f64; 3], LevelRef, serde_json::Value)>) {
        let mut pending = std::mem::take(&mut *self.aims.lock().unwrap());
        let lib = self.lib();
        pending.retain(|a| {
            let e = a.by;
            let Some(mob) = host.mob(e) else { return false };
            let valid = e.is_alive(host) == Some(true)
                && a.target.is_alive(host) == Some(true)
                && a.target.level(host) == e.level(host)
                && !self.down(e)
                && !self.down(a.target)
                && mob.living().health(host).is_some_and(|h| h >= a.health)
                && (!a.ally || self.is_follower(e.id()))
                && a.player.entity().is_alive(host) == Some(true);
            if valid && let (Some(level), Some(eye), Some([lo, hi])) = (e.level(host), e.eye_position(host), a.target.bounding_box(host)) {
                if let (Some(bow), AttackKind::Throw { damage, .. }) = (&a.bow, &a.kind) {
                    let holding = mob.living().hand_item(host, Hand::Main).is_some_and(|s| s.item().id(host) == *bow);
                    let mut draw =
                        saga_protocol::SwingDto::melee(e.id(), a.target.id(), saga_protocol::SwingKind::Shoot, bow, a.start, a.hit);
                    if holding && level.game_time(host).is_some_and(|t| t < a.hit) {
                        draw.aim = Shot::track(host, e, a.target);
                        shown.push((eye, level, draw.to_value()));
                        return true;
                    }
                    // На натяжении цель могла скрыться или перед стрелком мог оказаться его товарищ.
                    if holding
                        && let Some(shot) = Shot::clear(host, e, a.target)
                        && let Some(arrow) = shot.loose(host, e, *damage as f32)
                    {
                        self.melee.lock().unwrap().track_arrow(arrow, a.target);
                        if !a.ally
                            && let Some(projectile) = host.entity(arrow).and_then(|e| host.projectile(e))
                        {
                            projectile.set_pickup(host, ArrowPickup::Allowed);
                        }
                        draw.aim = Some(shot.angles());
                        draw.released = Some(true);
                        shown.push((eye, level, draw.to_value()));
                    }
                    if a.resume {
                        mob.set_no_ai(host, false);
                    }
                    return false;
                }
                let to = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
                let d = distance(eye, to).max(0.01);
                let dir = std::array::from_fn(|i| (to[i] - eye[i]) / d);
                let yaw = (-dir[0]).atan2(dir[2]).to_degrees() as f32;
                e.set_rotation(host, yaw, (-dir[1]).asin().to_degrees() as f32);
                e.set_head_yaw(host, yaw);
                if level.game_time(host).is_some_and(|t| t < a.hit) {
                    let row = match &a.kind {
                        AttackKind::Cast { spell, .. } => lib.spells.get(spell).map(|sp| {
                            if self.now() % 4 == 0 {
                                self.gather(host, e, &sp.school);
                            }
                            saga_protocol::SwingDto::cast(e.id(), a.target.id(), &sp.school, a.start, a.hit, None).to_value()
                        }),
                        AttackKind::Throw { item, .. } => Some(
                            saga_protocol::SwingDto::melee(e.id(), a.target.id(), saga_protocol::SwingKind::Throw, item, a.start, a.hit)
                                .to_value(),
                        ),
                    };
                    if let Some(row) = row {
                        shown.push((eye, level, row));
                    }
                    return true;
                }
                let origin = if a.ally { Origin::Friend(e) } else { Origin::Enemy(e) };
                let mut ctx = Ctx {
                    target: Some(a.target),
                    pos: eye,
                    dir,
                    block: None,
                    palm: Some(magic::palm(dir)),
                    ..self.story_ctx(host, a.player)
                };
                match &a.kind {
                    AttackKind::Cast { spell, mastery } => {
                        if let Some(sp) = lib.spells.get(spell) {
                            ctx.mastery = *mastery;
                            ctx.magic = Some(Magic::new(spell, origin));
                            self.run(host, &ctx, &sp.steps);
                        }
                    }
                    AttackKind::Throw { item, damage, steps } => {
                        let mut on_entity = vec![Step::Damage { amount: Num(*damage, 0.), kind: "minecraft:thrown".into() }];
                        on_entity.extend(steps.iter().cloned());
                        let bolt = Arc::new(Bolt {
                            range: Num(d + 5., 0.),
                            speed: 16.,
                            particle: format!("minecraft:item{{item:\"{item}\"}}"),
                            in_water: true,
                            on_entity: Arc::new(on_entity),
                            on_block: Default::default(),
                            on_end: Default::default(),
                        });
                        ctx.magic = Some(Magic::new("", origin));
                        self.flying.lock().unwrap().push(Flying { ctx, bolt, left: d + 5., arc: Some(velocity(eye, to)), gone: 0. });
                    }
                }
            }
            if a.resume {
                mob.set_no_ai(host, false);
            }
            false
        });
        self.aims.lock().unwrap().extend(pending);
    }
}

#[test]
fn throw_crosses_the_target_after_an_arc() {
    let mut p = [0., 1.7, 0.];
    let to = [0., 0.9, 8.];
    let mut v = velocity(p, to);
    let ticks = (to[2] / v[2]).round() as usize;
    for i in 0..ticks {
        p = along(p, v, 1.);
        if i == ticks / 2 {
            assert!(p[1] > 1.7);
        }
        v[1] -= 0.05;
    }
    assert!(distance(p, to) < 1e-6);
}
