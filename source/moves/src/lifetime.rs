//! Номер сущности живёт в пределах одного мира. При пропуске события выхода сверяем саму сущность.
use mod_api::*;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(EntityRef, Option<u128>);
impl Stamp {
    #[cfg(test)]
    pub fn test(id: u32) -> Self {
        Self(EntityRef::new(WorldEpoch::new(1), id), Some(id as u128))
    }
    pub fn of(host: &dyn Host, e: EntityRef) -> Self {
        Self(e, e.known_uuid(host))
    }
    pub fn id(self) -> u32 {
        self.0.id()
    }
    pub fn resolve(self, host: &dyn Host) -> Option<EntityRef> {
        (Self::current(host, self.0.id()) == Some(self)).then_some(self.0)
    }
    pub fn current(host: &dyn Host, id: u32) -> Option<Self> {
        host.entity(id).map(|e| Self::of(host, e))
    }
}

static LIVE: LazyLock<Mutex<HashMap<u32, Stamp>>> = LazyLock::new(Mutex::default);

fn clear(id: u32) {
    crate::draw::forget_one(id);
    crate::first::forget_one(id);
    crate::crowd::forget_one(id);
    crate::cast::forget_one(id);
    crate::skin::forget_one(id);
}

fn remember(id: u32, now: Option<Stamp>) -> bool {
    let old = match now {
        Some(stamp) => LIVE.lock().unwrap().insert(id, stamp),
        None => LIVE.lock().unwrap().remove(&id),
    };
    if old.is_some() && old != now {
        clear(id);
    }
    now.is_some()
}

/// До принятия приказа: новое появление не должно взять жест предыдущего.
pub fn watch(host: &dyn Host, id: u32) -> bool {
    remember(id, Stamp::current(host, id))
}

pub fn tick(host: &dyn Host) {
    let mut live = LIVE.lock().unwrap();
    live.retain(|&id, old| {
        if Stamp::current(host, id) == Some(*old) {
            true
        } else {
            clear(id);
            false
        }
    });
}

pub fn forget() {
    LIVE.lock().unwrap().clear();
}

#[test]
fn the_same_number_does_not_inherit_the_previous_occupant() {
    let id = 183112;
    let mark = |epoch, uuid| Some(Stamp(EntityRef::new(WorldEpoch::new(epoch), id), Some(uuid)));
    for next in [mark(1, 2), mark(2, 1), None] {
        remember(id, mark(1, 1));
        crate::draw::order(id, crate::draw::Order::Hold(Some("sit")));
        crate::skin::set(id, "common:textures/entity/hero/hero.png");
        remember(id, mark(1, 1));
        assert!(crate::draw::has_order(id) && crate::skin::has(id) && crate::crowd::has(id));
        remember(id, next);
        assert!(!crate::draw::has_order(id) && !crate::skin::has(id) && !crate::crowd::has(id));
    }
}
