//! Компактное описание побочных эффектов мира, возвращаемых доменными сценариями
//! для исполнения тонким ACL-слоем поверх `ServerHost`.

use saga_ids::NpcId;

/// Побочный эффект, который адаптер движка должен применить к миру Horizon.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldEffect {
    TellPlayer { message: String, color: &'static str },
    ActionBar { message: String, color: &'static str },
    NpcSayLine { npc: NpcId, key: &'static str, fallback: &'static str },
    CloseWindow,
    SyncFoes,
    PlaySound { sound: &'static str, volume: f32, pitch: f32 },
}
