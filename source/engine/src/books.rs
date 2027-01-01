//! Читаемые книги и записки: открываются со стола или прямо из сумки, могут учить или давать наводку.
use crate::play::{Engine, colored};
use crate::state;
use crate::windows::Window;
use mod_api::serde_json::json;
use mod_api::*;
use saga_protocol::locale::tr;

// Шаг 24 даёт перекрытие открытых участков даже на диагоналях. Вся строка
// занимает один флаг из 37 бит, точно представимый числом сохранения.
const STEP: i32 = 24;
const EDGE: i32 = 18;

fn square([x, _, z]: [f64; 3]) -> [i32; 2] {
    [x, z].map(|c| ((c / f64::from(STEP)).round() as i32).clamp(-EDGE, EDGE))
}

fn remember(s: &mut state::State, [x, z]: [i32; 2]) {
    let line = s.flags.entry(format!("~map:trail:{z}")).or_default();
    *line = (*line as u64 | (1u64 << (x + EDGE))) as f64;
}

fn trail(s: &state::State) -> Vec<[i32; 2]> {
    let mut squares = Vec::new();
    for z in -EDGE..=EDGE {
        let line = s.flag(&format!("~map:trail:{z}")) as u64;
        for x in -EDGE..=EDGE {
            if line & (1u64 << (x + EDGE)) != 0 {
                squares.push([x * STEP, z * STEP]);
            }
        }
    }
    squares
}

fn map_marks(lib: &crate::data::Library, tier: &str, full: bool, explored: &[[i32; 2]]) -> Vec<mod_api::serde_json::Value> {
    let mut marks = Vec::new();
    let mut mark = |spot: &str, name: &str, kind: &str| {
        if let Some(&[x, _, z, _]) = lib.spots.get(spot) {
            marks.push(json!({"spot": spot, "name": name, "x": x, "z": z, "kind": kind}));
        }
    };
    mark("village/center", tr("Подлужье", "Podluzhye"), "town");
    mark("town/bridge", tr("Мост", "Bridge"), "place");
    if tier != "village" {
        if full || explored.iter().any(|&[x, z]| (115..=185).contains(&x) && (-40..=35).contains(&z)) {
            mark("town/square", tr("Высокий Брод", "High Ford"), "town");
        }
        for (spot, name) in [
            ("inn/yard", tr("Три Подковы", "Three Horseshoes")),
            ("apiary/yard", tr("Пасека", "Apiary")),
            ("loggers/camp", tr("Лесорубы", "Loggers")),
            ("river/mill", tr("Мельница", "Mill")),
            ("fishers/pier", tr("Рыбаки", "Fishers")),
            ("swamp/mushrooms", tr("Болото", "Marsh")),
            ("blackwood/heart", tr("Чёрный лес", "Blackwood")),
            ("hills/cave", tr("Холмы", "Hills")),
            ("quarry/pit", tr("Карьер", "Quarry")),
            ("barrows/field", tr("Курганы", "Barrows")),
            ("ruins/heart", tr("Руины", "Ruins")),
            ("tower/foot", tr("Башня", "Tower")),
            ("pass/gate", tr("Снежная застава", "Snow Outpost")),
        ] {
            mark(spot, name, "place");
        }
    }
    if tier == "wilds" {
        for (spot, name) in [
            ("swamp/troll", tr("Тролль", "Troll")),
            ("forest/bear_den", tr("Берлога", "Bear den")),
            ("hills/goblins", tr("Гоблины", "Goblins")),
            ("blackwood/den", tr("Волки", "Wolves")),
            ("barrows/great", tr("Курган", "Barrow")),
            ("oldroad/camp", tr("Разбойники", "Bandits")),
        ] {
            mark(spot, name, "danger");
        }
    }
    marks
}

impl Engine {
    pub fn chart_walk(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        if player.is_spectator(host) != Some(false)
            || player.level(host) != host.level("minecraft:overworld")
            || !self.lib().spots.contains_key("village/center")
        {
            return;
        }
        let Some(pos) = player.entity().position(host) else { return };
        let tile = square(pos);
        if self.live(player.uuid(), |live| live.map_tile.replace(tile) != Some(tile)) {
            state::change(host, player.uuid(), |s| remember(s, tile));
        }
    }

    /// Открывает книгу/записку по её `id` (с проверкой, можно ли получить знание при прочтении).
    pub fn open_book(&self, host: &mut dyn ServerHost, player: PlayerRef, id: &str, page: usize) -> bool {
        let lib = self.lib();
        let Some(book) = lib.books.get(id) else { return false };
        let total = book.pages.len().max(1);
        let page = page.min(total - 1);
        let mut gained = String::new();
        if page + 1 == total {
            let mark = format!("~read:{id}");
            let first = state::change(host, player.uuid(), |s| {
                if s.flag(&mark) > 0.0 {
                    return false;
                }
                s.flags.insert(mark, 1.0);
                if !book.set.is_empty() {
                    s.flags.insert(book.set.clone(), 1.0);
                }
                if !book.stat.is_empty() && book.by != 0.0 {
                    let cur = crate::hero::stat(&lib, s, &book.stat);
                    let top = lib.stats.get(&book.stat).map_or(100.0, |x| x.max);
                    s.stats.insert(book.stat.clone(), (cur + book.by).min(top));
                }
                true
            });
            if first {
                if !book.stat.is_empty() && book.by != 0.0 {
                    let stat_name = lib.stats.get(&book.stat).map_or(book.stat.as_str(), |x| x.name.as_str());
                    gained = format!("{}: {stat_name} +{}", tr("Усвоено", "Learned"), book.by.round() as i64);
                    self.temper(host, player);
                    player.play_sound(host, "minecraft:entity.player.levelup", SoundSource::Players, 0.35, 1.45);
                    let _ = player.action_bar(host, colored(&gained, "#e8c872"));
                } else if !book.set.is_empty() {
                    gained = tr("Заметка сохранена в памяти", "Committed to memory").into();
                    let _ = player.action_bar(host, colored(&gained, "#e8c872"));
                }
            }
        }
        let token = self.open(host, player, Window::Book { id: id.to_string(), page });
        self.publish_window(
            host,
            player,
            json!({
                "id": token,
                "kind": "book",
                "title": book.title,
                "author": book.author,
                "page": page,
                "pages": total,
                "text": book.pages[page],
                "gained": gained,
            }),
        );
        true
    }

    /// Открывает книгу по имени предмета (из сумки или правой кнопкой в руке).
    pub fn open_book_item(&self, host: &mut dyn ServerHost, player: PlayerRef, item_id: &str) -> bool {
        let found = self.lib().books.iter().find(|(_, b)| b.item == item_id).map(|(id, _)| id.clone());
        found.is_some_and(|id| self.open_book(host, player, &id, 0))
    }

    /// Открывает физическую карту местности (купленную или найденную в мире).
    pub fn open_map_item(&self, host: &mut dyn ServerHost, player: PlayerRef, item_id: &str) -> bool {
        let (tier, title) = match item_id {
            "common:map_village" => ("village", tr("Карта округи Подлужья", "Podluzhye and its surroundings")),
            "common:map" => ("vale", tr("Карта Долины", "Map of the Vale")),
            "common:map_wilds" => ("wilds", tr("Охотничья карта пустошей", "Hunter's map of the wilds")),
            _ => return false,
        };
        let pos = player.entity().position(host).unwrap_or([0.0, 70.0, 0.0]);
        let yaw = player.entity().rotation(host).map_or(0.0, |r| f64::from(r[0]));
        let lib = self.lib();
        let extent = lib.story.as_ref().and_then(|story| story.map).map_or(436., |(_, radius)| radius);
        let s = state::load(host, player.uuid());
        // Старая отметка о посещении четверти карты не означает, что герой
        // видел каждый её двор. Полную карту по-прежнему даёт Ингра.
        let full = tier == "wilds" || (tier == "vale" && s.flag("ingra_charted") > 0.);
        let charted = if full { vec!["west", "east", "north", "south"] } else { Vec::new() };
        let mut explored = Vec::new();
        if tier == "vale" && !full {
            explored = trail(&s);
            // Окно можно открыть и между двумя отметками пути.
            explored.push([pos[0].round() as i32, pos[2].round() as i32]);
        }
        let marks = map_marks(&lib, tier, full, &explored);
        player.play_sound(host, "minecraft:item.book.page_turn", SoundSource::Players, 0.75, 1.0);
        let token = self.open(host, player, Window::Map);
        self.publish_window(
            host,
            player,
            json!({
                "id": token,
                "kind": "map",
                "tier": tier,
                "title": title,
                "x": pos[0],
                "z": pos[2],
                "yaw": yaw,
                "extent": extent,
                "explored": explored,
                "charted": charted,
                "marks": marks,
            }),
        );
        true
    }

    pub fn turn_book(&self, host: &mut dyn ServerHost, player: PlayerRef, delta: i64) {
        let Some((_, Window::Book { id, page })) = self.live(player.uuid(), |l| l.window.clone()) else { return };
        let next = if delta < 0 { page.saturating_sub(1) } else { page + 1 };
        player.play_sound(host, "minecraft:item.book.page_turn", SoundSource::Players, 0.5, 1.05);
        self.open_book(host, player, &id, next);
    }
}

#[test]
fn passing_the_mountains_does_not_chart_the_city_or_the_whole_north() {
    let mut state = state::State::default();
    state.flags.insert("~map:east".into(), 1.);
    assert!(trail(&state).is_empty());
    for x in [-436., -393., 436., -436.] {
        remember(&mut state, square([x, 65., 140.]));
    }
    remember(&mut state, square([285., 125., -286.]));
    assert_eq!(trail(&state), [[288, -288], [-432, 144], [-384, 144], [432, 144]]);
    assert_eq!(state.flag("~map:east"), 1.);
}

#[test]
fn map_identifies_a_spot_independently_of_its_caption() {
    let mut lib = crate::data::Library::default();
    lib.spots.insert("village/center".into(), [13., 64., 88., 0.]);
    lib.spots.insert("town/bridge".into(), [32., 64., 14., 0.]);
    for (ru, village, bridge) in [(false, "Podluzhye", "Bridge"), (true, "Подлужье", "Мост")] {
        saga_protocol::locale::set_russian(ru);
        let marks = map_marks(&lib, "village", false, &[]);
        assert_eq!(marks[0]["spot"], "village/center");
        assert_eq!(marks[0]["name"], village);
        assert_eq!(marks[1]["spot"], "town/bridge");
        assert_eq!(marks[1]["name"], bridge);
    }
}
