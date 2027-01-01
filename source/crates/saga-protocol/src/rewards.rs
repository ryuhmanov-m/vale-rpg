//! Контракт пачки наград `saga:view["rewards"]` между `engine` и `ui`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Вид строки награды в углу экрана.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewardKind {
    Gold,
    Xp,
    Item,
    #[default]
    #[serde(other)]
    Other,
}

/// Одна строка награды `{kind, text}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewardItemDto {
    #[serde(default)]
    pub kind: RewardKind,
    #[serde(default)]
    pub text: String,
}

impl RewardItemDto {
    pub fn new(kind: RewardKind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into() }
    }
}

/// Пачка наград `{seq, items}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewardsDto {
    pub seq: u64,
    #[serde(default)]
    pub items: Vec<RewardItemDto>,
}

impl RewardsDto {
    pub fn new(seq: u64, items: Vec<RewardItemDto>) -> Self {
        Self { seq, items }
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rewards_dto_matches_exact_wire_format() {
        let dto = RewardsDto::new(
            1,
            vec![
                RewardItemDto::new(RewardKind::Gold, "+15 з."),
                RewardItemDto::new(RewardKind::Xp, "+50 опыта"),
                RewardItemDto::new(RewardKind::Item, "+ Хлеб ×2"),
            ],
        );
        let wire = dto.to_value();
        assert_eq!(
            wire,
            json!({
                "seq": 1,
                "items": [
                    {"kind": "gold", "text": "+15 з."},
                    {"kind": "xp", "text": "+50 опыта"},
                    {"kind": "item", "text": "+ Хлеб ×2"}
                ]
            })
        );
        assert_eq!(RewardsDto::from_value(&wire), Some(dto));

        // Незнакомый вид награды не ломает разбор.
        let future = RewardsDto::from_value(&json!({
            "seq": 2,
            "items": [{"kind": "reputation", "text": "+1 слава"}]
        }))
        .unwrap();
        assert_eq!(future.items[0].kind, RewardKind::Other);
        assert_eq!(RewardsDto::from_value(&json!(null)), None);
    }
}
