//! Запись положения камеры на каждый кадр, для испытаний плавности. Включается, только если в
//! `horizon-mod-data/saga_camera/` лежит файл `trace`; тогда же в `now` лежит последний кадр, а файл `dump` просит сложить всё в `trace.csv`.
use mod_api::*;

#[derive(Default)]
pub struct Trace {
    pub on: bool,
    asked: bool,
    rows: String,
    ticks: u32,
    last: String,
}

impl Trace {
    pub fn tick(&mut self, host: &dyn ClientHost) {
        let path = |p| ConfigPath::new(p).unwrap();
        let files = host.data_files();
        if !self.asked {
            self.asked = true;
            self.on = matches!(files.stat(&path("trace")), Ok(Some(_)));
        }
        self.ticks += 1;
        if self.on && self.ticks % 2 == 0 {
            let _ = files.write(&path("now"), self.last.as_bytes());
        }
        if self.on && self.ticks % 10 == 0 && matches!(files.stat(&path("dump")), Ok(Some(_))) {
            let _ = files.write(&path("trace.csv"), self.rows.as_bytes());
            let _ = files.delete(&path("dump"));
            self.rows.clear();
        }
    }

    pub fn row(&mut self, values: &[f64]) {
        if self.rows.len() < 8 << 20 {
            let line: Vec<String> = values.iter().map(|v| format!("{v:.5}")).collect();
            self.last = line.join(",");
            self.rows += &self.last;
            self.rows.push('\n');
        }
    }
}
