//! В сохранении только адрес продолжения и его окружение. Действия берутся из текущих файлов.
use super::*;
use mod_api::serde_json::Value;

fn locate(all: &mut BTreeMap<String, Steps>, root: &str, steps: &Steps) {
    for (i, action) in steps.iter().enumerate() {
        let path = || format!("{root}/{i}");
        match action {
            Step::Wait { steps, .. } => {
                // На этой строке мог появиться другой wait. Не исполнять его вместо старого.
                let stamp = format!("{steps:?}").bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
                all.insert(format!("{}@{stamp:016x}", path()), steps.clone());
                locate(all, &path(), steps);
            }
            Step::If { yes, no, .. } => {
                locate(all, &format!("{}/yes", path()), yes);
                locate(all, &format!("{}/no", path()), no);
            }
            Step::Area { steps, .. } | Step::Myself(steps) => locate(all, &path(), steps),
            Step::Random(choices) => {
                for (j, choice) in choices.iter().enumerate() {
                    locate(all, &format!("{}/random/{j}", path()), choice);
                }
            }
            Step::Bolt(b) => {
                for (what, steps) in [("entity", &b.on_entity), ("block", &b.on_block), ("end", &b.on_end)] {
                    locate(all, &format!("{}/{what}", path()), steps);
                }
            }
            _ => {}
        }
    }
}

fn addresses(lib: &Library) -> BTreeMap<String, Steps> {
    let mut out = BTreeMap::new();
    if let Some(story) = &lib.story {
        locate(&mut out, "start", &story.start);
    }
    for (id, t) in &lib.triggers {
        locate(&mut out, &format!("trigger/{id}"), &t.steps);
    }
    for (id, q) in &lib.quests {
        for (i, step) in q.steps.iter().enumerate() {
            locate(&mut out, &format!("quest/{id}/{i}"), &step.steps);
        }
    }
    for (id, scene) in &lib.scenes {
        for (key, node) in &scene.nodes {
            let at = format!("scene/{id}/{key}");
            locate(&mut out, &format!("{at}/node"), &node.steps);
            for (i, a) in node.answers.iter().enumerate() {
                locate(&mut out, &format!("{at}/answer/{i}"), &a.steps);
            }
        }
    }
    for (id, spell) in &lib.spells {
        if let Some(h) = &spell.hold {
            locate(&mut out, &format!("spell/{id}/hold"), &h.steps);
        }
        locate(&mut out, &format!("spell/{id}"), &spell.steps);
    }
    for (id, beast) in &lib.beasts {
        locate(&mut out, &format!("beast/{id}"), &beast.hit);
    }
    out
}

fn clock(host: &dyn ServerHost) -> u64 {
    host.level("minecraft:overworld").and_then(|l| l.game_time(host)).unwrap_or_default().max(0) as u64
}

fn left(v: &Value, now: u64) -> u64 {
    let passed = now.saturating_sub(v["at"].as_u64().unwrap_or(now));
    v["left"].as_u64().unwrap_or_default().saturating_sub(passed)
}

fn context(host: &dyn ServerHost, player: PlayerRef, v: &Value) -> Option<Ctx> {
    let read = |key: &str| serde_json::from_value::<[f64; 3]>(v[key].clone()).ok();
    let target = match v["target"].as_str()? {
        "" => None,
        "self" => Some(player.entity()),
        id => Some(player.level(host)?.entity_by_uuid(host, EntityUuid(id.parse().ok()?))?),
    };
    Some(Ctx {
        player,
        magic: None,
        palm: None,
        target,
        pos: read("pos")?,
        dir: read("dir")?,
        block: serde_json::from_value(v["block"].clone()).ok()?,
        normal: serde_json::from_value(v["normal"].clone()).ok()?,
        mastery: v["mastery"].as_f64()?,
        power: v["power"].as_f64()?,
        depth: 0,
        fleeting: v["fleeting"].as_bool()?,
    })
}

impl Engine {
    pub(super) fn defer(&self, host: &mut dyn ServerHost, ctx: &Ctx, steps: &Steps, ticks: u64) -> Result<Option<Value>, ()> {
        let addresses = self.waits.read().unwrap();
        let Some((address, _)) = addresses.iter().find(|(_, value)| Arc::ptr_eq(value, steps)) else {
            // У произвольной команды постановщика нет адреса в истории.
            return Ok(None);
        };
        let address = address.clone();
        drop(addresses);
        let target = match ctx.target {
            None => String::new(),
            Some(e) if e == ctx.player.entity() => "self".into(),
            Some(e) => e.uuid(host).ok_or(())?.to_string(),
        };
        Ok(Some(json!({"path":address, "left":ticks, "at":clock(host), "target":target, "pos":ctx.pos,
            "dir":ctx.dir, "block":ctx.block, "normal":ctx.normal, "mastery":ctx.mastery, "power":ctx.power, "fleeting":ctx.fleeting})))
    }

    pub(super) fn index_waits(&self, lib: &Library) {
        *self.waits.write().unwrap() = addresses(lib);
    }

    pub(super) fn schedule(&self, host: &dyn ServerHost, me: u128, pending: &[Value]) {
        let next = if pending.is_empty() {
            None
        } else {
            let now = clock(host);
            pending.iter().map(|v| self.now().saturating_add(left(v, now).max(1))).min()
        };
        self.live(me, |l| l.due = next);
    }

    pub fn pause_waits(&self, host: &mut dyn ServerHost, me: u128) {
        if self.live(me, |l| l.due.is_none()) {
            return;
        }
        let now = clock(host);
        state::change(host, me, |s| {
            for v in &mut s.wait {
                if v.is_object() {
                    v["left"] = left(v, now).into();
                    v["at"] = Value::Null;
                }
            }
        });
    }

    pub(super) fn resume_waits(&self, host: &dyn ServerHost, me: u128, s: &mut State) {
        let now = clock(host);
        for v in &mut s.wait {
            if v.is_object() && v["at"].is_null() {
                v["at"] = now.into();
            }
        }
        self.schedule(host, me, &s.wait);
    }

    pub(super) fn due(&self, host: &mut dyn ServerHost, player: PlayerRef, now: u64) {
        let me = player.uuid();
        if !self.live(me, |l| l.due.is_some_and(|t| t <= now)) || player.entity().is_alive(host) != Some(true) {
            return;
        }
        let time = clock(host);
        // Если одному продолжению не хватает вещи, другие по-прежнему должны исполниться.
        let mut skipped = 0;
        loop {
            let Some(mut s) = state::restore(host, player) else { return };
            let Some((i, _)) = s.wait.iter().enumerate().skip(skipped).find(|(_, v)| left(v, time) == 0) else {
                if skipped == 0 {
                    self.schedule(host, me, &s.wait);
                } else {
                    let next = s.wait.iter().skip(skipped).map(|v| left(v, time).max(1)).min().unwrap_or(10).min(10);
                    self.live(me, |l| l.due = Some(now + next));
                }
                return;
            };
            let job = s.wait.remove(i);
            let path = job["path"].as_str().unwrap_or_default();
            let found = self.waits.read().unwrap().get(path).cloned();
            let (Some(steps), Some(ctx)) = (found, context(host, player, &job)) else {
                note(host, &format!("пропускаю продолжение {path}: нет прежнего действия или цели"));
                if state::save(host, me, s).is_err() {
                    return;
                }
                continue;
            };
            // Удаление из очереди, сама награда и новые ожидания — одна запись.
            if !self.batch(host, &ctx, &steps, Some(s)) {
                skipped = i + 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waits_point_to_exact_actions_and_keep_only_remaining_time() {
        let lib = |value| {
            let text = json!({"title":"x","start":[{"if":"a","do":{"wait":2,"do":{"gold":value}}}]}).to_string();
            Library::read([("a:story/main".into(), text.as_bytes())])
        };
        let a = addresses(&lib(1));
        assert_eq!(a.len(), 1);
        let key = a.keys().next().unwrap();
        assert!(addresses(&lib(1)).contains_key(key));
        assert!(!addresses(&lib(2)).contains_key(key));
        assert_eq!(left(&json!({"at": 50, "left":40}), 70), 20);
        assert_eq!(left(&json!({"at": null, "left":20}), 300), 20);
        assert_eq!(left(&json!({"at": 51, "left":40}), 110), 0);
    }
}
