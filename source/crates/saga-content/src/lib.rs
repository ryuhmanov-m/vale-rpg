//! Чистая модель данных контента Saga: условия, формулы правил и загрузчик/валидатор `saga/*.json`.
//! Не зависит от Horizon SDK и используется как игровым движком (`engine`), так и валидатором (`tools/check`).

pub mod cond;
pub mod data;
pub mod rules;

/// Проверка корректности идентификатора ресурса (`namespace:path` или `path`) по правилам Minecraft/Horizon.
pub(crate) fn is_valid_resource_id(text: &str) -> bool {
    let (namespace, path) = text.split_once(':').unwrap_or(("minecraft", text));
    let namespace = if namespace.is_empty() { "minecraft" } else { namespace };
    namespace != ".." && namespace.bytes().all(valid_id_char) && path.bytes().all(|c| valid_id_char(c) || c == b'/')
}

fn valid_id_char(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c)
}

#[cfg(test)]
mod tests {
    use super::is_valid_resource_id;

    #[test]
    fn validates_resource_identifiers_like_horizon() {
        for good in ["stone", ":stone", "minecraft:stone", "common:place.water", "a:x/y", "a.b:x_1-2", "a:.."] {
            assert!(is_valid_resource_id(good), "{good}");
        }
        for bad in ["..:x", "A:x", "a/b:x", "a:x y", "a:x:y", "a b"] {
            assert!(!is_valid_resource_id(bad), "{bad}");
        }
    }
}
