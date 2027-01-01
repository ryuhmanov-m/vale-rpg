//! Свет меняет только lit. Убранство помнит первую установку и последнее своё состояние.
use super::*;
use crate::state::PROPS;

fn around(center: [i32; 3], r: i32) -> impl Iterator<Item = [i32; 3]> {
    (-r..=r).flat_map(move |x| {
        (-r..=r).flat_map(move |y| (-r..=r).filter_map(move |z| (x * x + y * y + z * z <= r * r).then(|| add(center, [x, y, z]))))
    })
}

fn free(id: &str) -> bool {
    matches!(id, "minecraft:air" | "minecraft:cave_air" | "minecraft:short_grass" | "minecraft:grass")
}

impl Engine {
    pub(super) fn lit(&self, host: &dyn ServerHost, p: PlayerRef, name: &str) -> usize {
        let Some(at) = self.lib().spots.get(name).copied() else { return 0 };
        let Some(level) = p.level(host) else { return 0 };
        let center = cell([at[0], at[1], at[2]]);
        if !level.is_loaded(host, center) {
            return 0;
        }
        around(center, 3).filter(|at| level.block_property(host, *at, "lit").as_deref() == Some("true")).count()
    }

    pub(super) fn lights(&self, host: &mut dyn ServerHost, ctx: &Ctx, r: i32, lit: bool) {
        let Some(level) = ctx.player.level(host) else { return };
        let value = if lit { "true" } else { "false" };
        let center = if ctx.target.is_none() { ctx.block.unwrap_or(cell(ctx.pos)) } else { cell(ctx.pos) };
        for at in around(center, r) {
            let Some(old) = level.block_state(host, at) else { continue };
            let Ok(new) = old.with(&host.block_states(), "lit", value) else { continue };
            if new != old
                && (!lit || level.block_property(host, at, "waterlogged").as_deref() != Some("true"))
                && level.set_block(host, at, new, BlockUpdateFlags::CLIENTS) == Ok(true)
            {
                ctx.changed(at, old.block().id(host));
            }
        }
    }

    pub(super) fn decorate(&self, host: &mut dyn ServerHost, lib: &Library, seen: &Seen) {
        let Some(level) = host.level("minecraft:overworld") else { return };
        let Ok(mut saved) = PROPS.get(host, Holder::Level) else { return };
        let mut dirty = false;
        for (id, group) in &lib.props {
            let mut active = None;
            for (spot, offset, block) in &group.blocks {
                let Some(pos) = lib.point(spot) else { continue };
                let at = add(cell(pos), *offset);
                let key = format!("{id}/{at:?}");
                let near = seen.iter().find(|(_, p)| distance(*p, at.map(|n| n as f64 + 0.5)) <= 64.);
                let state = saved[&key].as_str();
                if state == Some("busy") || (near.is_none() && state != Some("near")) || (near.is_some() && state == Some("near")) {
                    continue;
                }
                if near.is_none() {
                    saved[&key] = json!("reset");
                    dirty = true;
                }
                if !level.is_loaded(host, at) {
                    continue;
                }
                let Some(old) = level.block_state(host, at) else { continue };
                let Some(new) = host.block_state_id(block) else { continue };
                let id_old = old.block().id(host);
                if saved[&key].is_null() {
                    let Some((p, _)) = near else { continue };
                    if !*active.get_or_insert_with(|| self.check(host, *p, &group.conds)) {
                        continue;
                    }
                    if !free(&id_old) {
                        note(host, &format!("убранство {id}: место {at:?} занято {id_old}"));
                        saved[&key] = json!("busy");
                        dirty = true;
                        continue;
                    }
                } else if free(&id_old) {
                    // Пустая клетка после разбитого предмета снова доступна.
                } else if new.block() != old.block() {
                    // Подменённый или снятый чужими руками блок больше не наш.
                    saved[&key] = json!("busy");
                    dirty = true;
                    continue;
                } else if old != new {
                    // Игровой огонь меняет lit. Иное количество свечей, поворот или наполнение — уже чужая правка.
                    let meta = host.block_states();
                    if !["true", "false"].iter().any(|lit| old.with(&meta, "lit", lit).ok() == Some(new)) {
                        saved[&key] = json!("busy");
                        dirty = true;
                        continue;
                    }
                }
                if old != new && level.set_block(host, at, new, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::SUPPRESS_DROPS) != Ok(true) {
                    continue;
                }
                saved[&key] = json!(if near.is_some() { "near" } else { "far" });
                dirty = true;
            }
        }
        if dirty && PROPS.set(host, Holder::Level, saved).is_err() {
            note(host, "не удалось запомнить убранство");
        }
    }
}

#[test]
fn lamps_and_grass() {
    assert_eq!(around([0; 3], 1).count(), 7);
    assert!(!around([0; 3], 3).any(|p| p == [3, 1, 0]));
    assert!(free("minecraft:short_grass"));
    for id in ["minecraft:grass_block", "minecraft:chest", "minecraft:candle"] {
        assert!(!free(id));
    }
}
