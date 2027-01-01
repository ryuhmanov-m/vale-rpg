//! Контракт вложения `saga_camera:fx`: импульсы камеры от `engine` к `camera`.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Вид импульса камеры. Незнакомый вид не ломает разбор записи (продвигается только `seq`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraFxKind {
    Dash,
    Cast,
    Ring,
    #[default]
    #[serde(other)]
    Unknown,
}

impl CameraFxKind {
    pub fn from_wire_str(s: &str) -> Self {
        match s {
            "dash" => Self::Dash,
            "cast" => Self::Cast,
            "ring" => Self::Ring,
            _ => Self::Unknown,
        }
    }
}

fn lossy_f32<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Value::deserialize(deserializer)?;
    Ok(v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0) as f32)
}

/// Запись `{seq, kind, strafe, power}` в `saga_camera:fx`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraFxDto {
    pub seq: u64,
    #[serde(default)]
    pub kind: CameraFxKind,
    #[serde(default, deserialize_with = "lossy_f32")]
    pub strafe: f32,
    #[serde(default, deserialize_with = "lossy_f32")]
    pub power: f32,
}

impl CameraFxDto {
    pub fn new(seq: u64, kind: CameraFxKind, strafe: f32, power: f32) -> Self {
        Self { seq, kind, strafe: if strafe.is_finite() { strafe } else { 0.0 }, power: if power.is_finite() { power } else { 0.0 } }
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
    fn camera_fx_round_trip_and_tolerance() {
        let dto = CameraFxDto::new(7, CameraFxKind::Dash, -1.0, 1.0);
        let value = dto.to_value();
        assert_eq!(value, json!({"seq": 7, "kind": "dash", "strafe": -1.0, "power": 1.0}));
        assert_eq!(CameraFxDto::from_value(&value), Some(dto));

        let ring = CameraFxDto::new(2, CameraFxKind::Ring, 0.0, 1.5);
        assert_eq!(CameraFxDto::from_value(&ring.to_value()), Some(ring));

        let cast = CameraFxDto::new(3, CameraFxKind::Cast, 0.0, 0.8);
        assert_eq!(CameraFxDto::from_value(&cast.to_value()), Some(cast));

        // Незнакомый вид сохраняет seq.
        let unknown = CameraFxDto::from_value(&json!({"seq": 9, "kind": "boom"})).unwrap();
        assert_eq!(unknown, CameraFxDto { seq: 9, kind: CameraFxKind::Unknown, strafe: 0.0, power: 0.0 });

        // Отсутствующий seq — невалидная запись.
        assert_eq!(CameraFxDto::from_value(&json!({"kind": "dash"})), None);

        // Нечисловой power не ломает разбор.
        let wild = CameraFxDto::from_value(&json!({"seq": 4, "kind": "dash", "strafe": 40, "power": "x"})).unwrap();
        assert_eq!(wild, CameraFxDto { seq: 4, kind: CameraFxKind::Dash, strafe: 40.0, power: 0.0 });
    }
}
