//! Контракт вложения `saga:swings` между `engine` и `moves`.
//! Описывает замахи ближнего боя, выстрелы, броски и сотворение чар.

use saga_ids::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Вид действия в записи `saga:swings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwingKind {
    Beast,
    Shoot,
    Punch,
    Cut,
    Chop,
    Thrust,
    Throw,
    Cast,
}

/// Запись одного замаха / выстрела / сотворения чар в массиве `saga:swings`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwingDto {
    pub npc: EntityId,
    pub kind: SwingKind,
    pub start: i64,
    pub hit: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<EntityId>,
    #[serde(default)]
    pub item: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub school: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heft: Option<u8>,
}

impl SwingDto {
    pub fn melee(npc: u32, target: u32, kind: SwingKind, item: impl Into<String>, start: i64, hit: i64) -> Self {
        Self {
            npc: EntityId::new(npc),
            kind,
            start,
            hit,
            target: Some(EntityId::new(target)),
            item: item.into(),
            school: None,
            held: None,
            aim: None,
            released: None,
            body: None,
            heft: None,
        }
    }

    pub fn cast(npc: u32, target: u32, school: impl Into<String>, start: i64, hit: i64, held: Option<bool>) -> Self {
        Self {
            npc: EntityId::new(npc),
            kind: SwingKind::Cast,
            start,
            hit,
            target: Some(EntityId::new(target)),
            item: String::new(),
            school: Some(school.into()),
            held,
            aim: None,
            released: None,
            body: None,
            heft: None,
        }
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
    fn melee_and_beast_swing_round_trip() {
        let mut beast = SwingDto::melee(1, 2, SwingKind::Beast, "", 100, 112);
        beast.body = Some("forest_bear".into());
        beast.heft = Some(2);
        let wire = beast.to_value();
        assert_eq!(
            wire,
            json!({
                "npc": 1,
                "target": 2,
                "kind": "beast",
                "item": "",
                "start": 100,
                "hit": 112,
                "body": "forest_bear",
                "heft": 2
            })
        );
        assert_eq!(SwingDto::from_value(&wire), Some(beast));
    }

    #[test]
    fn bow_shoot_and_cast_round_trip() {
        let mut shoot = SwingDto::melee(7, 9, SwingKind::Shoot, "common:bow_hunter", 200, 214);
        shoot.aim = Some([8.0, 9.0]);
        shoot.released = Some(true);
        let wire = shoot.to_value();
        assert_eq!(
            wire,
            json!({
                "npc": 7,
                "target": 9,
                "kind": "shoot",
                "item": "common:bow_hunter",
                "start": 200,
                "hit": 214,
                "aim": [8.0, 9.0],
                "released": true
            })
        );
        assert_eq!(SwingDto::from_value(&wire), Some(shoot));

        let cast = SwingDto::cast(3, 0, "fire", 50, 70, Some(true));
        let cast_wire = cast.to_value();
        assert_eq!(
            cast_wire,
            json!({
                "npc": 3,
                "target": 0,
                "kind": "cast",
                "school": "fire",
                "item": "",
                "start": 50,
                "hit": 70,
                "held": true
            })
        );
        assert_eq!(SwingDto::from_value(&cast_wire), Some(cast));

        let throw = SwingDto::melee(4, 5, SwingKind::Throw, "minecraft:bowl", 10, 18);
        assert_eq!(SwingDto::from_value(&throw.to_value()), Some(throw));
    }
}
