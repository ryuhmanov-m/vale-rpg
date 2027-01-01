//! Единый реестр имён вложений (OwnerAttachment / Attachment) между модами.
//! По правилу «одна запись — один читатель на клиенте» у каждого клиентского мода своя копия `foes`.

/// Пара `(namespace, name)` для регистрации `OwnerAttachmentType` / `AttachmentType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttachmentKey {
    pub namespace: &'static str,
    pub name: &'static str,
}

impl AttachmentKey {
    pub const fn new(namespace: &'static str, name: &'static str) -> Self {
        Self { namespace, name }
    }
}

pub const SAGA_NAMESPACE: &str = "saga";
pub const CAMERA_NAMESPACE: &str = "saga_camera";
pub const UI_NAMESPACE: &str = "saga_ui";
pub const MOVES_NAMESPACE: &str = "saga_moves";

/// Состояние героя (сохраняется на сервере и переживает смерть).
pub const STATE: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "state");
/// Данные HUD для `saga_ui`.
pub const VIEW: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "view");
/// Активное окно для `saga_ui`.
pub const WINDOW: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "window");
/// ID текущего собеседника для `saga_camera`.
pub const PARTNER: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "partner");
/// Импульсы камеры (рывок, отдача чар) для `saga_camera`.
pub const CAMERA_FX: AttachmentKey = AttachmentKey::new(CAMERA_NAMESPACE, "fx");
/// Признак «без песочницы» и скин героя для клиентской части `engine`.
pub const PLAIN: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "plain");
/// Активные замахи, выстрелы и сотворение чар для `saga_moves`.
pub const SWINGS: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "swings");
/// Враги героя — копия для клиентской части `engine`.
pub const FOES_ENGINE: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "foes");
/// Враги героя — копия для `saga_moves`.
pub const FOES_MOVES: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "foes_moves");
/// Враги героя — копия для `saga_ui`.
pub const FOES_UI: AttachmentKey = AttachmentKey::new(SAGA_NAMESPACE, "foes_ui");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_keys_match_wire_contract() {
        assert_eq!((STATE.namespace, STATE.name), ("saga", "state"));
        assert_eq!((VIEW.namespace, VIEW.name), ("saga", "view"));
        assert_eq!((WINDOW.namespace, WINDOW.name), ("saga", "window"));
        assert_eq!((PARTNER.namespace, PARTNER.name), ("saga", "partner"));
        assert_eq!((CAMERA_FX.namespace, CAMERA_FX.name), ("saga_camera", "fx"));
        assert_eq!((PLAIN.namespace, PLAIN.name), ("saga", "plain"));
        assert_eq!((SWINGS.namespace, SWINGS.name), ("saga", "swings"));
        assert_eq!((FOES_ENGINE.namespace, FOES_ENGINE.name), ("saga", "foes"));
        assert_eq!((FOES_MOVES.namespace, FOES_MOVES.name), ("saga", "foes_moves"));
        assert_eq!((FOES_UI.namespace, FOES_UI.name), ("saga", "foes_ui"));
    }
}
