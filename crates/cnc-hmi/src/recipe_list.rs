//! Список рецептов с диска (TASK17, шаг 1): каталог рецептов станка →
//! метаданные файлов (имя, размер, статус парсинга).
//!
//! Битый файл **помечается** ([`RecipeStatus::Broken`]), а не роняет UI —
//! приёмка TASK17: «битый рецепт помечен, не роняет UI». Парсинг — тот же
//! [`cnc_model::binary_recipe::parse_binary_recipe`], что и загрузчик
//! (round-trip уже тестирован в cnc-model).
//!
//! Каталог конфигерируемый: на HMI-ПК станка `C:\Rolling\Recipe\`, у нас —
//! настройка запуска (`--recipe-dir <path>` в main.rs).

use std::fs;
use std::path::{Path, PathBuf};

use cnc_model::binary_recipe::{BinaryRecipe, parse_binary_recipe};

/// Статус файла рецепта в списке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeStatus {
    /// Файл распарсен успешно.
    Valid,
    /// Файл битый (не парсится): причина — текст ошибки разбора.
    Broken(String),
}

/// Одна запись списка рецептов (метаданные для отображения).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeEntry {
    /// Имя файла = имя рецепта.
    pub name: String,
    /// Полный путь к файлу.
    pub path: PathBuf,
    /// Размер файла (байты).
    pub size: u64,
    /// Статус парсинга.
    pub status: RecipeStatus,
}

/// Результат сканирования каталога рецептов.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecipeListScan {
    /// Записи (отсортированы по имени).
    pub entries: Vec<RecipeEntry>,
    /// Ошибка чтения каталога (нет каталога / нет прав): текст для UI.
    pub dir_error: Option<String>,
}

impl RecipeListScan {
    /// Есть ли валидные рецепты (для статуса UI).
    #[must_use]
    pub fn has_valid(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.status == RecipeStatus::Valid)
    }
}

/// Сканирование каталога рецептов: файлы (без подкаталогов), сортировка по
/// имени, парсинг каждого файла (битые помечаются, каталог-ошибки — в
/// [`RecipeListScan::dir_error`]).
#[must_use]
pub fn scan_recipe_dir(dir: &Path) -> RecipeListScan {
    let reader = match fs::read_dir(dir) {
        Ok(reader) => reader,
        Err(err) => {
            return RecipeListScan {
                entries: Vec::new(),
                dir_error: Some(format!("каталог рецептов недоступен: {err}")),
            };
        }
    };
    let mut scan = RecipeListScan::default();
    for entry in reader.flatten() {
        let path = entry.path();
        // Только файлы: подкаталоги в список рецептов не входят.
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let status = match fs::read(&path) {
            Ok(bytes) => match parse_binary_recipe(&bytes) {
                Ok(_) => RecipeStatus::Valid,
                Err(parse_err) => RecipeStatus::Broken(parse_err.to_string()),
            },
            Err(io_err) => RecipeStatus::Broken(io_err.to_string()),
        };
        scan.entries.push(RecipeEntry {
            name,
            path,
            size,
            status,
        });
    }
    scan.entries.sort_by(|a, b| a.name.cmp(&b.name));
    scan
}

/// Загрузка выбранного рецепта с диска (парсинг файла).
///
/// # Errors
/// Текст ошибки ввода-вывода или разбора ([`ModelError`], Display).
pub fn load_selected_recipe(path: &Path) -> Result<BinaryRecipe, String> {
    let bytes = fs::read(path).map_err(|e| format!("чтение {}: {e}", path.display()))?;
    parse_binary_recipe(&bytes).map_err(|e| format!("разбор {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Юнит-тесты (скан с битыми файлами)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use cnc_model::binary_recipe::{FULL_SIZE, TRUNCATED_SIZE, write_binary_recipe};
    use cnc_model::machine::{BOOL32_LEN, BUKUM_COLS, BUKUM_ROWS, SETTINGS_COLS, SETTINGS_ROWS};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Валидный рецепт-образец (строка 0 — Büküm, строка 3 — SON).
    fn sample_recipe() -> BinaryRecipe {
        let mut bukum_rows = [[0.0; BUKUM_COLS]; BUKUM_ROWS];
        bukum_rows[0] = [
            1.0, 2.0, 420.0, 0.0, 35.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        bukum_rows[3] = [
            16.0, 0.0, 980.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        let mut settings = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        settings[9][0] = 60.0;
        settings[9][1] = 260.0;
        settings[9][2] = 270.0;
        settings[9][3] = 470.0;
        let mut selections = [false; BOOL32_LEN];
        selections[1] = true;
        BinaryRecipe {
            bukum_rows,
            extra_rows: Vec::new(),
            settings,
            selections,
            truncated_tail: false,
        }
    }

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cnc_hmi_recipe_list_{name}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn scan_marks_valid_and_broken_files() {
        let dir = unique_temp_dir("scan");
        // Валидный рецепт (полный 26592 B).
        write_binary_recipe(&dir.join("bkk_recipe"), &sample_recipe()).expect("write valid");
        // Битый файл: мусор правильного размера.
        fs::write(dir.join("broken_recipe"), vec![0xFFu8; FULL_SIZE]).expect("write broken");
        // Файл неверного размера.
        fs::write(dir.join("short_recipe"), vec![0u8; 100]).expect("write short");
        // Усечённый реальный размер (26591 B) — валиден (хвост False).
        let mut truncated = vec![0u8; TRUNCATED_SIZE];
        truncated[TRUNCATED_SIZE - 5..].copy_from_slice(b"False");
        fs::write(dir.join("truncated_recipe"), truncated).expect("write truncated");

        let scan = scan_recipe_dir(&dir);
        assert_eq!(scan.dir_error, None, "каталог читается");
        let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "bkk_recipe",
                "broken_recipe",
                "short_recipe",
                "truncated_recipe"
            ],
            "сортировка по имени"
        );

        let by_name = |name: &str| scan.entries.iter().find(|e| e.name == name).expect("entry");
        assert_eq!(by_name("bkk_recipe").status, RecipeStatus::Valid);
        assert_eq!(by_name("truncated_recipe").status, RecipeStatus::Valid);
        assert!(
            matches!(&by_name("broken_recipe").status, RecipeStatus::Broken(_)),
            "мусор помечен битым"
        );
        assert!(
            matches!(&by_name("short_recipe").status, RecipeStatus::Broken(_)),
            "неверный размер помечен битым"
        );
        assert!(scan.has_valid());
        // Размер файлов зафиксирован.
        assert_eq!(by_name("bkk_recipe").size, FULL_SIZE as u64);

        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn scan_missing_dir_reports_error_not_panic() {
        let scan = scan_recipe_dir(Path::new("/nonexistent/recipe/dir/xyz"));
        assert!(scan.entries.is_empty());
        assert!(scan.dir_error.is_some(), "ошибка каталога — в dir_error");
        assert!(!scan.has_valid());
    }

    #[test]
    fn scan_skips_subdirectories() {
        let dir = unique_temp_dir("subdir");
        fs::create_dir_all(dir.join("nested")).expect("subdir");
        write_binary_recipe(&dir.join("real_recipe"), &sample_recipe()).expect("write");
        let scan = scan_recipe_dir(&dir);
        assert_eq!(scan.entries.len(), 1, "подкаталог не попадает в список");
        assert_eq!(scan.entries[0].name, "real_recipe");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn load_selected_parses_and_errors() {
        let dir = unique_temp_dir("load");
        let path = dir.join("recipe.bin");
        write_binary_recipe(&path, &sample_recipe()).expect("write");
        let recipe = load_selected_recipe(&path).expect("parse");
        assert_eq!(recipe.bukum_rows[0][0], 1.0);
        assert_eq!(recipe.bukum_rows[3][0], 16.0);
        // Битый файл — ошибка строкой, без паники.
        fs::write(&path, vec![0u8; 10]).expect("write broken");
        let err = load_selected_recipe(&path).unwrap_err();
        assert!(err.contains("разбор"), "сообщение об ошибке: {err}");
        // Нет файла — ошибка ввода-вывода.
        fs::remove_file(&path).expect("remove");
        let err = load_selected_recipe(&path).unwrap_err();
        assert!(err.contains("чтение"), "сообщение об ошибке: {err}");
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
