# Долина · The Vale

**[Скачать «Долину» для Horizon · 41,8 МиБ](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack)** · [Что нового](https://github.com/ryuhmanov-m/vale-rpg/releases/tag/v0.2.0-beta) · [Сообщить об ошибке](https://github.com/ryuhmanov-m/vale-rpg/issues)

Одиночная ролевая игра на русском языке. Бесплатная бета **0.2.0** от [ryuhmanov-m](https://github.com/ryuhmanov-m) для Horizon и Minecraft Java Edition 26.4.1.

![Мост через реку и башни Высокого Брода](images/bridge.png)

[Видео из игры · 22 секунды без звука](https://raw.githubusercontent.com/ryuhmanov-m/vale-rpg/gh-pages/vale.mp4) · [Обсуждение в сообществе Horizon](https://github.com/horizon-rust/horizon/discussions/32805)

> «А, вот и ноги пожаловали! Мои с утра не держат, а хлеб сам по дворам не ходит».

У пекаря Лоренца три каравая. Один ждут в кузне, второй в корчме, третий у старосты. Можно взять их под мышку и за утро познакомиться с половиной Подлужья. Можно сразу свернуть на тракт.

За рекой видны башни Высокого Брода. У ворот спросят, кто тебя послал. Кому-то хватит слова Дирка, а кто-то приглядится к дыркам на твоей рубахе. А после смены одного из стражников можно вызвать на кулачный бой.

В долине 45 поручений, шесть школ магии, учителя оружия и ремёсел. О делах узнаёшь из разговоров. Дорогу подскажут местные жители, указатели и записи героя. Основная история ещё в работе.

## Первый запуск

1. Нужны своя копия Minecraft Java Edition 26.4.1 и [лаунчер Horizon](https://playhorizon.dev/).
2. Перетащи [vale.mrpack](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack) в лаунчер. При импорте создай отдельный экземпляр.
3. В настройках экземпляра выбери Horizon **`nightly-2026-12-28-a397cae`**.
4. Нажми «Играть», затем «Продолжить» и открой мир «Долина». Карта уже внутри.

**Если играешь в прошлую версию, сохрани её экземпляр.** «Новая игра» и «Начать заново» сбрасывают героя, вещи, золото и дела в выбранном мире.

Проверено на macOS. В [отзывах](https://github.com/ryuhmanov-m/vale-rpg/issues) пригодятся название системы, место в игре и то, что произошло перед ошибкой.

## В Подлужье и за его околицей

| У колодца с утра | Три каравая Лоренца |
|---|---|
| ![Деревня и колодец](images/village.png) | ![Разговор с Лоренцем](images/lorenz.png) |
| **Олень на опушке** | **Городской рынок** |
| ![Олень пасётся у леса](images/deer.png) | ![Рыночная площадь Высокого Брода](images/market.png) |

<details>
<summary>Кузница, вечер в деревне и ночной караул</summary>

![У Торма в кузнице](images/forge.png)
![Подлужье к вечеру](images/evening.png)
![Ночные ворота Высокого Брода](images/gate.png)

</details>

## Управление

| Клавиша | Действие |
|---|---|
| E | Сумка, навыки, чары и дневник |
| 1–9 | Положить вещь или чары на нижнюю панель |
| / | Поиск в сумке |
| Правая кнопка мыши | Заговорить, открыть дверь, собрать траву |
| Левая кнопка мыши | Лёгкий удар мечом. Удерживай для серии |
| Правая кнопка в бою | С мечом без щита — сильный удар. Со щитом — защита |
| F | Защита. Для парирования нажми перед ударом |
| R | Быстрые чары, назначаемые во вкладке «Чары» |
| V, левый Alt, + и − | Сменить плечо, приблизить вид, изменить расстояние до героя |

По умолчанию включён средний профиль «Поздняя осень». Если игре не хватает плавности, попробуй лёгкий профиль. В «Настройках Долины» отдельно регулируется громкость музыки, окружения, людей и зверей.

## Код и авторские права

Код этой версии [можно изучать](source), собирать и менять у себя для личного некоммерческого использования. Можно снимать прохождения, делать обзоры и [предлагать исправления](https://github.com/ryuhmanov-m/vale-rpg/issues). Для продажи, публикации своей версии или использования авторских материалов в другом проекте нужно разрешение автора. Подробности и исключения указаны в [лицензии «Долины»](LICENSE).

В игре используется библиотека Horizon mod API. Библиотека и её использование регулируются GNU LGPL версии 3 или новее. [Пересборка и замена библиотеки](BUILDING.md) · [Лицензии сторонних компонентов](THIRD_PARTY.md).

**Неофициальный проект для Minecraft. Mojang и Microsoft не участвовали в его создании и не одобряли его.**

## English

The Vale is a free single-player RPG in Russian, with a handcrafted starting world, 45 quests and six schools of magic. The main story is still in development. [Download the game](https://github.com/ryuhmanov-m/vale-rpg/releases/download/v0.2.0-beta/vale.mrpack), import it into a fresh Horizon instance for Minecraft Java Edition 26.4.1, and select `nightly-2026-12-28-a397cae`. Choose **«Продолжить»** and open **«Долина»**. Keep older instances if you have existing saves.

[Gameplay video · 22 seconds, silent](https://raw.githubusercontent.com/ryuhmanov-m/vale-rpg/gh-pages/vale.mp4) · [Horizon discussion](https://github.com/horizon-rust/horizon/discussions/32805)

[Source and build instructions](BUILDING.md) · [The Vale Licence](LICENSE) · [Third-party notices](THIRD_PARTY.md)

**Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.**
