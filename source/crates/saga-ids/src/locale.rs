//! Язык текущего экземпляра одиночной игры. У клиента и сервера раздельные
//! Wasm-модули. Идентификаторы данных и сохранений от языка не зависят.

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_arch = "wasm32")]
static RUSSIAN: AtomicBool = AtomicBool::new(false);

// Нативные сценарии проверяют исходные русские строки. Изменение языка
// в одном тесте не должно влиять на параллельный тест.
#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static RUSSIAN: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub fn is_ru() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        RUSSIAN.load(Ordering::Relaxed)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        RUSSIAN.get()
    }
}

pub fn set_russian(ru: bool) {
    #[cfg(target_arch = "wasm32")]
    RUSSIAN.store(ru, Ordering::Relaxed);
    #[cfg(not(target_arch = "wasm32"))]
    RUSSIAN.set(ru);
}

pub fn tr<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if is_ru() { ru } else { en }
}

/// Отделка хранится в уже выданных вещах. Ранее в неё записывалось русское
/// название; один и тот же предмет должен читаться на обоих языках.
pub fn finish(label: &str) -> &str {
    const FINISHES: &[(&str, &str)] = &[
        ("Удобный хват", "Comfortable grip"),
        ("Литое навершие", "Cast pommel"),
        ("Тонкая заточка", "Fine edge"),
        ("Точный баланс", "Well balanced"),
        ("Лёгкое древко", "Light stave"),
        ("Гибкие плечи", "Flexible limbs"),
        ("Облегчённый лук", "Lightweight bow"),
        ("Крепкая подкладка", "Sturdy lining"),
        ("Мягкая подошва", "Soft soles"),
        ("По мерке", "Tailored fit"),
        ("Усиленная отделка", "Reinforced trim"),
    ];
    FINISHES.iter().find(|&&(ru, en)| label == ru || label == en).map_or(label, |&(ru, en)| tr(ru, en))
}
