//! Уникальные вещи с характером, подгонка оружия у кузнеца, масла на клинок и связки одежды.
use crate::cond::Cond;
use crate::law::armed;
use crate::play::{Engine, colored, distance};
use crate::state;
use mod_api::*;
use saga_domain::character as dom;
use saga_protocol::locale::tr;

pub use saga_domain::character::{
    ActiveOil, Oil, Temper, bow_draw_mult, bow_speed_mult, consume_fire_blade_charge, consume_oil_hit, from_behind, is_alchemy_drink,
    is_armored_foe, is_axe, is_blunt, is_dagger, is_heavy_beast, is_herb_item, is_undead_or_mire,
};

pub fn temper_info_from_compound(data: &Compound) -> Temper {
    let legacy = match data.get(&"saga_temper".into()) {
        Some(Tag::String(s)) => s.to_string().unwrap_or_default(),
        _ => String::new(),
    };
    let balance = match data.get(&"saga_balance".into()) {
        Some(Tag::String(s)) => s.to_string().unwrap_or_default(),
        _ if matches!(legacy.as_str(), "light" | "heavy") => legacy.clone(),
        _ => String::new(),
    };
    let silver = match data.get(&"saga_silver".into()) {
        Some(Tag::Byte(b)) => *b != 0,
        Some(Tag::Int(n)) => *n != 0,
        _ => legacy == "silver",
    };
    Temper { balance, silver }
}

pub fn apply_temper_to_compound(data: &mut Compound, kind: &str) {
    let mut cur = temper_info_from_compound(data);
    match kind {
        "silver" => cur.silver = true,
        "light" | "heavy" => cur.balance = kind.to_string(),
        _ => {}
    }
    if !cur.balance.is_empty() {
        data.insert("saga_balance".into(), Tag::String(cur.balance.as_str().into()));
    }
    if cur.silver {
        data.insert("saga_silver".into(), Tag::Byte(1));
    }
    // Совместимость со старым кодом/UI, читающим `saga_temper`.
    let legacy = if !cur.balance.is_empty() {
        cur.balance.as_str()
    } else if cur.silver {
        "silver"
    } else {
        ""
    };
    if !legacy.is_empty() {
        data.insert("saga_temper".into(), Tag::String(legacy.into()));
    }
}

pub fn temper_info(host: &dyn ServerHost, stack: &ItemStack) -> Temper {
    let Some(id) = ComponentId::new("minecraft:custom_data") else { return Temper::default() };
    let Some(Tag::Compound(data)) = ItemResource::of(stack).value(host, &id) else { return Temper::default() };
    temper_info_from_compound(&data)
}

/// Читает пометку кузнечной подгонки (`light` | `heavy` | `silver`) из `custom_data` вещи.
#[allow(dead_code)]
pub fn temper_of(host: &dyn ServerHost, stack: &ItemStack) -> String {
    let t = temper_info(host, stack);
    if !t.balance.is_empty() {
        t.balance
    } else if t.silver {
        "silver".into()
    } else {
        String::new()
    }
}

fn set_temper(host: &dyn ServerHost, stack: &ItemStack, kind: &str) -> Option<ItemStack> {
    let cid = ComponentId::new("minecraft:custom_data")?;
    let mut data = match ItemResource::of(stack).value(host, &cid) {
        Some(Tag::Compound(c)) => c,
        _ => Compound::new(),
    };
    apply_temper_to_compound(&mut data, kind);
    let mut patch = Compound::new();
    patch.insert("minecraft:custom_data".into(), Tag::Compound(data));
    let mut next = stack.clone();
    next.apply_components(&patch).ok()?;
    Some(next)
}

pub fn is_melee_weapon(id: &str) -> bool {
    armed(id) && !id.contains("bow") && !id.contains("crossbow") && !id.contains("spell")
}

/// Дополнительный урон контрудара после удачного парирования.
/// Любое оружие ближнего боя: +25% × `block_riposte_mult`; «Клинок дозорного»: +45% × `block_riposte_mult`.
pub fn riposte_bonus(base_damage: f64, is_warden: bool, s: &crate::state::State) -> f64 {
    dom::riposte_bonus(base_damage, is_warden, crate::mastery::level_f(s, "block"))
}

fn give_effect(host: &mut dyn ServerHost, target: EntityRef, effect: &str, secs: u32, amp: u32) {
    if let Some(u) = target.uuid(host) {
        let hex = format!("{u:032x}");
        let id = format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]);
        host.commands().run_command(&format!("effect give {id} {effect} {secs} {amp} true"));
    }
}

impl Engine {
    /// Сколько вещей данного префикса надето на герое (`common:hunter_`, `common:robe_`, `common:guard_`, `common:plate_`).
    pub fn worn_set(&self, host: &mut dyn ServerHost, player: PlayerRef, prefix: &str) -> usize {
        let mut count = 0usize;
        for id in crate::pack::clothes(host, player.uuid()) {
            if id.starts_with(prefix) {
                count += 1;
            }
        }
        if let Some(l) = host.living(player.entity()) {
            for slot in [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet] {
                if let Some(st) = l.equipment(host, slot)
                    && st.item().id(host).starts_with(prefix)
                {
                    count += 1;
                }
            }
        }
        count
    }

    pub fn wears_item(&self, host: &mut dyn ServerHost, player: PlayerRef, item: &str) -> bool {
        if crate::pack::clothes(host, player.uuid()).iter().any(|x| x == item) {
            return true;
        }
        host.living(player.entity()).is_some_and(|l| {
            [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet, EquipmentSlot::OffHand]
                .into_iter()
                .any(|slot| l.equipment(host, slot).is_some_and(|st| st.item().id(host) == item))
        })
    }

    /// Множитель восстановления маны от мантий мага и «Плаща болотника».
    pub fn mana_gear_mult(&self, host: &mut dyn ServerHost, player: PlayerRef) -> f64 {
        let robes = self.worn_set(host, player, "common:robe_");
        let cloak = self.wears_item(host, player, "common:cloak_mire");
        let damp = cloak
            && [Cond::parse("raining").ok(), Cond::parse("in_water").ok()].into_iter().flatten().any(|c| self.check(host, player, &[c]));
        dom::mana_gear_mult(robes, cloak, damp)
    }

    /// Множитель дальности, с которой звери чуют героя (охотничий набор + Скрытность + веха 25).
    pub fn beast_notice_mult(&self, host: &mut dyn ServerHost, player: PlayerRef) -> f64 {
        let hunter = self.worn_set(host, player, "common:hunter_");
        let st = state::load(host, player.uuid());
        let sneaking = player.entity().is_shift_key_down(host) == Some(true);
        dom::beast_notice_mult(hunter, crate::mastery::level_f(&st, "stealth"), sneaking)
    }

    /// Скрытный набор (без тяжёлых лат + кинжал или «Нож карманника») для тихих дел среди людей.
    pub fn quiet_kit(&self, host: &mut dyn ServerHost, player: PlayerRef) -> (f64, i32) {
        let heavy = self.worn_set(host, player, "common:plate_") + self.worn_set(host, player, "common:guard_");
        let has_pick_knife = self.count_item(host, player, "common:knife_pickpocket") > 0;
        let hand_dagger = is_dagger(&self.hand(host, player));
        dom::quiet_kit_mods(heavy, has_pick_knife, hand_dagger)
    }

    /// Подгонка оружия в главной руке у кузнеца Хольгера или точильщика Залька.
    pub fn temper_weapon(&self, host: &mut dyn ServerHost, player: PlayerRef, kind: &str, fee: f64) -> bool {
        let Some(slot) = player.selected_slot(host) else { return false };
        let Some(stack) = self.slot(host, player, slot as u32) else {
            let _ = player.action_bar(host, colored(tr("Возьми оружие в правую руку", "Hold a weapon in your main hand"), "#ed8140"));
            return false;
        };
        let id = stack.item().id(host);
        if !armed(&id) || id.contains("bow") || id.contains("staff") {
            let _ = player.action_bar(
                host,
                colored(
                    tr("Мастер работает только с клинком, топором или булавой", "The smith only works on blades, axes and maces"),
                    "#ed8140",
                ),
            );
            return false;
        }
        let cur = temper_info(host, &stack);
        let already = match kind {
            "silver" => cur.silver,
            "light" | "heavy" => cur.balance == kind,
            _ => false,
        };
        if already {
            let _ = player.action_bar(
                host,
                colored(tr("Эта подгонка уже сделана на оружии", "This weapon already has that modification"), "#edcb90"),
            );
            return false;
        }
        let paid = state::change(host, player.uuid(), |s| {
            if s.gold < fee {
                return false;
            }
            s.gold -= fee;
            true
        });
        if !paid {
            let _ = player.action_bar(host, colored(tr("Не хватает золота на ковку", "Not enough gold for the smith"), "#d04040"));
            return false;
        }
        let Some(updated) = set_temper(host, &stack, kind) else {
            state::change(host, player.uuid(), |s| s.gold += fee);
            return false;
        };
        let label = temper_info(host, &updated).label();
        if player.set_inventory_slot(host, slot as u32, Some(updated)).is_err() {
            state::change(host, player.uuid(), |s| s.gold += fee);
            return false;
        }
        self.temper(host, player);
        let sound = if kind == "silver" { "minecraft:block.grindstone.use" } else { "minecraft:block.anvil.use" };
        player.play_sound(host, sound, SoundSource::Blocks, 0.75, 1.05);
        let _ = player.action_bar(host, colored(&format!("{}: {label}", tr("Подгонка готова", "Modification complete")), "#e8c872"));
        true
    }

    /// Наносит масло/настойку на оружие (из сумки или ПКМ в руке). `true` — предмет был маслом.
    pub fn apply_oil(&self, host: &mut dyn ServerHost, player: PlayerRef, slot: Option<u32>, item_id: &str) -> bool {
        let Some(oil) = Oil::from_item(item_id) else { return false };
        let has_weapon = (0..9).any(|s| self.slot(host, player, s).is_some_and(|st| armed(&st.item().id(host))));
        if !has_weapon {
            let _ = player.action_bar(
                host,
                colored(tr("Возьми оружие или лук на панель, чтобы смазать", "Put a weapon or bow on your hotbar to apply oil"), "#ed8140"),
            );
            return true;
        }
        if player.is_creative(host) != Some(true) {
            if let Some(s) = slot {
                let Some(stack) = self.slot(host, player, s).filter(|st| st.item().id(host) == item_id) else { return true };
                if player.set_inventory_slot(host, s, stack.shrink(1)).is_err() {
                    return true;
                }
            } else {
                let ctx = self.story_ctx(host, player);
                let taken = self.take(host, &ctx, item_id, Some(1));
                if taken == 0 {
                    return true;
                }
            }
        }
        let now = self.now();
        let lib = self.lib();
        let st_now = state::load(host, player.uuid());
        let int_mult = crate::hero::intellect_alchemy_mult(&lib, &st_now);
        let (hits, dur_ticks) = dom::oil_application_stats(int_mult, crate::mastery::has_milestone(&st_now, "alchemy", 25));
        self.live(player.uuid(), |l| {
            l.oil = Some(ActiveOil { kind: oil, hits, until: now + dur_ticks });
        });
        self.practice(host, player, "alchemy", 0.30);
        if self.plain_for(host, player) {
            self.close(host, player);
        }
        player.play_sound(host, "minecraft:block.honey_block.slide", SoundSource::Players, 0.75, 1.15);
        let main_hand = self.hand(host, player);
        let text = if main_hand.contains("bow") {
            format!("{}: {} ({hits} {})", tr("Стрелы смазаны", "Arrows coated"), oil.label(), tr("выстрелов", "shots"))
        } else {
            format!("{}: {} ({hits} {})", tr("Клинок смазан", "Blade coated"), oil.label(), tr("ударов", "hits"))
        };
        let _ = player.action_bar(host, colored(&text, "#e8c872"));
        true
    }

    /// Расходует 1 заряд активного масла на клинке или стрелах и накладывает его эффект на цель.
    pub fn apply_oil_effect(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        target: EntityRef,
        kind: &str,
        extra: &mut f32,
        note: &mut Option<&'static str>,
    ) -> bool {
        let now = self.now();
        let oil = self.live(player.uuid(), |l| consume_oil_hit(&mut l.oil, now));
        let Some(oil) = oil else { return false };
        let undead_mire = is_undead_or_mire(kind);
        let tpos = target.position(host);
        let burst = |host: &mut dyn ServerHost, particle: &str, count: u32| {
            if let Some(at) = tpos {
                let _ = host.commands().run_command(&format!(
                    "particle {particle} {:.2} {:.2} {:.2} 0.35 0.4 0.35 0.04 {count}",
                    at[0],
                    at[1] + 1.0,
                    at[2]
                ));
            }
        };
        match oil {
            Oil::Swamp if !undead_mire => {
                give_effect(host, target, "minecraft:poison", 4, 1);
                note.get_or_insert(tr("Яд пошёл в кровь", "Poison takes hold"));
                player.play_sound(host, "minecraft:block.brewing_stand.brew", SoundSource::Players, 0.45, 1.25);
                burst(host, "minecraft:item_slime", 6);
            }
            Oil::Pitch => {
                target.set_remaining_fire_ticks(host, 100);
                player.play_sound(host, "minecraft:item.firecharge.use", SoundSource::Players, 0.45, 1.2);
                burst(host, "minecraft:flame", 7);
                if kind == "common:swamp_troll" {
                    target.run_command_silent(host, "effect clear @s minecraft:regeneration", PermissionLevel::Gamemasters);
                    *note = Some(tr("Огонь сбил регенерацию тролля!", "Fire stopped the troll from healing!"));
                } else {
                    note.get_or_insert(tr("Смола вспыхнула!", "The pitch caught fire!"));
                }
            }
            Oil::Silver if undead_mire => {
                *extra += 3.0;
                note.get_or_insert(tr("Серебряная мазь жжёт!", "The silver salve burns!"));
                player.play_sound(host, "minecraft:block.fire.extinguish", SoundSource::Players, 0.5, 1.45);
                burst(host, "minecraft:soul_fire_flame", 7);
            }
            _ => {}
        }
        true
    }

    /// Расходует 1 заряд чар «Жар клинка» (ближний бой или стрела): +2.5 огня, поджог 4с, срыв регена тролля, вспышка света.
    pub fn apply_fire_blade_effect(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        target: EntityRef,
        kind: &str,
        extra: &mut f32,
        note: &mut Option<&'static str>,
    ) -> bool {
        let Some((dmg, fire_ticks, msg, troll)) = self.live(player.uuid(), |l| consume_fire_blade_charge(&mut l.fire_blade_charges, kind))
        else {
            return false;
        };
        *extra += dmg;
        target.set_remaining_fire_ticks(host, fire_ticks);
        player.play_sound(host, "minecraft:item.firecharge.use", SoundSource::Players, 0.55, 1.15);
        if let Some(at) = target.position(host) {
            let _ = host.commands().run_command(&format!(
                "particle minecraft:flame {:.2} {:.2} {:.2} 0.35 0.45 0.35 0.05 12",
                at[0],
                at[1] + 1.0,
                at[2]
            ));
            let _ = host.commands().run_command(&format!(
                "particle minecraft:lava {:.2} {:.2} {:.2} 0.25 0.3 0.25 0.02 3",
                at[0],
                at[1] + 1.0,
                at[2]
            ));
            if let Some(level) = target.level(host) {
                self.flash_light(host, level, [at[0], at[1] + 1.0, at[2]], 13, 6);
            }
        }
        if troll {
            target.run_command_silent(host, "effect clear @s minecraft:regeneration", PermissionLevel::Gamemasters);
            *note = Some(msg);
        } else {
            note.get_or_insert(msg);
        }
        true
    }

    /// Обработка попадания стрелы игрока: вехи, скрытность, «Ветреная тетива», «Остриё ветра», масла и «Жар клинка».
    pub fn apply_arrow_hit_effects(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        target_id: u32,
        was_sneak: bool,
        arrow_id: u32,
        slow_arrow: bool,
        targeting: &std::collections::BTreeSet<u32>,
    ) {
        let now = self.now();
        self.live(player.uuid(), |l| l.combat_until = now + 100);
        if was_sneak && !targeting.contains(&target_id) {
            self.practice(host, player, "stealth", 0.35);
        }
        let Some(target) = host.entity(target_id) else { return };
        if target.is_alive(host) != Some(true) {
            return;
        }
        if slow_arrow && let Some(u) = target.uuid(host) {
            let _ = host.commands().run_command(&format!("effect give {} minecraft:slowness 2 1 true", crate::play::uuid(u)));
        }
        let kind = target.kind(host).map(|t| t.id(host)).unwrap_or_default();
        let mut extra = 0.0_f32;
        let mut note: Option<&'static str> = None;

        // «Ветреная тетива»: заметный отброс цели после выстрела следом за «Порывком».
        let wind_shot = arrow_id != 0 && self.wind_arrows.lock().unwrap().remove(&arrow_id).is_some();
        if wind_shot {
            if let (Some(ap), Some(vp)) = (player.entity().position(host), target.position(host)) {
                let dx = vp[0] - ap[0];
                let dz = vp[2] - ap[2];
                let len = dx.hypot(dz).max(0.01);
                target.push(host, [dx / len * 1.15, 0.28, dz / len * 1.15]);
                let _ = host.commands().run_command(&format!(
                    "particle minecraft:gust {:.2} {:.2} {:.2} 0.3 0.35 0.3 0.04 3",
                    vp[0],
                    vp[1] + 1.0,
                    vp[2]
                ));
            }
            player.play_sound(host, "common:spell.air.hit", SoundSource::Players, 0.55, 1.15);
            note = Some(tr("Ветреная тетива!", "Windstring!"));
        } else if self.live(player.uuid(), |l| l.wind_edge_until > now)
            && let Some(vp) = target.position(host)
        {
            let _ = host.commands().run_command(&format!(
                "particle minecraft:small_gust {:.2} {:.2} {:.2} 0.25 0.3 0.25 0.03 2",
                vp[0],
                vp[1] + 1.0,
                vp[2]
            ));
        }

        // Активное масло работает и на выпущенных стрелах!
        self.apply_oil_effect(host, player, target, &kind, &mut extra, &mut note);
        // Активный «Жар клинка» работает и на стрелах!
        self.apply_fire_blade_effect(host, player, target, &kind, &mut extra, &mut note);

        if extra > 0.0
            && let Some(living) = host.living(target)
            && let Some(hp) = living.health(host)
        {
            if hp <= extra {
                living.set_health(host, 0.5);
                let _ = target.hurt(host, "minecraft:arrow", 4.0, Some(player.entity()), Some(player.entity()));
            } else {
                living.set_health(host, hp - extra);
            }
        }
        if let Some(msg) = note {
            let _ = player.action_bar(host, colored(msg, "#e8c872"));
        }
    }

    /// Фиксирует успешный блок/парирование игрока (~2.0с окно контрудара для любого оружия ближнего боя).
    pub fn mark_parry_window(&self, player_uuid: u128) {
        let now = self.now();
        self.live(player_uuid, |l| l.riposte_until = now + 40);
    }

    /// Применяет уникальные эффекты оружия, подгонки, масел и перстня при попадании игрока по цели.
    pub fn gear_hit(&self, host: &mut dyn ServerHost, players: &[PlayerRef], victim: u32, attacker: u32) {
        let Some(&player) = players.iter().find(|p| p.entity().id() == attacker) else { return };
        let now = self.now();
        self.live(player.uuid(), |l| l.combat_until = now + 100);
        let Some(target) = host.entity(victim) else { return };
        let Some(living) = host.living(target) else { return };
        if target.is_alive(host) != Some(true) {
            return;
        }
        let kind = target.kind(host).map(|t| t.id(host)).unwrap_or_default();
        let in_duel = crate::duel::is_target(player.uuid(), victim);
        let hand_stack = host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Main));
        let off_stack = host.living(player.entity()).and_then(|l| l.hand_item(host, Hand::Off));
        let weapon = hand_stack.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
        let off_weapon = off_stack.as_ref().map(|s| s.item().id(host)).unwrap_or_default();
        let temper = hand_stack.as_ref().map(|s| temper_info(host, s)).unwrap_or_default();
        let off_temper = off_stack.as_ref().map(|s| temper_info(host, s)).unwrap_or_default();
        let has_ironhand = self.count_item(host, player, "common:ring_ironhand") > 0;
        let base_dmg =
            host.living(player.entity()).and_then(|l| l.attribute_value(host, "minecraft:attack_damage")).unwrap_or(6.0).max(4.0);
        let tpos = target.position(host);
        let ppos = player.entity().position(host);
        let burst = |host: &mut dyn ServerHost, particle: &str, count: u32| {
            if let Some(at) = tpos {
                let _ = host.commands().run_command(&format!(
                    "particle {particle} {:.2} {:.2} {:.2} 0.35 0.4 0.35 0.04 {count}",
                    at[0],
                    at[1] + 1.0,
                    at[2]
                ));
            }
        };
        let push_away = |host: &mut dyn ServerHost, force: f64, lift: f64| {
            if let (Some(ap), Some(vp)) = (ppos, tpos) {
                let dx = vp[0] - ap[0];
                let dz = vp[2] - ap[2];
                let len = dx.hypot(dz).max(0.01);
                target.push(host, [dx / len * force, lift, dz / len * force]);
            }
        };

        let mut extra = 0.0_f32;
        let mut note: Option<&'static str> = None;
        let mut stun = false;

        // 1. Перстень тяжёлой руки и системный навык кулачного боя (урон оружия масштабируется через атрибут в hero::temper).
        let st_now = state::load(host, player.uuid());
        let style = crate::mastery::weapon_style(&weapon, &off_weapon);
        if style == "unarmed" {
            extra += crate::mastery::unarmed_bonus(&st_now);
            if crate::mastery::has_milestone(&st_now, "unarmed", 75) {
                extra += (base_dmg * 0.25) as f32;
            }
        }
        if has_ironhand {
            if weapon.is_empty() || !armed(&weapon) {
                extra += 2.5;
            } else if is_axe(&weapon) || is_blunt(&weapon) {
                extra += 1.5;
            }
        }

        // Благословение школы Света (+15% к ближайшему удару).
        let light_bless = self.live(player.uuid(), |l| {
            if now <= l.light_blessing_until {
                l.light_blessing_until = 0;
                true
            } else {
                false
            }
        });
        if light_bless {
            extra += (base_dmg * 0.15) as f32;
            note.get_or_insert(tr("Благословение света!", "Blessing of Light!"));
            burst(host, "minecraft:end_rod", 6);
        }

        self.practice(host, player, style, if in_duel { 0.28 } else { 0.22 });

        if in_duel {
            if style == "unarmed" {
                if crate::mastery::has_milestone(&st_now, "unarmed", 25) {
                    give_effect(host, target, "minecraft:slowness", 1, 1);
                }
                if crate::mastery::has_milestone(&st_now, "unarmed", 50) {
                    push_away(host, 0.45, 0.12);
                }
            }
            if extra > 0.0
                && let Some(hp) = living.health(host)
            {
                living.set_health(host, (hp - extra).max(3.5));
            }
            return;
        }

        // Тактические вехи 25 / 50 / 75 по боевым стилям.
        match style {
            "onehand" => {
                if crate::mastery::has_milestone(&st_now, "onehand", 50) && self.roll() < 0.15 {
                    extra += (base_dmg * 0.35) as f32;
                    note = Some(tr("Критический удар!", "Critical hit!"));
                    player.play_sound(host, "minecraft:entity.player.attack.crit", SoundSource::Players, 0.85, 1.3);
                    burst(host, "minecraft:crit", 10);
                }
                if crate::mastery::has_milestone(&st_now, "onehand", 75) && is_armored_foe(&kind) {
                    extra += (base_dmg * 0.25) as f32;
                    note.get_or_insert(tr("Пробитие брони!", "Armour pierced!"));
                }
            }
            "twohand" => {
                if crate::mastery::has_milestone(&st_now, "twohand", 25) {
                    push_away(host, 0.48, 0.12);
                }
                if crate::mastery::has_milestone(&st_now, "twohand", 50) && self.roll() < 0.35 {
                    stun = true;
                }
                if crate::mastery::has_milestone(&st_now, "twohand", 75)
                    && (is_armored_foe(&kind) || !crate::people::is_person(host, &kind))
                {
                    extra += (base_dmg * 0.20) as f32;
                    note.get_or_insert(tr("Мощный удар!", "Powerful blow!"));
                }
            }
            "dual" => {
                if crate::mastery::has_milestone(&st_now, "dual", 25) {
                    extra += (base_dmg * 0.15) as f32;
                }
                let third = self.live(player.uuid(), |l| {
                    l.dual_hits = l.dual_hits.wrapping_add(1);
                    l.dual_hits % 3 == 0
                });
                if third {
                    if crate::mastery::has_milestone(&st_now, "dual", 50) {
                        self.add_bleed(target, player, 60, 1.5);
                        note.get_or_insert(tr("Кровотечение!", "Bleeding!"));
                        burst(host, "minecraft:damage_indicator", 6);
                    }
                    if crate::mastery::has_milestone(&st_now, "dual", 75) {
                        give_effect(host, player.entity(), "minecraft:speed", 3, 0);
                    }
                }
            }
            "polearm" => {
                if crate::mastery::has_milestone(&st_now, "polearm", 25) {
                    push_away(host, 0.65, 0.14);
                }
                if crate::mastery::has_milestone(&st_now, "polearm", 50) {
                    let advancing = self.strikes.lock().unwrap().iter().any(|s| s.attacker.id() == victim)
                        || target.velocity(host).is_some_and(|v| v[0].hypot(v[2]) > 0.08);
                    if advancing {
                        extra += (base_dmg * 0.15) as f32;
                        note.get_or_insert(tr("Навстречу копью!", "Impaled!"));
                    }
                }
                if crate::mastery::has_milestone(&st_now, "polearm", 75) {
                    let had = self.cancel_windup(victim);
                    if had {
                        stun = true;
                        note = Some(tr("Замах сбит!", "Attack interrupted!"));
                    }
                }
            }
            "unarmed" => {
                if crate::mastery::has_milestone(&st_now, "unarmed", 25) && self.cancel_windup(victim) {
                    give_effect(host, target, "minecraft:slowness", 1, 1);
                    note.get_or_insert(tr("Джеб сбил замах!", "Jab interrupted the attack!"));
                }
                if crate::mastery::has_milestone(&st_now, "unarmed", 50) {
                    push_away(host, 0.55, 0.15);
                }
            }
            _ => {}
        }

        // 2. Удар со спины или из незамеченной скрытности кинжалом (и скейлинг кинжалов/короткого меча от Ловкости).
        let has_dagger = is_dagger(&weapon) || is_dagger(&off_weapon);
        if has_dagger || weapon == "common:sword_short" {
            let st = state::load(host, player.uuid());
            let agi = crate::hero::stat(&self.lib(), &st, "agility");
            if agi > 10.0 {
                extra += ((agi - 10.0) * 0.08) as f32;
            }
        }
        if has_dagger {
            let sneak = player.is_secondary_use_active(host) == Some(true);
            let (back, facing_away) = match (target.position(host), player.entity().position(host), target.rotation(host)) {
                (Some(vp), Some(ap), Some([yaw, _])) => {
                    let close = distance(vp, ap) < 4.5;
                    let behind = close && from_behind(f64::from(yaw), vp, ap);
                    // В приседе бонус работает только со спины или с фланга, а не в упор в лицо.
                    let to_player = (ap[0] - vp[0]).atan2(ap[2] - vp[2]).to_degrees();
                    let look_rad = (-f64::from(yaw)).to_radians();
                    let facing_deg = look_rad.sin().atan2(look_rad.cos()).to_degrees();
                    let diff = ((to_player - facing_deg + 540.0).rem_euclid(360.0) - 180.0).abs();
                    (behind, close && diff > 65.0)
                }
                _ => (false, false),
            };
            if back || (sneak && facing_away) {
                let pick = weapon == "common:knife_pickpocket" || off_weapon == "common:knife_pickpocket";
                extra += (if pick { 4.5 } else { 2.5 }) * crate::mastery::stealth_backstab_mult(&st_now) as f32;
                note = Some(tr("Удар в спину!", "Backstab!"));
                self.practice(host, player, "stealth", 0.45);
                player.play_sound(host, "minecraft:entity.player.attack.crit", SoundSource::Players, 0.75, 1.35);
                burst(host, "minecraft:crit", 8);
            }
        }

        // 3. Контрудар после блока/парирования для любого оружия ближнего боя (+25%, «Клинок дозорного» +45%).
        let now = self.now();
        if is_melee_weapon(&weapon) || is_melee_weapon(&off_weapon) {
            let riposte = self.live(player.uuid(), |l| {
                if now <= l.riposte_until {
                    l.riposte_until = 0;
                    true
                } else {
                    false
                }
            });
            if riposte {
                let is_warden = weapon == "common:sword_warden" || off_weapon == "common:sword_warden";
                extra += riposte_bonus(base_dmg, is_warden, &st_now) as f32;
                note = Some(if is_warden {
                    tr("Контрудар дозорного!", "Warden's riposte!")
                } else {
                    tr("Контрудар!", "Riposte!")
                });
                player.play_sound(host, "minecraft:entity.player.attack.crit", SoundSource::Players, 0.9, 1.22);
                burst(host, "minecraft:crit", 10);
            }
        }

        // 4. Топоры против бронированных врагов.
        if is_axe(&weapon) && is_armored_foe(&kind) {
            extra += 2.0;
            note.get_or_insert(tr("Пробитие брони!", "Armour pierced!"));
            player.play_sound(host, "minecraft:item.shield.break", SoundSource::Players, 0.45, 1.35);
            burst(host, "minecraft:crit", 6);
        }

        // 5. Булавы / молоты / «Кистень камнелома» против нежити и панцирных + оглушение.
        if is_blunt(&weapon) {
            if is_undead_or_mire(&kind) || is_armored_foe(&kind) {
                extra += if weapon == "common:mace_quarry" { 3.5 } else { 2.2 };
                note.get_or_insert(tr("Сокрушение!", "Crushing blow!"));
                player.play_sound(host, "minecraft:block.anvil.land", SoundSource::Players, 0.3, 0.72);
                burst(host, "minecraft:smoke", 6);
            }
            if weapon == "common:mace_quarry" || self.roll() < 0.3 {
                stun = true;
            }
        }

        // 6. Серебро («Серебряный кортик» или подгонка кузнеца `silver`, в любой руке).
        let undead_mire = is_undead_or_mire(&kind);
        let has_silver_dagger = weapon == "common:dagger_silver" || off_weapon == "common:dagger_silver";
        let has_silver_temper = temper.silver || off_temper.silver;
        if undead_mire && (has_silver_dagger || has_silver_temper) {
            extra += if has_silver_dagger { 3.5 } else { 3.0 };
            note.get_or_insert(tr("Серебро жжёт!", "Silver burns!"));
            player.play_sound(host, "minecraft:block.fire.extinguish", SoundSource::Players, 0.5, 1.45);
            burst(host, "minecraft:soul_fire_flame", 7);
        }

        // 7. Активное масло на клинке (расходует 1 заряд при ударе оружием).
        if armed(&weapon) {
            self.apply_oil_effect(host, player, target, &kind, &mut extra, &mut note);
        }

        // 8. Чары «Жар клинка» и воздушный шлейф «Острия ветра».
        self.apply_fire_blade_effect(host, player, target, &kind, &mut extra, &mut note);
        if self.live(player.uuid(), |l| l.wind_edge_until > now) {
            burst(host, "minecraft:small_gust", 2);
        }

        if stun {
            give_effect(host, target, "minecraft:slowness", 2, 2);
            give_effect(host, target, "minecraft:weakness", 2, 0);
            note.get_or_insert(tr("Оглушён!", "Stunned!"));
            burst(host, "minecraft:smoke", 5);
        }

        if extra > 0.0
            && let Some(hp) = living.health(host)
        {
            if hp <= extra {
                living.set_health(host, 0.5);
                let _ = target.hurt(host, "minecraft:player_attack", 4.0, Some(player.entity()), Some(player.entity()));
            } else {
                living.set_health(host, hp - extra);
            }
        }
        if let Some(msg) = note {
            let _ = player.action_bar(host, colored(msg, "#e8c872"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_classes_and_backstab_geometry() {
        assert!(is_dagger("common:dagger") && is_dagger("common:knife_pickpocket") && is_dagger("common:dagger_silver"));
        assert!(is_axe("common:axe_wood") && !is_axe("common:sword_iron"));
        assert!(is_blunt("common:mace_iron") && is_blunt("common:mace_quarry") && is_blunt("common:club_goblin"));
        assert!(is_undead_or_mire("minecraft:skeleton") && is_undead_or_mire("common:swamp_troll"));
        assert!(!is_undead_or_mire("common:grey_wolf"));
        assert!(from_behind(0.0, [0.0, 70.0, 0.0], [0.0, 70.0, -2.0]));
        assert!(!from_behind(0.0, [0.0, 70.0, 0.0], [0.0, 70.0, 2.0]));
        assert!(is_heavy_beast("common:forest_bear") && is_heavy_beast("common:swamp_troll") && is_heavy_beast("common:boar"));
        assert!(!is_heavy_beast("common:grey_wolf"));
        assert!(is_herb_item("common:singing_grass") && is_herb_item("common:river_sedge") && !is_herb_item("minecraft:bread"));
        assert!(
            is_alchemy_drink("common:potion_mana") && is_alchemy_drink("common:antidote") && !is_alchemy_drink("minecraft:cooked_beef")
        );
    }

    #[test]
    fn silvering_preserves_balance_temper_and_reads_legacy() {
        let mut data = Compound::new();
        apply_temper_to_compound(&mut data, "heavy");
        apply_temper_to_compound(&mut data, "silver");
        let t = temper_info_from_compound(&data);
        assert_eq!(t.balance, "heavy");
        assert!(t.silver);
        assert_eq!(t.label(), "Утяжелённый · Посеребрённый");

        // Обратный порядок: серебро → облегчение.
        let mut data2 = Compound::new();
        apply_temper_to_compound(&mut data2, "silver");
        apply_temper_to_compound(&mut data2, "light");
        let t2 = temper_info_from_compound(&data2);
        assert_eq!(t2.balance, "light");
        assert!(t2.silver);

        // Старый предмет только с `saga_temper: "silver"` или `"heavy"`.
        let mut legacy_silver = Compound::new();
        legacy_silver.insert("saga_temper".into(), Tag::String("silver".into()));
        let ts = temper_info_from_compound(&legacy_silver);
        assert_eq!(ts.balance, "");
        assert!(ts.silver);
    }

    #[test]
    fn riposte_works_for_any_melee_and_warden_hits_harder() {
        let mut s = crate::state::State::default();
        let normal = riposte_bonus(8.0, false, &s);
        let warden = riposte_bonus(8.0, true, &s);
        assert!((normal - 2.0).abs() < 1e-6);
        assert!((warden - 3.6).abs() < 1e-6);
        s.practices.insert("block".into(), 25.0);
        assert!(riposte_bonus(8.0, false, &s) > normal * 1.5);
    }

    #[test]
    fn bow_draw_and_speed_scaling_and_wind_bow_keep_zero_invariant() {
        // Инвариант probe/smoke: при archery == 0 без баффов натяг и скорость не меняются (ровно 1.0).
        assert!((bow_draw_mult(0.0, false, false) - 1.0).abs() < 1e-6);
        assert!((bow_speed_mult(0.0, false, false) - 1.0).abs() < 1e-6);

        // К 75 уровню archery: +28% натяг, +18% скорость стрелы.
        assert!((bow_draw_mult(75.0, false, false) - 1.28).abs() < 1e-6);
        assert!((bow_speed_mult(75.0, false, false) - 1.18).abs() < 1e-6);

        // Остриё ветра: +20% натяг, +30% скорость.
        assert!((bow_draw_mult(0.0, true, false) - 1.20).abs() < 1e-6);
        assert!((bow_speed_mult(0.0, true, false) - 1.30).abs() < 1e-6);

        // Ветреная тетива: +50% натяг, +25% скорость.
        assert!((bow_draw_mult(0.0, false, true) - 1.50).abs() < 1e-6);
        assert!((bow_speed_mult(0.0, false, true) - 1.25).abs() < 1e-6);

        // Проверка on_arrow_loose на FakeHost: без навыка charge не меняется, с Ветреной тетивой растёт на 50%.
        let e = Engine::default();
        let mut h = mod_api::testing::FakeHost::new();
        h.join(1, 11);
        let host: &mut dyn ServerHost = &mut h;
        let p = host.player(1).unwrap();
        let mut charge = 10;
        e.on_arrow_loose(host, p, &mut charge);
        assert_eq!(charge, 10);

        e.live(1, |l| l.wind_bow_until = e.now() + 38);
        e.on_arrow_loose(host, p, &mut charge);
        assert_eq!(charge, 15);
    }

    #[test]
    fn oil_and_fire_blade_work_on_arrows_and_consume_charges() {
        // Луки признаны оружием в law::armed -> apply_oil работает при луке на панели/в руке.
        assert!(armed("minecraft:bow") && armed("common:bow_long") && armed("common:bow_hunter"));

        // Масла расходуются по 1 заряду за удар/стрелу и обнуляются на последнем заряде или по времени.
        let mut oil = Some(ActiveOil { kind: Oil::Silver, hits: 2, until: 100 });
        assert_eq!(consume_oil_hit(&mut oil, 10), Some(Oil::Silver));
        assert_eq!(oil.map(|o| o.hits), Some(1));
        assert_eq!(consume_oil_hit(&mut oil, 20), Some(Oil::Silver));
        assert!(oil.is_none());

        let mut expired = Some(ActiveOil { kind: Oil::Pitch, hits: 5, until: 50 });
        assert_eq!(consume_oil_hit(&mut expired, 51), None);
        assert!(expired.is_none());

        // Жар клинка: +2.5 огня, 4с (80 тиков) горения, срыв регенерации у болотного тролля.
        let mut charges = 2u8;
        assert_eq!(consume_fire_blade_charge(&mut charges, "common:grey_wolf"), Some((2.5, 80, "Жар клинка!", false)));
        assert_eq!(charges, 1);
        assert_eq!(consume_fire_blade_charge(&mut charges, "common:swamp_troll"), Some((2.5, 80, "Огонь сбил регенерацию тролля!", true)));
        assert_eq!(charges, 0);
        assert_eq!(consume_fire_blade_charge(&mut charges, "common:grey_wolf"), None);
    }
}
