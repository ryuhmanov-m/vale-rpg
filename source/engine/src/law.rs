//! Порядок в поселении. Расчёты виры, отсрочки, розыска и слухов живут в `saga_domain::law`,
//! а этот модуль служит тонким ACL-слоем поверх `ServerHost`.
pub mod entry;
use crate::data::{Area, Library, Npc};
use crate::play::{Engine, colored, distance};
use crate::state::{self, State};
use crate::windows::Window;
use mod_api::serde_json::json;
use mod_api::*;
pub use saga_domain::law::Offence;
use saga_domain::law::{JurisdictionRecord, PursuitStage};
use saga_ids::{AreaId, Gold, NpcId, WorldClock};
use saga_protocol::locale::tr;
use std::collections::BTreeMap;

/// За связку ударов свидетель кричит один раз. После короткой передышки
/// сообщаем итог, если вира успела вырасти. Сам долг записывается сразу.
#[derive(Default)]
pub struct Notices {
    said: BTreeMap<String, Vec<String>>,
    last_line: String,
    series: BTreeMap<String, (u64, bool)>,
    last_cry: Option<(String, u64)>,
}

impl Notices {
    fn choose(&mut self, group: String, groups: &[&[String]], roll: f64) -> Option<String> {
        let used = self.said.entry(group).or_default();
        if groups.iter().flat_map(|g| g.iter()).all(|v| used.contains(v)) {
            used.clear();
        }
        for allow_repeat in [false, true] {
            for group in groups {
                let choices: Vec<_> = group.iter().filter(|v| !used.contains(v) && (allow_repeat || **v != self.last_line)).collect();
                if choices.is_empty() {
                    continue;
                }
                let line = choices[(roll * choices.len() as f64) as usize % choices.len()].clone();
                used.push(line.clone());
                self.last_line = line.clone();
                return Some(line);
            }
        }
        None
    }

    // Испуг при замахе и реакция свидетеля на удар могут выбрать одного жителя.
    fn shout(&mut self, speaker: &str, now: u64) -> bool {
        if self.last_cry.as_ref().is_some_and(|(who, until)| who == speaker && now < *until) {
            return false;
        }
        self.last_cry = Some((speaker.to_owned(), now + 45));
        true
    }

    fn announce(&mut self, area: &str, now: u64, what: Offence) -> bool {
        if what != Offence::Blow {
            self.series.remove(area);
            return true;
        }
        let repeat = self.series.get(area).is_some_and(|(until, _)| now < *until);
        self.series.insert(area.to_owned(), (now + 45, repeat));
        !repeat
    }

    fn totals(&mut self, now: u64) -> Vec<String> {
        let mut due = Vec::new();
        self.series.retain(|area, (until, changed)| {
            if now >= *until && *changed {
                due.push(area.clone());
            }
            now < *until
        });
        due
    }
}

fn law_record(s: &State) -> JurisdictionRecord {
    JurisdictionRecord::from_legacy_flags(&s.flags)
}

pub fn fine(s: &State, area: &str, clock: f64) -> f64 {
    law_record(s).effective_fine(&AreaId::new(area), WorldClock::from_raw_lossy(clock)).amount()
}

pub(crate) fn pursuit_stage(s: &State, area: &str) -> PursuitStage {
    law_record(s).pursuit_stage(&AreaId::new(area))
}

pub(crate) fn escalate_fight(s: &mut State, area: &str) {
    let mut law = law_record(s);
    let mut events = Vec::new();
    law.escalate_to_fight(&AreaId::new(area), &mut events);
    law.write_legacy_flags(&mut s.flags);
}

fn knows(s: &State, area: &str, id: &str, guard: bool, clock: f64) -> bool {
    law_record(s).resident_knows_crime(&AreaId::new(area), &NpcId::new(id), guard, WorldClock::from_raw_lossy(clock))
}

#[cfg(test)]
fn charge(s: &mut State, area: &str, clock: f64, what: Offence) -> f64 {
    charge_with(s, area, clock, what, false)
}

#[cfg(test)]
pub(crate) fn charge_with(s: &mut State, area: &str, clock: f64, what: Offence, skip_warning: bool) -> f64 {
    charge_with_witnesses(s, area, clock, what, skip_warning, &[])
}

fn charge_with_witnesses(s: &mut State, area: &str, clock: f64, what: Offence, skip_warning: bool, witnesses: &[NpcId]) -> f64 {
    let mut law = law_record(s);
    let mut events = Vec::new();
    let outcome = law.record_offence(&AreaId::new(area), WorldClock::from_raw_lossy(clock), what, skip_warning, witnesses, &mut events);
    law.write_legacy_flags(&mut s.flags);
    outcome.fine_amount().amount()
}

pub fn clear(s: &mut State, area: &str) {
    let mut law = law_record(s);
    let mut events = Vec::new();
    law.pardon(&AreaId::new(area), &mut events);
    law.write_legacy_flags(&mut s.flags);
    saga_domain::law::legacy::clear_area_legacy_flags(&mut s.flags, area);
}

// Одно послабление на героя за игровые сутки, даже после уплаты в другом округе.
fn can_defer(s: &State, area: &str, clock: f64, asked: f64) -> bool {
    let Ok(asked) = Gold::new(asked) else { return false };
    law_record(s).can_defer(&AreaId::new(area), WorldClock::from_raw_lossy(clock), Gold::from_clamped(s.gold), asked)
}

fn defer(s: &mut State, area: &str, clock: f64, asked: f64) -> bool {
    let Ok(asked) = Gold::new(asked) else { return false };
    let mut law = law_record(s);
    let mut events = Vec::new();
    let ok = law.defer_arrest(&AreaId::new(area), WorldClock::from_raw_lossy(clock), Gold::from_clamped(s.gold), asked, &mut events);
    if ok {
        law.write_legacy_flags(&mut s.flags);
    }
    ok
}

pub fn holding_weapon(host: &dyn ServerHost, p: PlayerRef) -> bool {
    host.living(p.entity())
        .is_none_or(|l| [Hand::Main, Hand::Off].into_iter().any(|h| l.hand_item(host, h).is_some_and(|s| armed(&s.item().id(host)))))
}

fn pay(s: &mut State, area: &str, clock: f64, asked: f64) -> bool {
    let Ok(asked) = Gold::new(asked) else { return false };
    let mut law = law_record(s);
    let mut purse = Gold::from_clamped(s.gold);
    let mut events = Vec::new();
    let ok = law.pay_fine(&AreaId::new(area), WorldClock::from_raw_lossy(clock), &mut purse, asked, &mut events);
    if ok {
        s.gold = purse.amount();
        law.write_legacy_flags(&mut s.flags);
        saga_domain::law::legacy::clear_area_legacy_flags(&mut s.flags, area);
    }
    ok
}

pub fn armed(item: &str) -> bool {
    let name = item.split_once(':').map_or(item, |p| p.1);
    name.split('_')
        .any(|p| matches!(p, "sword" | "axe" | "dagger" | "knife" | "staff" | "bow" | "crossbow" | "trident" | "spear" | "mace" | "spell"))
}

pub fn inside(lib: &Library, a: &Area, at: [f64; 3]) -> bool {
    lib.point(&a.at).is_some_and(|p| distance(p, at) <= a.radius)
}

pub fn district<'a>(lib: &'a Library, npc: &'a Npc, at: [f64; 3]) -> Option<&'a str> {
    if let Some(g) = &npc.guard {
        return Some(&g.area);
    }
    if !npc.area.is_empty() {
        return Some(&npc.area);
    }
    lib.areas
        .iter()
        .filter(|(_, a)| a.law && inside(lib, a, at))
        .min_by(|a, b| a.1.radius.total_cmp(&b.1.radius))
        .map(|(id, _)| id.as_str())
}

pub fn visible(host: &dyn ServerHost, e: EntityRef, at: [f64; 3]) -> bool {
    let Some(level) = e.level(host) else { return false };
    e.eye_position(host).is_some_and(|eye| level.line_of_sight(host, eye, at) == Some(true))
}

impl Engine {
    pub fn hostile_guard(&self, host: &dyn ServerHost, p: PlayerRef, s: &State, area: &str) -> bool {
        law_record(s).is_hostile_guard(&AreaId::new(area), WorldClock::from_raw_lossy(self.clock(host, p)), holding_weapon(host, p))
    }

    pub fn set_foes(&self, host: &mut dyn ServerHost, me: u128, ids: Vec<u32>) {
        if self.live(me, |l| l.foes.as_ref() == Some(&ids)) {
            return;
        }
        let value = json!(ids);
        let saved = host.transaction(|host, _| {
            state::FOES.set(host, me, value.clone())?;
            state::FOES_MOVES.set(host, me, value.clone())?;
            state::FOES_UI.set(host, me, value)
        });
        if saved.is_ok() {
            self.live(me, |l| l.foes = Some(ids));
        }
    }

    /// Состояние уже прочитано для экрана. Без погони даже не обходим жителей.
    pub fn show_foes(&self, host: &mut dyn ServerHost, p: PlayerRef, s: &State) {
        let mut ids = Vec::new();
        let law = law_record(s);
        let clock = WorldClock::from_raw_lossy(self.clock(host, p));
        let holding = holding_weapon(host, p);
        let mut active = law.pursued_areas().filter(|area| law.is_hostile_guard(area, clock, holding)).peekable();
        if active.peek().is_some()
            && p.entity().is_alive(host) == Some(true)
            && p.is_spectator(host) == Some(false)
            && p.dimension(host).is_some_and(|d| d.to_string() == "minecraft:overworld")
            && let Some(here) = p.entity().position(host)
        {
            let lib = self.lib();
            for area in active.filter(|a| lib.areas.get(a.as_str()).is_some_and(|bounds| inside(&lib, bounds, here))) {
                for (id, n) in &lib.npcs {
                    if let Some(g) = n.guard.as_ref().filter(|g| g.area == area.as_str())
                        && let Some(e) = self.resident(host, id)
                        && !self.down(e)
                        && e.position(host).is_some_and(|at| distance(here, at) <= g.reach.min(64.))
                    {
                        ids.push(e.id());
                    }
                }
            }
        }
        if let Some(foe) = crate::duel::target_id(p.uuid())
            && !ids.contains(&foe)
        {
            ids.push(foe);
        }
        self.set_foes(host, p.uuid(), ids);
    }

    pub fn pardon(&self, host: &mut dyn ServerHost, player: PlayerRef, area: &str) {
        state::change(host, player.uuid(), |s| clear(s, area));
        self.show_pardon(host, player, area);
    }

    pub fn show_pardon(&self, host: &mut dyn ServerHost, player: PlayerRef, area: &str) {
        let s = state::load(host, player.uuid());
        self.show_foes(host, player, &s);
        let asking = self.live(player.uuid(), |l| {
            l.stop.remove(area);
            l.blows.series.remove(area);
            matches!(&l.window, Some((_, Window::Fine { area: a, .. })) if a == area)
        });
        if let Some((id, _)) = self.live(player.uuid(), |l| l.partner.clone())
            && let Some(n) = self.lib().npcs.get(&id)
        {
            self.say_line(host, player, n, "forgive", tr("Долг погашен. Ступай с миром.", "Your debt is paid. Go in peace."));
        }
        if asking {
            self.close(host, player);
        }
    }

    pub fn fines(&self, host: &mut dyn ServerHost, player: PlayerRef) -> BTreeMap<String, f64> {
        let s = state::load(host, player.uuid());
        let clock = self.clock(host, player);
        self.lib()
            .areas
            .keys()
            .filter_map(|id| {
                let due = fine(&s, id, clock);
                (due > 0.0).then(|| (id.clone(), due))
            })
            .collect()
    }

    pub fn report_fines(&self, host: &mut dyn ServerHost, player: PlayerRef, state: &State, now: u64) {
        for area in self.live(player.uuid(), |l| l.blows.totals(now)) {
            let amount = fine(state, &area, self.clock(host, player));
            if amount > 0. {
                let _ = player.tell(
                    host,
                    colored(&format!("{} {amount} {}", tr("Теперь вира —", "Your fine is now"), tr("золотых.", "gold.")), "#e08048"),
                );
            }
        }
    }

    pub fn say_line(&self, host: &mut dyn ServerHost, p: PlayerRef, npc: &Npc, key: &str, fallback: &str) {
        if key == "alarm" && !self.live(p.uuid(), |l| l.blows.shout(&npc.name, self.now())) {
            return;
        }
        let lib = self.lib();
        let area = npc.guard.as_ref().map_or(npc.area.as_str(), |g| &g.area);
        let district = lib.areas.get(area).and_then(|a| a.lines.get(key));
        let words = npc.lines.get(key).or(district).and_then(|v| v.get((self.roll() * v.len() as f64) as usize));
        let ctx = self.story_ctx(host, p);
        let line = self.fill(host, &ctx, words.map_or(fallback, String::as_str));
        let _ = p.tell(host, colored(&format!("{}: {line}", npc.name), "#edcb90"));
    }

    pub fn offence(&self, host: &mut dyn ServerHost, player: PlayerRef, area: &str, victim: &str, what: Offence) {
        self.offence_with(host, player, area, victim, what, false);
    }

    pub fn offence_confirmed(&self, host: &mut dyn ServerHost, player: PlayerRef, area: &str, victim: &str, what: Offence) {
        self.offence_with(host, player, area, victim, what, true);
    }

    fn offence_with(&self, host: &mut dyn ServerHost, player: PlayerRef, area: &str, victim: &str, what: Offence, skip_warning: bool) {
        let lib = self.lib();
        if self.live(player.uuid(), |l| l.unreadable) || player.is_spectator(host) != Some(false) {
            return;
        }
        let Some(at) = player.entity().eye_position(host) else { return };
        let loud = what != Offence::Theft;
        let night = self.is_night(host, player);
        let witnesses = self.nearby_people(host, at, 14.0);
        let witness = witnesses.iter().find(|(id, e, pos)| {
            id != victim
                && lib.npcs.get(id).is_some_and(|n| district(&lib, n, *pos) == Some(area))
                && crate::crime::spots(host, *e, player, at, night, loud)
        });
        if what == Offence::Theft && witness.is_none() && victim.is_empty() {
            return;
        }
        let clock = self.clock(host, player);
        let saw: Vec<NpcId> = witnesses
            .iter()
            .filter(|(_, e, _)| crate::crime::spots(host, *e, player, at, night, loud))
            .map(|(id, _, _)| id.as_str())
            .chain([victim])
            .filter(|id| !id.is_empty())
            .map(NpcId::new)
            .collect();
        let amount = state::change(host, player.uuid(), |s| charge_with_witnesses(s, area, clock, what, skip_warning, &saw));
        if amount == 0.0 {
            if let Some(n) = lib.npcs.get(victim) {
                self.say_line(
                    host,
                    player,
                    n,
                    "warn",
                    tr("Руки убери! В другой раз позову стражу.", "Hands off! Next time I'll call the guards."),
                );
            }
            return;
        }
        let announce = self.live(player.uuid(), |l| {
            l.stop.insert(area.to_string(), (self.now(), at));
            l.remind = 0;
            l.heard_lines.clear();
            l.blows.announce(area, self.now(), what)
        });
        self.close(host, player);
        if !announce {
            return;
        }
        if let Some(n) = witness.and_then(|(id, _, _)| lib.npcs.get(id)).or_else(|| lib.npcs.get(victim)) {
            self.say_line(host, player, n, "alarm", tr("Стража! Сюда!", "Guards! Over here!"));
        }
        let _ = player.tell(
            host,
            colored(
                &format!(
                    "{} {amount} {}",
                    tr("Вира —", "Fine:"),
                    tr("золотых. Убери оружие и поговори со стражей.", "gold. Put your weapon away and speak to the guards.")
                ),
                "#e08048",
            ),
        );
    }

    pub fn stolen(&self, host: &mut dyn ServerHost, player: PlayerRef, block: [i32; 3]) {
        if player.dimension(host).is_none_or(|d| d.to_string() != "minecraft:overworld") {
            return;
        }
        if let Some((area, _)) = self.owner_area(host, player, block) {
            self.offence(host, player, &area, "", Offence::Theft);
        }
    }

    pub fn refuses(&self, host: &mut dyn ServerHost, p: PlayerRef, npc: &Npc) -> bool {
        let Some((id, e)) = self.live(p.uuid(), |l| l.partner.clone()) else { return true };
        let Some(at) = e.position(host) else { return true };
        let lib = self.lib();
        let Some(area) = district(&lib, npc, at) else { return false };
        let s = state::load(host, p.uuid());
        let clock = self.clock(host, p);
        let due = fine(&s, area, clock);
        if due <= 0. || !knows(&s, area, &id, npc.guard.is_some(), clock) {
            return false;
        }
        let limit = if crate::mastery::has_milestone(&s, "barter", 50) { lib.rules.major_fine * 1.5 } else { lib.rules.major_fine };
        if due < limit {
            return false;
        }
        self.rumour(host, p, npc, &s, area, due, "refuse");
        self.close(host, p);
        true
    }

    pub fn remark(&self, host: &mut dyn ServerHost, p: PlayerRef) -> Option<String> {
        let (id, e) = self.live(p.uuid(), |l| l.partner.clone())?;
        let key = format!("hearsay:{id}");
        let now = self.now();
        if self.live(p.uuid(), |l| l.greetings.get(&key).is_some_and(|t| *t > now)) {
            return None;
        }
        let lib = self.lib();
        let npc = lib.npcs.get(&id)?;
        let area = district(&lib, npc, e.position(host)?)?;
        let s = state::load(host, p.uuid());
        let clock = self.clock(host, p);
        let due = fine(&s, area, clock);
        if due <= 0. || !knows(&s, area, &id, npc.guard.is_some(), clock) {
            return None;
        }
        self.live(p.uuid(), |l| l.greetings.insert(key, now + 160));
        Some(self.rumour_text(host, p, npc, &s, area, due, "hearsay"))
    }

    fn rumour(&self, host: &mut dyn ServerHost, p: PlayerRef, npc: &Npc, s: &State, area: &str, due: f64, key: &str) {
        let text = self.rumour_text(host, p, npc, s, area, due, key);
        let _ = p.tell(host, colored(&format!("{}: {text}", npc.name), "#edcb90"));
    }

    fn rumour_text(&self, host: &mut dyn ServerHost, p: PlayerRef, npc: &Npc, s: &State, area: &str, due: f64, key: &str) -> String {
        let lib = self.lib();
        let crime = law_record(s).last_crime(&AreaId::new(area)).map_or("", Offence::rumour_key);
        let detail = format!("{key}_{crime}");
        let chief = lib
            .npcs
            .values()
            .find(|n| n.guard.as_ref().is_some_and(|g| g.chief && g.area == area))
            .map_or(tr("старший стражник", "the senior guard"), |n| n.name.as_str());
        let mut groups = Vec::new();
        for lines in [&npc.lines, &lib.areas[area].lines] {
            for k in [&detail[..], key] {
                if let Some(words) = lines.get(k) {
                    groups.push(words.as_slice());
                }
            }
        }
        let roll = self.roll();
        let group = format!("{area}:{}:{detail}", npc.name);
        let line = self.live(p.uuid(), |l| l.blows.choose(group, &groups, roll));
        let text = line
            .as_deref()
            .unwrap_or(if key == "refuse" {
                tr(
                    "Прости, пока не могу. За виру здесь отвечает {chief}.",
                    "Sorry, I can't help you yet. Speak to {chief} about your fine.",
                )
            } else {
                tr("Слышал, за тобой вира в {fine} золотых.", "I hear you owe a fine of {fine} gold.")
            })
            .replace("{chief}", chief)
            .replace("{fine}", &due.to_string());
        let ctx = self.story_ctx(host, p);
        self.fill(host, &ctx, &text)
    }

    pub fn demand(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, who: EntityRef, auto: bool) -> bool {
        let lib = self.lib();
        let Some(npc) = lib.npcs.get(id) else { return false };
        let Some(g) = &npc.guard else { return false };
        let area = &g.area;
        let s = state::load(host, player.uuid());
        let clock = self.clock(host, player);
        let due = fine(&s, area, clock);
        if due <= 0.0 {
            return false;
        }
        let stage = pursuit_stage(&s, area);
        if stage == PursuitStage::Fight || (stage == PursuitStage::Summon && holding_weapon(host, player)) {
            return true;
        }
        if stage == PursuitStage::None && !g.chief {
            if auto {
                self.rumour(host, player, npc, &s, area, due, if due < lib.rules.major_fine { "hearsay" } else { "refuse" });
                self.live(player.uuid(), |l| l.remind = self.now() + 1200);
            }
            return auto;
        }
        if auto && self.live(player.uuid(), |l| l.window.is_some() || self.now() < l.danger_until) {
            return true;
        }
        let arrest = stage == PursuitStage::Summon;
        self.live(player.uuid(), |l| l.partner = Some((id.to_string(), who)));
        let offered = can_defer(&s, area, clock, due);
        let token = self.open(host, player, Window::Fine { area: area.clone(), due, arrest, offered });
        let mut answers = vec![];
        if s.gold >= due {
            answers.push(json!({"n":0, "text": format!("{} {due} {}",tr("Заплатить", "Pay"),tr("золотых.", "gold."))}));
        } else if offered {
            answers
                .push(json!({"n":2, "text":tr("Денег нет. Пусть висит долг.", "I haven't got the money. I'll pay later."), "mark":"end"}));
        }
        if !s.quests.is_empty() && npc.scenes.iter().any(|(conds, _)| self.holds(host, player, &s, conds)) {
            answers.push(json!({"n":3,"text":tr("Я по поручению.", "I'm here on an errand.")}));
        }
        answers.push(json!({"n":1, "text":if arrest { tr("Не заплачу.", "I won't pay.") } else { tr("Вернусь позже.", "I'll come back later.") }, "mark":"end"}));
        self.publish_window(
            host,
            player,
            json!({"id":token, "kind":"talk", "npc":who.id(), "title":npc.name,
            "text":[format!("{} {due} {}",tr("За тобой вира —", "You owe a fine of"),tr("золотых.", "gold."))], "answers":answers, "locked":arrest}),
        );
        true
    }

    pub fn settle_fine(&self, host: &mut dyn ServerHost, p: PlayerRef, area: &str, due: f64, arrest: bool, offered: bool, n: i64) {
        let clock = self.clock(host, p);
        let Some(mut s) = state::restore(host, p) else { return };
        if n == 3
            && !s.quests.is_empty()
            && fine(&s, area, clock) == due
            && pursuit_stage(&s, area) != PursuitStage::Fight
            && let Some((id, _)) = self.live(p.uuid(), |l| l.partner.clone())
            && let Some(npc) = self.lib().npcs.get(&id)
            && npc.guard.as_ref().is_some_and(|g| g.area == area)
            && let Some((_, scene)) = npc.scenes.iter().find(|(conds, _)| self.holds(host, p, &s, conds))
        {
            let ctx = self.story_ctx(host, p);
            return self.scene(host, &ctx, scene);
        }
        let paid = match n {
            0 => pay(&mut s, area, clock, due),
            1 => {
                if arrest && pursuit_stage(&s, area) == PursuitStage::Summon && fine(&s, area, clock) > 0.0 {
                    escalate_fight(&mut s, area);
                }
                false
            }
            2 if offered && !holding_weapon(host, p) && defer(&mut s, area, clock, due) => false,
            _ => return,
        };
        if state::save(host, p.uuid(), s.clone()).is_err() {
            crate::play::note(host, "не удалось записать ответ страже");
            return;
        }
        self.show_foes(host, p, &s);
        if paid {
            if let Some(n) = self.live(p.uuid(), |l| l.partner.clone()).and_then(|(id, _)| self.lib().npcs.get(&id).cloned()) {
                self.say_line(host, p, &n, "forgive", tr("Долг погашен. Ступай с миром.", "Your debt is paid. Go in peace."));
            }
        } else if n == 0 {
            let _ = p.tell(
                host,
                Text::literal(tr("Сумма изменилась. Поговори со стражей ещё раз.", "The amount has changed. Speak to the guards again.")),
            );
        }
        self.live(p.uuid(), |l| {
            l.remind = self.now() + 2400;
            l.stop.remove(area);
            l.blows.series.remove(area);
        });
        self.close(host, p);
    }

    /// Отказ или побег после окрика. У лечебницы долг остаётся, погоня кончается.
    pub fn pursuit(&self, host: &mut dyn ServerHost, p: PlayerRef, area: &str, far: f64, from: [f64; 3]) -> Option<bool> {
        let s = state::load(host, p.uuid());
        let law = law_record(&s);
        let area_id = AreaId::new(area);
        let clock = WorldClock::from_raw_lossy(self.clock(host, p));
        if law.effective_fine(&area_id, clock).is_zero() {
            return None;
        }
        let stage = law.pursuit_stage(&area_id);
        if stage == PursuitStage::None && (far > 5.5 || law.is_released(&area_id) || self.live(p.uuid(), |l| l.remind > self.now())) {
            return None;
        }
        let now = self.now();
        let holding = holding_weapon(host, p);
        let fled = self.live(p.uuid(), |l| {
            let first = *l.stop.entry(area.to_string()).or_insert((now, from));
            distance(first.1, from) > 6.0 || (holding && far < 5.0 && now > first.0 + 140)
        });
        if stage == PursuitStage::Summon && fled {
            state::change(host, p.uuid(), |s| escalate_fight(s, area));
            self.close(host, p);
            return Some(true);
        }
        Some(stage == PursuitStage::Fight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::DAY;
    #[test]
    fn one_cry_per_series_but_every_hit_counts() {
        let mut notes = Notices::default();
        assert!(notes.shout("Свидетель", 1));
        assert!(!notes.shout("Свидетель", 7));
        assert!(notes.shout("Свидетель", 46));
        let mut s = State::default();
        assert_eq!(charge(&mut s, "v", 0., Offence::Blow), 0.);
        for (i, t) in [5, 23, 49].into_iter().enumerate() {
            assert_eq!(charge(&mut s, "v", t as f64, Offence::Blow), (i + 1) as f64 * 20.);
            assert_eq!(notes.announce("v", t, Offence::Blow), i == 0);
        }
        assert!(notes.announce("t", 55, Offence::Blow));
        assert!(notes.totals(93).is_empty());
        assert_eq!(notes.totals(94), ["v"]);
        assert!(notes.announce("v", 95, Offence::Blow));
        assert!(notes.announce("v", 96, Offence::Killing));
        assert!(notes.announce("v", 97, Offence::Blow));
        assert!(notes.totals(150).is_empty());
    }
    #[test]
    fn each_client_mod_gets_its_own_list_of_foes() {
        let engine = Engine::default();
        let mut host = mod_api::testing::FakeHost::new();
        host.join(7, 17);
        let host: &mut dyn ServerHost = &mut host;
        for ids in [vec![12, 15], vec![15], vec![]] {
            engine.set_foes(host, 7, ids.clone());
            for record in [&state::FOES, &state::FOES_MOVES, &state::FOES_UI] {
                assert_eq!(record.get_existing(host, 7).unwrap(), Some(json!(ids)));
            }
        }
    }

    #[test]
    fn release_survives_reload_but_a_new_offence_calls_the_guard() {
        let mut s = State::default();
        charge(&mut s, "v", 0., Offence::Entry);
        assert!(!defer(&mut s, "v", 1., 14.));
        s.gold = 15.;
        assert!(!defer(&mut s, "v", 1., 15.));
        s.gold = 0.;
        assert!(defer(&mut s, "v", 1., 15.));
        let mut s = State::from_json(&s.to_json());
        assert_eq!((pursuit_stage(&s, "v"), fine(&s, "v", 2.), s.flag("~released:v")), (PursuitStage::None, 15., 1.));
        assert_eq!(charge(&mut s, "v", 3., Offence::Blow), 35.);
        assert_eq!((pursuit_stage(&s, "v"), s.flag("~released:v")), (PursuitStage::Summon, 0.));
        assert!(!defer(&mut s, "v", 4., 35.));
        clear(&mut s, "v");
        charge(&mut s, "t", 5., Offence::Killing);
        assert!(!defer(&mut s, "t", DAY - 1., 60.));
        assert!(defer(&mut s, "t", DAY, 60.));
        assert_eq!(fine(&s, "t", DAY + 5.), 50.);
    }

    #[test]
    fn debts_are_personal_local_and_can_be_paid_once() {
        let mut a = State { gold: 40.0, ..Default::default() };
        let b = State::default();
        assert_eq!(charge(&mut a, "v", 0.0, Offence::Blow), 0.0);
        assert_eq!(charge(&mut a, "v", 2.0, Offence::Blow), 20.0);
        assert_eq!(fine(&b, "v", 2.0) + fine(&a, "t", 2.0), 0.0);
        assert_eq!(fine(&a, "v", DAY + 2.0), 10.0);
        assert!(!pay(&mut a, "v", DAY + 2.0, 20.0));
        assert!(pay(&mut a, "v", DAY + 2.0, 10.0));
        assert!(!pay(&mut a, "v", DAY + 2.0, 10.0));
        assert_eq!(a.gold, 30.0);
        assert_eq!(charge(&mut a, "t", 0.0, Offence::Theft), 10.0);
        assert_eq!(charge(&mut a, "t", 1.0, Offence::Killing), 70.0);
        assert_eq!(pursuit_stage(&a, "t"), PursuitStage::Fight);
        assert_eq!(fine(&a, "t", 7.0 * DAY + 1.0), 0.0);
    }
}

#[test]
fn rumour_starts_with_witnesses_and_ends_on_payment() {
    let mut s = State::default();
    s.gold = 100.;
    charge(&mut s, "v", 20., Offence::Killing);
    s.flags.insert("~saw:v:a".into(), 1.);
    assert!(knows(&s, "v", "a", false, 20.) && knows(&s, "v", "b", true, 20.));
    assert_ne!(saga_domain::law::rumour_delay("a"), saga_domain::law::rumour_delay("b"));
    assert!(!knows(&s, "v", "b", false, 19. + saga_domain::law::rumour_delay("b")));
    assert!(knows(&s, "v", "b", false, 20. + saga_domain::law::rumour_delay("b")));
    assert!(pay(&mut s, "v", 21., 60.));
    assert!(s.flags.is_empty());
    assert!(knows(&s, "v", "old", false, 21.));
}
#[test]
fn neighbours_take_turns() {
    let mut notes = Notices::default();
    let words = ["А".into(), "Б".into(), "В".into()];
    for expected in ["А", "Б", "В", "А"] {
        assert_eq!(notes.choose("v".into(), &[&words], 0.).unwrap(), expected);
    }
    assert_ne!(notes.choose("k".into(), &[&words], 0.).unwrap(), "А");
}
