//! Числа из `drops.json`: всё, что меняют на вкус, лежит там.
use mod_api::serde_json::{self, Value};
use std::sync::LazyLock;

pub static TUNE: LazyLock<Tune> = LazyLock::new(|| Tune::read(include_str!("../drops.json")).unwrap());

pub struct Tune {
    pub enabled: bool,
    pub far: f64,
    pub turn: f32,
    pub turn_max: f32,
    pub settle: f32,
    pub hop: f32,
    pub hop_max: f32,
    pub item: f32,
    pub block: f32,
    pub thin: f32,
    size: Vec<(String, f32)>,
    long: Vec<String>,
    shift: Vec<(String, f32)>,
    pile: usize,
    heap_pile: usize,
    heap: Vec<String>,
    pub volume: f32,
    pub hear: f64,
    pub pause: u64,
    what: Vec<(String, String, f32)>,
}

/// `*` в образце — что угодно.
fn like(pattern: &str, id: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == id,
        Some((head, rest)) => id
            .strip_prefix(head)
            .is_some_and(|tail| rest.is_empty() || (0..=tail.len()).any(|i| tail.is_char_boundary(i) && like(rest, &tail[i..]))),
    }
}

fn first(list: &[(String, f32)], id: &str) -> Option<f32> {
    list.iter().find(|(p, _)| like(p, id)).map(|(_, v)| *v)
}

impl Tune {
    pub fn read(text: &str) -> Result<Tune, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let n = |name: &str| v[name].as_f64().ok_or(format!("{name}: нужно число"));
        let names =
            |name: &str| -> Vec<String> { v[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect() };
        let pairs = |name: &str| -> Vec<(String, f32)> {
            v[name].as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_f64()? as f32))).collect()
        };
        let what = v["what"].as_array().into_iter().flatten();
        let what = what.map(|w| Some((w[0].as_str()?.into(), w[1].as_str()?.into(), w[2].as_f64()? as f32))).collect::<Option<_>>();
        Ok(Tune {
            enabled: v["enabled"].as_bool().ok_or("enabled: нужно true или false")?,
            far: n("far")?,
            turn: n("turn")? as f32,
            turn_max: n("turn_max")? as f32,
            settle: n("settle")?.max(1.0) as f32,
            hop: n("hop")? as f32,
            hop_max: n("hop_max")? as f32,
            item: n("item")? as f32,
            block: n("block")? as f32,
            thin: n("thin")? as f32,
            size: pairs("size"),
            long: names("long"),
            shift: pairs("shift"),
            pile: n("pile")? as usize,
            heap_pile: n("heap_pile")? as usize,
            heap: names("heap"),
            volume: n("volume")? as f32,
            hear: n("hear")?,
            pause: n("pause")? as u64,
            what: what.ok_or("what: нужны вещь, звук, высота")?,
        })
    }

    pub fn size(&self, id: &str) -> Option<f32> {
        first(&self.size, id)
    }

    pub fn shift(&self, id: &str) -> f32 {
        first(&self.shift, id).unwrap_or(0.0)
    }

    pub fn long(&self, id: &str) -> bool {
        self.long.iter().any(|p| like(p, id))
    }

    pub fn heap(&self, id: &str) -> bool {
        self.heap.iter().any(|p| like(p, id))
    }

    /// Сколько штук стопки видно на земле.
    pub fn seen(&self, id: &str, count: u32) -> usize {
        let count = count as usize;
        if self.heap(id) {
            return count.min(self.heap_pile);
        }
        let n = match count {
            0..=3 => count,
            4..=16 => 3,
            17..=32 => 4,
            _ => 5,
        };
        n.clamp(1, self.pile.max(1))
    }

    pub fn sound(&self, id: &str) -> Option<(&str, f32)> {
        self.what.iter().find(|w| like(&w.0, id)).map(|w| (w.1.as_str(), w.2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_and_patterns_match() {
        let t = &*TUNE;
        assert!(t.long("common:sword_iron") && t.long("minecraft:iron_axe") && !t.long("common:bread"));
        assert_eq!(t.size("common:coin"), Some(0.34));
        assert_eq!((t.seen("common:coin", 12), t.seen("common:bread", 64), t.seen("common:bread", 1)), (12, 5, 1));
        assert_eq!(t.sound("common:axe_wood").unwrap().1, 0.75);
        assert!(like("*:coin", "common:coin") && !like("*:coin", "common:coins"));
    }
}
