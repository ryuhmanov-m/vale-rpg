# The Vale · v0.2.0-beta · Build 1e02fa-9c1bcbb2

Чтобы поиграть, достаточно [готового архива](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack) и [инструкции по установке](README.md#первый-запуск). Здесь описана проверка кода и сборка собственной копии.

## Что входит в выпуск

- [Игровой архив](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack) содержит готовую карту, настройки, шейдеры и девять модулей. Сохрани его как `vale.mrpack` рядом с `rebuild.py`.
- [Исходники этой версии](https://github.com/ryuhmanov-m/vale-rpg/archive/refs/tags/v0.2.0-beta.zip) содержат все шесть исполняемых модулей и четыре общие библиотеки. При клонировании выбери метку `v0.2.0-beta`.
- [Исходники API Horizon](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/api-source.tar.xz) нужны для изменения самой библиотеки. Это точная копия [архива Horizon](https://github.com/horizon-rust/horizon/releases/download/sdk-a397caeaceaf33013856fcc42e439022effa5edb/api-source.tar.xz) со сгенерированным кодом.

| Часть | Назначение |
|---|---|
| [engine](source/engine) | Герой, жители, задания, законы и поведение животных |
| [ui](source/ui) | Интерфейс, торговля и дневник |
| [camera](source/camera) | Камера и ракурсы в диалогах |
| [moves](source/moves) | Бой, анимации и параметры движения |
| [drops](source/drops) | Вещи на земле |
| [mood/loader](source/mood/loader) | Загрузка оформления и шейдеров |
| [crates](source/crates) | Модель игры, чтение данных, идентификаторы и протокол |

Карта и три модуля данных (`vale`, `common`, `saga_autumn`) берутся из оригинального игрового архива. Если хочешь изучить диалоги, открой `vale.mrpack` как ZIP. Внутри лежит `overrides/horizon-mods/vale.hmod`, тоже ZIP. Диалоги находятся в `data/vale/saga/scene`. В них есть спойлеры.

## Проверка без компиляции

Из корня распакованного выпуска запусти команду с Python 3.11 или новее. На Windows вместо `python3` можно использовать `py -3`.

```sh
python3 rebuild.py vale.mrpack --check
```

Проверка не обращается к сети. Она сверяет архив, модули, исходники, контрольные суммы исполняемых файлов, встроенные движения и тексты лицензий с [описью](release.json). Запусти её до внесения правок. Файлы проекта, указанные в описи, должны сохранить исходные байты, включая переводы строк.

## Личная сборка

Нужны Python 3.11+, Git, [rustup](https://rustup.rs/) и инструменты сборки Rust для своей системы. Команды проверялись на macOS с Python 3.15. Используй версию инструментов Horizon из этого выпуска. Если она уже установлена, повторная установка не требуется.

```sh
rustup toolchain install 1.99.1 --component rust-src --target wasm32-unknown-unknown
cargo +1.99.1 install --locked --git https://github.com/horizon-rust/horizon --rev a397caeaceaf33013856fcc42e439022effa5edb cargo-horizon-mod
python3 rebuild.py vale.mrpack --output vale-local.mrpack
```

Сборщик работает с временной копией исходников. Для метаданных SDK и зависимостей может потребоваться сеть. По умолчанию модули собираются последовательно. Параметр `--jobs 2` разрешает две одновременные сборки. Выбери новое имя выходного файла. Существующая игра и сохранения не меняются.

## Замена библиотеки Horizon

Библиотека Horizon mod API и её использование подпадают под [GNU LGPL 3.0 или более позднюю версию](LICENSES/LGPL-3.0.txt). Её можно изменить и собрать игру с этой изменённой копией.

1. Скачай `api-source.tar.xz` из того же выпуска. Сверь SHA-256 с таблицей ниже.
2. Распакуй архив в отдельную папку `local-api`. В ней должны оказаться `Cargo.toml`, `Cargo.lock` и папка `crates`.
3. Внеси изменения в исходники библиотеки. Передай сборщику путь к распакованной папке.

```sh
mkdir local-api
tar -xJf api-source.tar.xz -C local-api
# Edit local-api/crates before running the next command.
python3 rebuild.py vale.mrpack --api local-api --output vale-modified.mrpack
```

В этом режиме все шесть модулей собираются с указанной копией библиотеки. Для метаданных и закреплённых зависимостей Horizon по-прежнему использует официальный SDK. Для запуска нужна совместимость с интерфейсом игры. Импортируй полученный файл отдельным экземпляром, выбери `nightly-2026-12-28-a397cae` для Minecraft Java Edition 26.4.1 и открой «Продолжить» → «Долина».

При чистой компиляции исполняемые файлы могут отличаться побайтно. У локальной версии собственное имя. Для проверки официального выпуска используй исходный архив и его SHA-256.

## Reference files

| File | SHA-256 |
|---|---|
| `vale.mrpack` | `ce66826856515ff8b4289d29b64198b01b112ebfeb501255ffba950fda5708d1` |
| `api-source.tar.xz` | `66d2429e1c0f868313935ea331c8106044316211a614193b220df1c4171b2832` |

## Rebuilding and relinking in English

Use the source at the **v0.2.0-beta** tag and download `vale.mrpack` from the same release. Keep the original pack as input. It supplies the starting world, data-only modules and settings. From the source root, run `python3 rebuild.py vale.mrpack --check` before modifying the inputs.

Install the toolchain and pinned mod builder with the commands above. Use `python3 rebuild.py vale.mrpack --output vale-local.mrpack` to compile the six WebAssembly modules. To replace the LGPL library, extract `api-source.tar.xz` into `local-api`, edit its source and run `python3 rebuild.py vale.mrpack --api local-api --output vale-modified.mrpack`. The directory supplied to `--api` must contain `crates/horizon-mod-api`. Builds may need network access to the official SDK metadata and Rust dependencies. Use a fresh output filename.

Import the resulting file into a new Horizon instance, select `nightly-2026-12-28-a397cae` and open the included world. Freshly built modules can differ from the official binaries. See [The Vale Licence](LICENSE) and [third-party notices](THIRD_PARTY.md).
