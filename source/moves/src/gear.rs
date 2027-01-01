//! Вещь в руке человека. Житель и противник используют хват игрока, рабочие инструменты видны лишь за работой.
use crate::draw::{Grip, item, put};
use crate::fight::{MIDDLE, RULES};
use crate::rig::Pose;
use crate::rig::*;
use mod_api::*;

pub fn person(host: &dyn Host, kind: &str) -> bool {
    undead(kind) || kind == "common:bandit" || kind.starts_with("common:") && host.entity_type_in_tag(kind, "common:people")
}

pub fn zombie(kind: &str) -> bool {
    matches!(kind, "minecraft:husk" | "minecraft:zombie" | "minecraft:drowned" | "minecraft:zombie_villager")
}

pub fn undead(kind: &str) -> bool {
    zombie(kind)
        || matches!(kind, "minecraft:skeleton" | "minecraft:stray" | "minecraft:wither_skeleton" | "minecraft:bogged" | "minecraft:parched")
}

pub fn lantern(id: &str) -> bool {
    matches!(id, "minecraft:lantern" | "common:lantern")
}

/// Ручка над корпусом фонаря. У ванильной картинки отдельного файла хвата нет.
pub fn lantern_grip(id: &str) -> Grip {
    let grip = Grip::of(id, None);
    if grip.blade.is_some() {
        return grip.times(1.35);
    }
    static RING: std::sync::LazyLock<Grip> = std::sync::LazyLock::new(|| {
        Grip::read(&serde_json::json!({"size":16, "grip":[7.5,2], "blade":[[8.5,2],[13.5,2]], "scale":0.675, "solid":true})).unwrap()
    });
    *RING
}

pub fn is_meal(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |x| x.1);
    matches!(
        name,
        "bread"
            | "apple"
            | "golden_apple"
            | "enchanted_golden_apple"
            | "carrot"
            | "golden_carrot"
            | "potato"
            | "baked_potato"
            | "beetroot"
            | "beef"
            | "porkchop"
            | "mutton"
            | "chicken"
            | "rabbit"
            | "cod"
            | "salmon"
            | "melon_slice"
            | "sweet_berries"
            | "glow_berries"
            | "cookie"
            | "pumpkin_pie"
            | "dried_kelp"
            | "mushroom_stew"
            | "beetroot_soup"
            | "rabbit_stew"
            | "suspicious_stew"
            | "honey_bottle"
            | "milk_bucket"
            | "glass_bottle"
            | "potion"
            | "bowl"
            | "wooden_bowl"
            | "mug"
            | "cup"
            | "tankard"
    ) || name.starts_with("cooked_")
        || name.starts_with("potion_")
        || name.ends_with("_stew")
        || name.ends_with("_soup")
        || name.ends_with("_bottle")
        || name.ends_with("_steak")
        || name.ends_with("_bowl")
        || name.ends_with("_mug")
}

pub fn meal_grip(id: &str) -> Grip {
    let grip = Grip::of(id, None);
    let grip = if grip.blade.is_some() { grip } else { grip.times(0.5 / 0.55) };
    // Объёмная 3D-толщина еды и зелий, чтобы хлеб и стейк не выглядели плоской бумажкой.
    grip.with_thickness(1.2)
}

/// Кулак впереди бедра. Кольцо следует за кистью, а дно всегда под ним.
pub fn carry_lantern(p: &mut Pose) {
    p[10..14].copy_from_slice(&[-16., 3., 13., 42.]);
}

pub fn hanging(hand: Place) -> Place {
    Place { t: hand.t, ..Place::turn([0., -51., 180.]) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gear {
    Weapon(usize),
    Bow,
    Lantern,
    Meal,
    Hammer,
    Broom,
    /// Любая другая вещь: миска, ком грязи в замахе.
    Thing,
    Empty,
}

impl Gear {
    pub fn of(id: &str, job: Option<&str>) -> Self {
        match job {
            Some("sweep") => Self::Broom,
            Some("hammer") => Self::Hammer,
            _ if id.is_empty() => Self::Empty,
            _ if lantern(id) => Self::Lantern,
            Some("eat" | "drink") => Self::Meal,
            _ if is_meal(id) => Self::Meal,
            _ if id.ends_with("bow") || id.contains(":bow_") => Self::Bow,
            _ => RULES.class(id).map_or(Self::Empty, Self::Weapon),
        }
    }

    /// Точка крепления относительно корпуса. На дежурстве кисть свободна для жестов,
    /// а в бою и за работой тот же предмет возвращается в руку.
    pub fn on_back(self, ready: bool, job: Option<&str>) -> Option<Place> {
        if ready || matches!(job, Some("practice" | "polish" | "whittle" | "hammer" | "dig")) {
            return None;
        }
        match self {
            // В draw к хвату лука прибавится bow_at. Кладём дугу поверх колчана, поперёк него.
            Self::Bow => Some(Place::at(2.25, 7.3, 4.85).then(&Place::turn([0., -90., 32.])).then(&Place::turn([-90., 0., 0.]))),
            Self::Weapon(i) if matches!(RULES.classes[i].name.as_str(), "sword" | "dagger") => {
                // Рукоять видна за правым плечом, клинок плашмя спускается к левому бедру.
                Some(Place::at(-5., 0.9, 3.65).then(&Place::turn([90., 0., -34.])).then(&Place::turn([0., 0., 90.])))
            }
            _ => None,
        }
    }

    pub fn stance(self, ready: bool) -> &'static str {
        match self {
            Self::Weapon(i) => {
                let style = &RULES.classes[i].styles[MIDDLE];
                if ready { &style.ready } else { &style.carry }
            }
            Self::Bow => {
                if ready {
                    "ready_bow"
                } else {
                    "carry_bow"
                }
            }
            Self::Hammer => "hammer",
            Self::Broom => "sweep",
            Self::Lantern | Self::Meal | Self::Thing => "idle",
            Self::Empty => {
                if ready {
                    "ready_fist"
                } else {
                    "idle"
                }
            }
        }
    }

    pub fn prepare(self, p: &mut Pose) {
        if let Self::Weapon(i) = self
            && let Some(at) = RULES.classes[i].two
        {
            (p[GRIP], p[GRIP + 1]) = (1., at);
        }
    }

    pub fn length(self, grip: Option<Grip>) -> f32 {
        match self {
            Self::Hammer => 10.,
            Self::Broom => 21.,
            Self::Bow => 9.,
            Self::Weapon(i) => grip.and_then(|g| g.blade).unwrap_or(RULES.classes[i].blade)[1],
            Self::Lantern | Self::Meal | Self::Thing | Self::Empty => 0.,
        }
    }
}

pub fn flinch(pose: &mut Pose, kick: [f32; 2]) {
    pose[0] += kick[0] * 14.;
    pose[2] += kick[1] * 12.;
}

/// Кто носит вещь в руке: люди и двуногие твари. Лишним вещь не помешает, её просто некуда вложить.
pub fn holds(host: &dyn Host, kind: &str) -> bool {
    kind.starts_with("common:") || person(host, kind)
}

/// На сколько блоков поверхность ступеньки/полублока под сидящим выше его ног.
pub fn seat_lift(host: &dyn ClientHost, e: EntityRef) -> Option<f32> {
    let at = e.position(host)?;
    let level = e.level(host)?;
    let y = (at[1] + 0.35).floor() as i32;
    let block = level.block(host, [at[0].floor() as i32, y, at[2].floor() as i32])?;
    let id = block.id(host);
    if !(id.ends_with("_stairs") || id.ends_with("_slab")) {
        return None;
    }
    let lift = (f64::from(y) + 0.5 - at[1]) as f32;
    (0.05..=0.85).contains(&lift).then_some(lift)
}

/// Доля прижатия ступней к полу для позы `sit` на ступеньке: бёдра ложатся на уровень сиденья.
pub fn seat_ground(lift: f32, scale: f32) -> f32 {
    let target_y = 24.0 - lift * 16.0 / scale.max(0.5);
    ((target_y - 12.2) / 7.1).clamp(0.0, 1.0)
}

/// У обычной нежити нет дочернего локтя. Его поворот переносим в плечо цельной руки.
pub fn body(pose: Pose, look: [f32; 2], walks: bool, elbows: bool, length: f32) -> Body {
    body_at(pose, look, if walks { 0. } else { 1. }, elbows, length)
}

pub fn body_at(mut pose: Pose, look: [f32; 2], ground: f32, elbows: bool, length: f32) -> Body {
    if !elbows {
        for i in [10, 14] {
            pose[i] -= pose[i + 3] * 0.55;
            pose[i + 3] = 0.;
        }
        pose[GRIP] = 0.;
    }
    armed(&pose, look, ground, [length, 0.])
}

// В файле хвата ось лука идёт вдоль стрелы, а в позе запястья — вдоль рукояти к верхнему концу дуги.
pub fn bow_at(hand: Place) -> Place {
    hand.then(&Place::turn([90., 0., 0.]))
}

/// В полном натяжении шаг и отдача не должны отклонять ось стрелы.
pub fn draw_weight(p: &Pose) -> f32 {
    ((p[AIM] - 0.3) / 0.7).clamp(0., 1.)
}

/// После выстрела верхний конец лука остаётся над кулаком. Тетива
/// поворачивается к плечу, когда рука опускается к бедру.
pub fn lower_bow(hand: Place, rest: f32) -> Place {
    if rest <= 0. {
        return hand;
    }
    let down = Place::turn([5., -32., 5.]).then(&Place::turn([-90., 0., 0.]));
    let turn = down.blend_angles(hand.angles(), rest).map(f32::to_degrees);
    Place { t: hand.t, ..Place::turn(turn) }
}

/// В модели скелета от локтя до центра костяного кулака 7,2 точки,
/// у человека — пять и ещё одна в сторону. Сохраняем обе точки хвата
/// и плоскость сгиба, подбирая угол для настоящей длины предплечья.
pub fn bone_arms(b: &mut Body, draw: f32) {
    // Длинная рука распрямляется, если чуть отвести плечо с луком
    // назад. Доворачиваем грудь в её осях, не меняя положения стрелы.
    let chest = b.parts[TORSO].then(&Place::about([-4. * draw, -18. * draw, 0.], [0., 12., 0.]));
    b.parts[TORSO] = chest;
    b.parts[HEAD].t = chest.t;
    for i in 0..2 {
        let arm = &mut b.parts[RIGHT_ARM + i];
        arm.t = chest.apply([if i == 0 { -5. } else { 5. }, 2., 0.]);
        let to: [f32; 3] = std::array::from_fn(|j| b.hands[i].t[j] - arm.t[j]);
        let d2 = to.iter().map(|x| x * x).sum::<f32>();
        let bend = -((d2 - 4. * 4. - 7.2 * 7.2) / (2. * 4. * 7.2)).clamp(-1., 1.).acos();
        let palm = arm.dir([0., 4. + 7.2 * bend.cos(), 7.2 * bend.sin()]);
        *arm = Place { t: arm.t, ..swing(palm, to).then(arm) };
        b.bends[i] = bend;
    }
}

/// Жители держат лук слева, тянут правой.
pub fn archer(p: &Pose, look: [f32; 2], walks: bool, elbows: bool) -> Body {
    let mut b = armed(p, look, if walks { 0. } else { 1. }, [0., 9.]);
    if !elbows {
        for (arm, hand) in b.parts[RIGHT_ARM..=LEFT_ARM].iter_mut().zip(b.hands) {
            let to = std::array::from_fn(|i| hand.t[i] - arm.t[i]);
            *arm = Place { t: arm.t, ..swing([0., 1., 0.], to) };
        }
    }
    b
}

/// Прицел вверх и вниз ведём от пояса. С раздельным наклоном от плеч
/// тетива уходила бы из пальцев, когда цель выше лучницы.
pub fn aim_bow(p: &mut Pose, [yaw, pitch]: [f32; 2]) {
    let pull = draw_weight(p);
    let chest = Place::turn([p[0], p[1], p[2]]);
    let tilt = Place::turn([pitch * pull, yaw * pull, 0.]);
    p[..3].copy_from_slice(&tilt.then(&chest).angles().map(f32::to_degrees));
    p[AIM] *= 1. - pull;
}

/// Гоблин держит лук правой лапой. У него нет подвижных локтей, а людская дуга достала бы земли.
/// Направление стрелы берём от выстрела, длину рук и размер лука — из скелета.
pub struct ShortBow {
    arms: [[f32; 3]; 2],
    reach: [f32; 2],
    aim: [f32; 2],
    t: f32,
    pub size: f32,
}

impl ShortBow {
    pub fn new(bones: &crate::beast::Bones, aim: [f32; 2], t: Option<f32>) -> Option<Self> {
        if bones.kin != "two" || bones.find("fore_r").is_some() {
            return None;
        }
        let arms = [bones.find("arm_r")?, bones.find("arm_l")?].map(|i| &bones.list[i]);
        let reach = arms.map(|a| a.hi[1] - 0.8);
        let size = (reach[0].min(reach[1]) / 11.).clamp(0.35, 1.);
        Some(Self { arms: arms.map(|a| a.at), reach, aim, t: t.unwrap_or(0.), size })
    }

    fn lifted(&self) -> f32 {
        ease(self.t / 0.18) * ease((1.06 - self.t) / 0.26)
    }

    /// Наклон короткого лука освобождает место для головы и ушей.
    pub fn grip(&self, hand: Place) -> Place {
        let [yaw, pitch] = self.aim;
        let drawn = Place::turn([pitch, yaw, 0.]).then(&Place::turn([0., 0., 59.])).then(&Place::turn([-90., 0., 0.]));
        let low = Place::turn([-27., 12., -14.]);
        let turn = drawn.blend_angles(low.angles(), self.lifted());
        Place { t: hand.t, ..Place::turn(turn.map(f32::to_degrees)) }
    }

    pub fn shooting(&self, mut pose: Pose, walks: bool) -> Body {
        // Высокая голова гоблина требует встать чуть прямее и сильнее выставить плечо.
        pose[0] -= 6. * self.lifted();
        pose[1] -= 13. * self.lifted();
        aim_bow(&mut pose, self.aim);
        let mut b = body(pose, self.aim, walks, false, 0.);
        // Кисти должны расходиться ровно на натяжение тетивы. Сместим левое плечо
        // на этот вектор: рукоять на пересечении двух сфер с радиусами длин рук.
        let [r, l] = self.arms.map(|p| b.parts[TORSO].dir(p));
        let bow = bow_at(self.grip(Place::ONE));
        let depth = 5.30 + 1.06 * ease((self.t - 0.24) / 0.13) + 2.13 * ease((self.t - 0.41) / 0.15);
        let nock = bow.dir([0., -2.12 * self.size, depth * self.size]);
        let diff = [0, 1, 2].map(|i| l[i] - nock[i] - r[i]);
        let norm = |v: [f32; 3]| v[0].hypot(v[1]).hypot(v[2]).max(1e-4);
        let d = norm(diff);
        let axis = diff.map(|x| x / d);
        let [a, c] = self.reach;
        let along = (a * a + d * d - c * c) / (2. * d);
        let radius = (a * a - along * along).max(0.).sqrt();
        // Передняя точка окружности. Стрела проходит под подбородком.
        let forward = bow.dir([0., 0.61, -1.]);
        let dot = (0..3).map(|i| forward[i] * axis[i]).sum::<f32>();
        let in_plane = [0, 1, 2].map(|i| forward[i] - dot * axis[i]);
        let span = radius / norm(in_plane);
        let grip = [0, 1, 2].map(|i| along * axis[i] + span * in_plane[i]);
        let string = [0, 1, 2].map(|i| grip[i] - diff[i]);
        for (i, to, k) in [(RIGHT_ARM, grip, self.lifted()), (LEFT_ARM, string, self.lifted() * ease((0.82 - self.t) / 0.12))] {
            let arm = &mut b.parts[i];
            let aiming = swing(arm.dir([0., 1., 0.]), to).then(arm);
            let turn = aiming.blend_angles(arm.angles(), k);
            *arm = Place { t: arm.t, ..Place::turn(turn.map(f32::to_degrees)) };
        }
        b
    }
}

/// Рендер от руки не получает состояние использования предмета. Выбираем фазу как у жителя.
pub fn string(stack: &mut ItemStack, id: &str, elapsed: f32) {
    if let Some(model) = crate::draw::bow_model(id, "", pull(elapsed)) {
        set_model(stack, &model);
    }
}

pub fn set_model(stack: &mut ItemStack, model: &str) {
    let _ = stack.set_components(Compound::from([("minecraft:item_model".into(), Tag::String(model.into()))]));
}

pub fn pull(fraction: f32) -> Option<u8> {
    match fraction {
        x if x < 0.25 => None,
        x if x < 0.44 => Some(0),
        x if x < 0.71 => Some(1),
        _ => Some(2),
    }
}

pub struct Held {
    pub gear: Gear,
    pub stack: Option<ItemStack>,
    pub grip: Option<Grip>,
    pub hand: Option<(Place, f32)>,
    pub stowed: bool,
    /// В лапе гоблина людская вещь мельче.
    pub size: f32,
    /// Поперёк плоскости рисунка. Ванильный лук иначе получает толщину плоских мелочей.
    thickness: f32,
}
impl Held {
    pub fn new(gear: Gear, id: &str, stack: Option<ItemStack>) -> Self {
        let grip = match gear {
            Gear::Weapon(i) => Some(Grip::of(id, Some(&RULES.classes[i]))),
            Gear::Lantern => Some(lantern_grip(id)),
            Gear::Meal => Some(meal_grip(id)),
            Gear::Bow | Gear::Thing => Some(Grip::of(id, None)),
            _ => None,
        };
        Self { gear, stack, grip, hand: None, stowed: false, size: 1., thickness: 1. }
    }

    pub fn draw(&self, draw: &mut dyn BlockEntityDrawContext) {
        let Some((hand, scale)) = self.hand else { return };
        draw.push();
        draw.rotate_about([1., 0., 0.], 180., [0.; 3]);
        draw.scale([scale; 3]);
        draw.translate([0., -1.501, 0.]);
        let hand = if self.gear == Gear::Bow && self.grip.is_some_and(|g| g.blade.is_some()) { bow_at(hand) } else { hand };
        put(draw, &hand);
        draw.scale([self.size * self.thickness, self.size, self.size]);
        if let (Some(stack), Some(grip)) = (&self.stack, self.grip) {
            if self.stowed
                && let Some([_, tip]) = grip.blade
                && matches!(self.gear, Gear::Weapon(_))
            {
                // Две кожаные петли прижимают клинок к перевязи. У короткого ножа одна.
                let leather = Some(CubeFace::new("block/brown_wool").with_uv([2., 2., 6., 6.]));
                for at in [6., 11.] {
                    if tip > at + 1. {
                        draw.cube([-1.55, -1.68, -at - 1.2], [0.83, 1.68, -at], [leather; 6], 0xffffff);
                    }
                }
            }
            item(draw, stack, &grip);
        } else {
            // У работников в расписании только название дела. Инструмент не попадает в инвентарь.
            let mut bar = |lo, hi, texture: &'static str| {
                // Координаты бруска уходят за ноль, автоматическая развёртка брала соседнюю картинку атласа.
                draw.cube(lo, hi, [Some(CubeFace::new(texture).with_uv([1., 1., 15., 15.])); 6], 0xffffff);
            };
            match self.gear {
                Gear::Hammer => {
                    bar([-0.5, -0.5, -9.], [0.5, 0.5, 3.], "block/oak_planks");
                    bar([-1.5, -2.5, -10.], [1.5, 2.5, -7.], "block/iron_block");
                }
                Gear::Broom => {
                    // Доводим прутья до земли в каждом кадре взмаха.
                    let len = ((24. - hand.t[1]) / hand.dir([0., 0., -1.])[1].max(0.1)).clamp(7., 21.);
                    bar([-0.5, -0.5, 3. - len], [0.5, 0.5, 6.], "block/oak_planks");
                    bar([-0.8, -1.2, 1. - len], [0.8, 1.2, 4. - len], "block/hay_block_side");
                    bar([-1., -2., -len], [1., 2., 2. - len], "block/hay_block_side");
                }
                _ => {}
            }
        }
        draw.pop();
    }
}

#[test]
fn the_hunter_draws_the_string_and_punches_with_the_free_hand() {
    let pose = |name, t, pitch| {
        let mut p = [0.; N];
        for part in ["idle", Gear::Bow.stance(true), name] {
            crate::clip::clip(part).unwrap().over(&mut p, t, 1.);
        }
        if name == "bow_shoot" {
            aim_bow(&mut p, [0., pitch]);
        }
        body(p, [0., pitch], false, true, Gear::Bow.length(None))
    };
    // В трёх рисунках тетива отходит от рукояти на 5,3, 6,36 и 8,49 точки.
    let shot = crate::watch::Swing {
        heft: 1,
        released: false,
        aim: None,
        npc: 1,
        target: None,
        start: 0,
        hit: 14,
        item: "common:bow_hunter".into(),
        name: "bow_shoot",
    };
    for i in 4..shot.hit {
        let nock = match shot.pull(i) {
            Some(0) => 5.3,
            Some(1) => 6.36,
            Some(2) => 8.49,
            _ => panic!("тетива не натянута"),
        };
        let b = pose(shot.name, shot.moment(i, 0.).unwrap(), 0.);
        let bow = bow_at(b.hands[0]);
        let string = bow.apply([0., -2.12, nock]);
        let miss = (0..3).map(|j| (string[j] - b.hands[1].t[j]).powi(2)).sum::<f32>().sqrt();
        assert!(miss < 2.5, "такт {i}, кисть мимо тетивы на {miss}");
        assert!(bow.dir([0., -1., 0.])[1] < -0.9);
    }
    for pitch in [-30., 30.] {
        let b = pose(shot.name, 0.7, pitch);
        let bow = bow_at(b.hands[0]);
        let string = bow.apply([0., -2.12, 8.49]);
        assert!((0..3).map(|j| (string[j] - b.hands[1].t[j]).powi(2)).sum::<f32>().sqrt() < 2.5);
        assert!((bow.dir([0., 0., -1.])[1] - pitch.to_radians().sin()).abs() < 0.08);
    }
    let b = pose("bow_punch", crate::clip::clip("bow_punch").unwrap().mark("hit").unwrap(), 0.);
    assert!(b.hands[0].t[0] < -7. && b.hands[1].t[2] < -11.);
}

#[test]
fn the_arrow_rest_and_the_string_follow_the_world_aim() {
    for name in ["bow_shoot", "bow", "bow_loose"] {
        let c = crate::clip::clip(name).unwrap();
        let t = match name {
            "bow_shoot" => c.mark("hit").unwrap(),
            "bow" => c.length,
            _ => 0.,
        };
        for yaw in [-78., -30., 0., 60., 105.] {
            for pitch in [-78., -46., -20., 0., 20., 46., 78.] {
                let mut pose = [0.; N];
                c.over(&mut pose, t, 1.);
                let look = [yaw, pitch];
                aim_bow(&mut pose, look);
                let b = body(pose, look, false, true, 9.);
                let bow = bow_at(b.hands[0]);
                let axis = Place::turn([pitch, yaw, 0.]);
                let miss = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
                let direction = miss(axis.dir([0., 0., -1.]), bow.dir([0., 0., -1.]));
                let shelf = miss(Place::about([pitch, yaw, 0.], [0., 12., 0.]).apply([0., 0.68, -11.94]), bow.apply([0., -2.12, 0.]));
                let string = miss(b.hands[1].t, bow.apply([0., -2.12, 8.49]));
                assert!(
                    direction < 0.005 && shelf < 0.15 && string < 0.4,
                    "{name} {look:?} направление {direction} полка {shelf} тетива {string}"
                );
            }
        }
    }
}

#[test]
fn the_string_stays_in_the_fingers_and_the_sight_stays_open() {
    for (t, pull) in [(0.25, 5.30), (0.55, 6.36), (1., 8.49)] {
        let mut p = [0.; N];
        crate::clip::FIRST["bow"].over(&mut p, t, 1.);
        let h = crate::eyes::hands(&p, RULES.eyes_away, true);
        let turn = crate::eyes::aim([p[15], p[16], p[17]]).then(&Place::turn([0., 0., 180.]));
        let bow = Place { t: h.off_item.t, ..turn };
        let string = bow.apply([0., -2.12, pull]);
        let miss = (0..3).map(|i| (string[i] - h.fists[0].t[i]).powi(2)).sum::<f32>().sqrt();
        let [x, y, z] = bow.apply([0., -2.12, pull - 14.6]);
        assert!(miss < 1., "тетива мимо пальцев правой руки на {miss}, фаза {t}");
        assert!(h.off_item.t[0] < 0. && h.fists[0].t[0] > h.off_item.t[0], "лук в левой руке, тетива справа от него");
        assert!(x < 0. && y < 0. && x.hypot(y) > -z * 0.06, "наконечник закрыл прицел, фаза {t}");
        assert!(bow.apply([0., -12.6, 2.])[1] > 0., "верхняя накладка ушла вниз, фаза {t}");
    }
}

#[test]
fn string_faces_archer_at_rest() {
    for name in ["carry_bow", "ready_bow"] {
        let mut p = [0.; N];
        for part in ["idle", name] {
            crate::clip::clip(part).unwrap().over(&mut p, 0., 1.);
        }
        let hand = body(p, [0.; 2], false, true, 9.).hands[0];
        let back = bow_at(hand).dir([0., 0., 1.]);
        assert!(back[0] > 0.3 && back[2] > 0.6, "{name} {back:?}");
    }
    let mut p = [0.; N];
    crate::clip::FIRST["rest_bow"].over(&mut p, 0., 1.);
    let back = crate::eyes::aim([p[15], p[16], p[17]]).dir([0., 0., 1.]);
    // Лук в левой руке (p[9] < 0): тетива развёрнута к стрелку и ближе к центру экрана.
    assert!(p[9] < 0. && back[0] > 0.3 && back[2] > 0.6, "{:?} {back:?}", &p[9..12]);
}

#[test]
fn meals_have_chunky_3d_thickness() {
    for id in ["common:bread", "minecraft:cooked_beef", "common:potion_heal"] {
        assert!(is_meal(id), "{id}");
        let g = meal_grip(id);
        let eff = g.with_thickness(1.2);
        assert!((eff.times(1.).blade.unwrap_or_default()[0] >= 0.));
        assert_eq!(g, eff);
    }
}

#[test]
fn daily_chores_repeat_without_a_jump() {
    for name in ["lean", "watch", "warm", "polish", "whittle", "count", "yawn"] {
        let c = &crate::clip::LIFE[name];
        assert!(c.looped);
        let mut a = [0.; N];
        let mut b = a;
        c.over(&mut a, 0., 1.);
        c.over(&mut b, c.length - 0.001, 1.);
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.1));
    }
}

#[test]
fn skeleton_hands_reach_the_handle_and_string_through_release() {
    let c = crate::clip::clip("bow_shoot").unwrap();
    let mut miss = 0f32;
    for frame in 0..=106 {
        let t = frame as f32 * 0.01;
        let mut p = [0.; N];
        c.over(&mut p, t, 1.);
        let mut p = mirror(&p);
        let draw = draw_weight(&p);
        let look = [20., -15.];
        aim_bow(&mut p, look);
        let mut b = archer(&p, look, false, true);
        bone_arms(&mut b, draw);
        for i in 0..2 {
            let arm = b.parts[RIGHT_ARM + i];
            let bend = b.bends[i];
            let fist = arm.apply([0., 4. + 7.2 * bend.cos(), 7.2 * bend.sin()]);
            let dist = (0..3).map(|j| (fist[j] - b.hands[i].t[j]).powi(2)).sum::<f32>().sqrt();
            miss = miss.max(dist);
        }
        if frame == 70 {
            let bow = bow_at(b.hands[1]);
            assert!(b.bends[0] < -1.4 && b.bends[1].abs() < 0.8, "{:?}", b.bends);
            let string = bow.apply([0., -2.12, 8.49]);
            assert!((0..3).all(|j| (string[j] - b.hands[0].t[j]).abs() < 0.15));
        }
    }
    assert!(miss < 0.2, "кулак скелета оторвался на {miss}");
}

#[test]
fn the_food_and_bottle_reach_the_lips() {
    for (name, time, tip) in [("eat", 0.3, [0., 3.64, -2.2]), ("drink", 0.83, [0., 4.45, 0.])] {
        let mut p = [0.; N];
        crate::clip::clip(name).unwrap().over(&mut p, time, 1.);
        let b = body(p, [0.; 2], false, true, 0.);
        let lips = b.parts[HEAD].apply([0., -1.55, -4.05]);
        let bite = b.hands[0].apply(tip);
        assert!((0..3).all(|j| (bite[j] - lips[j]).abs() < 0.2), "{name}: {bite:?}, рот {lips:?}");
    }
}

#[test]
fn lantern_hangs_below_the_fist_even_when_leaning() {
    for id in ["minecraft:lantern", "common:lantern"] {
        assert_eq!(Gear::of(id, None), Gear::Lantern);
        assert!(lantern_grip(id).upright());
    }
    let mut p = [0.; N];
    carry_lantern(&mut p);
    p[0] = 15.;
    let hand = solve(&p, [0.; 2], 0.).hands[0];
    let lamp = hanging(hand);
    assert_eq!(lamp.t, hand.t);
    assert!(lamp.dir([0., -1., 0.])[1] > 0.999);
}

#[test]
fn the_mace_stays_head_up_in_both_hands() {
    let gear = Gear::of("common:mace_iron", None);
    for ready in [false, true] {
        let c = crate::clip::clip(gear.stance(ready)).unwrap();
        for frame in 0..24 {
            let mut p = [0.; N];
            c.over(&mut p, c.length * frame as f32 / 24., 1.);
            gear.prepare(&mut p);
            let [right, left] = body(p, [0.; 2], true, true, gear.length(None)).hands;
            assert!(right.dir([0., 0., -1.])[1] < -0.8);
            let end = right.apply([0., 0., p[GRIP + 1]]);
            assert!((0..3).all(|j| (left.t[j] - end[j]).abs() < 0.1));
        }
    }
}

#[test]
fn sitting_on_a_chair_keeps_thighs_on_the_seat_and_shins_clear() {
    let c = crate::clip::clip("sit").unwrap();
    for frame in 0..=16 {
        let mut p = [0.; N];
        c.over(&mut p, c.length * frame as f32 / 16., 1.);
        assert!(p[0] <= 6.0 && p[0] >= 0.0, "слишком сутулая спина в sit: {}", p[0]);
        assert!((p[21] - p[25]).abs() <= 8.0, "перекос коленей в sit: {} vs {}", p[21], p[25]);
        assert!(p[8] <= -2.0, "таз должен быть чуть впереди спинки: {}", p[8]);
        // На ступеньке (сущность опущена на 0.2 блока, сиденье на +0.5 от пола → lift = 0.70):
        // низ бёдер ложится на уровень сиденья (~70.5) для всех ростов.
        for scale in [0.92_f32, 0.96, 1.0625] {
            let g = seat_ground(0.70, scale);
            let b = body_at(p, [0.; 2], g, true, 0.);
            let thigh_bottom_model = b.parts[RIGHT_LEG].t[1] + 2.0 + b.shift[1];
            let world_y = 69.8 + (24.0 - thigh_bottom_model) * scale / 16.0;
            assert!((70.42..=70.58).contains(&world_y), "scale={scale}: бёдра на {world_y}, ожидалось ~70.50");
        }
        // На ровной земле (ground = 1.0) ступни стоят на полу (y ≈ 24).
        let b = body_at(p, [0.; 2], 1.0, true, 0.);
        let calf = b.parts[RIGHT_LEG].then(&Place::about([b.bends[2].to_degrees(), 0., 0.], [0., 6., 0.]));
        let foot_y = calf.apply([0., 12., 0.])[1] + b.shift[1];
        assert!((23.5..=24.2).contains(&foot_y), "на земле ступня на {foot_y}");
    }
}

#[test]
fn bowls_and_sticks_keep_proper_grips() {
    for id in ["minecraft:bowl", "common:mushroom_stew", "common:cooked_mutton"] {
        assert!(is_meal(id), "{id}");
        assert_eq!(Gear::of(id, Some("sit")), Gear::Meal);
        assert_eq!(Gear::of(id, Some("stir")), Gear::Meal);
        assert!(meal_grip(id).upright());
    }
    let stick = Grip::of("minecraft:stick", None);
    assert!(!stick.upright(), "палка должна лежать вдоль оси руки, а не торчать стоймя");
    assert!(stick.blade.is_some());
    // В stir предплечье сгибается от 26° до 96°, и hand.t едет вместе с согнутым кулаком.
    let stir = &crate::clip::LIFE["stir"];
    for t in [0.35_f32, 3.7] {
        let mut p = [0.; N];
        stir.over(&mut p, t, 1.);
        let b = body(p, [0.; 2], false, true, 0.);
        let elbow_palm = b.parts[RIGHT_ARM].then(&Place::about([b.bends[0].to_degrees(), 0., 0.], [0., 4., 0.])).apply([-1., 9., -0.5]);
        let miss = (0..3).map(|i| (elbow_palm[i] - b.hands[0].t[i]).powi(2)).sum::<f32>().sqrt();
        assert!(miss < 0.01, "t={t}: палка оторвалась от согнутой ладони на {miss}");
    }
}

#[test]
fn patrol_gear_is_slung_clear_of_the_face_and_drawn_for_a_fight() {
    for item in ["common:bow_hunter", "common:sword_rusty", "common:sword_guard", "common:dagger"] {
        let gear = Gear::of(item, None);
        for job in [None, Some("watch"), Some("yawn"), Some("lean"), Some("talk"), Some("sit")] {
            let at = gear.on_back(false, job).unwrap();
            let at = if gear == Gear::Bow { bow_at(at) } else { at };
            // Толщина перпендикулярна спине. Ни одно плечо дуги или конец клинка
            // не проходят сквозь тело, как бы ни повернулась голова.
            assert!(at.dir([1., 0., 0.])[2].abs() > 0.999);
            for y in [-15., 15.] {
                for z in [-19., 7.] {
                    assert!(at.apply([0., y, z])[2] > 3.2);
                }
            }
            assert!(gear.on_back(true, job).is_none());
        }
        for job in ["practice", "polish", "whittle"] {
            assert!(gear.on_back(false, Some(job)).is_none());
        }
    }
    for gear in [Gear::Empty, Gear::Lantern, Gear::Thing, Gear::Hammer, Gear::Meal, Gear::Broom, Gear::of("common:axe_wood", None)] {
        assert!(gear.on_back(false, Some("watch")).is_none());
    }
}

#[test]
fn short_archer_aims_between_a_fixed_grip_and_the_draw_hand() {
    // Короткие цельные руки с посадкой на плечах маленького лучника.
    let shot = crate::clip::clip("bow_shoot").unwrap();
    let hit = shot.mark("hit").unwrap();
    for aim in [[0., 0.], [27., -18.], [-80., 25.], [0., 42.]] {
        for tick in 5..=20 {
            let frac = tick as f32 / 20.;
            let t = frac * hit;
            let a = ShortBow { aim, t, size: 4.6 / 11., arms: [[-3., -4.4, 0.], [3., -4.4, 0.]], reach: [4.6; 2] };
            let mut pose = [0.; N];
            shot.over(&mut pose, t, 1.);
            let b = a.shooting(pose, false);
            let [grip, draw] = [0, 1].map(|i| {
                let shoulder = b.parts[TORSO].dir(a.arms[i]);
                let arm = b.parts[RIGHT_ARM + i].dir([0., a.reach[i], 0.]);
                [0, 1, 2].map(|k| shoulder[k] + arm[k])
            });
            let bow = bow_at(a.grip(Place { t: grip, ..Place::ONE }));
            let depth = [5.30, 6.36, 8.49][pull(frac).unwrap() as usize];
            let nock = bow.apply([0., -2.12 * a.size, depth * a.size]);
            let miss = (0..3).map(|k| (nock[k] - draw[k]).powi(2)).sum::<f32>().sqrt();
            assert!(miss < 0.7, "{aim:?} {tick}: тетива мимо ладони на {miss}");
            if tick == 20 {
                let v = bow.dir([0., 0., -1.]);
                let target = Place::turn([aim[1], aim[0], 0.]).dir([0., 0., -1.]);
                assert!((0..3).all(|k| (v[k] - target[k]).abs() < 1e-4));
            }
        }
    }
}
