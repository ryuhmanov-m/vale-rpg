//! Кладёт поверх ванильных картинок набор «Поздняя осень». Картинки лежат в отдельном пакете autumn:
//! при регистрации Horizon заново читает и проверяет весь архив с набором. Свет — отдельный набор шейдеров, см. tools/build.py.
//! Также отсекает дальние частицы дыма и огня костров за границей дымки, чтобы костры не просвечивали из-за края видимости.
use mod_api::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Последнее положение игрока и предельная дальность (квадрат) для дальнего дыма/огня.
/// Частицы появляются на горячем пути, поэтому без замка: три числа по отдельности.
/// Рассогласование на один такт между ними безвредно — дым отсекается с запасом.
struct View {
    x: AtomicU64,
    z: AtomicU64,
    /// Квадрат дальности; не число — игрока нет, ничего не отсекаем.
    limit_sq: AtomicU64,
}

impl Default for View {
    fn default() -> Self {
        Self { x: AtomicU64::new(0), z: AtomicU64::new(0), limit_sq: AtomicU64::new(f64::NAN.to_bits()) }
    }
}

impl View {
    fn set(&self, at: Option<([f64; 3], f64)>) {
        let Some((pos, limit_sq)) = at else {
            self.limit_sq.store(f64::NAN.to_bits(), Ordering::Relaxed);
            return;
        };
        self.x.store(pos[0].to_bits(), Ordering::Relaxed);
        self.z.store(pos[2].to_bits(), Ordering::Relaxed);
        self.limit_sq.store(limit_sq.to_bits(), Ordering::Relaxed);
    }

    /// Дальше ли точка предела. Без игрока — нет.
    fn beyond(&self, at: [f64; 3]) -> bool {
        let limit_sq = f64::from_bits(self.limit_sq.load(Ordering::Relaxed));
        if !(limit_sq > 0.0) {
            return false;
        }
        let dx = at[0] - f64::from_bits(self.x.load(Ordering::Relaxed));
        let dz = at[2] - f64::from_bits(self.z.load(Ordering::Relaxed));
        dx * dx + dz * dz > limit_sq
    }
}

#[derive(Default)]
struct Mod {
    view: View,
    /// Ключи частиц костра и дыма, которые не должны просвечивать за краем видимости.
    hearth: OnceLock<Vec<ParticleKey>>,
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let keys: Vec<ParticleKey> = [
            "minecraft:campfire_cosy_smoke",
            "minecraft:campfire_signal_smoke",
            "minecraft:smoke",
            "minecraft:large_smoke",
            "minecraft:flame",
            "minecraft:lava",
        ]
        .into_iter()
        .map(|name| r.particle_key(name))
        .collect();
        let _ = self.hearth.set(keys);
    }

    fn add_pack_finders(&self, _: HostSide<'_>, event: &mut AddPackFindersEvent<'_>) {
        if event.packs.pack_type() != PackType::ClientResources {
            return;
        }
        let Ok(place) = Identifier::parse("saga_autumn:assets/saga_autumn/resourcepacks/autumn") else { return };
        let title = Text::translate_with_fallback("pack.saga_mood.autumn", "Late Autumn", vec![]);
        let mut pack = PackRegistration::new(place, PackType::ClientResources, title);
        (pack.always_active, pack.hidden) = (true, true);
        let _ = event.packs.add_pack_finders(pack);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let Some(me) = host.local_player() else {
            self.view.set(None);
            return;
        };
        let Some(pos) = me.entity().position(host) else { return };
        let chunks = f64::from(host.graphics_options().render_distance.max(4));
        let limit = (chunks * 16.0 * 0.62).clamp(44.0, 96.0);
        self.view.set(Some((pos, limit * limit)));
    }

    fn client_particle_added(&self, _: &dyn LoopContext, event: &mut ClientParticleAddedEvent<'_>) -> Flow {
        let Some(keys) = self.hearth.get() else { return Flow::Continue };
        if !keys.contains(&event.options.ty) {
            return Flow::Continue;
        }
        if self.view.beyond(event.position) { Flow::Cancel } else { Flow::Continue }
    }
}

#[test]
fn far_smoke_is_cut_without_a_lock() {
    let view = View::default();
    assert!(!view.beyond([1000.0, 0.0, 0.0]), "без игрока ничего не отсекаем");
    view.set(Some(([10.0, 64.0, -5.0], 44.0 * 44.0)));
    assert!(!view.beyond([40.0, 200.0, -5.0]));
    assert!(view.beyond([60.0, 64.0, -5.0]));
    view.set(None);
    assert!(!view.beyond([60.0, 64.0, -5.0]));
}
