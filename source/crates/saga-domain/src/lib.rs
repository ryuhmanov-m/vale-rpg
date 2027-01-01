//! Чистое доменное ядро Saga (Bounded Contexts, доменные события и эффекты).
//! Не зависит от Horizon SDK, I/O и сетевого слоя.

pub mod character;
pub mod effects;
pub mod events;
pub mod law;
pub mod magic;

pub use effects::WorldEffect;
pub use events::DomainEvent;
