//! Замах и удержание живут у колдующего, результат одного срыва — у всех его сгустков.
use super::*;
use saga_domain::magic as mdom;
use saga_protocol::locale::tr;

pub use saga_domain::magic::dash_velocity;
pub(crate) use saga_domain::magic::{CastGate, resolve_cast_gate};
pub(super) use saga_domain::magic::{drift, is_flash_spell, palm, ticks};

/// Зажатая кнопка повторяется раз в четыре такта, об отпускании клиент говорит сам.
/// Запас нужен на просадку такта.
const HELD: u64 = 14;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Origin {
    Hero,
    Scroll,
    Enemy(EntityRef),
    Friend(EntityRef),
}

#[derive(Default, Debug)]
struct Impact {
    blocks: BTreeMap<[i32; 3], String>,
    seen: BTreeSet<[i32; 3]>,
    bodies: BTreeMap<u32, (String, [f64; 3])>,
    touched: BTreeSet<u32>,
    damaged: BTreeSet<u32>,
    killed: bool,
    tempo_triggered: bool,
    applied: bool,
    credited: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Magic {
    spell: String,
    pub(super) origin: Origin,
    impact: Arc<Mutex<Impact>>,
    pub(super) projectile: bool,
    pub(super) deflected: Arc<std::sync::atomic::AtomicBool>,
}

impl Magic {
    pub(super) fn new(id: &str, origin: Origin) -> Self {
        Self { spell: id.into(), origin, impact: Default::default(), projectile: false, deflected: Default::default() }
    }

    pub(super) fn spell_id(&self) -> &str {
        &self.spell
    }
}

impl Ctx {
    pub(super) fn caster(&self) -> EntityRef {
        match self.magic.as_ref().map(|m| m.origin) {
            Some(Origin::Enemy(e) | Origin::Friend(e)) => e,
            _ => self.player.entity(),
        }
    }

    pub(super) fn foreign(&self) -> bool {
        self.caster() != self.player.entity()
    }

    pub(super) fn applied(&self) {
        if let Some(m) = &self.magic {
            m.impact.lock().unwrap().applied = true;
        }
    }
    pub(super) fn struck(&self, at: [i32; 3], id: String) {
        if let Some(m) = &self.magic {
            let mut imp = m.impact.lock().unwrap();
            if imp.seen.insert(at) {
                imp.blocks.insert(at, id);
            }
        }
    }
    pub(super) fn changed(&self, at: [i32; 3], id: String) {
        self.applied();
        self.struck(at, id);
    }

    pub(super) fn damaged_target(&self, entity_id: u32, killed: bool) {
        if let Some(m) = &self.magic {
            let mut imp = m.impact.lock().unwrap();
            imp.damaged.insert(entity_id);
            imp.killed |= killed;
        }
    }
}

#[derive(Clone)]
pub(super) struct Channel {
    spell: String,
    next: u64,
    end: u64,
    start: i64,
    hit: i64,
}

pub(super) fn scroll(steps: &[Step]) -> Option<(&str, f64)> {
    steps.iter().find_map(|s| if let Step::Cast { spell, mastery } = s { Some((spell.as_str(), *mastery)) } else { None })
}

pub(crate) fn fire_blade_charge_count(lib: &Library, s: &State) -> u8 {
    mdom::fire_blade_charge_count(crate::hero::intellect_above_base(lib, s))
}

pub(crate) fn build_quick_view(lib: &Library, s: &State, spell_id: &str, cost: f64, left: u64, rest: u64) -> Option<serde_json::Value> {
    if spell_id.is_empty() || !s.spells.iter().any(|known| known == spell_id) {
        return None;
    }
    let qsp = lib.spells.get(spell_id)?;
    let seconds = |t: u64| (t as f64 / 2.0).ceil() / 10.0;
    let color = lib.schools.get(&qsp.school).map_or("#ffffff", |x| &x.color);
    Some(json!({
        "id": spell_id,
        "name": qsp.name,
        "enough": s.mana >= cost,
        "rest": seconds(left),
        "rest_of": seconds(rest),
        "school": qsp.school,
        "color": color,
    }))
}

fn slow(host: &mut dyn ServerHost, e: EntityRef, move_factor: Option<f64>) {
    if let Some(l) = host.living(e)
        && let Ok(id) = Identifier::parse("saga:windup")
    {
        match move_factor {
            Some(factor) if factor < 0.9 => {
                e.set_sprinting(host, false);
                let delta = (factor - 1.0).clamp(-0.95, 0.0);
                let m = AttributeModifier::new(id, delta, AttributeOperation::AddMultipliedTotal);
                l.replace_attribute_modifier(host, "minecraft:movement_speed", m, ModifierLifetime::Transient);
            }
            Some(_) => {}
            None => {
                l.remove_attribute_modifier(host, "minecraft:movement_speed", &id);
            }
        }
    }
}

impl Engine {
    pub(super) fn valid_target(&self, host: &dyn ServerHost, ctx: &Ctx, e: EntityRef) -> bool {
        match ctx.magic.as_ref().map(|m| m.origin) {
            Some(Origin::Enemy(_)) => e == ctx.player.entity() || self.is_follower(e.id()) || self.is_resident(e),
            Some(Origin::Friend(_)) => {
                !self.is_resident(e) && !self.is_follower(e.id()) && host.living(e).and_then(|l| l.player(host)).is_none()
            }
            Some(_) => !self.is_follower(e.id()),
            None => true,
        }
    }

    pub(super) fn blocked(&self, host: &dyn ServerHost, e: EntityRef, dir: [f64; 3]) -> bool {
        host.living(e).and_then(|l| l.is_blocking(host)) == Some(true)
            && e.rotation(host).is_some_and(|r| {
                let forward = look(r);
                forward[0] * dir[0] + forward[2] * dir[2] < 0.
            })
    }

    pub(super) fn ward_for(&self, host: &dyn ServerHost, t: EntityRef, ctx: &Ctx) -> f64 {
        if ctx.magic.as_ref().is_none_or(|m| m.spell.is_empty()) {
            return 1.;
        }
        host.living(t)
            .and_then(|l| l.player(host))
            .and_then(|p| self.live(p.uuid(), |l| l.ward))
            .filter(|(until, _)| *until > self.now())
            .map_or(1., |(_, fraction)| fraction)
    }

    pub(super) fn touched(&self, host: &dyn ServerHost, ctx: &Ctx, e: EntityRef) {
        let Some(m) = &ctx.magic else { return };
        if ctx.foreign() || ctx.caster() == e {
            return;
        }
        let Some(pos) = e.position(host) else { return };
        let lib = self.lib();
        let beast = self
            .beasts
            .lock()
            .unwrap()
            .iter()
            .find(|b| b.entity == e)
            .map(|b| b.beast.clone())
            .or_else(|| e.kind(host).and_then(|k| lib.beast_of(&k.id(host)).map(|(id, _)| id.clone())))
            .unwrap_or_default();
        let mut imp = m.impact.lock().unwrap();
        if imp.touched.insert(e.id()) {
            imp.bodies.insert(e.id(), (beast, pos));
        }
    }

    /// После всех шагов, чтобы lit: уже видел зажжённые соседние свечи.
    pub(super) fn impacts(&self, host: &mut dyn ServerHost, ctx: &Ctx) {
        let Some(m) = &ctx.magic else { return };
        if ctx.foreign() {
            return;
        }
        let (blocks, bodies, credit, tempo) = {
            let mut imp = m.impact.lock().unwrap();
            let credit = imp.applied && !imp.credited && m.origin == Origin::Hero;
            imp.credited |= credit;
            let tempo = m.origin == Origin::Hero && !imp.tempo_triggered && (imp.killed || imp.damaged.len() >= 2);
            imp.tempo_triggered |= tempo;
            (std::mem::take(&mut imp.blocks), std::mem::take(&mut imp.bodies), credit, tempo)
        };
        let lib = self.lib();
        let Some(sp) = lib.spells.get(&m.spell) else { return };
        if credit && lib.rules.practice > 0. {
            state::change(host, ctx.player.uuid(), |s| {
                let now = s.mastery(&sp.school);
                s.mastery.insert(sp.school.clone(), lib.rules.practiced(now));
            });
        }
        if tempo {
            self.apply_tempo_flow(host, ctx.player);
        }
        let mut strike = |block: &str, beast: &str, pos: [f64; 3]| {
            self.happen(host, ctx.player, |on| {
                let On::Struck { spell, school, block: b, beast: kind, at, radius } = on else { return false };
                (spell.is_empty() || spell == &m.spell)
                    && (school.is_empty() || school == &sp.school)
                    && (b.is_empty() || !block.is_empty() && matches(std::slice::from_ref(b), block))
                    && (kind.is_empty() || kind == beast)
                    && at.as_ref().is_none_or(|a| {
                        lib.point(a).is_some_and(|p| if *radius == 0. { cell(p) == cell(pos) } else { distance(pos, p) <= *radius })
                    })
            })
        };
        for (at, b) in blocks {
            strike(&b, "", at.map(|x| x as f64 + 0.5));
        }
        for (id, (kind, pos)) in bodies {
            strike("", &kind, pos);
            self.wake_beast(id, ctx.player.entity().id());
            if self.is_townsman(id) {
                let mut hits = self.hits.lock().unwrap();
                let attacker = ctx.player.entity().id();
                if !hits.iter().any(|h| h.0 == id && h.1 == attacker) {
                    hits.push((id, attacker, false, 0.0));
                }
            }
        }
    }

    pub(super) fn begin_cast(&self, host: &mut dyn ServerHost, p: PlayerRef, id: &str, forced: Option<(f64, Option<String>)>) -> bool {
        let lib = self.lib();
        let Some(sp) = lib.spells.get(id) else { return false };
        let now = self.now();
        if p.is_spectator(host) != Some(false)
            || p.entity().is_alive(host) != Some(true)
            || self.live(p.uuid(), |l| l.chant.is_some() || l.channel.is_some() || forced.is_some() && l.ready_at > now)
        {
            return false;
        }
        let standing = sp.chant > 0. && forced.is_none();
        let seconds = if standing { sp.chant } else { sp.windup };
        let start = p.level(host).and_then(|l| l.game_time(host)).unwrap_or_default();
        let c = Chant {
            spell: id.into(),
            from: now,
            until: now + ticks(seconds),
            pos: p.entity().position(host).unwrap_or_default(),
            standing,
            forced,
            start,
        };
        if seconds <= 0. {
            return self.finish_cast(host, p, c);
        }
        if !standing {
            slow(host, p.entity(), Some(sp.move_factor));
            self.hum(host, p.entity(), &sp.school);
        }
        self.live(p.uuid(), |l| l.chant = Some(c));
        true
    }

    fn finish_cast(&self, host: &mut dyn ServerHost, p: PlayerRef, c: Chant) -> bool {
        let lib = self.lib();
        let Some(sp) = lib.spells.get(&c.spell) else { return false };
        if p.entity().is_alive(host) != Some(true) || p.is_spectator(host) != Some(false) {
            return false;
        }
        if let Some((mastery, event)) = c.forced {
            let mut ctx = self.story_ctx(host, p);
            ctx.magic = Some(Magic::new(&c.spell, Origin::Scroll));
            ctx.mastery = mastery;
            ctx.fleeting = self.plain();
            ctx.pos = along(p.entity().eye_position(host).unwrap_or(ctx.pos), ctx.dir, 0.5);
            ctx.palm = Some(palm(ctx.dir));
            let mut steps = Vec::new();
            let Some(mut s) = state::restore(host, p) else { return false };
            if let Some(event) = event {
                let Some(t) = lib.triggers.get(&event) else { return false };
                let On::Use(item) = &t.on else { return false };
                let mark = format!("~{event}");
                if t.once && s.flag(&mark) > 0. || !self.check(host, p, &t.conds) || self.count_item(host, p, item) == 0 {
                    return false;
                }
                if t.once {
                    s.flags.insert(mark, 1.);
                }
                let mut paid = false;
                for action in t.steps.iter() {
                    match action {
                        Step::Cast { .. } => steps.extend(sp.steps.iter().cloned()),
                        Step::Take(i) if split_count(i).0 == item => {
                            paid = true;
                            steps.push(Step::Take(format!("{item} {}", split_count(i).1.unwrap_or(1))));
                        }
                        _ => steps.push(action.clone()),
                    }
                }
                if !paid {
                    steps.insert(0, Step::Take(format!("{item} 1")));
                }
            } else {
                steps.extend(sp.steps.iter().cloned());
            }
            let pause = (lib.rules.pause * 20.) as u64;
            self.live(p.uuid(), |l| (l.ready_at, l.rest) = (self.now() + pause.max(1), pause));
            if !self.batch(host, &ctx, &steps, Some(s.clone())) {
                return false;
            }
            self.apply_spell_specials(host, p, &c.spell, sp, &s, ctx.pos);
            self.happen(host, p, |on| matches!(on,On::Cast(id) if id.is_empty()||id==&c.spell));
        } else {
            let hand = self.focus(host, p);
            if !self.check(host, p, &sp.conds) || !self.has_needs(host, p, sp) {
                return false;
            }
            self.release(host, p, &c.spell, &hand);
        }
        true
    }

    pub fn release_button(&self, p: PlayerRef) {
        self.live(p.uuid(), |l| {
            l.pressed_at = 0;
            if l.channel.take().is_some() {
                l.ready_at = self.now() + l.rest;
            }
        });
    }
    fn stop_cast(&self, p: PlayerRef) -> bool {
        self.live(p.uuid(), |l| {
            l.channel = None;
            l.chant.take().is_some_and(|c| !c.standing)
        })
    }

    pub fn break_cast(&self, host: &mut dyn ServerHost, p: PlayerRef) {
        if self.stop_cast(p) {
            slow(host, p.entity(), None);
        }
    }

    /// Поток темпа: убийство врага или попадание по >=2 целям сокращает паузу вдвое и возвращает 2.5 маны.
    pub(super) fn apply_tempo_flow(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let now = self.now();
        self.live(player.uuid(), |l| {
            l.ready_at = mdom::tempo_flow_ready_at(now, l.ready_at);
        });
        let max = self.mana_top(host, player);
        state::change(host, player.uuid(), |s| {
            s.mana = (s.mana + mdom::TEMPO_FLOW_MANA_REFUND).min(max);
        });
        #[cfg(not(test))]
        player.play_sound(host, "minecraft:block.amethyst_block.chime", SoundSource::Players, 0.35, 1.35);
    }

    /// Спецэффекты новых заклинаний: ветровой рывок (`dash`), чары на оружие (`enchant`), «Светоч» (`wisp`), вспышки света и импульсы камеры.
    pub(super) fn apply_spell_specials(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        id: &str,
        spell: &Spell,
        s: &State,
        cast_pos: [f64; 3],
    ) {
        let me = player.uuid();
        let now = self.now();
        let lib = self.lib();
        if spell.dash {
            let [fwd, strafe] =
                self.live(me, |l| l.dash_input.take().filter(|(t, _)| now.saturating_sub(*t) <= 40).map_or([0.0, 0.0], |(_, v)| v));
            let yaw = f64::from(player.entity().rotation(host).unwrap_or_default()[0]);
            let vel = dash_velocity(yaw, fwd, strafe);
            player.set_velocity(host, vel);
            player.entity().reset_fall_distance(host);
            self.live(me, |l| {
                l.entity_id = player.entity().id();
                l.no_fall_until = now + 35;
                l.wind_bow_until = now + 38;
            });
            if let Some(at) = player.entity().position(host) {
                let _ = host.commands().run_command(&format!(
                    "particle minecraft:gust {:.2} {:.2} {:.2} 0.35 0.25 0.35 0.04 4 force",
                    at[0],
                    at[1] + 0.6,
                    at[2]
                ));
            }
            self.send_camera_fx(host, player, saga_protocol::CameraFxKind::Dash, strafe, 1.0);
        }
        match spell.enchant.as_str() {
            "fire" => {
                let charges = fire_blade_charge_count(&lib, s);
                self.live(me, |l| l.fire_blade_charges = charges);
                let _ = player.action_bar(
                    host,
                    colored(&format!("{} ({charges} {})", spell.name, tr("ударов", if charges == 1 { "hit" } else { "hits" })), "#f08030"),
                );
            }
            "wind" => {
                self.live(me, |l| l.wind_edge_until = now + 360);
                self.temper(host, player);
                let _ = player.action_bar(host, colored(&format!("{} (18{})", spell.name, tr("с", "s")), "#98d8f0"));
            }
            _ => {}
        }
        if spell.wisp > 0.0 {
            let dur = ticks(spell.wisp);
            self.live(me, |l| l.wisp_until = now + dur);
            let _ = player.action_bar(host, colored(tr("Светоч зажжён", "Wisp lit"), "#f8e080"));
        }
        if let Some((lvl, dur)) = is_flash_spell(id, &spell.school)
            && let Some(level) = player.level(host)
        {
            self.flash_light(host, level, cast_pos, lvl, dur);
        }
        if !spell.dash {
            if id.contains("cinder_ring") || id.contains("repulse") || id.contains("circle") {
                self.send_camera_fx(host, player, saga_protocol::CameraFxKind::Ring, 0.0, 1.0);
            } else if spell.mana >= 8.0 || spell.windup >= 0.25 || id.contains("fireball") {
                let power = (spell.mana / 12.0).clamp(0.4, 1.2) as f32;
                self.send_camera_fx(host, player, saga_protocol::CameraFxKind::Cast, 0.0, power);
            }
        }
    }
    pub(super) fn start_hold(&self, host: &dyn ServerHost, p: PlayerRef, id: &str, sp: &Spell) {
        let Some(h) = &sp.hold else { return };
        let now = self.now();
        let hit = p.level(host).and_then(|l| l.game_time(host)).unwrap_or_default();
        if self.held_spell(host, p).as_deref() != Some(id) {
            return;
        }
        self.live(p.uuid(), |l| {
            if l.pressed_at > 0 && now - l.pressed_at <= HELD {
                l.channel = Some(Channel {
                    spell: id.into(),
                    start: hit - ticks(sp.windup) as i64,
                    hit,
                    next: now + ticks(h.every),
                    end: now + ticks(h.max),
                });
            }
        });
    }

    fn pulse(&self, host: &mut dyn ServerHost, p: PlayerRef, c: Channel, now: u64) -> bool {
        let lib = self.lib();
        let Some(sp) = lib.spells.get(&c.spell) else { return false };
        let Some(h) = &sp.hold else { return false };
        if now > c.end
            || self.live(p.uuid(), |l| now - l.pressed_at > HELD)
            || self.held_spell(host, p).as_deref() != Some(&c.spell)
            || p.entity().is_alive(host) != Some(true)
            || p.is_spectator(host) != Some(false)
        {
            return false;
        }
        if now < c.next {
            return true;
        }
        let Some(mut s) = state::restore(host, p) else { return false };
        if !s.spells.contains(&c.spell) {
            return false;
        }
        let focus = self.focus(host, p);
        let odds = self.odds(host, p, &lib, &s, sp, &focus);
        let mastery = s.mastery(&sp.school);
        let cost = if h.mana == 0. || p.is_creative(host) == Some(true) {
            0.
        } else {
            lib.rules.cost(h.mana, mastery, odds.difficulty, odds.factor)
        };
        if s.mana < cost || odds.chance <= 0. {
            return false;
        }
        s.mana -= cost;
        let mut ctx = self.story_ctx(host, p);
        ctx.pos = along(p.entity().eye_position(host).unwrap_or(ctx.pos), ctx.dir, 0.5);
        ctx.magic = Some(Magic::new(&c.spell, Origin::Hero));
        ctx.palm = Some(palm(ctx.dir));
        ctx.mastery = mastery;
        ctx.power = odds.power;
        ctx.fleeting = self.plain();
        if !self.batch(host, &ctx, &h.steps, Some(s)) {
            return false;
        }
        self.live(p.uuid(), |l| {
            if let Some(c) = &mut l.channel {
                c.next = now + ticks(h.every);
            }
        });
        now < c.end
    }

    pub(super) fn chanting(&self, host: &mut dyn ServerHost, p: PlayerRef, now: u64) {
        if let Some(c) = self.live(p.uuid(), |l| l.channel.clone())
            && !self.pulse(host, p, c, now)
        {
            self.live(p.uuid(), |l| {
                l.channel = None;
                l.ready_at = now + l.rest;
            });
        }
        let Some(c) = self.live(p.uuid(), |l| l.chant.clone()) else { return };
        let lib = self.lib();
        let here = p.entity().position(host).unwrap_or_default();
        if c.standing && distance(here, c.pos) > 0.6 || p.entity().is_alive(host) != Some(true) {
            self.break_cast(host, p);
            let _ = p.action_bar(host, colored(lib.text("chant_broken"), "#c0c0c0"));
        } else if now >= c.until {
            self.break_cast(host, p);
            self.finish_cast(host, p, c);
        } else if c.standing && now % 10 == 0 {
            let _ = p.action_bar(host, colored(lib.text("chant"), "#c0c0c0"));
            let ctx = self.story_ctx(host, p);
            self.command(host, &ctx, "particle minecraft:enchant ~ ~1 ~ 0.6 0.6 0.6 0.4 12 force");
        } else if !c.standing {
            let keep_sprint = lib.spells.get(&c.spell).is_some_and(|sp| sp.move_factor >= 0.9);
            if !keep_sprint {
                p.entity().set_sprinting(host, false);
            }
            if now % 4 == 0
                && let Some(sp) = lib.spells.get(&c.spell)
            {
                self.gather(host, p.entity(), &sp.school);
            }
        }
    }

    /// Звук замаха.
    pub(crate) fn hum(&self, host: &mut dyn ServerHost, e: EntityRef, school: &str) {
        if let Some(s) = self.lib().schools.get(school).filter(|s| !s.hum.is_empty()) {
            e.run_command_silent(host, &format!("playsound {} player @a ~ ~ ~ 0.7 1", s.hum), OP);
        }
    }

    pub(crate) fn gather(&self, host: &mut dyn ServerHost, e: EntityRef, school: &str) {
        let lib = self.lib();
        let Some(s) = lib.schools.get(school).filter(|s| !s.gather.is_empty()) else { return };
        e.run_command_silent(
            host,
            &format!(
                "execute at @s anchored eyes positioned ^-0.35 ^-0.4 ^0.75 run particle {} ~ ~ ~ 0.08 0.08 0.08 0.01 3 force",
                s.gather
            ),
            OP,
        );
    }

    pub(crate) fn hero_swings(&self, host: &dyn ServerHost, players: &[PlayerRef]) -> Vec<([f64; 3], LevelRef, serde_json::Value)> {
        let lib = self.lib();
        players
            .iter()
            .filter_map(|p| {
                let (id, start, hit, held) = self.live(p.uuid(), |l| {
                    if let Some(c) = &l.chant {
                        Some((c.spell.clone(), c.start, c.start + (c.until - c.from) as i64, false))
                    } else {
                        l.channel.as_ref().map(|c| (c.spell.clone(), c.start, c.hit, true))
                    }
                })?;
                let school = &lib.spells.get(&id)?.school;
                let dto = saga_protocol::SwingDto::cast(p.entity().id(), 0, school, start, hit, Some(held));
                Some((p.entity().position(host)?, p.level(host)?, dto.to_value()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    fn context(player: PlayerRef) -> Ctx {
        Ctx {
            player,
            target: Some(player.entity()),
            dir: [0., 0., 1.],
            pos: [0.; 3],
            magic: None,
            palm: None,
            block: None,
            normal: [0; 3],
            mastery: 0.,
            power: 1.,
            depth: 0,
            fleeting: false,
        }
    }
    fn library() -> Library {
        let files = [
            ("s:school/fire", r#"{"name":"F"}"#),
            ("s:spell/one", r#"{"name":"S","mana":4,"difficulty":0,"school":"fire","windup":1}"#),
            ("s:story/main", r#"{"title":"T","rules":{"practice":0.05,"learn_rate":0}}"#),
        ];
        Library::read(files.iter().map(|(n, s)| (n.to_string(), s.as_bytes())))
    }

    #[test]
    fn the_trail_leaves_the_right_palm_and_joins_the_ray() {
        // Взгляд на юг (+z): справа запад (−x).
        let p = palm([0., 0., 1.]);
        assert!(p[0] < -0.4 && p[1] < 0. && p[2] > 0.);
        let at = [0., 1.6, 5.];
        assert_eq!(drift(at, Some(p), 5.), at);
        assert_eq!(drift(at, None, 0.), at);
        assert!(palm([0., -1., 0.]).iter().all(|x| x.is_finite()));
    }

    #[test]
    fn one_effective_release_per_school_even_with_several_hits() {
        let e = Engine::default();
        *e.lib.write().unwrap() = Arc::new(library());
        let mut host = FakeHost::new();
        host.join(5, 15);
        let host: &mut dyn ServerHost = &mut host;
        let p = host.player(5).unwrap();
        let mut ctx = context(p);
        ctx.magic = Some(Magic::new("s:one", Origin::Hero));
        ctx.struck([1; 3], "minecraft:stone".into());
        e.impacts(host, &ctx);
        assert_eq!(state::load(host, 5).mastery("fire"), 0.);
        for n in [2, 2, 3, 2] {
            ctx.clone().changed([n; 3], "minecraft:candle".into());
            e.impacts(host, &ctx);
        }
        let s = state::load(host, 5);
        assert_eq!(s.mastery("fire"), 0.05);
        assert_eq!(ctx.magic.as_ref().unwrap().impact.lock().unwrap().seen.len(), 3);
        ctx.magic = Some(Magic::new("s:one", Origin::Scroll));
        ctx.applied();
        e.impacts(host, &ctx);
        assert_eq!(state::load(host, 5).mastery("fire"), 0.05);
    }

    #[test]
    fn release_is_not_interruption_and_neither_spends_a_scroll() {
        let e = Engine::default();
        let mut host = FakeHost::new();
        host.join(5, 15);
        let host: &mut dyn ServerHost = &mut host;
        let p = host.player(5).unwrap();
        e.live(5, |l| {
            l.chant = Some(Chant {
                spell: "s:one".into(),
                forced: Some((1., Some("s:paper".into()))),
                start: 0,
                from: 0,
                until: 20,
                standing: false,
                pos: [0.; 3],
            })
        });
        e.release_button(p);
        assert!(e.live(5, |l| l.chant.is_some()));
        assert!(e.stop_cast(p));
        assert!(e.live(5, |l| l.chant.is_none()));
        assert!(e.flying.lock().unwrap().is_empty());
        assert_eq!(state::load(host, 5), State::default());
    }

    #[test]
    fn origin_follows_the_caster_and_enemy_magic_cannot_run_story_commands() {
        let engine = Engine::default();
        let mut h = FakeHost::new();
        h.join(1, 11);
        h.join(2, 12);
        h.join(3, 13);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        let caster = host.player(2).unwrap().entity();
        let other = host.player(3).unwrap().entity();
        let mut ctx = context(p);
        ctx.magic = Some(Magic::new("s:one", Origin::Enemy(caster)));
        assert_eq!(ctx.caster(), caster);
        assert!(!engine.valid_target(host, &ctx, other));
        assert!(engine.valid_target(host, &ctx, p.entity()));
        let steps = Library::default()
            .steps(r#"[{"gold":2},{"light":3},{"run":"say test"},{"if":"!x","do":{"give":"minecraft:stone 1"}}]"#)
            .unwrap();
        assert!(engine.batch(host, &ctx, &steps, None));
        assert_eq!(state::load(host, 1), State::default());
    }

    #[test]
    fn companion_changes_are_exclusive_and_conditions_see_the_same_batch() {
        let engine = Engine::default();
        let mut h = FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        let ctx = context(p);
        let lib = Library::read([
            ("s:story/main".into(), br#"{"title":"T"}"#.as_slice()),
            ("s:npc/a".into(), br#"{"name":"A"}"#.as_slice()),
            ("s:beast/b".into(), br#"{"entity":"minecraft:wolf"}"#.as_slice()),
        ]);
        let steps =
            lib.steps(r#"[{"join":"a"},{"join":"beast:b"},{"leave":"a"},{"if":["with:beast:b","!with:a"],"do":{"set":"dog"}}]"#).unwrap();
        engine.run(host, &ctx, &steps);
        let saved = state::load(host, 1);
        assert_eq!(saved.companion, "beast:s:b");
        assert_eq!(saved.flag("dog"), 1.);
        engine.run(host, &ctx, &lib.steps(r#"{"leave":"beast:b"}"#).unwrap());
        assert_eq!(state::load(host, 1).companion, "");
    }

    #[test]
    fn dash_vector_handles_forward_back_strafe_and_default() {
        let eps = 1e-6;
        // yaw = 0 -> взгляд на юг (+Z), вправо (+strafe, D) -> -X (запад), влево (-strafe, A) -> +X (восток).
        let fwd = dash_velocity(0.0, 1.0, 0.0);
        assert!(fwd[0].abs() < eps && (fwd[1] - 0.24).abs() < eps && (fwd[2] - 1.15).abs() < eps);

        let idle = dash_velocity(0.0, 0.0, 0.0);
        assert_eq!(idle, fwd);

        let back = dash_velocity(0.0, -1.0, 0.0);
        assert!(back[0].abs() < eps && (back[2] + 1.15).abs() < eps);

        let right = dash_velocity(0.0, 0.0, 1.0);
        assert!((right[0] + 1.15).abs() < eps && right[2].abs() < eps);

        let left = dash_velocity(0.0, 0.0, -1.0);
        assert!((left[0] - 1.15).abs() < eps && left[2].abs() < eps);

        let diag = dash_velocity(0.0, 1.0, 1.0);
        assert!((diag[0].hypot(diag[2]) - 1.15).abs() < eps);

        // yaw = 90 -> взгляд на запад (-X), назад -> +X, вправо (+strafe, D) -> -Z (север), влево (-strafe, A) -> +Z (юг).
        let w_fwd = dash_velocity(90.0, 1.0, 0.0);
        assert!((w_fwd[0] + 1.15).abs() < eps && w_fwd[2].abs() < eps);
        let w_back = dash_velocity(90.0, -1.0, 0.0);
        assert!((w_back[0] - 1.15).abs() < eps && w_back[2].abs() < eps);
        let w_right = dash_velocity(90.0, 0.0, 1.0);
        assert!(w_right[0].abs() < eps && (w_right[2] + 1.15).abs() < eps);
        let w_left = dash_velocity(90.0, 0.0, -1.0);
        assert!(w_left[0].abs() < eps && (w_left[2] - 1.15).abs() < eps);
    }

    #[test]
    fn instant_cancel_and_own_cooldown_and_tempo_flow() {
        let files = [
            ("common:school/fire", r##"{"name":"Огонь","color":"#ff6020"}"##),
            ("common:school/air", r##"{"name":"Воздух","color":"#90d8f0"}"##),
            ("common:spell/slow_fire", r#"{"name":"Шар","school":"fire","mana":10,"difficulty":0,"windup":1.0,"move_factor":0.45}"#),
            (
                "common:spell/dash",
                r#"{"name":"Порывок","school":"air","mana":6,"difficulty":0,"windup":0.0,"move_factor":1.0,"instant_cancel":true,"own_cooldown":2.5,"dash":true}"#,
            ),
            ("common:story/main", r#"{"title":"T","rules":{"pause":2.0,"mana_max":30}}"#),
        ];
        let lib = Library::read(files.iter().map(|(n, s)| (n.to_string(), s.as_bytes())));
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        let slow_sp = &lib.spells["common:slow_fire"];
        let dash_sp = &lib.spells["common:dash"];
        assert_eq!(slow_sp.move_factor, 0.45);
        assert!(!slow_sp.instant_cancel);
        assert_eq!(dash_sp.move_factor, 1.0);
        assert!(dash_sp.instant_cancel);
        assert_eq!(dash_sp.own_cooldown, 2.5);
        assert!(dash_sp.dash);

        // Во время общей паузы (ready_at = 50 > now = 10) И активного замаха `slow_fire`:
        // обычное заклинание заблокировано, а `dash` (instant_cancel + own_cooldown) разрешён с отменой старого замаха!
        let mut own_cd = HashMap::new();
        assert_eq!(resolve_cast_gate(slow_sp, "common:slow_fire", 10, 50, &own_cd, None, false), CastGate::Blocked);
        assert_eq!(resolve_cast_gate(dash_sp, "common:dash", 10, 50, &own_cd, Some("common:slow_fire"), false), CastGate::CancelAndCast);
        // Само себя `dash` не отменяет.
        assert_eq!(resolve_cast_gate(dash_sp, "common:dash", 10, 50, &own_cd, Some("common:dash"), false), CastGate::Blocked);
        // После запуска `own_cooldown` (2.5с = 50 тиков) повторный каст `dash` заблокирован до истечения личного таймера.
        own_cd.insert("common:dash".into(), (60, 50));
        assert_eq!(resolve_cast_gate(dash_sp, "common:dash", 30, 0, &own_cd, None, false), CastGate::Blocked);
        assert_eq!(resolve_cast_gate(dash_sp, "common:dash", 60, 99, &own_cd, None, false), CastGate::Allowed);

        // Прерывание старого замаха не тратит ману.
        let e = Engine::default();
        e.set_test_lib(lib);
        let mut h = FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        state::change(host, 1, |s| {
            s.story = "common:main".into();
            s.mana = 20.0;
        });
        e.live(1, |l| {
            l.chant =
                Some(Chant { spell: "common:slow_fire".into(), forced: None, standing: false, start: 0, from: 0, until: 20, pos: [0.; 3] });
            l.ready_at = e.now() + 40;
        });
        assert!(e.stop_cast(p));
        assert!(e.live(1, |l| l.chant.is_none()));
        assert_eq!(state::load(host, 1).mana, 20.0);

        // Поток темпа: 1 цель без убийства не срабатывает; >=2 цели сокращают паузу вдвое и возвращают +2.5 маны (до max_mana).
        let now = e.now();
        let mut ctx = context(p);
        ctx.magic = Some(Magic::new("common:slow_fire", Origin::Hero));
        ctx.damaged_target(101, false);
        e.impacts(host, &ctx);
        assert_eq!(e.live(1, |l| l.ready_at), now + 40);
        assert_eq!(state::load(host, 1).mana, 20.0);

        ctx.damaged_target(102, false);
        e.impacts(host, &ctx);
        assert_eq!(e.live(1, |l| l.ready_at), now + 20);
        assert!((state::load(host, 1).mana - 22.5).abs() < 1e-6);

        // Повторный вызов impacts того же каста не даёт вторую награду.
        ctx.damaged_target(103, true);
        e.impacts(host, &ctx);
        assert!((state::load(host, 1).mana - 22.5).abs() < 1e-6);

        // Убийство 1 цели тоже запускает Поток темпа, не превышая max_mana (30).
        state::change(host, 1, |s| s.mana = 29.0);
        e.live(1, |l| l.ready_at = now + 20);
        let mut ctx2 = context(p);
        ctx2.magic = Some(Magic::new("common:slow_fire", Origin::Hero));
        ctx2.damaged_target(201, true);
        e.impacts(host, &ctx2);
        assert_eq!(e.live(1, |l| l.ready_at), now + 10);
        assert_eq!(state::load(host, 1).mana, 30.0);
    }

    #[test]
    fn fire_blade_wind_edge_wisp_and_camera_fx() {
        let files = [
            ("common:school/fire", r##"{"name":"Огонь","color":"#ff6020"}"##),
            ("common:school/air", r##"{"name":"Воздух","color":"#90d8f0"}"##),
            ("common:school/light", r##"{"name":"Свет","color":"#f8e080"}"##),
            ("common:stat/intellect", r#"{"name":"Разум","start":5,"max":100}"#),
            ("common:spell/blade_heat", r#"{"name":"Жар клинка","school":"fire","mana":12,"difficulty":0,"enchant":"fire"}"#),
            ("common:spell/wind_edge", r#"{"name":"Остриё ветра","school":"air","mana":14,"difficulty":0,"enchant":"wind"}"#),
            ("common:spell/wisp_light", r#"{"name":"Светоч","school":"light","mana":8,"difficulty":0,"wisp":90}"#),
            ("common:spell/dash", r#"{"name":"Порывок","school":"air","mana":6,"difficulty":0,"dash":true}"#),
            ("common:spell/cinder_ring", r#"{"name":"Кольцо углей","school":"fire","mana":10,"difficulty":0}"#),
            ("common:story/main", r#"{"title":"T"}"#),
        ];
        let lib = Library::read(files.iter().map(|(n, s)| (n.to_string(), s.as_bytes())));
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        assert_eq!(lib.spells["common:blade_heat"].enchant, "fire");
        assert_eq!(lib.spells["common:wind_edge"].enchant, "wind");
        assert_eq!(lib.spells["common:wisp_light"].wisp, 90.0);
        assert_eq!(is_flash_spell("common:cinder_ring", "fire"), Some((15, 8)));
        assert_eq!(is_flash_spell("common:blade_heat", "fire"), Some((13, 6)));
        assert_eq!(is_flash_spell("common:heal", "light"), Some((12, 6)));

        // Жар клинка: база 6 + 1 за каждые 10 Разума сверх 5.
        let mut s = State { story: "common:main".into(), ..Default::default() };
        assert_eq!(fire_blade_charge_count(&lib, &s), 6);
        s.stats.insert("intellect".into(), 25.0);
        assert_eq!(fire_blade_charge_count(&lib, &s), 8);

        // Временные окна wisp (90с = 1800 тиков), wind_edge (18с = 360 тиков), no_fall (35 тиков), CAMERA_FX.
        let e = Engine::default();
        e.set_test_lib(lib);
        let mut h = FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        let now = e.now();
        e.live(1, |l| {
            l.entity_id = 11;
            l.no_fall_until = now + 35;
            l.wind_edge_until = now + 360;
            l.wisp_until = now + ticks(90.0);
        });
        assert!(e.has_no_fall(11));
        assert_eq!(e.live(1, |l| l.wisp_until), now + 1800);
        assert_eq!(e.live(1, |l| l.wind_edge_until), now + 360);

        e.send_camera_fx(host, p, saga_protocol::CameraFxKind::Dash, -1.0, 1.0);
        let fx1 = state::CAMERA_FX.get_existing(host, 1).unwrap().unwrap();
        assert_eq!(fx1["seq"], 1);
        assert_eq!(fx1["kind"], "dash");
        assert_eq!(fx1["strafe"], -1.0);
        assert_eq!(fx1["power"], 1.0);

        e.send_camera_fx(host, p, saga_protocol::CameraFxKind::Ring, 0.0, 1.0);
        let fx2 = state::CAMERA_FX.get_existing(host, 1).unwrap().unwrap();
        assert_eq!(fx2["seq"], 2);
        assert_eq!(fx2["kind"], "ring");
    }

    #[test]
    fn quick_spell_auto_assign_toggle_and_view_contract() {
        let files = [
            ("common:school/air", r##"{"name":"Воздух","color":"#90d8f0"}"##),
            ("common:school/fire", r##"{"name":"Огонь","color":"#ff6020"}"##),
            ("common:spell/dash", r#"{"name":"Порывок","school":"air","mana":6,"difficulty":0,"own_cooldown":2.5,"dash":true}"#),
            ("common:spell/ember", r#"{"name":"Искра","school":"fire","mana":4,"difficulty":0}"#),
            (
                "common:spell/flame",
                r#"{"name":"Пламя","school":"fire","mana":5,"difficulty":0,"hold":{"every":0.2,"mana":1,"max":4,"do":[{"particles":"minecraft:flame"}]}}"#,
            ),
            ("common:story/main", r#"{"title":"T"}"#),
        ];
        let lib = Library::read(files.iter().map(|(n, s)| (n.to_string(), s.as_bytes())));
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);

        let e = Engine::default();
        e.set_test_lib(lib.clone());
        let mut h = FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();

        // Автоустановка quick_spell при выучивании common:dash и сохранение в JSON.
        state::change(host, 1, |s| {
            s.story = "common:main".into();
            s.mana = 20.0;
            s.learn("common:ember");
            s.learn("common:flame");
            assert!(s.quick_spell.is_empty());
            s.learn("common:dash");
            assert_eq!(s.quick_spell, "common:dash");
        });
        let saved = state::load(host, 1);
        assert_eq!(State::from_json(&saved.to_json()).quick_spell, "common:dash");

        // Контракт saga:view["quick"].
        let qv = build_quick_view(&lib, &saved, &saved.quick_spell, 6.0, 25, 50).unwrap();
        assert_eq!(qv["id"], "common:dash");
        assert_eq!(qv["name"], "Порывок");
        assert_eq!(qv["enough"], true);
        assert_eq!(qv["school"], "air");
        assert_eq!(qv["color"], "#90d8f0");
        assert_eq!(qv["rest"], 1.3);
        assert_eq!(qv["rest_of"], 2.5);

        // В окне "hero" есть и верхнее поле "quick", и флаги "quick" / "can_quick" у каждого заклинания.
        let win = e.build_hero_window(host, p, &lib, lib.story.as_ref().unwrap(), &saved, "", 1, json!([]), json!([]), json!([]));
        assert_eq!(win["quick"], "common:dash");
        let spells = win["spells"].as_array().unwrap();
        let dash_row = spells.iter().find(|r| r["id"] == "common:dash").unwrap();
        let ember_row = spells.iter().find(|r| r["id"] == "common:ember").unwrap();
        let flame_row = spells.iter().find(|r| r["id"] == "common:flame").unwrap();
        assert_eq!(dash_row["quick"], true);
        assert_eq!(dash_row["can_quick"], true);
        assert_eq!(ember_row["quick"], false);
        assert_eq!(ember_row["can_quick"], true);
        assert_eq!(flame_row["quick"], false);
        assert_eq!(flame_row["can_quick"], false);

        // Hold-заклинание ("Пламя") нельзя привязать к клавише R.
        assert!(!e.toggle_quick_spell(host, p, "common:flame", false));
        assert_eq!(state::load(host, 1).quick_spell, "common:dash");

        // Переключение quick_spell: повторно то же снимает, другое — привязывает, off: true — снимает.
        assert!(e.toggle_quick_spell(host, p, "common:dash", false));
        assert_eq!(state::load(host, 1).quick_spell, "");
        assert!(!e.toggle_quick_spell(host, p, "common:flame", false));
        assert_eq!(state::load(host, 1).quick_spell, "");
        assert!(e.toggle_quick_spell(host, p, "common:ember", false));
        assert_eq!(state::load(host, 1).quick_spell, "common:ember");
        assert!(e.toggle_quick_spell(host, p, "common:ember", true));
        assert_eq!(state::load(host, 1).quick_spell, "");
    }
}
