//! Окна взлома замка и карманной кражи.
use crate::look::*;
use crate::screen::{Act, Screen};
use crate::trade::item;
use mod_api::ClientHost;
use saga_protocol::locale::tr;

const ORANGE: u32 = 0xFFED_8140;

impl Screen {
    pub fn lockpick(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        let window = self.window.clone();
        let total = int(&window["total"]).clamp(1, 9) as usize;
        let step = (int(&window["step"]).max(0) as usize).min(total);
        let picks = int(&window["picks"]).max(0);
        let last = text(&window["last"]);

        let r = self.panel(
            p,
            [270.0, 154.0],
            text(&window["title"]),
            tr("← → — повернуть   ·   Esc — отойти", "← → to turn   ·   Esc to leave"),
        );

        // Число отмычек в правом верхнем углу, с отступом от крестика закрытия.
        let right = r[0] + r[2] - 16.0;
        let picks_str = format!("×{picks}");
        let px = p.right(&picks_str, [right, r[1] + 3.0], if picks > 1 { TEXT } else { ORANGE });
        item(p, host, "common:lockpick", [px - 22.0, r[1] - 2.0]);

        // Прогресс штифтов слева сверху.
        p.text(&local_format!("Штифты: {step} / {total}", "Pins: {step} / {total}"), [r[0] + 2.0, r[1] + 3.0], DIM);

        // Штифты замка в колодце по центру.
        let well = [r[0], r[1] + 22.0, r[2], 46.0];
        p.frame("well", well);
        let gap = 6.0;
        let pin_w = 18.0;
        let row_w = total as f32 * pin_w + (total.saturating_sub(1)) as f32 * gap;
        let start_x = well[0] + ((well[2] - row_w) / 2.0).floor();
        let base_y = well[1] + 8.0;
        for i in 0..total {
            let x = start_x + i as f32 * (pin_w + gap);
            let done = i < step;
            let current = i == step;
            // Канал штифта.
            p.d.fill([x, base_y, pin_w, 30.0], 0xD012_0E0A);
            let border = if current {
                GOLD
            } else if done {
                0xFF8A_6534
            } else {
                0xFF3E_3124
            };
            p.d.fill([x, base_y, pin_w, 1.0], border);
            p.d.fill([x, base_y + 29.0, pin_w, 1.0], border);
            p.d.fill([x, base_y, 1.0, 30.0], border);
            p.d.fill([x + pin_w - 1.0, base_y, 1.0, 30.0], border);
            // Сам штифт: пройденный поднят вверх и светится золотом.
            let pin_y = if done { base_y + 3.0 } else { base_y + 13.0 };
            let fill = if done {
                0xFFD4_A24C
            } else if current {
                0xFF9C_7B46
            } else {
                0xFF5A_4936
            };
            p.d.fill([x + 3.0, pin_y, pin_w - 6.0, 14.0], fill);
            p.d.fill([x + 4.0, pin_y + 1.0, pin_w - 8.0, 2.0], if done { BRIGHT } else { 0xFF7A_644B });
        }

        // Отклик от последнего поворота.
        let (msg, color) = match last {
            "click" => (tr("Щёлк… штифт подался", "Click… the pin gives way"), GREEN),
            "jam" => (tr("Не туда — штифты сбросились", "Wrong turn. The pins reset."), GOLD),
            "snap" => (tr("Хруст! Отмычка сломалась", "Snap! Your pick broke."), RED),
            _ => (tr("Нащупай череду поворотов", "Feel out the right sequence"), DIM),
        };
        p.center(msg, [r[0] + r[2] / 2.0, well[1] + well[3] + 7.0], color);

        // Кнопки «Влево» и «Вправо».
        let btn_w = ((r[2] - 10.0) / 2.0).floor();
        let btn_y = well[1] + well[3] + 22.0;
        let btn_h = 22.0;
        for (dir, title) in [(0i64, tr("◄  Влево  (A)", "◄  Left  (A)")), (1i64, tr("(D)  Вправо  ►", "(D)  Right  ►"))]
        {
            let cell = [r[0] + dir as f32 * (btn_w + 10.0), btn_y, btn_w, btn_h];
            self.button(p, cell, title, TEXT, Act::PickDir(dir));
        }
    }

    pub fn pickpocket(&mut self, p: &mut Pen, host: &dyn ClientHost) {
        let window = self.window.clone();
        let rows = list(&window["rows"]);
        const ROW_H: f32 = 24.0;
        let tall = rows.len().clamp(2, 6) as f32 * ROW_H + 84.0;
        let r = self.panel(
            p,
            [330.0, tall],
            text(&window["title"]),
            tr("Щелчок или Enter — вытянуть   ·   Esc — отойти", "Click or Enter to steal   ·   Esc to leave"),
        );

        let watched = window["watched"] == true;
        let note = text(&window["note"]);
        if watched {
            p.text(tr("Кто-то поглядывает в твою сторону", "Someone's watching you"), [r[0] + 2.0, r[1] - 2.0], ORANGE);
        } else if !note.is_empty() {
            let line = p.fit(note, r[2] - 18.0);
            p.text(&line, [r[0] + 2.0, r[1] - 2.0], GREEN);
        } else {
            p.text(tr("Нащупано в кармане", "In their pocket"), [r[0] + 2.0, r[1] - 2.0], GOLD);
        }

        let well = [r[0], r[1] + 10.0, r[2], r[3] - 14.0];
        p.frame("well", well);
        if rows.is_empty() {
            p.center(tr("В карманах пусто.", "Their pockets are empty."), [r[0] + r[2] / 2.0, well[1] + 16.0], FAINT);
            return;
        }
        let acts = rows.iter().map(|g| if g["can"] == true { Act::Steal(int(&g["n"])) } else { Act::Refused }).collect();
        let area = [well[0] + 2.0, well[1] + 2.0, well[2] - 4.0, ((well[3] - 4.0) / ROW_H).floor() * ROW_H];
        for (i, row_r, on) in self.rows(p, 0, area, &vec![ROW_H; rows.len()], acts) {
            let g = &rows[i];
            let can = g["can"] == true;
            item(p, host, text(&g["item"]), [row_r[0] + 2.0, row_r[1] + 3.0]);
            let risk = text(&g["risk"]);
            let risk_color = match text(&g["tone"]) {
                "good" => GREEN,
                "warn" => GOLD,
                "risk" => ORANGE,
                "bad" => RED,
                _ => FAINT,
            };
            let end = row_r[0] + row_r[2] - 6.0;
            let risk = p.fit(risk, row_r[2] * 0.45);
            let start = p.right(&risk, [end, row_r[1] + 8.0], risk_color);
            crate::bag::label(
                p,
                text(&g["name"]),
                [row_r[0] + 24.0, row_r[1] + 2.0],
                start - row_r[0] - 30.0,
                if !can {
                    FAINT
                } else if on {
                    BRIGHT
                } else {
                    TEXT
                },
            );
        }
    }

    pub fn dice(&mut self, p: &mut Pen) {
        let window = self.window.clone();
        let phase = int(&window["phase"]);
        let gold = int(&window["gold"]);
        let bet = int(&window["bet"]);
        let hint = match phase {
            0 => tr("Выбери ставку   ·   Esc — уйти", "Choose a bet   ·   Esc to leave"),
            1 => tr("Щелчок по своей кости — переброс   ·   Esc — уйти", "Click one of your dice to reroll   ·   Esc to leave"),
            _ => tr("Enter — сыграть ещё   ·   Esc — уйти", "Enter to play again   ·   Esc to leave"),
        };
        let r = self.panel(p, [300.0, 178.0], text(&window["title"]), hint);
        let right = r[0] + r[2] - 16.0;
        let gx = p.right(&money(gold), [right, r[1] + 2.0], TEXT) - 9.0;
        p.icon("coin", [gx, r[1] + 2.0]);
        if bet > 0 {
            p.text(&local_format!("Ставка: {}", "Bet: {}", money(bet)), [r[0] + 2.0, r[1] + 2.0], GOLD);
        } else {
            p.text(tr("Две кости, один переброс", "Two dice, one reroll"), [r[0] + 2.0, r[1] + 2.0], DIM);
        }

        let well = [r[0], r[1] + 18.0, r[2], 92.0];
        p.frame("well", well);

        if phase == 0 {
            p.center(tr("Сколько поставишь?", "How much will you bet?"), [well[0] + well[2] / 2.0, well[1] + 18.0], BRIGHT);
            let bets = list(&window["bets"]);
            let count = bets.len().max(1);
            let gap = 8.0;
            let bw = ((well[2] - 24.0 - gap * (count - 1) as f32) / count as f32).floor().min(80.0);
            let row_w = bw * count as f32 + gap * (count - 1) as f32;
            let sx = well[0] + ((well[2] - row_w) / 2.0).floor();
            let by = well[1] + 44.0;
            for (i, b) in bets.iter().enumerate() {
                let stake = int(b);
                let can = gold >= stake;
                let cell = [sx + i as f32 * (bw + gap), by, bw, 24.0];
                let action = if can { Act::DiceBet(i as i64) } else { Act::Refused };
                self.button(p, cell, &local_format!("{} з.", "{} gold", money(stake)), if can { GOLD } else { RED }, action);
            }
            return;
        }

        let pair = |k: &str| {
            let a = list(&window[k]);
            [int(a.first().unwrap_or(&mod_api::serde_json::Value::Null)), int(a.get(1).unwrap_or(&mod_api::serde_json::Value::Null))]
        };
        let mine = pair("mine");
        let theirs = pair("theirs");
        let left_c = (well[0] + well[2] * 0.27).round();
        let right_c = (well[0] + well[2] * 0.73).round();
        p.d.fill([well[0] + well[2] / 2.0, well[1] + 8.0, 1.0, 62.0], RULE);
        p.center(tr("Твои", "You"), [left_c, well[1] + 8.0], GOLD);
        p.center(tr("Соперник", "Opponent"), [right_c, well[1] + 8.0], DIM);

        for (i, &v) in mine.iter().enumerate() {
            let dx = (left_c - 34.0 + i as f32 * 38.0).floor();
            let dy = well[1] + 24.0;
            let box_r = [dx, dy, 30.0, 30.0];
            let over = phase == 1 && inside(box_r, p.mouse);
            draw_die(p, box_r, v, over);
            if phase == 1 {
                self.hit(p, box_r, Act::DiceReroll(i as i64));
            }
        }
        for (i, &v) in theirs.iter().enumerate() {
            let dx = (right_c - 34.0 + i as f32 * 38.0).floor();
            let dy = well[1] + 24.0;
            draw_die(p, [dx, dy, 30.0, 30.0], v, false);
        }
        for (pair, x) in [(mine, left_c), (theirs, right_c)] {
            let sum = pair[0] + pair[1];
            let (label, color) = if pair[0] == pair[1] {
                (local_format!("Дубль · {sum}", "Doubles · {sum}"), GOLD)
            } else {
                (local_format!("Сумма · {sum}", "Total · {sum}"), TEXT)
            };
            p.center(&label, [x, well[1] + 62.0], color);
        }

        let cell = [(r[0] + (r[2] - 130.0) / 2.0).floor(), well[1] + well[3] + 10.0, 130.0, 22.0];
        if phase == 1 {
            p.center(tr("Дубль бьёт любую обычную пару", "Doubles beat any mixed roll"), [r[0] + r[2] / 2.0, well[1] + 77.0], DIM);
            self.button(p, cell, tr("Оставить как есть", "Keep roll"), TEXT, Act::DiceKeep);
        } else {
            let outcome = text(&window["outcome"]);
            let col = if window["result"] == "win" {
                GREEN
            } else if window["result"] == "draw" {
                GOLD
            } else {
                RED
            };
            p.center(outcome, [r[0] + r[2] / 2.0, well[1] + 77.0], col);
            self.button(p, cell, tr("Сыграть ещё", "Play again"), GOLD, Act::DiceAgain);
        }
    }

    pub fn book(&mut self, p: &mut Pen) {
        let window = self.window.clone();
        let page = int(&window["page"]).max(0);
        let pages = int(&window["pages"]).max(1);
        let author = text(&window["author"]);
        let gained = text(&window["gained"]);
        let body = text(&window["text"]);
        let hint = if pages > 1 {
            tr("A / ← — назад   ·   D / → — дальше   ·   Esc — закрыть", "A / ← back   ·   D / → next   ·   Esc to close")
        } else {
            tr("Esc — закрыть", "Esc to close")
        };
        let r = self.panel(p, [340.0, 212.0], text(&window["title"]), hint);
        let counter = local_format!("Стр. {} / {}", "Page {} / {}", page + 1, pages);
        let end = p.right(&counter, [r[0] + r[2] - 16.0, r[1] + 1.0], DIM);
        let by = p.fit(author, end - r[0] - 10.0);
        p.text(&by, [r[0] + 2.0, r[1] + 1.0], GOLD);

        let well = [r[0], r[1] + 14.0, r[2], r[3] - 42.0];
        p.frame("well", well);
        // Сохраняем авторские переносы. Справа остаётся место под прокрутку.
        let lines: Vec<_> = body.lines().flat_map(|line| p.wrap(line, well[2] - 24.0)).map(|l| (l, TEXT)).collect();
        self.description(
            p,
            &format!("{}:{page}", text(&window["title"])),
            [well[0] + 8.0, well[1] + 8.0, well[2] - 14.0, well[3] - 16.0],
            &lines,
        );

        let btn_y = well[1] + well[3] + 6.0;
        if !gained.is_empty() {
            let left = r[0] + if page > 0 { 78.0 } else { 0.0 };
            let right = r[0] + r[2] - if page + 1 < pages { 78.0 } else { 0.0 };
            let line = p.fit(gained, right - left);
            p.center(&line, [(left + right) / 2.0, btn_y + 5.0], GREEN);
        }
        if page > 0 {
            let cell = [r[0], btn_y, 72.0, 18.0];
            self.button(p, cell, tr("◄ Назад", "◄ Back"), TEXT, Act::BookPage(-1));
        }
        if page + 1 < pages {
            let cell = [r[0] + r[2] - 72.0, btn_y, 72.0, 18.0];
            self.button(p, cell, tr("Дальше ►", "Next ►"), TEXT, Act::BookPage(1));
        }
    }
}

fn draw_die(p: &mut Pen, r: Rect, value: i64, over: bool) {
    let bg = if over { 0xFF42_3525 } else { 0xFF2C_2319 };
    let border = if over { GOLD } else { 0xFF8A_6534 };
    p.d.fill(r, bg);
    p.d.fill([r[0], r[1], r[2], 1.0], border);
    p.d.fill([r[0], r[1] + r[3] - 1.0, r[2], 1.0], border);
    p.d.fill([r[0], r[1], 1.0, r[3]], border);
    p.d.fill([r[0] + r[2] - 1.0, r[1], 1.0, r[3]], border);
    let mut pip = |fx: f32, fy: f32| {
        let px = (r[0] + r[2] * fx - 2.0).floor();
        let py = (r[1] + r[3] * fy - 2.0).floor();
        p.d.fill([px, py, 4.0, 4.0], BRIGHT);
    };
    let (l, c, h) = (0.26, 0.50, 0.74);
    match value {
        1 => pip(c, c),
        2 => {
            pip(l, l);
            pip(h, h);
        }
        3 => {
            pip(l, l);
            pip(c, c);
            pip(h, h);
        }
        4 => {
            pip(l, l);
            pip(h, l);
            pip(l, h);
            pip(h, h);
        }
        5 => {
            pip(l, l);
            pip(h, l);
            pip(c, c);
            pip(l, h);
            pip(h, h);
        }
        6 => {
            pip(l, l);
            pip(h, l);
            pip(l, c);
            pip(h, c);
            pip(l, h);
            pip(h, h);
        }
        _ => {}
    }
}
