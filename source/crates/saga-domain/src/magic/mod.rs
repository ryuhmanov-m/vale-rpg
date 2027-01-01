//! Bounded Context: Магия — расчёт чар (`SpellOdds`), долг крови (Strain) и отдача (`Backlash`),
//! чистая таблица стихийных синергий (`ElementalTag` / `ElementalReaction`) и точка расширения для иннатов (`InnatePolicy`).

pub mod innate;
pub mod odds;
pub mod synergy;

pub use innate::{InnateEffect, InnatePolicy, InnateSpec};
pub use odds::{
    BacklashEffectSpec, BacklashOutcome, CastGate, CastResolution, OddsInput, SpellOdds, TEMPO_FLOW_MANA_REFUND, cast_pause_ticks,
    dash_velocity, drift, evaluate_backlash, evaluate_odds, fire_blade_charge_count, is_flash_spell, palm, resolve_cast_cost,
    resolve_cast_gate, tempo_flow_ready_at, ticks,
};
pub use synergy::{ElementalReaction, ElementalTag, ElementalTarget, ReactionKind, evaluate_synergy};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{BodyEquipment, compute_body_modifiers, mana_max_with_innates};
    use saga_content::data::{Focus, Place, Spell, Stat};
    use saga_content::rules::{Backlash, Rules};
    use std::collections::BTreeMap;

    fn sample_spell(school: &str, mana: f64, difficulty: f64) -> Spell {
        Spell {
            name: "Тест".into(),
            about: String::new(),
            school: school.into(),
            mana,
            difficulty,
            master: 0,
            windup: 0.5,
            chant: 0.0,
            move_factor: 0.65,
            instant_cancel: false,
            own_cooldown: 0.0,
            dash: false,
            enchant: String::new(),
            wisp: 0.0,
            items: Vec::new(),
            near: BTreeMap::new(),
            near_radius: 4,
            conds: Vec::new(),
            cond_text: String::new(),
            steps: Default::default(),
            hold: None,
        }
    }

    #[test]
    fn evaluate_odds_combines_focus_gift_place_sorcery_and_intellect() {
        let rules = Rules::default();
        let spell = sample_spell("fire", 20.0, 2.0);
        let focus = Focus { item: "common:staff_fire".into(), school: "fire".into(), own: [0.8, -0.3], other: [1.0, 0.0] };
        let place = Place {
            school: "fire".into(),
            conds: Vec::new(),
            cost: 0.9,
            power: 1.2,
            difficulty: -0.2,
            regen: 1.0,
            text: "Жар очага питает огонь".into(),
        };
        let places = [&place];

        let odds = evaluate_odds(
            &OddsInput {
                rules: &rules,
                spell: &spell,
                mastery: 1.0,
                has_gift: true,
                focus: Some(&focus),
                active_places: &places,
                sorcery_level: 50.0,
                intellect_above_base: 10.0, // +15% power
            },
            &InnatePolicy::empty(),
        );

        // difficulty = 2.0 - 0.3(focus) - 0.25(gift) - 0.2(place) = 1.25
        assert!((odds.difficulty - 1.25).abs() < 1e-9);
        // factor = 0.8 * 0.9 * (1.0 - 50*0.0025 = 0.875) = 0.63
        assert!((odds.factor - 0.63).abs() < 1e-9);
        // power = 1.2 * 1.15 = 1.38
        assert!((odds.power - 1.38).abs() < 1e-9);
        // base chance at mastery=1.0, diff=1.25 -> 1 - 0.25/1.5 = 0.8333..., + 0.12 (sorcery 50) = 0.9533...
        assert!((odds.chance - (1.0 - 0.25 / 1.5 + 0.12)).abs() < 1e-9);
        assert_eq!(odds.place, "Жар очага питает огонь");
        assert_eq!(odds.cost, rules.cost(20.0, 1.0, odds.difficulty, odds.factor));
    }

    #[test]
    fn cast_cost_blood_debt_overdraw_and_backlash_tiers() {
        let rules = Rules::default();
        let odds = SpellOdds { factor: 1.0, chance: 1.0, cost: 20.0, difficulty: 1.0, power: 1.2, place: String::new() };

        // Перерасход: маны 8, цена 20 -> долг +12, мощность +25% (1.2 * 1.25 = 1.5).
        let res = resolve_cast_cost(&rules, &odds, 1.0, false, 8.0, 0.0, true, false);
        assert_eq!(res.new_mana, 0.0);
        assert_eq!(res.new_strain, 12.0);
        assert!(res.overdrew);
        assert_eq!(res.triggered_strain, Some(12.0));
        assert!((res.effective_power - 1.5).abs() < 1e-9);

        // Отдача на уровне Bleed (12 < 20): обычный урон 2.0, с вехой Колдовства 75 -> 1.0 и половина длительности.
        let bleed = evaluate_backlash(&rules, 12.0, 0.0, &InnatePolicy::empty()).unwrap();
        assert_eq!(bleed.tier, Backlash::Bleed);
        assert_eq!(bleed.damage, 2.0);
        assert_eq!(bleed.effects[0].seconds, 20);

        let bleed_soft = evaluate_backlash(&rules, 12.0, 75.0, &InnatePolicy::empty()).unwrap();
        assert_eq!(bleed_soft.damage, 1.0);
        assert_eq!(bleed_soft.effects[0].seconds, 10);

        // Обморок (25 >= 20) и смерть (65 >= 60).
        let faint = evaluate_backlash(&rules, 25.0, 0.0, &InnatePolicy::empty()).unwrap();
        assert_eq!(faint.tier, Backlash::Faint);
        assert_eq!(faint.damage, 4.0);
        assert_eq!(faint.pause_ticks, Some(160));
        assert_eq!(faint.effects.len(), 3);

        let death = evaluate_backlash(&rules, 65.0, 75.0, &InnatePolicy::empty()).unwrap();
        assert_eq!(death.tier, Backlash::Death);
        assert_eq!(death.damage, 10_000.0);
    }

    #[test]
    fn elemental_synergy_table_handles_frost_fire_water_light_shadow() {
        assert_eq!(ElementalTag::from_spell("common:frost", "water"), ElementalTag::Frost);
        assert_eq!(ElementalTag::from_spell("common:splash", "water"), ElementalTag::Water);
        assert_eq!(ElementalTag::from_spell("common:ember", "fire"), ElementalTag::Fire);
        assert_eq!(ElementalTag::from_spell("common:heal", "light"), ElementalTag::Light);
        assert_eq!(ElementalTag::from_spell("common:decay", "dark"), ElementalTag::Shadow);

        // Мороз по мокрому: +35% урона, замедление и снежинки.
        let wet_wolf = ElementalTarget::from_entity_kind("common:grey_wolf", true, false);
        let r_frost = evaluate_synergy(ElementalTag::Frost, wet_wolf);
        assert_eq!(r_frost.kind, ReactionKind::ShatterFreeze);
        assert!((r_frost.damage_mult - 1.35).abs() < 1e-9);
        assert_eq!(r_frost.slowness, Some((4, 1)));

        // Огонь по промасленной цели: вспышка +30% и поджог.
        let oiled_bandit = ElementalTarget::from_entity_kind("common:bandit", false, true);
        let r_oil = evaluate_synergy(ElementalTag::Fire, oiled_bandit);
        assert_eq!(r_oil.kind, ReactionKind::OilFlare);
        assert!((r_oil.damage_mult - 1.30).abs() < 1e-9);
        assert_eq!(r_oil.ignite_ticks, Some(100));

        // Огонь по болотному троллю: сбивает регенерацию.
        let troll = ElementalTarget::from_entity_kind("common:swamp_troll", false, false);
        let r_troll = evaluate_synergy(ElementalTag::Fire, troll);
        assert_eq!(r_troll.kind, ReactionKind::CauterizeTroll);
        assert!(r_troll.clear_regeneration);

        // Вода намочила и тушит огонь.
        let r_water = evaluate_synergy(ElementalTag::Water, troll);
        assert_eq!(r_water.kind, ReactionKind::Douse);
        assert_eq!(r_water.wet_ticks, Some(200));
        assert!(r_water.douse_fire);

        // Свет против нежити / тьмы: +25%.
        let skeleton = ElementalTarget::from_entity_kind("minecraft:skeleton", false, false);
        let r_light = evaluate_synergy(ElementalTag::Light, skeleton);
        assert_eq!(r_light.kind, ReactionKind::PurifyShadow);
        assert!((r_light.damage_mult - 1.25).abs() < 1e-9);

        // Тьма против светлой цели: +20%.
        let light_target = ElementalTarget { affinity: ElementalTag::Light, ..Default::default() };
        let r_shadow = evaluate_synergy(ElementalTag::Shadow, light_target);
        assert_eq!(r_shadow.kind, ReactionKind::EclipseLight);
        assert!((r_shadow.damage_mult - 1.20).abs() < 1e-9);
    }

    #[test]
    fn custom_innate_modifies_body_and_spell_odds_without_engine_changes() {
        let rules = Rules::default();
        let defs = BTreeMap::from([(
            "strength".to_string(),
            Stat {
                name: "Сила".into(),
                about: String::new(),
                skill: false,
                start: 10.0,
                max: 100.0,
                attributes: BTreeMap::new(),
                mana: 0.0,
                health: 0.0,
                arrow: 0.0,
            },
        )]);
        let stats = BTreeMap::new();
        let practices = BTreeMap::new();
        let equip = BodyEquipment { main_hand_id: "common:sword_iron", ..Default::default() };
        let fire_spell = sample_spell("fire", 20.0, 1.5);
        let water_spell = sample_spell("water", 20.0, 1.5);

        let empty = InnatePolicy::empty();
        let innate = InnatePolicy::empty().with_innate(InnateSpec {
            id: "example:ember_vein".into(),
            name: "Тлеющая жила".into(),
            effects: vec![
                InnateEffect::BodyAttributeDelta { attribute: "minecraft:max_health".into(), delta: 4.0 },
                InnateEffect::BodyAttributeDelta { attribute: "minecraft:armor".into(), delta: 2.0 },
                InnateEffect::WeaponSkillDelta { damage_permille: 80, speed_permille: 40 },
                InnateEffect::SpellAffinity {
                    school: Some("fire".into()),
                    cost_mult: 0.85,
                    power_mult: 1.20,
                    difficulty_delta: -0.3,
                    chance_bonus: 0.05,
                },
                InnateEffect::ManaMaxBonus(15.0),
                InnateEffect::StrainDamageMult(0.5),
            ],
        });

        // 1. BodyModifiers изменяются без правок движка.
        let body_plain = compute_body_modifiers(&defs, &rules, 1, &stats, &practices, 0.0, &equip, &empty);
        let body_innate = compute_body_modifiers(&defs, &rules, 1, &stats, &practices, 0.0, &equip, &innate);
        assert_eq!(body_innate.attributes["minecraft:max_health"], body_plain.attributes["minecraft:max_health"] + 4.0);
        assert_eq!(body_innate.attributes["minecraft:armor"], body_plain.attributes["minecraft:armor"] + 2.0);
        assert_eq!(body_innate.skill_damage, body_plain.skill_damage + 80);
        assert_eq!(body_innate.skill_speed, body_plain.skill_speed + 40);

        // 2. Максимальная мана и отдача долга крови тоже реагируют на иннат.
        let mana_plain = mana_max_with_innates(&defs, &rules, &stats, &practices, 0.0, 0.0, &empty);
        let mana_innate = mana_max_with_innates(&defs, &rules, &stats, &practices, 0.0, 0.0, &innate);
        assert_eq!(mana_innate, mana_plain + 15.0);
        let bleed_plain = evaluate_backlash(&rules, 10.0, 0.0, &empty).unwrap();
        let bleed_innate = evaluate_backlash(&rules, 10.0, 0.0, &innate).unwrap();
        assert_eq!(bleed_innate.damage, bleed_plain.damage * 0.5);

        // 3. SpellOdds изменяются для профильной школы (fire) и не трогают чужую (water).
        let base_in = OddsInput {
            rules: &rules,
            spell: &fire_spell,
            mastery: 0.5,
            has_gift: false,
            focus: None,
            active_places: &[],
            sorcery_level: 0.0,
            intellect_above_base: 0.0,
        };
        let fire_plain = evaluate_odds(&base_in, &empty);
        let fire_innate = evaluate_odds(&base_in, &innate);
        assert!(fire_innate.cost < fire_plain.cost);
        assert!((fire_innate.power - fire_plain.power * 1.20).abs() < 1e-9);
        assert!(fire_innate.chance > fire_plain.chance);

        let water_in = OddsInput { spell: &water_spell, ..base_in };
        let water_plain = evaluate_odds(&water_in, &empty);
        let water_innate = evaluate_odds(&water_in, &innate);
        assert_eq!(water_plain, water_innate);
    }

    #[test]
    fn cast_gate_dash_tempo_and_flash_spells_work_purely() {
        let mut dash = sample_spell("air", 6.0, 0.0);
        dash.instant_cancel = true;
        dash.own_cooldown = 2.5;
        let slow = sample_spell("fire", 10.0, 0.0);

        let mut own_cd = std::collections::HashMap::new();
        assert_eq!(resolve_cast_gate(&slow, "common:slow", 10, 50, &own_cd, None, false), CastGate::Blocked);
        assert_eq!(resolve_cast_gate(&dash, "common:dash", 10, 50, &own_cd, Some("common:slow"), false), CastGate::CancelAndCast);
        assert_eq!(resolve_cast_gate(&dash, "common:dash", 10, 50, &own_cd, Some("common:dash"), false), CastGate::Blocked);
        own_cd.insert("common:dash".into(), (60, 50));
        assert_eq!(resolve_cast_gate(&dash, "common:dash", 30, 0, &own_cd, None, false), CastGate::Blocked);
        assert_eq!(resolve_cast_gate(&dash, "common:dash", 60, 99, &own_cd, None, false), CastGate::Allowed);

        let fwd = dash_velocity(0.0, 1.0, 0.0);
        assert!((fwd[2] - 1.15).abs() < 1e-9 && (fwd[1] - 0.24).abs() < 1e-9);
        assert_eq!(dash_velocity(0.0, 0.0, 0.0), fwd);

        assert_eq!(tempo_flow_ready_at(100, 140), 120);
        assert_eq!(cast_pause_ticks(2.0, false), 40);
        assert_eq!(cast_pause_ticks(2.0, true), 30);
        assert_eq!(fire_blade_charge_count(0.0), 6);
        assert_eq!(fire_blade_charge_count(20.0), 8);
        assert_eq!(is_flash_spell("common:fireball", "fire"), Some((15, 8)));
        assert_eq!(is_flash_spell("common:frost", "water"), None);
    }
}
