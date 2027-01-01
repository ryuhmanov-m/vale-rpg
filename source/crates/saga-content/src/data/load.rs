//! Загрузка библиотеки контента (`Library`, `Reader`), индексы и проверка ссылок.
use super::fields::{Fields, R};
use super::npc::{Attack, AttackKind, Npc, Subject, parse_npc};
use super::quest::{Book, On, Quest, Scene, Trigger, parse_book, parse_quest, parse_scene, parse_trigger};
use super::spell::{Focus, Place, School, Spell, parse_focus, parse_place, parse_school, parse_spell};
use super::step::{Spot, Step, Steps};
use super::story::{Story, TEXTS, parse_story};
use super::world::{
    Ambience, Area, Beast, Den, Hospital, Props, Recipe, Stat, parse_ambience, parse_area, parse_beast, parse_den, parse_hospital,
    parse_props, parse_recipe, parse_spots, parse_stat,
};
use crate::cond::Cond;
use crate::rules::Rules;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub rules: Rules,
    pub schools: BTreeMap<String, School>,
    pub spells: BTreeMap<String, Spell>,
    pub focuses: BTreeMap<String, Focus>,
    pub places: BTreeMap<String, Place>,
    pub npcs: BTreeMap<String, Npc>,
    pub scenes: BTreeMap<String, Scene>,
    pub triggers: BTreeMap<String, Trigger>,
    pub stats: BTreeMap<String, Stat>,
    pub hospitals: BTreeMap<String, Hospital>,
    pub beasts: BTreeMap<String, Beast>,
    pub props: BTreeMap<String, Props>,
    pub dens: BTreeMap<String, Den>,
    pub quests: BTreeMap<String, Quest>,
    pub areas: BTreeMap<String, Area>,
    pub ambience: BTreeMap<String, Ambience>,
    pub recipes: BTreeMap<String, Recipe>,
    pub books: BTreeMap<String, Book>,
    pub spots: BTreeMap<String, [f64; 4]>,
    pub story_id: String,
    pub story: Option<Story>,
    pub problems: Vec<String>,
    /// По тактам: кого обслужить сейчас, в том же порядке, что и в словаре.
    pub residents: Vec<Vec<String>>,
    /// Персонажи без расписания по типу существа. Узнаём при появлении в мире.
    pub scripted: BTreeMap<String, Vec<String>>,
    pub lairs: Vec<Vec<String>>,
    /// Кто бывает в одной точке в течение суток, по имени.
    pub neighbours: BTreeMap<[u64; 4], Vec<String>>,
}

/// Читает содержание по файлу: игра даёт моду на один вызов мало времени, а файлов сотни.
#[derive(Default)]
pub struct Reader {
    lib: Library,
    stories: BTreeMap<String, (Story, Value)>,
}

impl Reader {
    pub fn file(&mut self, id: &str, bytes: &[u8]) {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(v) => self.value(id, &v),
            Err(e) => self.lib.problems.push(format!("{id}: не читается: {e}")),
        }
    }

    pub(super) fn value(&mut self, id: &str, v: &Value) {
        if super::locale::catalogue(id) {
            return;
        }
        let Some((space, path)) = id.split_once(':') else { return };
        let Some((kind, name)) = path.split_once('/') else {
            self.lib.problems.push(format!("{id}: файл должен лежать в папке вида (spell, scene, …)"));
            return;
        };
        let key = format!("{space}:{name}");
        let result = self.lib.add(space, kind, &key, v, &mut self.stories);
        if let Err(e) = result {
            self.lib.problems.push(format!("{space}/saga/{path}.json: {e}"));
        }
    }

    pub fn finish(self) -> Library {
        let Reader { mut lib, stories } = self;
        if stories.len() > 1 {
            let names = stories.keys().cloned().collect::<Vec<_>>().join(", ");
            lib.problems.push(format!("в сборке несколько историй ({names}), играет первая"));
        }
        if let Some((id, (story, rules))) = stories.into_iter().next() {
            if rules.is_object()
                && let Err(e) = lib.rules.apply(&rules)
            {
                lib.problems.push(format!("{id}: {e}"));
            }
            lib.story_id = id;
            lib.story = Some(story);
        }
        lib.check_links();
        lib.residents = vec![vec![]; 20];
        lib.lairs = vec![vec![]; 40];
        for (id, npc) in lib.npcs.iter().filter(|(_, n)| n.at.is_none()) {
            lib.scripted.entry(npc.entity.clone()).or_default().push(id.clone());
        }
        for (i, (id, npc)) in lib.npcs.iter().filter(|(_, n)| n.at.is_some()).enumerate() {
            lib.residents[(20 - i % 20) % 20].push(id.clone());
            for at in npc.at.iter().chain(npc.day.iter().flat_map(|d| std::iter::once(&d.at).chain(&d.walk))) {
                let Some(spot) = lib.at(at) else { continue };
                let names = lib.neighbours.entry(spot_key(spot)).or_default();
                if names.last() != Some(id) {
                    names.push(id.clone())
                }
            }
        }
        for (i, id) in lib.dens.keys().enumerate() {
            lib.lairs[(40 - i % 40) % 40].push(id.clone());
        }
        lib
    }
}

pub fn spot_key(spot: [f64; 4]) -> [u64; 4] {
    spot.map(|x| if x == 0.0 { 0 } else { x.to_bits() })
}

impl Library {
    /// `files`: имя вида `пространство:вид/имя` и содержимое.
    pub fn read<'a>(files: impl IntoIterator<Item = (String, &'a [u8])>) -> Library {
        let mut reader = Reader::default();
        files.into_iter().for_each(|(id, bytes)| reader.file(&id, bytes));
        reader.finish()
    }

    fn add(&mut self, space: &str, kind: &str, key: &str, v: &Value, stories: &mut BTreeMap<String, (Story, Value)>) -> R<()> {
        let f = Fields { v, space };
        let k = key.to_string();
        match kind {
            "rules" => {
                let mut rules = self.rules.clone();
                rules.apply(v)?;
                self.rules = rules;
            }
            "school" => {
                let (short, school) = parse_school(&f, key)?;
                self.schools.insert(short, school);
            }
            "spell" => {
                self.spells.insert(k, parse_spell(&f)?);
            }
            "focus" => {
                self.focuses.insert(k, parse_focus(&f)?);
            }
            "place" => {
                self.places.insert(k, parse_place(&f)?);
            }
            "npc" => {
                self.npcs.insert(k, parse_npc(&f)?);
            }
            "scene" => {
                self.scenes.insert(k, parse_scene(&f)?);
            }
            "trigger" => {
                self.triggers.insert(k, parse_trigger(&f)?);
            }
            "spots" => {
                parse_spots(&f, &mut self.spots)?;
            }
            "stat" => {
                let (short, stat) = parse_stat(&f, key)?;
                self.stats.insert(short, stat);
            }
            "hospital" => {
                self.hospitals.insert(k, parse_hospital(&f)?);
            }
            "beast" => {
                self.beasts.insert(k, parse_beast(&f)?);
            }
            "props" => {
                self.props.insert(k, parse_props(&f)?);
            }
            "den" => {
                self.dens.insert(k, parse_den(&f)?);
            }
            "quest" => {
                self.quests.insert(k, parse_quest(&f)?);
            }
            "ambience" => {
                self.ambience.insert(k, parse_ambience(&f)?);
            }
            "recipe" => {
                self.recipes.insert(k, parse_recipe(&f)?);
            }
            "book" => {
                self.books.insert(k, parse_book(&f)?);
            }
            "area" => {
                self.areas.insert(k, parse_area(&f)?);
            }
            "story" => {
                stories.insert(k, parse_story(&f)?);
            }
            other => return Err(format!("незнакомый вид «{other}»")),
        }
        Ok(())
    }

    /// Действия из строки: для команды `saga do`.
    pub fn steps(&self, text: &str) -> R<Steps> {
        let v = serde_json::from_str::<Value>(text).map_err(|e| format!("не читается: {e}"))?;
        let space = self.story_id.split_once(':').map_or("", |p| p.0);
        let steps = Fields { v: &serde_json::json!({ "do": v }), space }.steps("do")?;
        let mut bad = Vec::new();
        self.links("команда", &steps, &mut bad);
        if bad.is_empty() { Ok(steps) } else { Err(bad.join("; ")) }
    }

    pub fn text(&self, name: &str) -> &str {
        if let Some(t) = self.story.as_ref().and_then(|s| s.texts.get(name)) {
            return t;
        }
        TEXTS.iter().find(|(n, ..)| *n == name).map_or("", |(_, ru, en)| saga_ids::locale::tr(ru, en))
    }

    /// Место точки: x, y, z и поворот.
    pub fn at(&self, spot: &Spot) -> Option<[f64; 4]> {
        match spot {
            Spot::Named(name) => self.spots.get(name).copied(),
            Spot::Here(p) => Some(*p),
        }
    }

    pub fn point(&self, spot: &Spot) -> Option<[f64; 3]> {
        self.at(spot).map(|[x, y, z, _]| [x, y, z])
    }

    /// Чем это существо считается: порода со своим видом важнее общей.
    pub fn beast_of(&self, kind: &str) -> Option<(&String, &Beast)> {
        self.beasts.iter().find(|(_, b)| b.entity == kind).or_else(|| self.beasts.iter().find(|(_, b)| matches(&b.fits, kind)))
    }

    pub fn rank(&self, mastery: f64) -> String {
        let ranks = self.story.as_ref().map(|s| s.ranks.as_slice()).unwrap_or_default();
        let step = (if self.rules.practice > 0. { mastery } else { mastery + 1e-4 }).max(0.0) as usize;
        match ranks.len() {
            0 if saga_ids::locale::is_ru() => format!("ступень {step}"),
            0 => format!("Rank {step}"),
            n => ranks[step.min(n - 1)].clone(),
        }
    }

    /// Ссылки на то, чего нет: самая частая ошибка при правке истории.
    fn check_links(&mut self) {
        let mut bad = Vec::new();
        for (id, s) in &self.spells {
            if !self.schools.contains_key(&s.school) {
                bad.push(format!("заклинание {id}: нет школы «{}»", s.school));
            }
            if let Some(h) = &s.hold {
                self.links(&format!("заклинание {id}, hold"), &h.steps, &mut bad);
            }
            self.links(&format!("заклинание {id}"), &s.steps, &mut bad);
            self.cond_links(&format!("заклинание {id}"), &s.conds, &mut bad);
        }
        for (id, f) in &self.focuses {
            if !self.schools.contains_key(&f.school) {
                bad.push(format!("предмет {id}: нет школы «{}»", f.school));
            }
        }
        for (id, n) in &self.npcs {
            let at = format!("персонаж {id}");
            if let Some(area) = n.guard.as_ref().map(|g| &g.area).or_else(|| (!n.area.is_empty()).then_some(&n.area))
                && !self.areas.contains_key(area)
            {
                bad.push(format!("{at}: нет области «{area}»"));
            }
            if let Some(a) = &n.ally {
                self.attack_links(&at, &a.attacks, &mut bad);
            }
            for d in &n.day {
                for spot in &d.walk {
                    self.spot_link(&at, spot, &mut bad);
                }
                if !d.with.is_empty() && (&d.with == id || !self.npcs.contains_key(&d.with)) {
                    bad.push(format!("{at}: day.with — нужен другой житель, указан «{}»", d.with));
                }
                if (d.job == "cast" || !d.school.is_empty()) && !self.schools.contains_key(&d.school) {
                    bad.push(format!("{at}: нет школы «{}»", d.school));
                }
            }
            for c in &n.chat {
                if !c.with.is_empty() && !self.npcs.contains_key(&c.with) {
                    bad.push(format!("{at}: chat, нет собеседника «{}»", c.with));
                }
                self.cond_links(&at, &c.conds, &mut bad);
            }
            for spot in n.at.iter().chain(&n.home).chain(n.day.iter().map(|d| &d.at)) {
                self.spot_link(&at, spot, &mut bad);
            }
            for d in &n.day {
                self.cond_links(&at, &d.conds, &mut bad);
            }
            for w in n.sell.iter().chain(&n.buy) {
                self.cond_links(&at, &w.conds, &mut bad);
            }
            for l in &n.teach {
                self.cond_links(&at, &l.conds, &mut bad);
                let missing = match &l.what {
                    Subject::Stat(s) if !self.stats.contains_key(s) => Some(("стата", s)),
                    Subject::Mastery(s) if !self.schools.contains_key(s) => Some(("школы", s)),
                    Subject::Spell(s) if !self.spells.contains_key(s) => Some(("заклинания", s)),
                    _ => None,
                };
                if let Some((what, name)) = missing {
                    bad.push(format!("{at} учит тому, чего нет: нет {what} «{name}»"));
                }
            }
            for (conds, _) in &n.scenes {
                self.cond_links(&at, conds, &mut bad);
            }
            for (_, s) in &n.scenes {
                if !self.scenes.contains_key(s) {
                    bad.push(format!("персонаж {id}: нет сцены «{s}»"));
                }
            }
        }
        for (id, s) in &self.scenes {
            if !s.nodes.contains_key(&s.start) {
                bad.push(format!("сцена {id}: нет начала «{}»", s.start));
            }
            for (name, n) in &s.nodes {
                let at = format!("сцена {id}, реплика {name}");
                self.links(&at, &n.steps, &mut bad);
                for a in &n.answers {
                    self.cond_links(&at, &a.conds, &mut bad);
                    self.links(&at, &a.steps, &mut bad);
                    if !a.to.is_empty() && !s.nodes.contains_key(&a.to) {
                        bad.push(format!("{at}: ответ ведёт в «{}», а такой реплики нет", a.to));
                    }
                }
            }
        }
        for (id, t) in &self.triggers {
            let at = format!("событие {id}");
            self.links(&at, &t.steps, &mut bad);
            self.cond_links(&at, &t.conds, &mut bad);
            if let On::Enter { at: spot, .. } | On::Touch { at: Some(spot), .. } = &t.on {
                self.spot_link(&at, spot, &mut bad);
            }
            if let On::Struck { school, beast, at: spot, .. } = &t.on {
                if let Some(spot) = spot {
                    self.spot_link(&at, spot, &mut bad);
                }
                if !school.is_empty() && !self.schools.contains_key(school) {
                    bad.push(format!("{at}: нет школы «{school}»"));
                }
                if !beast.is_empty() && !self.beasts.contains_key(beast) {
                    bad.push(format!("{at}: нет породы «{beast}»"));
                }
            }
            if let On::Cast(s) | On::Struck { spell: s, .. } = &t.on
                && !s.is_empty()
                && !self.spells.contains_key(s)
            {
                bad.push(format!("событие {id}: нет заклинания «{s}»"));
            }
        }
        for (id, h) in &self.hospitals {
            self.spot_link(&format!("лечебница {id}"), &h.at, &mut bad);
        }
        for (id, b) in &self.beasts {
            self.attack_links(&format!("порода {id}"), &b.attacks, &mut bad);
            self.links(&format!("порода {id}"), &b.hit, &mut bad);
            for l in &b.loot {
                self.cond_links(&format!("порода {id}"), &l.conds, &mut bad);
            }
        }
        for (id, p) in &self.props {
            let at = format!("убранство {id}");
            self.cond_links(&at, &p.conds, &mut bad);
            for (spot, ..) in &p.blocks {
                self.spot_link(&at, spot, &mut bad);
            }
        }
        for (id, d) in &self.dens {
            let at = format!("нора {id}");
            self.spot_link(&at, &d.at, &mut bad);
            self.cond_links(&at, &d.conds, &mut bad);
            for first in &d.life {
                for job in std::iter::successors(Some(first), |a| a.then.as_deref()) {
                    for spot in &job.at {
                        self.spot_link(&at, spot, &mut bad);
                    }
                    self.cond_links(&at, &job.conds, &mut bad);
                    if job.count > d.count as usize {
                        bad.push(format!("{at}: для {} нужно больше участников, чем в логове", job.job));
                    }
                }
            }
            match self.beasts.get(&d.beast) {
                None => bad.push(format!("{at}: нет породы «{}»", d.beast)),
                Some(b) if b.entity.is_empty() => bad.push(format!("{at}: у породы «{}» нет entity, селить некого", d.beast)),
                _ => {}
            }
        }
        for (id, q) in &self.quests {
            for (i, s) in q.steps.iter().enumerate() {
                let at = format!("поручение {id}, шаг {}", i + 1);
                self.cond_links(&at, &s.conds, &mut bad);
                for update in &s.updates {
                    self.cond_links(&at, &update.conds, &mut bad);
                }
                self.links(&at, &s.steps, &mut bad);
            }
        }
        for (id, a) in &self.ambience {
            let at = format!("звук места {id}");
            self.spot_link(&at, &a.at, &mut bad);
            if let Some(source) = &a.source {
                self.spot_link(&at, source, &mut bad);
            }
            self.cond_links(&at, &a.conds, &mut bad);
            if let Some(npc_id) = &a.near_npc
                && !self.npcs.contains_key(npc_id)
            {
                bad.push(format!("{at}: near_npc — нет персонажа «{npc_id}»"));
            }
        }
        for (id, a) in &self.areas {
            let place = format!("область {id}");
            self.cond_links(&place, &a.known, &mut bad);
            for g in &a.gates {
                self.spot_link(&place, &g.outside, &mut bad);
                self.spot_link(&place, &g.inside, &mut bad);
                self.cond_links(&place, &g.pass, &mut bad);
                self.cond_links(&place, &g.known, &mut bad);
                if !self.npcs.contains_key(&g.guard) {
                    bad.push(format!("{place}: gate.guard — нет стражника {}", g.guard));
                }
                if !self.scenes.contains_key(&g.scene) {
                    bad.push(format!("{place}: gate.scene — нет сцены {}", g.scene));
                }
                if let (Some(a), Some(b)) = (self.point(&g.outside), self.point(&g.inside))
                    && a[0] == b[0]
                    && a[2] == b[2]
                {
                    bad.push(format!("{place}: gate.outside совпадает с inside"));
                }
            }
            for h in &a.houses {
                self.cond_links(&place, &h.invited, &mut bad);
                self.cond_links(&place, &h.own, &mut bad);
                for door in &h.doors {
                    self.spot_link(&place, door, &mut bad);
                }
                for name in &h.owners {
                    if !self.npcs.contains_key(name) {
                        bad.push(format!("{place}: houses, нет хозяина {name}"));
                    }
                }
            }
            for spot in std::iter::once(&a.at).chain(&a.owner).chain(&a.lamps) {
                self.spot_link(&format!("область {id}"), spot, &mut bad);
            }
        }
        if let Some(s) = &self.story {
            self.links("начало истории", &s.start, &mut bad);
            for lead in &s.leads {
                self.cond_links("начало истории, leads", &lead.conds, &mut bad);
            }
            if let Some(spot) = &s.spawn {
                self.spot_link("начало истории", spot, &mut bad);
            }
            if !s.hospital.is_empty() && !self.hospitals.contains_key(&s.hospital) {
                bad.push(format!("начало истории: нет лечебницы «{}»", s.hospital));
            }
        }
        self.problems.extend(bad);
    }

    fn attack_links(&self, at: &str, attacks: &[Attack], bad: &mut Vec<String>) {
        for a in attacks {
            self.cond_links(at, &a.conds, bad);
            match &a.kind {
                AttackKind::Cast { spell, .. } if !self.spells.contains_key(spell) => bad.push(format!("{at}: нет заклинания «{spell}»")),
                AttackKind::Throw { steps, .. } => self.links(at, steps, bad),
                _ => {}
            }
        }
    }

    fn companion_exists(&self, id: &str) -> bool {
        if let Some(b) = id.strip_prefix("beast:") {
            self.beasts.get(b).is_some_and(|b| !b.entity.is_empty())
        } else {
            self.npcs.contains_key(id)
        }
    }

    fn spot_link(&self, at: &str, spot: &Spot, bad: &mut Vec<String>) {
        if let Spot::Named(name) = spot
            && !self.spots.contains_key(name)
        {
            bad.push(format!("{at}: нет точки «{name}»"));
        }
    }

    /// Метки сюжета могут зваться как угодно, а вот ссылки в условиях обязаны вести куда-то.
    fn cond_links(&self, at: &str, conds: &[Cond], bad: &mut Vec<String>) {
        for c in conds {
            let missing = if let Some(s) = c.name.strip_prefix("stat.") {
                (!self.stats.contains_key(s)).then_some(("стата", s))
            } else if let Some(s) = c.name.strip_prefix("mastery.") {
                (!self.schools.contains_key(s)).then_some(("школы", s))
            } else {
                match c.name.split_once(':') {
                    Some(("quest" | "done" | "after_dawn", id)) if !self.quests.contains_key(id) => Some(("поручения", id)),
                    Some(("with", id)) if !self.companion_exists(id) => Some(("спутника", id)),
                    Some(("lit", id)) if !self.spots.contains_key(id) => Some(("точки", id)),
                    Some(("fine", id)) if !self.areas.contains_key(id) => Some(("области", id)),
                    Some(("hospital", id)) if !self.hospitals.contains_key(id) => Some(("лечебницы", id)),
                    Some(("knows", id)) if !self.spells.contains_key(id) => Some(("заклинания", id)),
                    Some(("den_kills", id)) if !self.dens.contains_key(id) => Some(("логова", id)),
                    Some(("kills", id)) if !self.beasts.contains_key(id) && !id.starts_with("minecraft:") => Some(("породы", id)),
                    _ => None,
                }
            };
            if let Some((what, id)) = missing {
                bad.push(format!("{at}: в условии нет {what} «{id}»"));
            }
        }
    }

    fn links(&self, at: &str, steps: &Steps, bad: &mut Vec<String>) {
        for s in steps.iter() {
            let missing = match s {
                Step::Join(id) | Step::Leave(id) if !self.companion_exists(id) => Some(("спутника", id)),
                Step::Cast { spell: id, .. } | Step::Learn(id) | Step::Forget(id) if !self.spells.contains_key(id) => {
                    Some(("заклинания", id))
                }
                Step::Gift(id) | Step::Mastery { school: id, .. } if !self.schools.contains_key(id) => Some(("школы", id)),
                Step::Scene(id) if !self.scenes.contains_key(id) => Some(("сцены", id)),
                Step::Npc { id, .. } | Step::NpcGone(id) if !self.npcs.contains_key(id) => Some(("персонажа", id)),
                Step::Trade(id) | Step::Teach(id) if !id.is_empty() && !self.npcs.contains_key(id) => Some(("персонажа", id)),
                Step::Stat { stat: id, .. } if !self.stats.contains_key(id) => Some(("стата", id)),
                Step::Pardon(id) if !self.areas.contains_key(id) => Some(("области", id)),
                Step::Book(id) if !self.books.contains_key(id) => Some(("книги", id)),
                Step::Duel { npc, .. } if !npc.is_empty() && !self.npcs.contains_key(npc) => Some(("персонажа", npc)),
                Step::Dice { npc, .. } if !npc.is_empty() && !self.npcs.contains_key(npc) => Some(("персонажа", npc)),
                Step::Hospital(id) if !self.hospitals.contains_key(id) => Some(("лечебницы", id)),
                Step::Quest(id) if !self.quests.contains_key(id) => Some(("поручения", id)),
                _ => None,
            };
            if let Some((what, id)) = missing {
                bad.push(format!("{at}: нет {what} «{id}»"));
            }
            match s {
                Step::Npc { at: Some(spot), .. } | Step::Teleport(spot) => self.spot_link(at, spot, bad),
                Step::Bolt(b) => {
                    for inner in [&b.on_entity, &b.on_block, &b.on_end] {
                        self.links(at, inner, bad);
                    }
                }
                Step::Area { steps, .. } | Step::Myself(steps) | Step::Wait { steps, .. } => self.links(at, steps, bad),
                Step::If { conds, yes, no } => {
                    self.cond_links(at, conds, bad);
                    self.links(at, yes, bad);
                    self.links(at, no, bad);
                }
                Step::Random(all) => all.iter().for_each(|s| self.links(at, s, bad)),
                _ => {}
            }
        }
    }
}

/// `*_log`, `minecraft:oak_*`, точное имя. Без пространства подразумевается любое.
pub fn matches(patterns: &[String], id: &str) -> bool {
    let short = id.split_once(':').map_or(id, |p| p.1);
    patterns.iter().any(|p| glob(p, if p.contains(':') { id } else { short }))
}

fn glob(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((head, rest)) => {
            text.strip_prefix(head).is_some_and(|t| (0..=t.len()).filter(|i| t.is_char_boundary(*i)).any(|i| glob(rest, &t[i..])))
        }
    }
}
