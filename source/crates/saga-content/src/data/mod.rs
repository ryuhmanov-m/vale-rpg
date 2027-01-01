//! Читает содержание игры из файлов `data/<пространство>/saga/<вид>/<имя>.json` всех модов.
//! Ошибка в одном файле пропускает только этот файл и называет его в журнале.

mod fields;
mod load;
pub mod locale;
mod npc;
mod quest;
mod spell;
mod step;
mod story;
mod world;

#[cfg(test)]
mod tests;

pub use load::{Library, Reader, matches, spot_key};
pub use npc::{Activity, Ally, Attack, AttackKind, Chat, Guard, Hour, Lesson, Npc, Pocket, Subject, Ware};
pub use quest::{Answer, Book, GoalLine, Node, On, Quest, QuestStep, Scene, Trigger};
pub use spell::{Focus, Hold, Place, School, Spell};
pub use step::{At, Bolt, Num, Spot, Step, Steps};
pub use story::Story;
pub use world::{Ambience, Area, Beast, Den, Gate, Hospital, House, Lock, Loot, Props, Recipe, Stat};
