# Долина · 0.3.0 · Сборка 0ce9cf-e4876dee

[EN](BUILDING.md) · **RU**

Для игры нужна одна из двух [версий](README.ru.md#первый-запуск). Дальше описано, как проверить файлы, собрать игру у себя или заменить библиотеку Horizon.

[Игра на русском](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/vale-ru.mrpack) · [Код игры](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/vale-source.zip) · [Код библиотеки](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/api-source.tar.xz) · [Контрольные суммы](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.3.0-beta/SHA256SUMS.txt)

## Что входит в выпуск

- В игровом архиве лежат карта, настройки, шейдеры и девять модулей. Возьми `vale-ru.mrpack` для русского первого запуска или `vale.mrpack` для английского. Положи выбранный архив рядом с `rebuild.py`.
- В `vale-source.zip` находятся шесть исполняемых модулей и четыре общие библиотеки. При сборке английского варианта имена и оформление берутся из [отдельной папки](localized/en_us). У обеих версий общие правила игры и полные тексты на двух языках.
- В `api-source.tar.xz` лежат [исходники библиотеки Horizon](https://github.com/horizon-rust/horizon/releases/download/sdk-a397caeaceaf33013856fcc42e439022effa5edb/api-source.tar.xz) для этой версии.

| Часть | Назначение |
|---|---|
| [engine](source/engine) | Герой, жители, задания, законы и поведение животных |
| [ui](source/ui) | Интерфейс, торговля и дневник |
| [camera](source/camera) | Камера и ракурсы в диалогах |
| [moves](source/moves) | Бой, анимации и параметры движения |
| [drops](source/drops) | Вещи на земле |
| [mood/loader](source/mood/loader) | Загрузка оформления и шейдеров |
| [crates](source/crates) | Модель игры, чтение данных, идентификаторы и протокол |

Карта и три модуля данных (`vale`, `common`, `saga_autumn`) берутся из оригинального игрового архива. Если хочешь изучить диалоги, открой `vale-ru.mrpack` как ZIP. Внутри лежит `overrides/horizon-mods/vale.hmod`, тоже ZIP. Диалоги находятся в `data/vale/saga/scene`. Английские переводы находятся в `data/vale/saga/i18n/en_us`. В них есть спойлеры.

## Проверка без компиляции

Если выбрал английский вариант, во всех командах замени `vale-ru.mrpack` на `vale.mrpack`. Из корня распакованного выпуска запусти команду с Python 3.11 или новее. На Windows вместо `python3` можно использовать `py -3`.

```sh
python3 rebuild.py vale-ru.mrpack --check
```

Проверка не обращается к сети. Она сверяет архив, модули, исходники, контрольные суммы исполняемых файлов, встроенные движения и тексты лицензий с [описью](release.json). Запусти её до внесения правок. Файлы проекта, указанные в описи, должны сохранить исходные байты, включая переводы строк.

## Личная сборка

Нужны Python 3.11+, Git, [rustup](https://rustup.rs/) и инструменты сборки Rust для своей системы. Команды проверялись на macOS с Python 3.15. Используй версию инструментов Horizon из этого выпуска. Если она уже установлена, повторная установка не требуется.

```sh
rustup toolchain install 1.99.1 --component rust-src --target wasm32-unknown-unknown
cargo +1.99.1 install --locked --git https://github.com/horizon-rust/horizon --rev a397caeaceaf33013856fcc42e439022effa5edb cargo-horizon-mod
python3 rebuild.py vale-ru.mrpack --output vale-local.mrpack
```

Сборщик работает с временной копией исходников. Для метаданных SDK и зависимостей может потребоваться сеть. По умолчанию модули собираются последовательно. Параметр `--jobs 2` разрешает две одновременные сборки. Выбери новое имя выходного файла. Существующая игра и сохранения не меняются.

## Замена библиотеки Horizon

Библиотека Horizon mod API и её использование подпадают под [GNU LGPL 3.0 или более позднюю версию](LICENSES/LGPL-3.0.txt). Её можно изменить и собрать игру с этой изменённой копией.

1. Возьми `api-source.tar.xz` из комплекта этой версии. Сверь SHA-256 с таблицей ниже.
2. Распакуй архив в отдельную папку `local-api`. В ней должны оказаться `Cargo.toml`, `Cargo.lock` и папка `crates`.
3. Внеси изменения в исходники библиотеки. Передай сборщику путь к распакованной папке.

```sh
mkdir local-api
tar -xJf api-source.tar.xz -C local-api
# Перед следующей командой внеси изменения в local-api/crates.
python3 rebuild.py vale-ru.mrpack --api local-api --output vale-modified.mrpack
```

В этом режиме все шесть модулей собираются с указанной копией библиотеки. Для метаданных и закреплённых зависимостей Horizon по-прежнему использует официальный SDK. Для запуска нужна совместимость с интерфейсом игры. Импортируй полученный файл отдельным экземпляром, выбери `nightly-2026-12-28-a397cae` для Minecraft: Java Edition 26.4.1 и открой «Продолжить» → «Долина».

При чистой компиляции исполняемые файлы могут отличаться побайтно. У локальной версии собственное имя. Для проверки официального выпуска используй исходный архив и его SHA-256.

## Файлы выпуска

| Файл | SHA-256 |
|---|---|
| `vale.mrpack` | `092f6476e934e07f06f169b5851ad8c9e9711cff7cf9bbf77a5e574834c4cd3e` |
| `vale-ru.mrpack` | `3a777d2eb80db651000dcca534e66bd820105f57a1a0af21c75a671c355bf917` |
| `api-source.tar.xz` | `66d2429e1c0f868313935ea331c8106044316211a614193b220df1c4171b2832` |
