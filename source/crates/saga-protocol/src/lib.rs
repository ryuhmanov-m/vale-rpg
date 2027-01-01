//! Published Language (единый контракт проволочного JSON и имён вложений)
//! между модами `engine`, `ui`, `camera` и `moves`.
//! Сохраняет 100% обратную совместимость с существующим JSON-протоколом и `saga ui <json>`.

pub mod attachments;
pub mod camera_fx;
pub use saga_ids::locale;
pub mod rewards;
pub mod swings;
pub mod ui_command;

pub use attachments::AttachmentKey;
pub use camera_fx::{CameraFxDto, CameraFxKind};
pub use rewards::{RewardItemDto, RewardKind, RewardsDto};
pub use swings::{SwingDto, SwingKind};
pub use ui_command::{ChestAct, DiceAct, ItemAct, SpellAct, UiCommand};

/// Временная поправка к скорости при еде из сумки. Пока она действует, камера не включает бег.
pub const MEAL_PACE: &str = "saga:meal";
