//! Собирает имена файлов движений в список, чтобы новый файл подхватывался сам.
use std::{env, fs, path::Path};

fn main() {
    let here = env::var("CARGO_MANIFEST_DIR").unwrap();
    // Показ лент (tools/moves_preview) собирается отдельно и берёт те же файлы.
    let clips = [Path::new(&here).join("clips"), Path::new(&here).join("../../moves/clips")].into_iter().find(|p| p.is_dir()).unwrap();
    println!("cargo:rerun-if-changed={}", clips.display());
    let list = |dir: &Path| -> String {
        let mut names: Vec<_> =
            fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        names.sort();
        names
            .iter()
            .map(|p| {
                format!(
                    "    ({:?}, include_str!({:?})),\n",
                    p.file_stem().unwrap().to_str().unwrap(),
                    Path::new("../clips").join(p.strip_prefix(&clips).unwrap())
                )
            })
            .collect()
    };
    let text = format!(
        "// Список движений создаётся автоматически при сборке.\npub const CLIP_FILES: &[(&str, &str)] = &[\n{}];\npub const FIRST_FILES: &[(&str, &str)] = &[\n{}];\n\
         pub const LIFE_FILES: &[(&str, &str)] = &[\n{}];\npub const BEAST_FILES: &[(&str, &str)] = &[\n{}];\n",
        list(&clips),
        list(&clips.join("first")),
        list(&clips.join("life")),
        list(&clips.join("beast"))
    );
    // Horizon проверяет только явные пути внутри мода, в том числе у вложенных include_str!.
    let catalog = clips.parent().unwrap().join("src/clip_files.rs");
    if fs::read_to_string(&catalog).ok().as_deref() != Some(&text) {
        // Предпросмотр и игра могут собираться одновременно.
        let temp = clips.join(format!(".files-{}.tmp", std::process::id()));
        fs::write(&temp, text).unwrap();
        fs::rename(temp, catalog).unwrap();
    }
}
