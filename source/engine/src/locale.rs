//! На локальном сервере Horizon отдаёт тот же словарь, что и окнам клиента.
//! Сохранение и очередь действий при смене языка не переписываются.
use crate::play::ENGINE;
use saga_protocol::locale::is_ru;

pub fn saved(value: &str) -> String {
    ENGINE.editions.read().unwrap().words.saved(value, is_ru()).to_owned()
}
