//! Перевод содержания до разбора сценария. Русский оригинал служит msgid,
//! как в gettext: перестановка сцен не меняет ключей и не сдвигает ответы.
//! Не переводим команды, условия, ключи, ID и значения, от которых зависит игра.
use super::{Library, Reader};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

pub fn catalogue(id: &str) -> bool {
    id.split_once(':').is_some_and(|(_, path)| path.starts_with("i18n/en_us/"))
}

#[derive(Default)]
pub struct Words {
    english: BTreeMap<Arc<str>, Arc<str>>,
    russian: BTreeMap<Arc<str>, Arc<str>>,
}

impl Words {
    /// Для старых заметок и результатов заданий, уже записанных в сохранении.
    pub fn saved<'a>(&'a self, value: &'a str, russian: bool) -> &'a str {
        let map = if russian { &self.russian } else { &self.english };
        map.get(value).map_or(value, AsRef::as_ref)
    }

    fn merge(&mut self, value: &Value) -> Result<(), String> {
        for (source, target) in value.as_object().ok_or("ожидается словарь переводов")? {
            let translated = target.as_str().filter(|s| !s.trim().is_empty()).ok_or("пустой перевод")?;
            if source.trim().is_empty() || translated.chars().any(|c| matches!(c, '\u{0400}'..='\u{052F}')) {
                return Err(format!("проверьте перевод «{source}»"));
            }
            if let Some(previous) = self.english.get(source.as_str()) {
                if previous.as_ref() != translated {
                    return Err(format!("разные переводы «{source}»"));
                }
                continue;
            }
            let ru: Arc<str> = Arc::from(source.as_str());
            let en: Arc<str> = Arc::from(translated);
            self.russian.entry(en.clone()).or_insert_with(|| ru.clone());
            self.english.insert(ru, en);
        }
        Ok(())
    }

    fn render(&self, node: &mut Value, display: bool) {
        match node {
            Value::String(line) if display => {
                if let Some(en) = self.english.get(line.as_str()) {
                    *line = en.to_string();
                }
            }
            Value::Array(elements) => {
                for value in elements {
                    self.render(value, display);
                }
            }
            Value::Object(fields) => {
                for (key, value) in fields {
                    let visible = matches!(
                        key.as_str(),
                        "title"
                            | "author"
                            | "pages"
                            | "goal"
                            | "journal"
                            | "note"
                            | "name"
                            | "about"
                            | "if_text"
                            | "text"
                            | "from"
                            | "say"
                            | "speaker"
                            | "subtitle"
                            | "ranks"
                            | "barks"
                            | "hearsay"
                            | "hearsay_theft"
                            | "hearsay_blow"
                            | "hearsay_entry"
                            | "hearsay_killing"
                            | "refuse"
                            | "refuse_theft"
                            | "refuse_blow"
                            | "refuse_entry"
                            | "refuse_killing"
                            | "greet"
                            | "alarm"
                            | "warn"
                            | "knock"
                            | "inside"
                            | "count"
                            | "requires"
                            | "fear"
                            | "armed"
                            | "forgive"
                            | "stranger"
                            | "no_spell"
                    );
                    if key == "texts"
                        && let Some(texts) = value.as_object_mut()
                    {
                        for text in texts.values_mut() {
                            self.render(text, true);
                        }
                    } else {
                        self.render(value, visible);
                    }
                }
            }
            _ => (),
        }
    }
}

/// Два представления одних ресурсов. Переключение не перезагружает мир и
/// не повторяет вступления, действия, выдачу наград или создание жителей.
#[derive(Default)]
pub struct Editions {
    original: Arc<Library>,
    english: Arc<Library>,
    pub words: Words,
}

impl Editions {
    pub fn select(&self, russian: bool) -> Arc<Library> {
        if russian { self.original.clone() } else { self.english.clone() }
    }
}

pub struct TranslationReader {
    files: std::vec::IntoIter<(String, Vec<u8>)>,
    original: Reader,
    english: Reader,
    words: Words,
    problems: Vec<String>,
    require_english: bool,
}

impl TranslationReader {
    pub fn new(mut files: Vec<(String, Vec<u8>)>) -> Self {
        // Стабильный порядок остальных ресурсов важен для приоритета историй.
        files.sort_by_key(|(id, _)| !catalogue(id));
        Self {
            files: files.into_iter(),
            original: Reader::default(),
            english: Reader::default(),
            words: Words::default(),
            problems: vec![],
            require_english: false,
        }
    }

    /// При проверке выпуска проверяется именно отрендеренный документ.
    /// Иначе строка может быть в словаре, но пропущена загрузчиком нового поля.
    pub fn require_english(&mut self) {
        self.require_english = true;
    }

    /// Декодируем JSON ровно один раз. Большие словари разбираются по одному на такт.
    pub fn advance(&mut self, budget: usize) -> bool {
        for (id, bytes) in self.files.by_ref().take(budget) {
            let mut value = match serde_json::from_slice::<Value>(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    self.problems.push(format!("{id}: {e}"));
                    continue;
                }
            };
            if catalogue(&id) {
                if let Err(e) = self.words.merge(&value) {
                    self.problems.push(format!("{id}: {e}"));
                }
                break;
            }
            self.original.value(&id, &value);
            if self.require_english || !self.words.english.is_empty() {
                self.words.render(&mut value, false);
                if self.require_english
                    && let Some(text) = untranslated(&value)
                {
                    self.problems.push(format!("{id}: остался русский текст «{text}»"));
                }
                self.english.value(&id, &value);
            }
        }
        self.files.len() == 0
    }

    pub fn finish(self) -> Editions {
        let mut original = self.original.finish();
        original.problems.extend(self.problems);
        let original = Arc::new(original);
        let english = if self.words.english.is_empty() {
            original.clone()
        } else {
            let mut en = self.english.finish();
            en.problems.extend(original.problems.iter().filter(|p| !en.problems.contains(p)).cloned().collect::<Vec<_>>());
            Arc::new(en)
        };
        Editions { original, english, words: self.words }
    }
}

fn untranslated(value: &Value) -> Option<&str> {
    match value {
        Value::String(s) if s.chars().any(|c| matches!(c, '\u{0400}'..='\u{052F}')) => Some(s),
        Value::Array(rows) => rows.iter().find_map(untranslated),
        Value::Object(fields) => fields.iter().filter(|(key, _)| !key.starts_with('_')).find_map(|(_, v)| untranslated(v)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn dialogue_shares_source_but_never_changes_actions() {
        let mut words = Words::default();
        words.merge(&json!({"Ночь":"Night","Утро":"Morning"})).unwrap();
        let mut data = json!({"title":"Утро","text":["Ночь"],"if":"Ночь","run":"Утро","to":"Ночь","texts":{"goal":"Утро"}});
        words.render(&mut data, false);
        assert_eq!(data, json!({"title":"Morning","text":["Night"],"if":"Ночь","run":"Утро","to":"Ночь","texts":{"goal":"Morning"}}));
        assert_eq!(words.saved("Ночь", false), "Night");
        assert_eq!(words.saved("Night", true), "Ночь");
        assert_eq!(words.saved("custom", false), "custom");
        assert!(words.merge(&json!({"Ночь":"Day"})).is_err());
        assert!(words.merge(&json!({"Утро":"Утро"})).is_err());
    }
    #[test]
    fn catalogues_can_arrive_after_story_and_language_changes_are_reversible() {
        let mut reader = TranslationReader::new(vec![
            ("x:story/story".into(), json!({"title":"Долина","texts":{"goal":"Цель"}}).to_string().into_bytes()),
            ("x:i18n/en_us/main".into(), json!({"Долина":"The Vale","Цель":"Goal"}).to_string().into_bytes()),
        ]);
        assert!(!reader.advance(1));
        assert!(reader.advance(1));
        let data = reader.finish();
        assert_eq!(data.select(false).text("goal"), "Goal");
        assert_eq!(data.select(true).text("goal"), "Цель");
        assert_eq!(data.select(false).story_id, data.select(true).story_id);
        assert_eq!(data.select(false).story.as_ref().unwrap().title, "The Vale");
    }
    #[test]
    fn check_reports_untranslated_values_and_ignores_editor_notes() {
        let mut words = Words::default();
        words.merge(&json!({"Хорошего дня.":"Good day."})).unwrap();
        let mut doc = json!({"greet":["Хорошего дня."],"_":"Комментарий"});
        words.render(&mut doc, false);
        assert_eq!(untranslated(&doc), None);
        doc["new_field"] = json!("Новая строка");
        assert_eq!(untranslated(&doc), Some("Новая строка"));
    }
}
