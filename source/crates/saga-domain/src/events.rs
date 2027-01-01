//! Доменные события, порождаемые чистыми агрегатами и контекстами.

use crate::law::{Offence, PursuitStage};
use saga_ids::{AreaId, Gold, WorldClock};
use serde::{Deserialize, Serialize};

/// События, фиксирующие произошедшие изменения в доменной модели.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DomainEvent {
    OffenceWarned { area: AreaId, offence: Offence, clock: WorldClock },
    FineCharged { area: AreaId, offence: Offence, total_fine: Gold, stage: PursuitStage },
    FinePaid { area: AreaId, paid: Gold },
    ArrestDeferred { area: AreaId, day: u64 },
    PursuitEscalated { area: AreaId, stage: PursuitStage },
    Pardoned { area: AreaId },
}
