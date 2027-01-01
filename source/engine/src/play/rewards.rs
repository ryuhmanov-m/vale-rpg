//! Плата, награда и её отметка либо записаны вместе, либо останутся до следующей попытки.
use super::*;
use crate::{hero::clean, pack::Pack, state::Progress};
use saga_protocol::locale::tr;

/// Сколько тактов (~3.5 с) показывать пачку наград в `saga:view["rewards"]`.
pub const REWARD_SHOW_TICKS: u8 = 70;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RewardNotice {
    pub seq: u64,
    pub at: u64,
    pub left: u8,
    pub shown: bool,
    pub gold: f64,
    pub xp: f64,
    pub items: Vec<(String, u32)>,
}

impl RewardNotice {
    pub fn is_empty(&self) -> bool {
        self.gold <= 0.0 && self.xp <= 0.0 && self.items.is_empty()
    }

    pub fn add_item(&mut self, name: String, count: u32) {
        if count == 0 || name.is_empty() {
            return;
        }
        if let Some(existing) = self.items.iter_mut().find(|(n, _)| n == &name) {
            existing.1 = existing.1.saturating_add(count);
        } else {
            self.items.push((name, count));
        }
    }

    pub fn merge_from(&mut self, other: &Self) {
        if other.gold > 0.0 {
            self.gold += other.gold;
        }
        if other.xp > 0.0 {
            self.xp += other.xp;
        }
        for (name, count) in &other.items {
            self.add_item(name.clone(), *count);
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        let mut items = Vec::new();
        if self.gold > 0.0 {
            items.push(saga_protocol::RewardItemDto::new(
                saga_protocol::RewardKind::Gold,
                format!("+{} {}", clean(self.gold), tr("з.", "gold")),
            ));
        }
        if self.xp > 0.0 {
            items.push(saga_protocol::RewardItemDto::new(
                saga_protocol::RewardKind::Xp,
                format!("+{} {}", clean(self.xp), tr("опыта", "XP")),
            ));
        }
        for (name, count) in &self.items {
            let text = if *count > 1 { format!("+ {name} ×{count}") } else { format!("+ {name}") };
            items.push(saga_protocol::RewardItemDto::new(saga_protocol::RewardKind::Item, text));
        }
        saga_protocol::RewardsDto::new(self.seq, items).to_value()
    }

    pub fn tick_view(slot: &mut Option<Self>, visible: bool) -> Option<serde_json::Value> {
        if !visible {
            return None;
        }
        let r = slot.as_mut()?;
        r.shown = true;
        let out = r.to_json();
        r.left = r.left.saturating_sub(2);
        if r.left == 0 {
            *slot = None;
        }
        Some(out)
    }
}

enum After {
    World(Ctx, Step),
    Tell(Text),
    Tip(String),
    Level(u32, u32),
    Temper,
    Console(Later),
}

#[derive(Default)]
struct Plan {
    pack: Option<Pack>,
    after: Vec<After>,
    coin: bool,
    rewards: RewardNotice,
}

impl Engine {
    pub fn run(&self, host: &mut dyn ServerHost, ctx: &Ctx, steps: &[Step]) {
        self.batch(host, ctx, steps, None);
    }

    pub fn batch(&self, host: &mut dyn ServerHost, ctx: &Ctx, steps: &[Step], initial: Option<State>) -> bool {
        self.commit_steps(host, ctx, steps, initial, false, None)
    }

    pub(super) fn start_batch(&self, host: &mut dyn ServerHost, ctx: &Ctx, steps: &[Step], start: State, spawn: Option<[f64; 4]>) -> bool {
        self.commit_steps(host, ctx, steps, Some(start), true, spawn)
    }

    pub(super) fn push_rewards(&self, me: u128, now: u64, mut incoming: RewardNotice) {
        if incoming.is_empty() {
            return;
        }
        self.live(me, |l| {
            let merge = l.rewards.as_ref().is_some_and(|cur| cur.at == now || (l.window.is_some() && !cur.shown));
            if merge && let Some(cur) = &mut l.rewards {
                cur.merge_from(&incoming);
                cur.at = now;
                cur.left = REWARD_SHOW_TICKS;
            } else {
                l.reward_seq = l.reward_seq.saturating_add(1);
                incoming.seq = l.reward_seq;
                incoming.at = now;
                incoming.left = REWARD_SHOW_TICKS;
                incoming.shown = false;
                l.rewards = Some(incoming);
            }
        });
    }

    fn commit_steps(
        &self,
        host: &mut dyn ServerHost,
        ctx: &Ctx,
        steps: &[Step],
        initial: Option<State>,
        start: bool,
        spawn: Option<[f64; 4]>,
    ) -> bool {
        if initial.is_none() && steps.is_empty() && ctx.magic.is_none() {
            return true;
        }
        let player = ctx.player;
        let me = player.uuid();
        let Some(old) = state::restore(host, player) else { return false };
        let mut s = initial.unwrap_or_else(|| old.clone());
        let mut plan = Plan::default();
        if self.prepare(host, ctx, steps, &mut s, &mut plan).is_err() {
            return false;
        }
        let companion = (start || s.companion != old.companion).then(|| s.companion.clone());
        let moved = plan.pack.is_some();
        let changed = s != old;
        let sounds = crate::sound::rewards(&old, &s, start, plan.coin && !start);
        let has_coin_sound = sounds.contains(&"common:coin.purse");
        let waits = (start || s.wait != old.wait).then(|| s.wait.clone());
        if (changed || moved) && self.write_reward(host, player, plan.pack, changed.then_some(s), || Ok(())).is_err() {
            note(host, "не вышло сохранить действие истории, награда и отметка отменены");
            return false;
        }
        if let Some(id) = companion {
            self.live(me, |l| l.companion_id = id);
        }
        crate::sound::committed(self, host, player, sounds);
        if !start && !plan.rewards.is_empty() {
            if !has_coin_sound {
                crate::sound::reward_chime(host, player);
            }
            self.push_rewards(me, self.now(), plan.rewards);
        }
        if let Some(waits) = waits {
            self.schedule(host, me, &waits);
        }
        if start {
            if let Some([x, y, z, yaw]) = spawn {
                self.clear_held_light(host, player.uuid());
                player.entity().teleport_to(host, [x, y, z], Some([yaw as f32, 0.0]));
            }
            self.conform(host, player);
            self.heal_body(host, player);
            if self.plain() {
                self.command(host, ctx, "recipe take @s *");
            }
        } else if moved {
            self.tidy(host, player);
        }
        for action in plan.after {
            match action {
                After::World(at, step) => self.step(host, &at, &step),
                After::Tell(text) => {
                    let _ = player.tell(host, text);
                }
                After::Tip(line) => {
                    let _ = player.action_bar(host, colored(&line, "#e8c872"));
                }
                After::Level(level, up) => self.level_up(host, player, level, up),
                After::Temper => self.temper(host, player),
                After::Console(later) => self.later.lock().unwrap().push(later),
            }
        }
        self.impacts(host, ctx);
        true
    }

    fn prepare(&self, host: &mut dyn ServerHost, parent: &Ctx, steps: &[Step], s: &mut State, plan: &mut Plan) -> Result<(), ()> {
        if parent.depth > 24 {
            note(host, "слишком длинная цепочка действий, остановлена");
            return Err(());
        }
        let ctx = &Ctx { depth: parent.depth + 1, ..parent.clone() };
        let player = ctx.player;
        let lib = self.lib();
        for step in steps {
            if ctx.foreign()
                && !matches!(
                    step,
                    Step::Area { .. }
                        | Step::Myself(_)
                        | Step::Bolt(_)
                        | Step::Damage { .. }
                        | Step::Burn(_)
                        | Step::Unburn
                        | Step::Push { .. }
                        | Step::Effect { .. }
                        | Step::Particles { .. }
                        | Step::Sound { .. }
                        | Step::If { .. }
                        | Step::Random(_)
                )
            {
                continue;
            }
            match step {
                Step::Join(id) => s.companion = id.clone(),
                Step::Leave(id) => {
                    if s.companion == *id {
                        s.companion.clear();
                    }
                }
                Step::Set { flag, value } => {
                    s.flags.insert(flag.clone(), *value);
                }
                Step::Add { flag, value } => *s.flags.entry(flag.clone()).or_default() += value,
                Step::Learn(id) => {
                    let new = !s.spells.contains(id);
                    s.learn(id);
                    if let (true, Some(sp)) = (new, lib.spells.get(id)) {
                        let line = lib.text("learned").replace("{}", &sp.name);
                        let color = lib.schools.get(&sp.school).map_or("#ffffff", |s| &s.color);
                        plan.after.push(After::Tell(colored(&line, color)));
                    }
                }
                Step::Forget(id) => s.forget(id),
                Step::Gift(school) => {
                    s.gifts.insert(school.clone());
                }
                Step::Mastery { school, value } => {
                    s.mastery.insert(school.clone(), *value);
                }
                Step::Mana(n) => {
                    let delta = if *n > 0.0 && ctx.magic.is_none() && ctx.power > 1.0 { (*n * ctx.power).round() } else { *n };
                    s.mana = (s.mana + delta).clamp(0.0, mana_max(&lib, s, self.wound(host, player, s)));
                }
                Step::ManaBonus(n) => s.mana_bonus += n,
                Step::Give(item) | Step::Craft(item) | Step::Take(item) => {
                    if plan.pack.is_none() {
                        plan.pack = self.pack(host, player);
                    }
                    let pack = plan.pack.as_mut().ok_or(())?;
                    let (id, count) = split_count(item);
                    if matches!(step, Step::Give(_) | Step::Craft(_)) {
                        let qty = count.unwrap_or(1);
                        let make = matches!(step, Step::Craft(_)).then(|| self.workshop_finish(id)).flatten();
                        let c = self.goods(host, player, id, qty).ok_or(())?;
                        let c = crate::workmanship::finish(host, c, make).ok_or(())?;
                        if self.plain_for(host, player) {
                            pack.stow(c);
                        } else {
                            pack.give_in_slots(c)?;
                        }
                        let mut label = self.translate_item(host, crate::windows::bare_item(id));
                        if let Some(make) = make {
                            label.push_str(" · ");
                            label.push_str(saga_protocol::locale::finish(make.name));
                        }
                        plan.rewards.add_item(label, qty);
                    } else {
                        plan.coin |= id == "common:coin";
                        let taken = pack.take_matching(host, id, count.unwrap_or(u32::MAX));
                        if taken == 0 || count.is_some_and(|n| n != taken) {
                            return Err(());
                        }
                    }
                }
                Step::Goal(text) => {
                    s.tracked.clear();
                    s.goal = self.fill_from(host, ctx, text, Some(s));
                }
                Step::Note(text) => s.notes.push(self.fill_from(host, ctx, text, Some(s))),
                Step::Xp(n) => {
                    let (level, xp) = lib.rules.grow(s.level, (s.xp + n).max(0.0));
                    let up = level - s.level;
                    (s.level, s.xp) = (level, xp);
                    s.points += f64::from(up) * lib.rules.points_per_level;
                    if *n > 0.0 {
                        plan.rewards.xp += *n;
                    }
                    plan.after.push(After::Tip(lib.text("xp").replace("{}", &clean(*n))));
                    if up > 0 {
                        plan.after.push(After::Level(level, up));
                    }
                }
                Step::Gold(n) => {
                    s.gold = (s.gold + n).max(0.0);
                    if *n > 0.0 {
                        plan.rewards.gold += *n;
                        plan.coin = true;
                    }
                    let signed = format!("{}{}", if *n >= 0.0 { "+" } else { "" }, clean(*n));
                    plan.after.push(After::Tip(lib.text("gold").replace("{}", &signed)));
                }
                Step::Points(n) => s.points = (s.points + n).max(0.0),
                Step::Stat { stat: id, by } => {
                    let x = lib.stats.get(id).ok_or(())?;
                    let next = (stat(&lib, s, id) + by).clamp(0.0, x.max);
                    s.stats.insert(id.clone(), next);
                    plan.after.push(After::Tip(lib.text("stat_up").replacen("{}", &x.name, 1).replacen("{}", &clean(next), 1)));
                    plan.after.push(After::Temper);
                }
                Step::Hospital(id) => {
                    let h = lib.hospitals.get(id).ok_or(())?;
                    s.hospital = id.clone();
                    plan.after.push(After::Tell(colored(&lib.text("hospital").replace("{}", &h.name), "#e8c872")));
                }
                Step::Quest(id) => {
                    let q = lib.quests.get(id).ok_or(())?;
                    if !s.quests.contains_key(id) && !s.done.contains(id) {
                        if !crate::hero::keeps_focus(&lib, s) {
                            s.tracked = id.clone();
                        }
                        let clock = self.clock(host, player);
                        s.quests.insert(
                            id.clone(),
                            Progress {
                                step: 0,
                                kills: s.kills.clone(),
                                when: crate::hero::when_label(clock),
                                updated: clock.max(0.0).round() as u64,
                                result: String::new(),
                            },
                        );
                        // Нулевой счёт отличает только что принятое дело от старого сохранения.
                        if let Some(step) = q.steps.first() {
                            for cond in &step.conds {
                                if let Some(den) = cond.name.strip_prefix("den_kills:") {
                                    s.flags.entry(format!("~den_kills:{den}")).or_default();
                                }
                            }
                        }
                        plan.after.push(After::Tell(colored(&lib.text("quest_new").replace("{}", &q.title), "#e8c872")));
                    }
                }
                Step::Npc { id, .. } | Step::NpcGone(id) if lib.npcs.get(id).is_some_and(|n| n.at.is_some()) => {
                    let key = format!("~gone:{id}");
                    if matches!(step, Step::NpcGone(_)) {
                        s.flags.insert(key, 1.0);
                    } else {
                        s.flags.remove(&key);
                    }
                    plan.after.push(After::World(ctx.clone(), step.clone()));
                }
                Step::Pardon(id) => {
                    crate::law::clear(s, id);
                    plan.after.push(After::World(ctx.clone(), step.clone()));
                }
                Step::Cure => {
                    s.wounded_at = None;
                    plan.after.push(After::Temper);
                    plan.after.push(After::Tip(lib.text("cured").into()));
                }
                Step::HealFull => {
                    s.mana = mana_max(&lib, s, self.wound(host, player, s));
                    s.strain = 0.0;
                    plan.after.push(After::World(ctx.clone(), step.clone()));
                }
                Step::If { conds, yes, no } => {
                    let ok = conds.iter().all(|c| {
                        if let Some(pack) = &plan.pack {
                            if let Some(id) = c.name.strip_prefix("has:") {
                                return c.test(f64::from(pack.count(id)));
                            }
                            if let Some(id) = c.name.strip_prefix("wears:") {
                                return c.test(if pack.cells[36..40].iter().chain(&pack.cells[41..44]).flatten().any(|x| x.id == id) {
                                    1.0
                                } else {
                                    0.0
                                });
                            }
                        }
                        c.test(self.value(host, player, s, &c.name))
                    });
                    self.prepare(host, ctx, if ok { yes } else { no }, s, plan)?;
                }
                Step::Random(all) => {
                    if !all.is_empty() {
                        let pick = ((self.roll() * all.len() as f64) as usize).min(all.len() - 1);
                        self.prepare(host, ctx, &all[pick], s, plan)?;
                    }
                }
                Step::Wait { seconds, steps } => {
                    let ticks = ((*seconds * 20.0) as u64).max(1);
                    match self.defer(host, ctx, steps, ticks)? {
                        Some(job) => s.wait.push(job),
                        None => plan.after.push(After::Console(Later {
                            at: self.now().saturating_add(ticks),
                            player: player.uuid(),
                            ctx: Ctx { depth: 0, ..ctx.clone() },
                            steps: steps.clone(),
                        })),
                    }
                }
                Step::Area { range, angle, all, steps } => {
                    let r = range.at(ctx.mastery);
                    let [x, y, z] = ctx.pos;
                    let found = ctx
                        .player
                        .entity()
                        .level(host)
                        .and_then(|l| l.entities_in(host, [x - r, y - r, z - r], [x + r, y + r, z + r]))
                        .unwrap_or_default();
                    let near = (angle.to_radians() / 2.0).cos();
                    for e in found {
                        if (!*all && e == ctx.caster())
                            || host.living(e).is_none()
                            || e.is_alive(host) != Some(true)
                            || !self.valid_target(host, ctx, e)
                        {
                            continue;
                        }
                        let p = along(e.position(host).unwrap_or_default(), [0.0, 1.0, 0.0], e.eye_height(host).unwrap_or(1.0) / 2.0);
                        let d = distance(p, ctx.pos);
                        let to = [0, 1, 2].map(|i| if d > 0.01 { (p[i] - ctx.pos[i]) / d } else { ctx.dir[i] });
                        let facing: f64 = (0..3).map(|i| to[i] * ctx.dir[i]).sum();
                        if d <= r && (*angle >= 360.0 || facing >= near) {
                            self.touched(host, ctx, e);
                            let mut inner = Ctx { target: Some(e), dir: to, pos: p, palm: None, ..ctx.clone() };
                            if let Some(m) = &mut inner.magic {
                                m.projectile = false;
                            }
                            self.prepare(host, &inner, steps, s, plan)?;
                        }
                    }
                }
                Step::Myself(steps) => {
                    let e = ctx.caster();
                    let pos = e.position(host).unwrap_or(ctx.pos);
                    let own = Ctx {
                        target: Some(e),
                        pos,
                        dir: look(e.rotation(host).unwrap_or_default()),
                        block: Some(add(cell(pos), [0, -1, 0])),
                        normal: [0, 1, 0],
                        palm: None,
                        ..ctx.clone()
                    };
                    self.prepare(
                        host,
                        &Ctx { mastery: ctx.mastery, power: ctx.power, depth: ctx.depth, fleeting: ctx.fleeting, ..own },
                        steps,
                        s,
                        plan,
                    )?;
                }

                _ => plan.after.push(After::World(ctx.clone(), step.clone())),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx(player: PlayerRef) -> Ctx {
        Ctx {
            player,
            magic: None,
            target: Some(player.entity()),
            pos: [0.0; 3],
            palm: None,
            block: None,
            normal: [0; 3],
            dir: [0.0, 0.0, 1.0],
            mastery: 0.0,
            power: 1.0,
            depth: 0,
            fleeting: false,
        }
    }

    #[test]
    fn reward_labels_follow_the_language_without_changing_amounts_or_sequence() {
        let reward = RewardNotice { seq: 7, gold: 3., xp: 10., ..Default::default() };
        for (ru, gold, xp) in [(false, "+3 gold", "+10 XP"), (true, "+3 з.", "+10 опыта")] {
            saga_protocol::locale::set_russian(ru);
            let row = reward.to_json();
            assert_eq!(row["seq"], 7);
            assert_eq!(row["items"][0], json!({"kind":"gold", "text":gold}));
            assert_eq!(row["items"][1], json!({"kind":"xp", "text":xp}));
        }
    }

    #[test]
    fn rewards_batch_combines_gold_xp_item_and_expires_in_view() {
        let e = Engine::default();

        // В одном такте пришло золото + опыт + предмет — объединяются в одну пачку одного seq.
        let mut batch1 = RewardNotice { gold: 12.0, xp: 50.0, ..Default::default() };
        batch1.add_item("Рабочие штаны".into(), 1);
        e.push_rewards(1, 100, batch1);

        let mut extra_same_tick = RewardNotice { gold: 3.0, ..Default::default() };
        extra_same_tick.add_item("Хлеб".into(), 2);
        e.push_rewards(1, 100, extra_same_tick);

        // Пока открыто окно (разговор/сундук), плашка не тратит таймер показа.
        assert_eq!(e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, false)), None);
        assert_eq!(e.live(1, |l| l.rewards.as_ref().map(|r| r.left)), Some(REWARD_SHOW_TICKS));

        // Первый видимый кадр `saga:view["rewards"]`.
        let first = e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, true)).unwrap();
        assert_eq!(
            first,
            json!({
                "seq": 1,
                "items": [
                    {"kind": "gold", "text": "+15 з."},
                    {"kind": "xp", "text": "+50 опыта"},
                    {"kind": "item", "text": "+ Рабочие штаны"},
                    {"kind": "item", "text": "+ Хлеб ×2"}
                ]
            })
        );

        // За оставшиеся 34 кадра show (всего 35 * 2 = 70 тактов / 3.5 с) пачка истекает.
        for _ in 1..35 {
            assert!(e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, true)).is_some());
        }
        assert!(e.live(1, |l| l.rewards.is_none()));
        assert_eq!(e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, true)), None);

        // Новая награда позже — seq увеличивается, показывается свежая пачка.
        let batch2 = RewardNotice { gold: 8.0, ..Default::default() };
        e.push_rewards(1, 200, batch2);
        let second = e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, true)).unwrap();
        assert_eq!(second, json!({"seq": 2, "items": [{"kind": "gold", "text": "+8 з."}]}));
    }

    #[test]
    fn prepare_collects_positive_gold_and_xp_with_coin_sound_and_skips_spending() {
        let e = Engine::default();
        let lib = Library::read([("a:story/main".into(), br#"{"title":"T"}"#.as_slice())]);
        e.set_test_lib(lib);
        let mut host = mod_api::testing::FakeHost::new();
        host.join(1, 11);
        let server: &mut dyn ServerHost = &mut host;
        let player = server.player(1).unwrap();
        let ctx = test_ctx(player);

        // Трата золота не создаёт пачку наград и не звенит монетой.
        let mut spend_state = State { story: "a:main".into(), gold: 30.0, ..State::default() };
        let mut spend_plan = Plan::default();
        e.prepare(server, &ctx, &[Step::Gold(-10.0)], &mut spend_state, &mut spend_plan).unwrap();
        assert!(spend_plan.rewards.is_empty());
        assert!(!spend_plan.coin);

        // Получение золота и опыта формирует пачку и включает звон `common:coin.purse`.
        let old = State { story: "a:main".into(), gold: 10.0, ..State::default() };
        let mut s = old.clone();
        let mut plan = Plan::default();
        e.prepare(server, &ctx, &[Step::Xp(50.0), Step::Gold(12.0)], &mut s, &mut plan).unwrap();
        assert_eq!(plan.rewards.gold, 12.0);
        assert_eq!(plan.rewards.xp, 50.0);
        assert!(plan.coin);
        assert_eq!(crate::sound::rewards(&old, &s, false, plan.coin), ["common:coin.purse"]);
        // На старте новой игры звук монет не шумит.
        assert!(crate::sound::rewards(&old, &s, true, false).is_empty());

        e.push_rewards(1, 50, plan.rewards);
        let shown = e.live(1, |l| RewardNotice::tick_view(&mut l.rewards, true)).unwrap();
        assert_eq!(
            shown,
            json!({
                "seq": 1,
                "items": [
                    {"kind": "gold", "text": "+12 з."},
                    {"kind": "xp", "text": "+50 опыта"}
                ]
            })
        );
    }
}
