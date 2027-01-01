//! Контракт команд `saga ui <json>` от `ui` (и сценариев `smoke.py` / `stories/`) к `engine`.

use saga_ids::{ItemId, QuestId, SpellId};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

fn is_false(v: &bool) -> bool {
    !*v
}

/// Сериализует целые значения как целое JSON-число (`1`, `-1`, `0`), дробные как `f32`.
/// Сохраняет точное равенство `json!({"do": "quick_cast", "fwd": 1, "strafe": -1})`.
fn serialize_axis<S>(v: &f32, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let x = if v.is_finite() { *v } else { 0.0 };
    if x.fract() == 0.0 && (-128.0..=127.0).contains(&x) { serializer.serialize_i32(x as i32) } else { serializer.serialize_f32(x) }
}

fn deserialize_axis<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Value::deserialize(deserializer)?;
    Ok(v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0) as f32)
}

/// Действия над предметом в окне вещей (`{"do": "item", "act": ...}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemAct {
    Use,
    Equip,
    Unequip,
    Drop,
    Panel,
    Left,
}

impl ItemAct {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Use => "use",
            Self::Equip => "equip",
            Self::Unequip => "unequip",
            Self::Drop => "drop",
            Self::Panel => "panel",
            Self::Left => "left",
        }
    }

    pub fn from_wire_str(s: &str) -> Option<Self> {
        match s {
            "use" => Some(Self::Use),
            "equip" => Some(Self::Equip),
            "unequip" => Some(Self::Unequip),
            "drop" => Some(Self::Drop),
            "panel" => Some(Self::Panel),
            "left" => Some(Self::Left),
            _ => None,
        }
    }
}

/// Действия на вкладке чар (`{"do": "spell", "act": ...}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellAct {
    Panel,
    Clear,
    Quick,
}

impl SpellAct {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Clear => "clear",
            Self::Quick => "quick",
        }
    }
}

/// Действия в окне сундука (`{"do": "chest", "act": ...}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChestAct {
    Take,
    Put,
}

impl ChestAct {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Put => "put",
        }
    }
}

/// Действия в игре в кости (`{"do": "dice", "act": ...}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiceAct {
    Bet,
    Reroll,
    Keep,
    Again,
}

impl DiceAct {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bet => "bet",
            Self::Reroll => "reroll",
            Self::Keep => "keep",
            Self::Again => "again",
        }
    }
}

/// Типизированная команда протокола `saga ui <json>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum UiCommand {
    NewGame,
    Stand,
    Close {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
    },
    Hero {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
    },
    Cast,
    QuickCast {
        #[serde(default, serialize_with = "serialize_axis", deserialize_with = "deserialize_axis")]
        fwd: f32,
        #[serde(default, serialize_with = "serialize_axis", deserialize_with = "deserialize_axis")]
        strafe: f32,
    },
    Next,
    Back,
    Choose {
        #[serde(default)]
        spell: SpellId,
    },
    Answer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
    },
    Buy {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
    },
    Sell {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
        #[serde(default, skip_serializing_if = "is_false")]
        stolen: bool,
    },
    /// Явный алиас продажи краденого (помимо `Sell { stolen: true }`).
    SellStolen {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
    },
    Learn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
    },
    Track {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        quest: QuestId,
    },
    Item {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        act: ItemAct,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bag: Option<u32>,
        #[serde(default)]
        item: ItemId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u32>,
    },
    Spell {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        act: SpellAct,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spell: Option<SpellId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u32>,
        #[serde(default, skip_serializing_if = "is_false")]
        off: bool,
    },
    Chest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<i64>,
        act: ChestAct,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<Vec<usize>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bag: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<ItemId>,
    },
    Pick {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        dir: i64,
    },
    Steal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
    },
    Dice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        act: DiceAct,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n: Option<u64>,
    },
    Book {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        delta: i64,
    },
    Cook {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        n: i64,
    },
}

impl UiCommand {
    pub fn window_id(&self) -> Option<i64> {
        match self {
            Self::Close { id }
            | Self::Hero { id }
            | Self::Answer { id, .. }
            | Self::Buy { id, .. }
            | Self::Sell { id, .. }
            | Self::SellStolen { id, .. }
            | Self::Learn { id, .. }
            | Self::Track { id, .. }
            | Self::Item { id, .. }
            | Self::Spell { id, .. }
            | Self::Chest { id, .. }
            | Self::Pick { id, .. }
            | Self::Steal { id, .. }
            | Self::Dice { id, .. }
            | Self::Book { id, .. }
            | Self::Cook { id, .. } => *id,
            Self::NewGame | Self::Stand | Self::Cast | Self::QuickCast { .. } | Self::Next | Self::Back | Self::Choose { .. } => None,
        }
    }

    pub fn set_window_id(&mut self, new_id: Option<i64>) {
        match self {
            Self::Close { id }
            | Self::Hero { id }
            | Self::Answer { id, .. }
            | Self::Buy { id, .. }
            | Self::Sell { id, .. }
            | Self::SellStolen { id, .. }
            | Self::Learn { id, .. }
            | Self::Track { id, .. }
            | Self::Item { id, .. }
            | Self::Spell { id, .. }
            | Self::Chest { id, .. }
            | Self::Pick { id, .. }
            | Self::Steal { id, .. }
            | Self::Dice { id, .. }
            | Self::Book { id, .. }
            | Self::Cook { id, .. } => *id = new_id,
            Self::NewGame | Self::Stand | Self::Cast | Self::QuickCast { .. } | Self::Next | Self::Back | Self::Choose { .. } => {}
        }
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn from_json_str(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_ui_commands_round_trip_with_wire_compatibility() {
        let cases: Vec<(UiCommand, Value)> = vec![
            (UiCommand::NewGame, json!({"do": "new_game"})),
            (UiCommand::Stand, json!({"do": "stand"})),
            (UiCommand::Close { id: None }, json!({"do": "close"})),
            (UiCommand::Close { id: Some(5) }, json!({"do": "close", "id": 5})),
            (UiCommand::Hero { id: None }, json!({"do": "hero"})),
            (UiCommand::Hero { id: Some(7) }, json!({"do": "hero", "id": 7})),
            (UiCommand::Cast, json!({"do": "cast"})),
            (UiCommand::QuickCast { fwd: 1.0, strafe: -1.0 }, json!({"do": "quick_cast", "fwd": 1, "strafe": -1})),
            (UiCommand::Next, json!({"do": "next"})),
            (UiCommand::Back, json!({"do": "back"})),
            (UiCommand::Choose { spell: SpellId::new("common:ember") }, json!({"do": "choose", "spell": "common:ember"})),
            (UiCommand::Answer { id: Some(10), n: -1 }, json!({"do": "answer", "id": 10, "n": -1})),
            (UiCommand::Buy { id: Some(11), n: 1, count: Some(2) }, json!({"do": "buy", "id": 11, "n": 1, "count": 2})),
            (UiCommand::Sell { id: Some(12), n: 0, count: Some(3), stolen: false }, json!({"do": "sell", "id": 12, "n": 0, "count": 3})),
            (
                UiCommand::Sell { id: Some(12), n: 0, count: Some(1), stolen: true },
                json!({"do": "sell", "id": 12, "n": 0, "count": 1, "stolen": true}),
            ),
            (UiCommand::SellStolen { id: Some(12), n: 2, count: Some(1) }, json!({"do": "sell_stolen", "id": 12, "n": 2, "count": 1})),
            (UiCommand::Learn { id: Some(13), n: 2, count: None }, json!({"do": "learn", "id": 13, "n": 2})),
            (
                UiCommand::Track { id: Some(9), quest: QuestId::new("probe:debt_a") },
                json!({"do": "track", "id": 9, "quest": "probe:debt_a"}),
            ),
            (
                UiCommand::Item {
                    id: Some(4),
                    act: ItemAct::Panel,
                    slot: Some(9),
                    bag: None,
                    item: ItemId::new("common:sword_iron"),
                    to: Some(0),
                },
                json!({"do": "item", "id": 4, "act": "panel", "slot": 9, "item": "common:sword_iron", "to": 0}),
            ),
            (
                UiCommand::Item {
                    id: Some(4),
                    act: ItemAct::Left,
                    slot: None,
                    bag: Some(17),
                    item: ItemId::new("common:shield_wood"),
                    to: Some(1),
                },
                json!({"do": "item", "id": 4, "act": "left", "bag": 17, "item": "common:shield_wood", "to": 1}),
            ),
            (
                UiCommand::Spell { id: Some(4), act: SpellAct::Panel, spell: Some(SpellId::new("common:flame")), to: Some(2), off: false },
                json!({"do": "spell", "id": 4, "act": "panel", "spell": "common:flame", "to": 2}),
            ),
            (
                UiCommand::Spell { id: Some(4), act: SpellAct::Clear, spell: None, to: Some(2), off: false },
                json!({"do": "spell", "id": 4, "act": "clear", "to": 2}),
            ),
            (
                UiCommand::Spell { id: Some(4), act: SpellAct::Quick, spell: Some(SpellId::new("common:stream")), to: None, off: true },
                json!({"do": "spell", "id": 4, "act": "quick", "spell": "common:stream", "off": true}),
            ),
            (
                UiCommand::Chest {
                    id: Some(3),
                    state: Some(8),
                    act: ChestAct::Take,
                    slots: Some(vec![0, 2]),
                    slot: None,
                    bag: None,
                    item: None,
                },
                json!({"do": "chest", "id": 3, "state": 8, "act": "take", "slots": [0, 2]}),
            ),
            (
                UiCommand::Chest {
                    id: Some(3),
                    state: Some(8),
                    act: ChestAct::Put,
                    slots: None,
                    slot: None,
                    bag: Some(5),
                    item: Some(ItemId::new("common:bread")),
                },
                json!({"do": "chest", "id": 3, "state": 8, "act": "put", "bag": 5, "item": "common:bread"}),
            ),
            (UiCommand::Pick { id: Some(6), dir: 1 }, json!({"do": "pick", "id": 6, "dir": 1})),
            (UiCommand::Steal { id: Some(6), n: 0 }, json!({"do": "steal", "id": 6, "n": 0})),
            (UiCommand::Dice { id: Some(6), act: DiceAct::Bet, n: Some(1) }, json!({"do": "dice", "id": 6, "act": "bet", "n": 1})),
            (UiCommand::Dice { id: Some(6), act: DiceAct::Reroll, n: Some(0) }, json!({"do": "dice", "id": 6, "act": "reroll", "n": 0})),
            (UiCommand::Dice { id: Some(6), act: DiceAct::Keep, n: None }, json!({"do": "dice", "id": 6, "act": "keep"})),
            (UiCommand::Dice { id: Some(6), act: DiceAct::Again, n: None }, json!({"do": "dice", "id": 6, "act": "again"})),
            (UiCommand::Book { id: Some(6), delta: -1 }, json!({"do": "book", "id": 6, "delta": -1})),
            (UiCommand::Cook { id: Some(6), n: 2 }, json!({"do": "cook", "id": 6, "n": 2})),
        ];

        for (cmd, expected_json) in cases {
            let serialized = cmd.to_value();
            assert_eq!(serialized, expected_json, "serialize mismatch for {cmd:?}");
            let deserialized: UiCommand = serde_json::from_value(expected_json.clone()).unwrap();
            assert_eq!(deserialized, cmd, "deserialize mismatch for {expected_json}");
        }
    }

    #[test]
    fn legacy_and_edge_case_wire_payloads_parse_cleanly() {
        // Старые сценарии smoke/probe без id, с count=0, с отрицательным n, с дробным quick_cast.
        let buy_zero = UiCommand::from_json_str(r#"{"do":"buy","id":1,"n":0,"count":0}"#).unwrap();
        assert_eq!(buy_zero, UiCommand::Buy { id: Some(1), n: 0, count: Some(0) });

        let bad_answer = UiCommand::from_json_str(r#"{"do":"answer","id":2,"n":-9}"#).unwrap();
        assert_eq!(bad_answer, UiCommand::Answer { id: Some(2), n: -9 });

        let quick_default = UiCommand::from_json_str(r#"{"do":"quick_cast"}"#).unwrap();
        assert_eq!(quick_default, UiCommand::QuickCast { fwd: 0.0, strafe: 0.0 });

        let spell_legacy = UiCommand::from_json_str(r#"{"do":"spell","act":"panel","spell":"common:flame","to":2}"#).unwrap();
        assert_eq!(spell_legacy.window_id(), None);

        assert!(UiCommand::from_json_str(r#"{"do":"unknown_action"}"#).is_err());
    }
}
