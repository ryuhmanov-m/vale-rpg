//! Облик героя из картинки истории. Только на экране: сервер присылает имя картинки, остальное здесь.
use mod_api::*;

const TEXTURE: &str = "saga:hero";

#[derive(Default)]
pub struct Look {
    /// Какую картинку просили в последний раз, даже если она не подошла.
    asked: String,
    made: bool,
    model: Option<PlayerModel>,
}

impl Look {
    pub fn current(&self) -> Option<PlayerSkinOverride> {
        Some(PlayerSkinOverride::new(Identifier::parse(TEXTURE).ok()?, self.model?))
    }

    pub fn wear(&mut self, host: &mut dyn ClientHost, image: &str) {
        if self.asked == image {
            return;
        }
        self.asked = image.to_string();
        self.model = None;
        if image.is_empty() {
            return;
        }
        match self.load(host, image) {
            Ok(model) => self.model = Some(model),
            Err(e) => eprintln!("saga: облик героя {image}: {e}"),
        }
    }

    fn load(&mut self, host: &mut dyn ClientHost, image: &str) -> Result<PlayerModel, String> {
        let place = Identifier::parse(image).map_err(|_| "негодное имя картинки")?;
        let bytes = host.resource(PackType::ClientResources, &place).ok_or("нет такой картинки")?;
        let pixels = skin(&bytes)?;
        let id = Identifier::parse(TEXTURE).map_err(|e| e.to_string())?;
        if self.made {
            host.update_dynamic_texture(&id, 64, 64, &pixels).map_err(|e| e.to_string())?;
        } else {
            host.create_dynamic_texture(&id, 64, 64, &pixels).map_err(|e| e.to_string())?;
            self.made = true;
        }
        // У узких рук последние столбцы развёртки руки пусты.
        let slim = (20..32).all(|y| pixels[(y * 64 + 54) * 4 + 3] == 0);
        Ok(if slim { PlayerModel::Slim } else { PlayerModel::Wide })
    }
}

/// Точки картинки 64×64 по четыре байта.
fn skin(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    if (reader.info().width, reader.info().height) != (64, 64) {
        return Err("нужна картинка 64 на 64".into());
    }
    let mut out = vec![0; reader.output_buffer_size().ok_or("картинка слишком велика")?];
    reader.next_frame(&mut out).map_err(|e| e.to_string())?;
    if out.len() != 64 * 64 * 4 { Err("нужна цветная картинка".into()) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hero_picture_reads() {
        let pixels = super::skin(include_bytes!("../../common/assets/common/textures/entity/hero/hero.png")).unwrap();
        assert!(pixels[(12 * 64 + 12) * 4 + 3] == 255, "лицо непрозрачно");
    }
}
