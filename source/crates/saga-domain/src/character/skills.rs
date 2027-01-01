//! 13 практических навыков героя: кривая практики (0 → 100+ без жёсткого потолка),
//! кросс-тренировка смежных веток, мягкие пороги учителей (20 / 40 / 60 / 80), вехи (25 / 50 / 75),
//! множители урона и скорости оружия, торговля и бонусы навыков.

use crate::character::stat_value;
use saga_content::data::{Stat, Subject};
use std::collections::BTreeMap;

/// Описание вехи практического навыка (25 / 50 / 75).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MilestoneDef {
    pub at: u32,
    pub text: &'static str,
}

/// Описание одного практического навыка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkillDef {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub stat: &'static str,
    pub cross: &'static [(&'static str, f64)],
    pub teacher_hint: &'static str,
    pub milestones: &'static [MilestoneDef],
}

/// Все 13 практических навыков.
pub const SKILLS: &[SkillDef] = &[
    SkillDef {
        id: "onehand",
        name: "Одноручное оружие",
        about: "Мечи, кинжалы и лёгкие клинки в одной руке.",
        stat: "strength",
        cross: &[],
        teacher_hint: "Учителя боя: Дирк (Подлужье), Рената (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Быстрее серия и отклик (+6% к урону)" },
            MilestoneDef { at: 50, text: "Крит 15% (+35% урона)" },
            MilestoneDef { at: 75, text: "Пробивает 25% брони" },
        ],
    },
    SkillDef {
        id: "twohand",
        name: "Двуручное оружие",
        about: "Топоры, булавы и тяжёлые клинки — мощный удар и сбивание.",
        stat: "strength",
        cross: &[("onehand", 0.25)],
        teacher_hint: "Учителя боя: Торм, Хольгер, Рената.",
        milestones: &[
            MilestoneDef { at: 25, text: "+20% отброс и сбивание" },
            MilestoneDef { at: 50, text: "Тяжёлый удар оглушает цель на 1с" },
            MilestoneDef { at: 75, text: "+20% урона по броне и зверям" },
        ],
    },
    SkillDef {
        id: "dual",
        name: "Два клинка",
        about: "Быстрая серия с двух рук. Попутно ставит руку в одноручном бою.",
        stat: "agility",
        cross: &[("onehand", 0.45)],
        teacher_hint: "Учителя боя: Дирк, Шило, Рената.",
        milestones: &[
            MilestoneDef { at: 25, text: "+15% урон левой рукой" },
            MilestoneDef { at: 50, text: "Каждый 3-й удар вешает кровотечение (3с)" },
            MilestoneDef { at: 75, text: "Ускорение шага после серии" },
        ],
    },
    SkillDef {
        id: "polearm",
        name: "Древковое и посохи",
        about: "Копья и боевые посохи — дальний выпад и удержание дистанции.",
        stat: "endurance",
        cross: &[("twohand", 0.30)],
        teacher_hint: "Учителя: Дирк, Рената, наставники магии.",
        milestones: &[
            MilestoneDef { at: 25, text: "Усиленный отброс с дистанции" },
            MilestoneDef { at: 50, text: "+15% урон по наступающим врагам" },
            MilestoneDef { at: 75, text: "Тяжёлый выпад сбивает замах врага" },
        ],
    },
    SkillDef {
        id: "archery",
        name: "Стрельба из лука",
        about: "Точность и пробивная сила стрел.",
        stat: "perception",
        cross: &[],
        teacher_hint: "Учителя стрельбы: Ивар (Подлужье), Фрида (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Выстрел замедляет цель на 2с" },
            MilestoneDef { at: 50, text: "Натянутый выстрел пробивает 25% защиты" },
            MilestoneDef { at: 75, text: "Скрытный выстрел +35% урона" },
        ],
    },
    SkillDef {
        id: "unarmed",
        name: "Кулачный бой",
        about: "Рукопашная схватка и кулачные споры в трактире.",
        stat: "strength",
        cross: &[],
        teacher_hint: "Учителя силы: Торм (Подлужье), Хольгер (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Оглушающий джеб (сбивает замах)" },
            MilestoneDef { at: 50, text: "Тяжёлый хук сильнее отбрасывает" },
            MilestoneDef { at: 75, text: "+25% к урону в кулачных боях" },
        ],
    },
    SkillDef {
        id: "block",
        name: "Блок и парирование",
        about: "Крепче щит и острее контрудар после отбоя.",
        stat: "endurance",
        cross: &[("onehand", 0.20)],
        teacher_hint: "Учителя боя: Дирк (Подлужье), Рената (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "+20% к контрудару" },
            MilestoneDef { at: 50, text: "Удачное парирование возвращает силы и дыхание" },
            MilestoneDef { at: 75, text: "Держит даже удар крупного зверя без пробоя щита" },
        ],
    },
    SkillDef {
        id: "stealth",
        name: "Скрытность",
        about: "Тише шаг, меньше дальность взгляда врагов и сильнее удар в спину.",
        stat: "agility",
        cross: &[],
        teacher_hint: "Учителя: Ивар (Подлужье), Шило (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Тише шаг при беге" },
            MilestoneDef { at: 50, text: "+25% урон в спину" },
            MilestoneDef { at: 75, text: "Быстрее теряешь преследование в тени" },
        ],
    },
    SkillDef {
        id: "lockpick",
        name: "Взлом замков",
        about: "Тоньше чувство штифтов — отмычки реже ломаются.",
        stat: "perception",
        cross: &[("stealth", 0.15)],
        teacher_hint: "Учитель: Шило (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "1 промах на замок не ломает отмычку" },
            MilestoneDef { at: 50, text: "Шире окно успеха" },
            MilestoneDef { at: 75, text: "Отмычка почти не ломается" },
        ],
    },
    SkillDef {
        id: "pickpocket",
        name: "Карманная кража",
        about: "Ловче пальцы и выше шанс обобрать прохожего незаметно.",
        stat: "agility",
        cross: &[("stealth", 0.35)],
        teacher_hint: "Учитель: Шило (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Меньше подозрения при неудаче" },
            MilestoneDef { at: 50, text: "+20% добычи монет" },
            MilestoneDef { at: 75, text: "Мгновенная оценка ценности кармана" },
        ],
    },
    SkillDef {
        id: "alchemy",
        name: "Травничество и варка",
        about: "Сбор трав, приготовление пищи, зелья и масла на клинок.",
        stat: "intellect",
        cross: &[],
        teacher_hint: "Учителя: Агна (Подлужье), Ингра (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "+2 удара у масел на клинок" },
            MilestoneDef { at: 50, text: "Зелья действуют на 30% дольше" },
            MilestoneDef { at: 75, text: "Шанс не потратить траву при варке" },
        ],
    },
    SkillDef {
        id: "barter",
        name: "Торговля",
        about: "Ниже цены в лавках и выше выручка за добычу.",
        stat: "speech",
        cross: &[],
        teacher_hint: "Учителя речи: Шило и Рената (город).",
        milestones: &[
            MilestoneDef { at: 25, text: "Лучше выкуп трофеев" },
            MilestoneDef { at: 50, text: "Мягче скидка даже при мелкой вире" },
            MilestoneDef { at: 75, text: "Доступ к лучшей цене у всех лавочников" },
        ],
    },
    SkillDef {
        id: "sorcery",
        name: "Общее колдовство",
        about: "Общая выучка чар: экономит ману и расширяет её запас.",
        stat: "intellect",
        cross: &[],
        teacher_hint: "Наставники школ магии, Агна и Ингра.",
        milestones: &[
            MilestoneDef { at: 25, text: "Быстрее восстановление после каста" },
            MilestoneDef { at: 50, text: "Чары реже срываются" },
            MilestoneDef { at: 75, text: "Долг маны бьёт мягче по своему здоровью" },
        ],
    },
];

pub fn find_skill(id: &str) -> Option<&'static SkillDef> {
    SKILLS.iter().find(|s| s.id == id)
}

pub fn cap_of(caps: &BTreeMap<String, u8>, id: &str) -> u8 {
    caps.get(id).copied().unwrap_or(20).clamp(20, 80)
}

pub fn practice_value(practices: &BTreeMap<String, f64>, id: &str) -> f64 {
    practices.get(id).copied().unwrap_or(0.0).max(0.0)
}

pub fn skill_level_f(practices: &BTreeMap<String, f64>, id: &str) -> f64 {
    practice_value(practices, id).floor()
}

pub fn skill_level(practices: &BTreeMap<String, f64>, id: &str) -> u32 {
    skill_level_f(practices, id) as u32
}

pub fn has_milestone(practices: &BTreeMap<String, f64>, id: &str, at: u32) -> bool {
    skill_level(practices, id) >= at
}

/// Старые ступени учителей, которые объединены с `masteries` в окне «Герой».
pub fn is_merged_legacy_skill(id: &str) -> bool {
    matches!(id, "sword" | "bow" | "sleight" | "blade")
}

/// Какой старый стат ступеней учителя относится к данному практическому навыку.
pub fn legacy_skill_for(id: &str) -> &'static [&'static str] {
    match id {
        "onehand" | "twohand" | "dual" | "polearm" | "block" => &["sword", "blade"],
        "archery" => &["bow"],
        "lockpick" | "pickpocket" | "stealth" => &["sleight"],
        _ => &[],
    }
}

pub fn grade_name(grade: u32) -> &'static str {
    match grade {
        0 => "Не обучен",
        1 => "Ученик",
        2 => "Умелец",
        _ => "Мастер",
    }
}

pub fn rank_label(cap: u8) -> &'static str {
    match cap {
        0..=20 => "Самоучка (порог 20)",
        21..=40 => "Подмастерье (порог 40)",
        41..=60 => "Мастер (порог 60)",
        _ => "Грандмастер (порог 80+)",
    }
}

pub fn is_trophy_item(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |p| p.1);
    matches!(
        name,
        "wolf_pelt"
            | "fox_pelt"
            | "bear_pelt"
            | "troll_hide"
            | "deer_antler"
            | "spider_gland"
            | "rat_tail"
            | "snake_venom"
            | "goblin_ear"
            | "raven_feather"
            | "boar_tusk"
            | "boar_hide"
            | "beetle_shell"
            | "feather_hawk"
            | "goblin_totem"
            | "rabbit_hide"
            | "bone"
            | "slime_ball"
            | "spider_eye"
            | "rotten_flesh"
            | "feather"
    ) || name.contains("pelt")
        || name.contains("hide")
        || name.contains("tusk")
        || name.contains("gland")
        || name.contains("venom")
        || name.contains("antler")
}

pub fn bonus_text(id: &str, lvl: f64) -> String {
    let f = |n: f64| format!("{:.1}", n).replace('.', ",");
    let weapon_summary = |style: &str| {
        let dmg = (weapon_damage_mult_for(style, lvl) * 100.0).round() as i64;
        let spd = (weapon_speed_mult_for(style, lvl) * 100.0).round() as i64;
        format!("урон {dmg}%, скорость удара {spd}%")
    };
    match id {
        "onehand" => weapon_summary("onehand"),
        "twohand" => weapon_summary("twohand"),
        "dual" => weapon_summary("dual"),
        "polearm" => weapon_summary("polearm"),
        "archery" => format!("+{}% к урону стрелами", f(lvl * 0.8)),
        "unarmed" => format!("+{} к урону кулаками", f(lvl * 0.12)),
        "block" => format!("+{}% к силе контрудара", f(lvl * 1.2)),
        "stealth" => format!("−{}% заметности, +{}% бэкстаб", f((lvl * 0.4).min(38.0)), f(lvl * 0.6)),
        "lockpick" => format!("+{}% к шансу сохранить отмычку", f((lvl * 0.5).min(45.0))),
        "pickpocket" => format!("+{}% к шансу кражи", f((lvl * 0.5).min(45.0))),
        "alchemy" => format!("+{}% к действию зелий и бинтов", f(lvl * 0.6)),
        "barter" => format!("−{}% на покупку, +{}% к продаже", f((lvl * 0.18).min(18.0)), f((lvl * 0.20).min(20.0))),
        "sorcery" => format!("−{}% расхода маны, +{} к мане", f((lvl * 0.25).min(25.0)), ((lvl / 10.0).floor() * 3.0) as i64),
        _ => String::new(),
    }
}

/// Определяет навык оружия для текущей пары рук.
pub fn weapon_style(weapon: &str, off_weapon: &str) -> &'static str {
    let armed = |id: &str| {
        id.contains("sword")
            || id.contains("dagger")
            || id.contains("axe")
            || id.contains("mace")
            || id.contains("spear")
            || id.contains("staff")
            || id.contains("club")
            || id.contains("knife")
    };
    if !armed(weapon) {
        return "unarmed";
    }
    if weapon.contains("spear") || weapon.contains("staff") {
        return "polearm";
    }
    if weapon.contains("axe") || weapon.contains("mace") || weapon.contains("greatsword") || weapon.contains("twohand") {
        return "twohand";
    }
    if armed(off_weapon) && !off_weapon.contains("shield") && !off_weapon.contains("staff") {
        return "dual";
    }
    "onehand"
}

/// Плавный множитель урона оружием от уровня навыка (0 → 100+):
/// - на 0 ур. новичок бьёт слабее (~0.66), чтобы свинья не падала с 1 сильного удара Ржавым мечом;
/// - плавно доходит до 1.00 к 36 ур.;
/// - выше 36 ур. растёт дальше к мастерству (~1.54+ на 100 ур.).
pub fn weapon_damage_mult_for(style: &str, lvl: f64) -> f64 {
    if !matches!(style, "onehand" | "twohand" | "dual" | "polearm") {
        return 1.0;
    }
    let lvl = lvl.max(0.0);
    let base = if lvl <= 36.0 {
        0.66 + (lvl / 36.0) * 0.34
    } else {
        let rate = match style {
            "onehand" => 0.0075,
            "twohand" => 0.0085,
            "dual" => 0.009,
            "polearm" => 0.0085,
            _ => 0.0,
        };
        1.0 + (lvl - 36.0) * rate
    };
    if style == "onehand" && lvl >= 25.0 { base + 0.06 } else { base }
}

pub fn weapon_damage_mult(practices: &BTreeMap<String, f64>, style: &str) -> f64 {
    weapon_damage_mult_for(style, skill_level_f(practices, style))
}

/// Плавный множитель скорости атаки оружием от уровня навыка (0 → 100+):
/// - на 0 ур. удары заметно тяжелее и медленнее (0.72 от базы);
/// - с каждым уровнем от 0 к 40 скорость плавно растёт до 1.00;
/// - на мастерстве 40–100 продолжает ускоряться (до 1.15 к 100 ур., потолок 1.22).
pub fn weapon_speed_mult_for(style: &str, lvl: f64) -> f64 {
    if !matches!(style, "onehand" | "twohand" | "dual" | "polearm") {
        return 1.0;
    }
    let lvl = lvl.max(0.0);
    if lvl <= 40.0 { 0.72 + (lvl / 40.0) * 0.28 } else { (1.0 + (lvl - 40.0) * 0.0025).min(1.22) }
}

pub fn weapon_speed_mult(practices: &BTreeMap<String, f64>, style: &str) -> f64 {
    weapon_speed_mult_for(style, skill_level_f(practices, style))
}

pub fn unarmed_bonus_for(lvl: f64) -> f32 {
    (lvl.max(0.0) * 0.12) as f32
}

pub fn archery_bonus_for(lvl: f64) -> f64 {
    lvl.max(0.0) * 0.008
}

pub fn block_riposte_mult_for(lvl: f64) -> f64 {
    let lvl = lvl.max(0.0);
    (1.0 + lvl * 0.012) * if lvl >= 25.0 { 1.20 } else { 1.0 }
}

pub fn stealth_notice_mult_for(lvl: f64) -> f64 {
    (1.0 - lvl.max(0.0) * 0.004).clamp(0.62, 1.0)
}

pub fn stealth_backstab_mult_for(lvl: f64) -> f64 {
    let lvl = lvl.max(0.0);
    1.0 + lvl * 0.006 + if lvl >= 50.0 { 0.25 } else { 0.0 }
}

pub fn lockpick_bonus_for(lvl: f64) -> f64 {
    (lvl.max(0.0) * 0.005).min(0.45)
}

pub fn pickpocket_bonus_for(lvl: f64) -> f64 {
    (lvl.max(0.0) * 0.005).min(0.45)
}

pub fn alchemy_mult_for(lvl: f64) -> f64 {
    1.0 + lvl.max(0.0) * 0.006
}

pub fn sorcery_mana_bonus_for(lvl: f64) -> f64 {
    (lvl.max(0.0) / 10.0).floor() * 3.0
}

pub fn sorcery_cost_mult_for(lvl: f64) -> f64 {
    (1.0 - lvl.max(0.0) * 0.0025).clamp(0.75, 1.0)
}

/// Учёт навыков Торговли (включая вехи 25/50/75) и Речи в цене сделки.
pub fn trade_price_for(barter_lvl: f64, speech_stat: f64, base: f64, player_buys: bool, item_id: &str) -> f64 {
    let barter = barter_lvl.max(0.0);
    let speech = (speech_stat - 5.0).max(0.0);
    if player_buys {
        let cap = if barter >= 75.0 { 0.28 } else { 0.22 };
        let milestone_disc = if barter >= 75.0 {
            0.05
        } else if barter >= 50.0 {
            0.03
        } else {
            0.0
        };
        let disc = (barter * 0.0018 + speech * 0.003 + milestone_disc).min(cap);
        (base * (1.0 - disc)).round().max(1.0)
    } else {
        let cap = if barter >= 75.0 { 0.34 } else { 0.25 };
        let trophy = if barter >= 25.0 && is_trophy_item(item_id) { 0.12 } else { 0.0 };
        let top = if barter >= 75.0 { 0.05 } else { 0.0 };
        let bonus = (barter * 0.002 + speech * 0.003 + trophy + top).min(cap);
        (base * (1.0 + bonus)).round().max(base.round().max(1.0))
    }
}

/// Отчёт о начислении практики навыка: какие уровни взяты и выросла ли связанная характеристика.
#[derive(Default, Debug, PartialEq)]
pub struct GainReport {
    pub leveled: Vec<(&'static str, u32)>,
    pub stat_up: Option<(String, i64)>,
}

/// Размер одного шага практики с учётом кривой затухания и мягкого порога учителя (20 / 40 / 60 / 80).
pub fn step_amount(cur: f64, cap: u8, raw: f64) -> f64 {
    if raw <= 0.0 {
        return 0.0;
    }
    let curve = 1.0 / (1.0 + cur * 0.032);
    let soft = if cur >= f64::from(cap) { if cur >= 80.0 { 0.33 / (1.0 + (cur - 80.0) * 0.08) } else { 0.33 } } else { 1.0 };
    raw * curve * soft
}

fn apply_one(
    practices: &mut BTreeMap<String, f64>,
    caps: &BTreeMap<String, u8>,
    stats: &mut BTreeMap<String, f64>,
    stat_defs: &BTreeMap<String, Stat>,
    id: &str,
    raw: f64,
    report: &mut GainReport,
) {
    let Some(def) = find_skill(id) else { return };
    let old = practice_value(practices, id);
    let cap = cap_of(caps, id);
    let delta = step_amount(old, cap, raw);
    if delta <= 0.0 {
        return;
    }
    let new = old + delta;
    practices.insert(id.to_string(), (new * 1000.0).round() / 1000.0);
    let old_lvl = old.floor() as u32;
    let new_lvl = new.floor() as u32;
    if new_lvl > old_lvl {
        report.leveled.push((def.name, new_lvl));
        // Каждые 5 полных уровней навыка — естественный прирост связанной характеристики на +1.
        if new_lvl / 5 > old_lvl / 5
            && let Some(st) = stat_defs.get(def.stat)
        {
            let cur = stat_value(stat_defs, stats, def.stat);
            if cur < st.max {
                let raised = (cur + 1.0).min(st.max);
                stats.insert(def.stat.to_string(), raised);
                report.stat_up = Some((st.name.clone(), raised.round() as i64));
            }
        }
    }
}

/// Начисляет практику по навыку и всем его перекрёстным связям.
pub fn gain_practice(
    practices: &mut BTreeMap<String, f64>,
    caps: &BTreeMap<String, u8>,
    stats: &mut BTreeMap<String, f64>,
    stat_defs: &BTreeMap<String, Stat>,
    id: &str,
    raw: f64,
) -> GainReport {
    let mut report = GainReport::default();
    let Some(def) = find_skill(id) else { return report };
    apply_one(practices, caps, stats, stat_defs, id, raw, &mut report);
    for &(other, share) in def.cross {
        apply_one(practices, caps, stats, stat_defs, other, raw * share, &mut report);
    }
    report
}

fn raise_cap(practices: &mut BTreeMap<String, f64>, caps: &mut BTreeMap<String, u8>, id: &str, cap: u8, bonus: f64) {
    let prev = cap_of(caps, id);
    if cap > prev {
        caps.insert(id.to_string(), cap);
    }
    if bonus > 0.0 {
        let cur = practice_value(practices, id);
        practices.insert(id.to_string(), ((cur + bonus) * 1000.0).round() / 1000.0);
    }
}

/// Когда герой учится у учителя, снимаются пороги замедления (20 → 40 → 60 → 80) для профильных навыков.
pub fn unlock_from_lesson(practices: &mut BTreeMap<String, f64>, caps: &mut BTreeMap<String, u8>, subject: &Subject, new_val: f64) {
    let tier_cap = |v: f64| match v.round() as i64 {
        ..=0 => 20,
        1 => 40,
        2 => 60,
        _ => 80,
    };
    let stat_cap = |v: f64| match v.round() as i64 {
        ..=19 => 40,
        20..=34 => 60,
        _ => 80,
    };
    match subject {
        Subject::Stat(id) => match id.as_str() {
            "sword" => {
                let c = tier_cap(new_val);
                for k in ["onehand", "twohand", "dual", "polearm", "block"] {
                    raise_cap(practices, caps, k, c, 2.0);
                }
            }
            "bow" => raise_cap(practices, caps, "archery", tier_cap(new_val), 3.0),
            "sleight" => {
                let c = tier_cap(new_val);
                for k in ["lockpick", "pickpocket", "stealth"] {
                    raise_cap(practices, caps, k, c, 2.0);
                }
            }
            "hunting" => {
                let c = tier_cap(new_val);
                for k in ["alchemy", "stealth", "archery"] {
                    raise_cap(practices, caps, k, c, 1.5);
                }
            }
            "strength" => {
                let c = stat_cap(new_val);
                raise_cap(practices, caps, "unarmed", c, 1.0);
                raise_cap(practices, caps, "twohand", c, 0.5);
            }
            "agility" => {
                let c = stat_cap(new_val);
                raise_cap(practices, caps, "dual", c, 0.5);
                raise_cap(practices, caps, "stealth", c, 0.5);
            }
            "endurance" => {
                let c = stat_cap(new_val);
                raise_cap(practices, caps, "block", c, 0.5);
                raise_cap(practices, caps, "polearm", c, 0.5);
            }
            "intellect" => {
                let c = stat_cap(new_val);
                raise_cap(practices, caps, "alchemy", c, 1.0);
                raise_cap(practices, caps, "sorcery", c, 1.0);
            }
            "perception" => {
                let c = stat_cap(new_val);
                raise_cap(practices, caps, "archery", c, 0.5);
                raise_cap(practices, caps, "lockpick", c, 1.0);
            }
            "speech" => raise_cap(practices, caps, "barter", stat_cap(new_val), 2.0),
            _ => {}
        },
        Subject::Mastery(_) => raise_cap(practices, caps, "sorcery", tier_cap(new_val), 2.5),
        Subject::Spell(_) => raise_cap(practices, caps, "sorcery", 40, 1.0),
    }
}
