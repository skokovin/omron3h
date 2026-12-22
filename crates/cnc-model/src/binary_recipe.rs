//! Бинарные рецепты `Rolling/Recipe/<имя>` (и `Adana yedek/Recipe/*`).
//!
//! Формат (`RECIPE_FORMATS.md` §1): рекорд = **6 ASCII-байт**, содержимое —
//! десятичное число (разделитель `.`; на чтении также допускать `,`) или
//! `True`/`False`, дополнение — **NUL (0x00)**. Плоская нумерация рекордов
//! (0-based):
//!
//! - рекорды `0..4000`   — `BukumData[200][20]` построчно (VB-загрузчик читает
//!   только строки 0–49; строки 50–199 сохраняются в [`BinaryRecipe::extra_rows`],
//!   если ненулевые);
//! - рекорды `4000..4400` — `Settings[20][20]` (рекорд = 4000 + k*20 + j);
//! - рекорды `4400..4432` — `Selections[0..31]` (`True`/`False`).
//!
//! Реальные файлы станка имеют размер **26591 B** = 4431 полный рекорд + 5 байт
//! `False` без завершающего NUL (усечённый рекорд 4432 — см. §1.3 RECIPE_FORMATS);
//! парсер толерантно принимает и 26591 B, и полные 26592 B.
//!
//! Исправленный legacy-баг `Selections` (RECIPE_FORMATS §6.1): в VB
//! `If Strings.Trim(record)` при `OptionStrict=Off` давало `True` для ЛЮБОЙ
//! непустой строки, включая `"False"`. Здесь — строгий разбор: `"true"` → true,
//! `"false"` → false (регистронезависимо, после trim пробелов/NUL), пусто → false,
//! иначе [`ModelError::InvalidSelection`].

use std::fs;
use std::path::Path;

use crate::error::ModelError;
use crate::machine::{
    BOOL32_LEN, BUKUM_COLS, BUKUM_ROWS, RECIPE_BUKUM_ROWS, SETTINGS_COLS, SETTINGS_ROWS,
};

/// Размер рекорда в байтах (`FileOpen ..., OpenMode.Random, , , 6`).
pub const RECORD_SIZE: usize = 6;
/// Полный размер файла рецепта: 4432 рекорда × 6 = 26592 B.
pub const FULL_SIZE: usize = 4432 * RECORD_SIZE;
/// Размер реальных файлов станка: 26591 B (усечённый хвостовой NUL).
pub const TRUNCATED_SIZE: usize = FULL_SIZE - 1;

/// Распарсенный бинарный рецепт.
#[derive(Debug, Clone, PartialEq)]
pub struct BinaryRecipe {
    /// Строки `BukumData` 0..50 (то, что реально загружает VB-загрузчик).
    pub bukum_rows: [[f64; BUKUM_COLS]; BUKUM_ROWS],
    /// Ненулевые строки `BukumData` 50..200: `(индекс строки, значения)`.
    /// В реальных 90 файлах станка пусты (строки 50–199 обнулены `SaveRecipe`).
    pub extra_rows: Vec<(usize, [f64; BUKUM_COLS])>,
    /// `Settings[20][20]`.
    pub settings: [[f64; SETTINGS_COLS]; SETTINGS_ROWS],
    /// `Selections[0..31]` (строгий разбор `True`/`False`, не legacy-баг).
    pub selections: [bool; BOOL32_LEN],
    /// Файл был усечён (26591 B): `Selections[31]` разобран из 5-байтового хвоста.
    pub truncated_tail: bool,
}

/// Разбор байтов бинарного рецепта (26591 или 26592 B).
///
/// # Errors
/// - [`ModelError::InvalidLength`] — размер не 26591/26592;
/// - [`ModelError::InvalidTail`] — хвост усечённого файла не `True`/`False`;
/// - [`ModelError::InvalidNumber`] — рекорд не распознан как число;
/// - [`ModelError::InvalidSelection`] — рекорд `Selections` не `True`/`False`/пусто.
pub fn parse_binary_recipe(bytes: &[u8]) -> Result<BinaryRecipe, ModelError> {
    match bytes.len() {
        FULL_SIZE => parse_records(&bytes[..FULL_SIZE]),
        TRUNCATED_SIZE => {
            let full = TRUNCATED_SIZE / RECORD_SIZE; // 4431 полных рекорда
            let tail = &bytes[full * RECORD_SIZE..];
            let tail_text = String::from_utf8_lossy(tail);
            let normalized = trim_nul_space(&tail_text).to_ascii_lowercase();
            if normalized != "true" && normalized != "false" {
                return Err(ModelError::InvalidTail {
                    tail: tail_text.into_owned(),
                });
            }
            let mut recipe = parse_records(&bytes[..full * RECORD_SIZE])?;
            recipe.selections[BOOL32_LEN - 1] = normalized == "true";
            recipe.truncated_tail = true;
            Ok(recipe)
        }
        size => Err(ModelError::InvalidLength { size }),
    }
}

fn parse_records(bytes: &[u8]) -> Result<BinaryRecipe, ModelError> {
    let records = bytes.len() / RECORD_SIZE;
    let mut all_rows: Vec<[f64; BUKUM_COLS]> = vec![[0.0; BUKUM_COLS]; RECIPE_BUKUM_ROWS];

    for record in 0..records.min(4000) {
        let text = decode_record(
            &bytes[record * RECORD_SIZE..(record + 1) * RECORD_SIZE],
            record,
        )?;
        let value = parse_number(&text, record)?;
        let row = record / BUKUM_COLS;
        let col = record % BUKUM_COLS;
        all_rows[row][col] = value;
    }

    let mut recipe = BinaryRecipe {
        bukum_rows: [[0.0; BUKUM_COLS]; BUKUM_ROWS],
        extra_rows: Vec::new(),
        settings: [[0.0; SETTINGS_COLS]; SETTINGS_ROWS],
        selections: [false; BOOL32_LEN],
        truncated_tail: false,
    };

    for (row, values) in all_rows.iter().enumerate() {
        if row < BUKUM_ROWS {
            recipe.bukum_rows[row] = *values;
        } else if values.iter().any(|&value| value != 0.0) {
            recipe.extra_rows.push((row, *values));
        }
    }

    for record in 4000..records.min(4400) {
        let text = decode_record(
            &bytes[record * RECORD_SIZE..(record + 1) * RECORD_SIZE],
            record,
        )?;
        let value = parse_number(&text, record)?;
        let index = record - 4000;
        recipe.settings[index / SETTINGS_COLS][index % SETTINGS_COLS] = value;
    }

    for record in 4400..records.min(4432) {
        let text = decode_record(
            &bytes[record * RECORD_SIZE..(record + 1) * RECORD_SIZE],
            record,
        )?;
        let value = parse_selection(&text, record)?;
        recipe.selections[record - 4400] = value;
    }

    Ok(recipe)
}

/// Чтение файла рецепта с диска.
///
/// # Errors
/// Ошибки ввода-вывода ([`ModelError::Io`]) и разбор ([`parse_binary_recipe`]).
pub fn read_binary_recipe(path: &Path) -> Result<BinaryRecipe, ModelError> {
    let bytes = fs::read(path).map_err(|e| ModelError::io(Some(path), e))?;
    parse_binary_recipe(&bytes)
}

/// Запись рецепта на диск (всегда полные 26592 B).
///
/// # Errors
/// [`encode_binary_recipe`] (ширина полей) и ошибки ввода-вывода.
pub fn write_binary_recipe(path: &Path, recipe: &BinaryRecipe) -> Result<(), ModelError> {
    let bytes = encode_binary_recipe(recipe)?;
    fs::write(path, bytes).map_err(|e| ModelError::io(Some(path), e))
}

/// Кодирование рецепта в байты бинарного файла — всегда полные **26592 B**
/// (4432 × 6, NUL-дополнение, `True`/`False`).
///
/// Строки 50..200 берутся из [`BinaryRecipe::extra_rows`], иначе — нули.
///
/// # Errors
/// - [`ModelError::FieldTooWide`] — числовое поле не умещается в 6 ASCII-байт
///   (тихая порча данных запрещена);
/// - [`ModelError::InvalidNumber`] — не-конечное число (NaN/inf) при кодировании.
pub fn encode_binary_recipe(recipe: &BinaryRecipe) -> Result<Vec<u8>, ModelError> {
    let mut out = Vec::with_capacity(FULL_SIZE);

    for row in 0..RECIPE_BUKUM_ROWS {
        let values = if row < BUKUM_ROWS {
            recipe.bukum_rows[row]
        } else if let Some((_, extra)) = recipe.extra_rows.iter().find(|&&(index, _)| index == row)
        {
            *extra
        } else {
            [0.0; BUKUM_COLS]
        };
        for (col, &value) in values.iter().enumerate() {
            let record = row * BUKUM_COLS + col;
            let text = format_value(value, record, &format!("BukumData[{row}][{col}]"))?;
            write_record(&mut out, &text);
        }
    }

    for (k, row_values) in recipe.settings.iter().enumerate() {
        for (j, &value) in row_values.iter().enumerate() {
            let record = 4000 + k * SETTINGS_COLS + j;
            let text = format_value(value, record, &format!("Settings[{k}][{j}]"))?;
            write_record(&mut out, &text);
        }
    }

    for &flag in &recipe.selections {
        write_record(&mut out, if flag { "True" } else { "False" });
    }

    debug_assert_eq!(out.len(), FULL_SIZE);
    Ok(out)
}

/// Декодирование одного 6-байтового рекорда: ASCII до первого NUL.
fn decode_record(bytes: &[u8], record: usize) -> Result<String, ModelError> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    match std::str::from_utf8(&bytes[..end]) {
        Ok(text) => Ok(text.to_string()),
        Err(_) => Err(ModelError::InvalidNumber {
            record,
            text: String::from_utf8_lossy(&bytes[..end]).into_owned(),
        }),
    }
}

/// Число из текста рекорда: пусто → 0.0; разделитель `,` заменяется на `.`.
fn parse_number(text: &str, record: usize) -> Result<f64, ModelError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(0.0);
    }
    trimmed
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| ModelError::InvalidNumber {
            record,
            text: text.to_string(),
        })
}

/// Строгий разбор `Selections`: `"true"`/`"false"` (регистронезависимо, trim
/// пробелов и NUL), пусто → false; иначе ошибка (исправление legacy-бага VB).
fn parse_selection(text: &str, record: usize) -> Result<bool, ModelError> {
    let normalized = trim_nul_space(text).to_ascii_lowercase();
    match normalized.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        "" => Ok(false),
        _ => Err(ModelError::InvalidSelection {
            record,
            text: text.to_string(),
        }),
    }
}

fn trim_nul_space(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\0' || c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// Форматирование значения для рекорда: не-конечные числа и ширина > 6 байт —
/// явные ошибки (без тихой порчи).
fn format_value(value: f64, record: usize, context: &str) -> Result<String, ModelError> {
    if !value.is_finite() {
        return Err(ModelError::InvalidNumber {
            record,
            text: value.to_string(),
        });
    }
    let text = value.to_string();
    if text.len() <= RECORD_SIZE {
        return Ok(text);
    }
    // Review P2: хвосты двоичной арифметики (12.300000000000001) не должны
    // ронять сохранение из UI — пробуем ужать точность, принимая округление
    // ТОЛЬКО если оно не искажает значение (погрешность ~1e-9). Иначе
    // (например, 123456.7 → «123457») — честная FieldTooWide: тихая порча
    // данных запрещена.
    for digits in 0..=5 {
        let candidate = format!("{:.*}", digits, value);
        if candidate.len() > RECORD_SIZE {
            continue;
        }
        let faithful = candidate
            .parse::<f64>()
            .is_ok_and(|back| (back - value).abs() <= value.abs() * 1e-9 + 1e-9);
        if faithful {
            return Ok(candidate);
        }
    }
    Err(ModelError::FieldTooWide {
        context: context.to_string(),
        value: text,
        max_len: RECORD_SIZE,
    })
}

/// Запись рекорда: текст + добивка NUL до 6 байт.
fn write_record(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    for _ in text.len()..RECORD_SIZE {
        out.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Рекорд: текст + NUL-добивка до 6 байт.
    fn record(text: &str) -> [u8; RECORD_SIZE] {
        let mut out = [0u8; RECORD_SIZE];
        out[..text.len()].copy_from_slice(text.as_bytes());
        out
    }

    /// Сборка полного (26592 B) файла: строки 0..200, Settings, Selections.
    fn build_file(
        rows: &[[f64; BUKUM_COLS]; RECIPE_BUKUM_ROWS],
        settings: &[[f64; SETTINGS_COLS]; SETTINGS_ROWS],
        selections: &[bool; BOOL32_LEN],
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(FULL_SIZE);
        for row in rows.iter() {
            for &value in row.iter() {
                out.extend_from_slice(&record(&value.to_string()));
            }
        }
        for row in settings.iter() {
            for &value in row.iter() {
                out.extend_from_slice(&record(&value.to_string()));
            }
        }
        for &flag in selections.iter() {
            out.extend_from_slice(&record(if flag { "True" } else { "False" }));
        }
        assert_eq!(out.len(), FULL_SIZE);
        out
    }

    fn sample_rows() -> [[f64; BUKUM_COLS]; RECIPE_BUKUM_ROWS] {
        let mut rows = [[0.0; BUKUM_COLS]; RECIPE_BUKUM_ROWS];
        // Строка 0: büküm из «25 rollingli».
        rows[0] = [
            1.0, 3.0, 100.0, 0.0, 91.0, 0.0, 350.0, 0.0, 0.0, 0.0, 299.6, 90.5, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        // Строка 1: rolling из «25 rollingli».
        rows[1] = [
            2.0, 1.0, 105.0, 90.0, 12.5, 12.5, 600.0, 0.0, 149.8, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        // Строка 2: Special из «25 rollingli» (коды осей 2, 10, 3, 6, 1).
        rows[2] = [
            8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 10.0, 3.0, 6.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        // Строка 3: Son.
        rows[3] = [
            16.0, 3.0, 100.0, -90.0, 91.0, 0.0, 280.0, 0.0, 0.0, 78.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        rows
    }

    fn sample_settings() -> [[f64; SETTINGS_COLS]; SETTINGS_ROWS] {
        let mut settings = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        settings[0][0] = 411.95;
        settings[0][1] = 659.12;
        settings[9] = [
            25.0, 98.0, 120.0, 120.0, 0.0, 0.0, 300.0, 300.0, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        settings
    }

    /// Первые 50 строк `sample_rows` — для поля `BinaryRecipe::bukom_rows`
    /// (структура хранит только строки 0..50, которые загружает VB).
    fn sample_bukum_rows() -> [[f64; BUKUM_COLS]; BUKUM_ROWS] {
        let full = sample_rows();
        let mut out = [[0.0; BUKUM_COLS]; BUKUM_ROWS];
        out.copy_from_slice(&full[..BUKUM_ROWS]);
        out
    }

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "cnc-model-binary-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn parse_full_26592() {
        let rows = sample_rows();
        let settings = sample_settings();
        let mut selections = [false; BOOL32_LEN];
        selections[1] = true;
        selections[2] = true;
        selections[10] = true;
        selections[11] = true;
        let bytes = build_file(&rows, &settings, &selections);
        assert_eq!(bytes.len(), FULL_SIZE);

        let recipe = parse_binary_recipe(&bytes).unwrap();
        assert!(!recipe.truncated_tail);
        assert_eq!(recipe.bukum_rows[0], rows[0]);
        assert_eq!(recipe.bukum_rows[1], rows[1]);
        assert_eq!(recipe.bukum_rows[2], rows[2]);
        assert_eq!(recipe.bukum_rows[3], rows[3]);
        assert_eq!(recipe.settings, settings);
        assert_eq!(recipe.selections, selections);
        assert!(recipe.extra_rows.is_empty());
    }

    #[test]
    fn parse_truncated_26591_false_tail() {
        let rows = sample_rows();
        let settings = sample_settings();
        let mut selections = [false; BOOL32_LEN];
        selections[1] = true;
        let full = build_file(&rows, &settings, &selections);
        // Реальные файлы станка: последние 5 байт `False` без завершающего NUL.
        let truncated: Vec<u8> = full[..TRUNCATED_SIZE].to_vec();
        assert_eq!(truncated.len(), 26591);
        assert_eq!(&truncated[TRUNCATED_SIZE - 5..], b"False");

        let recipe = parse_binary_recipe(&truncated).unwrap();
        assert!(recipe.truncated_tail);
        // Исправление legacy-бага: `False` остаётся false (VB давало true).
        assert!(!recipe.selections[31]);
        assert!(recipe.selections[1]);
        assert_eq!(recipe.bukum_rows[0], rows[0]);
    }

    #[test]
    fn parse_truncated_26591_true_tail() {
        let rows = sample_rows();
        let settings = sample_settings();
        let mut selections = [false; BOOL32_LEN];
        selections[31] = true;
        let full = build_file(&rows, &settings, &selections);
        let truncated: Vec<u8> = full[..TRUNCATED_SIZE].to_vec();
        assert_eq!(&truncated[TRUNCATED_SIZE - 5..], b"True\0");

        let recipe = parse_binary_recipe(&truncated).unwrap();
        assert!(recipe.truncated_tail);
        assert!(recipe.selections[31]);
    }

    #[test]
    fn parse_invalid_sizes_and_tails() {
        // 26591 B с мусорным хвостом (5 байт, не True/False).
        let mut bytes = vec![0u8; TRUNCATED_SIZE];
        bytes[TRUNCATED_SIZE - 5..].copy_from_slice(b"xxxxx");
        match parse_binary_recipe(&bytes).err() {
            Some(ModelError::InvalidTail { tail }) => assert_eq!(tail, "xxxxx"),
            other => panic!("ожидался InvalidTail, получен {other:?}"),
        }
        // Прочие размеры.
        assert!(matches!(
            parse_binary_recipe(&[0u8; 100]).unwrap_err(),
            ModelError::InvalidLength { size: 100 }
        ));
        assert!(parse_binary_recipe(&vec![0u8; FULL_SIZE + 6]).is_err());
        assert!(parse_binary_recipe(&[]).is_err());
    }

    #[test]
    fn selections_strict_parsing() {
        // Строгий разбор: «False» → false (legacy-баг исправлен).
        assert!(!parse_selection("False", 0).unwrap());
        assert!(parse_selection("True", 0).unwrap());
        assert!(parse_selection(" true ", 0).unwrap());
        assert!(parse_selection("TRUE\0", 0).unwrap());
        assert!(!parse_selection("", 0).unwrap());
        assert!(!parse_selection("\0\0", 0).unwrap());
        // Мусор (включая «1»/«0» вместо True/False) → ошибка.
        match parse_selection("yes", 4405).err() {
            Some(ModelError::InvalidSelection { record, text }) => {
                assert_eq!(record, 4405);
                assert_eq!(text, "yes");
            }
            other => panic!("ожидался InvalidSelection, получен {other:?}"),
        }
        assert!(parse_selection("1", 0).is_err());
        assert!(parse_selection("0", 0).is_err());
    }

    #[test]
    fn comma_decimal_separator_on_read() {
        let rows = sample_rows();
        let settings = sample_settings();
        let selections = [false; BOOL32_LEN];
        let mut bytes = build_file(&rows, &settings, &selections);
        // Рекорд 2 (BukumData[0][2], ilerleme) с запятой как разделителем.
        bytes[2 * RECORD_SIZE..2 * RECORD_SIZE + 4].copy_from_slice(b"12,5");
        let recipe = parse_binary_recipe(&bytes).unwrap();
        assert_eq!(recipe.bukum_rows[0][2], 12.5);
    }

    #[test]
    fn extra_rows_preserved_and_encoded() {
        let rows = sample_rows();
        let settings = sample_settings();
        let selections = [false; BOOL32_LEN];
        let mut file = build_file(&rows, &settings, &selections);
        // Ненулевые строки 60 и 61 (рекорды 1200..1240).
        file[60 * BUKUM_COLS * RECORD_SIZE..60 * BUKUM_COLS * RECORD_SIZE + 2]
            .copy_from_slice(b"70");
        file[61 * BUKUM_COLS * RECORD_SIZE..61 * BUKUM_COLS * RECORD_SIZE + 1]
            .copy_from_slice(b"3");

        let recipe = parse_binary_recipe(&file).unwrap();
        assert_eq!(recipe.extra_rows.len(), 2);
        assert_eq!(recipe.extra_rows[0].0, 60);
        assert_eq!(recipe.extra_rows[0].1[0], 70.0);
        assert_eq!(recipe.extra_rows[1].0, 61);
        assert_eq!(recipe.extra_rows[1].1[0], 3.0);

        // encode -> parse round-trip.
        let encoded = encode_binary_recipe(&recipe).unwrap();
        assert_eq!(encoded.len(), FULL_SIZE);
        let back = parse_binary_recipe(&encoded).unwrap();
        assert_eq!(back, recipe);
    }

    #[test]
    fn encode_always_full_size_and_field_width_check() {
        let recipe = BinaryRecipe {
            bukum_rows: sample_bukum_rows(),
            extra_rows: Vec::new(),
            settings: sample_settings(),
            selections: [false; BOOL32_LEN],
            truncated_tail: true, // даже усечённый источник кодируется полным файлом
        };
        let encoded = encode_binary_recipe(&recipe).unwrap();
        assert_eq!(encoded.len(), FULL_SIZE);
        // Хвостовые 6 байт — рекорд Selections[31] = "False\0\0".
        assert_eq!(&encoded[FULL_SIZE - 6..], b"False\0");

        // Слишком широкое поле → FieldTooWide (без тихой порчи).
        let mut wide = recipe.clone();
        wide.bukum_rows[0][0] = 123456.7; // "123456.7" = 8 байт
        match encode_binary_recipe(&wide).unwrap_err() {
            ModelError::FieldTooWide {
                context,
                value,
                max_len,
            } => {
                assert_eq!(context, "BukumData[0][0]");
                assert_eq!(value, "123456.7");
                assert_eq!(max_len, 6);
            }
            other => panic!("ожидался FieldTooWide, получен {other:?}"),
        }
        // Граница ширины: ровно 6 байт — ок.
        let mut edge = recipe.clone();
        edge.bukum_rows[0][0] = -123.4; // "-123.4" = 6 байт
        assert!(encode_binary_recipe(&edge).is_ok());
        // Не-конечное число → InvalidNumber.
        let mut nan_recipe = recipe.clone();
        nan_recipe.settings[0][0] = f64::NAN;
        assert!(matches!(
            encode_binary_recipe(&nan_recipe).unwrap_err(),
            ModelError::InvalidNumber { .. }
        ));
    }

    #[test]
    fn format_value_trims_binary_noise_tails() {
        // Review P2: хвосты двоичной арифметики не должны ронять сохранение
        // из UI — округляются, если не искажают значение.
        // 12.3 + 1e-15 воспроизводит хвост «12.300000000000002» (литерал с
        // такой точностью запрещает clippy::excessive_precision); округление
        // до «12.3» точно (погрешность ~2e-15).
        let noisy = 12.3f64 + 1e-15;
        assert_eq!(format_value(noisy, 0, "test").unwrap(), "12.3");
        // 0.1 + 0.2 = 0.30000000000000004 → "0.3".
        assert_eq!(format_value(0.1 + 0.2, 0, "test").unwrap(), "0.3");
        // Отрицательный хвост: -12345.0000000001 → "-12345".
        assert_eq!(
            format_value(-12345.0000000001, 0, "test").unwrap(),
            "-12345"
        );
        // Настоящее искажение запрещено: 123456.7 → FieldTooWide
        // («123457» изменило бы значение на 0.3).
        assert!(matches!(
            format_value(123456.7, 0, "test").unwrap_err(),
            ModelError::FieldTooWide { .. }
        ));
        // Короткие значения не трогаем.
        assert_eq!(format_value(-123.4, 0, "test").unwrap(), "-123.4");
        assert_eq!(format_value(42.0, 0, "test").unwrap(), "42");
    }

    #[test]
    fn read_write_file_helpers() {
        let recipe = BinaryRecipe {
            bukum_rows: sample_bukum_rows(),
            extra_rows: Vec::new(),
            settings: sample_settings(),
            selections: [false; BOOL32_LEN],
            truncated_tail: false,
        };
        let path = unique_temp_path("rw");
        write_binary_recipe(&path, &recipe).unwrap();
        let loaded = read_binary_recipe(&path).unwrap();
        assert_eq!(loaded, recipe);
        fs::remove_file(&path).unwrap();
        // Чтение отсутствующего файла → Io-ошибка (не паника).
        let err = read_binary_recipe(&path).unwrap_err();
        assert!(matches!(err, ModelError::Io { .. }));
    }
}
