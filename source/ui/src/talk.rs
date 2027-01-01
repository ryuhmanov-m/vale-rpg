//! Разговор: имя, реплика и ответы поверх тени у нижнего края.
use crate::look::*;
use crate::screen::{Act, Screen};
use saga_protocol::locale::tr;

/// Знаков в секунду: чуть быстрее, чем читают вслух.
const SPEED: u64 = 60;
const LINE: f32 = 11.0;

impl Screen {
    /// Реплика досказана до конца, и есть из чего выбирать.
    pub fn choosing(&self) -> bool {
        self.full && self.page + 1 >= self.pages && !list(&self.window["answers"]).is_empty()
    }

    pub fn can_answer(&self) -> bool {
        !list(&self.window["answers"]).is_empty()
    }

    pub fn talk(&mut self, p: &mut Pen, now: u64) {
        let [w, h] = p.size();
        let wide = (w - 12.0).min(430.0).floor();
        let x = ((w - wide) / 2.0).floor();
        let most = wide - 26.0;
        let per_page = if h < 220.0 { 3 } else { 4 };

        let mut paragraphs: Vec<Vec<String>> = Vec::new();
        for t in list(&self.window["text"]) {
            for part in text(t).split('\n').filter(|t| !t.trim().is_empty()) {
                paragraphs.push(p.wrap(part, most));
            }
        }
        let pages = paginate(&paragraphs, per_page);
        self.pages = pages.len();
        self.page = self.page.min(self.pages - 1);
        let page = &pages[self.page];
        let total: usize = page.iter().map(|l| l.chars().count()).sum();
        let mut typed = (now.saturating_sub(self.since) * SPEED / 1000) as usize;
        if self.full || typed >= total {
            self.full = true;
            typed = total;
        }

        // Ответы: длинные переносятся, строка тогда выше.
        let answers = if self.choosing() { list(&self.window["answers"]).to_vec() } else { Vec::new() };
        let blocks: Vec<Vec<String>> = answers.iter().map(|a| p.wrap(text(&a["text"]), most - 34.0)).collect();
        let body = page.len() as f32 * LINE;
        let head = 16.0 + body;
        let room = (h * 0.46 - head - 16.0).floor().max(28.0);
        let rows = answer_rows(&blocks, room);
        let heights: Vec<f32> = rows.iter().map(|(_, lines)| lines.len() as f32 * LINE + 4.0).collect();
        // Высоты первых коротких ответов может не хватить для следующего длинного.
        let shown = heights.iter().sum::<f32>().min(room);
        let want = head + if answers.is_empty() { 15.0 } else { 7.0 + shown + 9.0 };
        // Новые ответы сразу видны и доступны. Сокращаем панель плавно.
        self.tall = if self.tall <= want + 1. { want } else { want + (self.tall - want) * 0.65 };
        let tall = self.tall.round().min((h * 0.46).ceil().max(want));
        let y = h - tall;

        // Тень набирает плотность к имени, не закрывая мир рамкой.
        let fade_in = (h * 0.14).round().min(52.);
        p.d.fill_gradient([0., y - fade_in, w, fade_in], fade(GRAPHITE, 0.), fade(GRAPHITE, 0.74));
        p.d.fill_gradient([0., y, w, tall], fade(GRAPHITE, 0.74), fade(GRAPHITE, 0.97));
        let left = x + 13.0;
        let mut end = left + most;
        if let Some(hp) = self.health {
            end -= crate::hud::Health::WIDTH;
            hp.plate(p, [end, y - 3.]);
            end -= 9.;
        }
        let name = p.fit(text(&self.window["title"]), end - left);
        p.text(&name, [left, y + 1.], GOLD);
        let rule = left + p.width(&name) + 8.;
        if rule < end {
            p.d.fill([rule, y + 5., end - rule, 1.], fade(BRONZE, 0.4));
        }
        let clip = p.d.push_clip([x + 4., y + 13., wide - 8., tall - 13.]).is_ok();
        let mut at = y + 16.;
        for line in page {
            let part: String = line.chars().take(typed).collect();
            typed -= part.chars().count();
            p.text(&part, [left, at], TEXT);
            at += LINE;
        }

        if answers.is_empty() {
            if self.full {
                self.hint(p, [x + wide - 12.0, y + tall - 14.0], now);
            }
        } else {
            p.d.fill([left, at + 2., most, 1.], fade(BRONZE, 0.5));
            at += 7.0;
            let acts = rows.iter().map(|(i, _)| Act::Answer(answers[*i]["n"].as_i64().unwrap_or(*i as i64))).collect();
            for (i, r, on) in self.rows(p, 0, [left - 4.0, at, most + 8.0, shown], &heights, acts) {
                let (i, lines) = rows[i];
                let mark = text(&answers[i]["mark"]);
                let color = if on {
                    BRIGHT
                } else if mark.is_empty() || mark == "end" {
                    TEXT
                } else {
                    GOLD
                };
                let number = if i < 9 { format!("{}", i + 1) } else { "·".into() };
                p.right(&number, [r[0] + 12.0, r[1] + 3.0], if on { GOLD } else { DIM });
                for (k, line) in lines.iter().enumerate() {
                    p.text(line, [r[0] + 18.0, r[1] + 3.0 + k as f32 * LINE], color);
                }
                if matches!(mark, "trade" | "teach" | "quest" | "end") {
                    p.icon(mark, [r[0] + r[2] - 12.0, r[1] + 3.0]);
                }
            }
        }
        if clip {
            let _ = p.d.pop_clip();
        }
    }

    /// Внизу справа: сколько ещё страниц и чем листать.
    fn hint(&mut self, p: &mut Pen, [x, y]: [f32; 2], now: u64) {
        let bob = if now / 450 % 2 == 0 { 0.0 } else { 1.0 };
        let last = self.page + 1 >= self.pages;
        p.icon("next", [x - 8.0, y + bob]);
        let line = match (last, self.pages) {
            (true, _) => tr("Пробел — закончить", "Space to finish").to_string(),
            (_, n) => local_format!("Пробел — дальше  {}/{n}", "Space to continue  {}/{n}", self.page + 1),
        };
        p.right(&line, [x - 13.0, y], DIM);
    }
}

/// Ответ может быть длиннее всего окна. Любая его часть выбирает тот же ответ.
fn answer_rows(blocks: &[Vec<String>], room: f32) -> Vec<(usize, &[String])> {
    let count = (((room - 4.0) / LINE).floor() as usize).max(1);
    blocks.iter().enumerate().flat_map(|(i, b)| b.chunks(count).map(move |part| (i, part))).collect()
}

#[test]
fn long_answer_keeps_its_number_at_any_scale() {
    let blocks = [vec!["Первая".into(); 19], vec!["Следующая".into()]];
    for room in [28.0, 68.0, 290.0] {
        let rows = answer_rows(&blocks, room);
        assert!(rows.iter().all(|(_, lines)| lines.len() as f32 * LINE + 4.0 <= room));
        assert_eq!(rows.last().unwrap().0, 1);
        assert_eq!(rows.iter().filter(|r| r.0 == 0).map(|r| r.1.len()).sum::<usize>(), 19);
    }
}

/// Делит реплику на страницы, по возможности не разрывая абзац.
fn paginate(paragraphs: &[Vec<String>], most: usize) -> Vec<Vec<String>> {
    let mut pages: Vec<Vec<String>> = vec![Vec::new()];
    for lines in paragraphs {
        let last = pages.last().unwrap();
        if !last.is_empty() && last.len() + lines.len() > most && lines.len() <= most {
            pages.push(Vec::new());
        }
        for line in lines {
            if pages.last().unwrap().len() == most {
                pages.push(Vec::new());
            }
            pages.last_mut().unwrap().push(line.clone());
        }
    }
    pages
}

#[cfg(test)]
mod tests {
    #[test]
    fn paragraphs_stay_whole_when_they_fit() {
        let p = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        let sizes = |ps: &[Vec<String>]| super::paginate(ps, 4).iter().map(Vec::len).collect::<Vec<_>>();
        assert_eq!(sizes(&[p(3), p(2)]), [3, 2]);
        assert_eq!(sizes(&[p(1), p(3), p(1)]), [4, 1]);
        assert_eq!(sizes(&[p(9)]), [4, 4, 1]);
        assert_eq!(sizes(&[]), [0]);
    }
}
