//! CSV `ybc/*.csv` — экспорт/импорт программ гибки (`RECIPE_FORMATS.md` §3).
//!
//! Экспорт (`SaveRecipe`, FormReçete.vb:596-647): `c:\ybc\<ModelName>.csv`,
//! разделитель = `CSVsymbol` из реестра (на станке `;`), CRLF, десятичная точка,
//! ASCII; строки до `End (16)` включительно:
//!
//! - обычный шаг — 7 колонок `N;ilerleme;yay;döndürme;angle;radius;kalıp`;
//! - `Delme`/`Special` (и прочие op) — 5 колонок `N;ilerleme;yay;döndürme;kalıp`
//!   (без углов/radius);
//! - `Son` — только `N;ilerleme` (2 колонки; переход `SkipNextSon` в VB).
//!
//! Исправленные legacy-баги:
//! - **радиус Bukum**: VB всегда брал `Settings(9,1)/2` независимо от kalıp
//!   (Case 1/2/3 идентичны, FormReçete.vb:612-619). Здесь — `settings[9][mould_no]/2`
//!   при `mould_no ∈ 1..=4` (целое), иначе `settings[9][1]/2`;
//! - **импорт**: kalıp не хардкодится в 3 (legacy Button12 `[1]←3`); берётся 7-я
//!   колонка 7-колоночных строк, 5-я колонка 5-колоночных строк (delme/özel —
//!   kalıp, а НЕ угол; legacy `importcsv` клал её в список углов), иначе
//!   `default_mould_no`; исходный файл никогда не удаляется (legacy `DeleteFile ... Permanently`).
//!
//! `xyz.csv` — сторонний формат (5-колоночные координаты стороннего ПО Cansa, без
//! SON-строки и без завершающего CRLF): импорт отказывает с [`ModelError::NotYbcFormat`].

use crate::error::ModelError;
use crate::machine::BUKUM_COLS;

/// Одна строка импортированной YBC-программы.
#[derive(Debug, Clone, PartialEq)]
pub struct YbcStep {
    /// Колонка 0 — № строки (1-based).
    pub row_no: u32,
    /// Колонка 1 — ilerleme (подача).
    pub feed: f64,
    /// Колонка 2 — «yay boyu» (`BukumData(i,6)`; в büküm-строках семантика не
    /// определена кодом, сохраняется как есть).
    pub spread: f64,
    /// Колонка 3 — döndürme (поворот).
    pub rotation: f64,
    /// Колонка 4 — угол гиба: `Some` только для 7-колоночных строк (для rolling —
    /// вычисленное значение); `None` для 2-колоночных SON и 5-колоночных
    /// delme/özel (col 4 — kalıp, а не угол).
    pub bend_angle: Option<f64>,
    /// № kalıp: 7-я колонка 7-колоночных строк, 5-я колонка 5-колоночных
    /// (delme/özel); для 2-колоночных SON — `default_mould_no` импорта.
    pub mould_no: u8,
    /// Строка `Son` (2 колонки).
    pub is_son: bool,
}

/// Импортированная YBC-программа.
#[derive(Debug, Clone, PartialEq)]
pub struct YbcProgram {
    /// Строки программы (до и включая SON).
    pub steps: Vec<YbcStep>,
}

/// Экспорт строк `BukumData` в CSV (`SaveRecipe`-совместимый формат).
///
/// - CRLF после каждой строки (включая последнюю — как `File.WriteAllLines`);
/// - десятичный разделитель «.»;
/// - итерация до строки `End (16)` включительно (SON — 2 колонки);
/// - [`BUKUM_COLS`]-колоночные строки; `settings` — массив 20×20 (используется
///   строка 9 для радиусов kalıp).
#[must_use]
pub fn export_ybc_csv(
    rows: &[[f64; BUKUM_COLS]],
    settings: &[[f64; 20]; 20],
    delimiter: char,
) -> String {
    let d = delimiter.to_string();
    let mut out = String::new();

    for (index, row) in rows.iter().enumerate() {
        let op_code = ((row[0] as i64) & 0xFF) as u8;
        let number = index + 1;
        let line = match op_code {
            16 => {
                // SON: только «N;ilerleme» (VB GoTo SkipNextSon после записи).
                format!("{number}{d}{}", row[2])
            }
            1 => {
                // Bukum: угол = col 4; радиус — исправленный выбор по kalıp.
                let radius = bend_radius(row[1], settings);
                format!(
                    "{number}{d}{}{d}{}{d}{}{d}{}{d}{}{d}{}",
                    row[2], row[6], row[3], row[4], radius, row[1]
                )
            }
            2 => {
                // Rolling: угол вычисляется из yay и çap1 (защита от çap1 == 0).
                let dia1 = row[9];
                let angle = if dia1 == 0.0 {
                    0.0
                } else {
                    row[6] * 360.0 / (dia1 * std::f64::consts::PI)
                };
                let radius = dia1 / 2.0;
                format!(
                    "{number}{d}{}{d}{}{d}{}{d}{}{d}{}{d}{}",
                    row[2], row[6], row[3], angle, radius, row[1]
                )
            }
            // Delme (4) / Special (8) / NoOp (32) / прочие: 5 колонок без
            // углов/radius (как delme/özel в VB SaveRecipe).
            _ => format!(
                "{number}{d}{}{d}{}{d}{}{d}{}",
                row[2], row[6], row[3], row[1]
            ),
        };
        out.push_str(&line);
        out.push_str("\r\n");
        if op_code == 16 {
            break;
        }
    }

    out
}

/// Радиус kalıp для büküm-строки (исправление legacy-бага).
///
/// VB всегда использовал `Settings(9,1)/2` для любого kalıp (Case 1/2/3
/// идентичны). Здесь: `settings[9][mould_no]/2`, если `mould_no` — целое в
/// 1..=4; иначе (нулевой/дробный/внедиапазонный kalıp) — `settings[9][1]/2`.
fn bend_radius(mould_no: f64, settings: &[[f64; 20]; 20]) -> f64 {
    let column = if mould_no.fract() == 0.0 && (1.0..=4.0).contains(&mould_no) {
        mould_no as usize
    } else {
        1
    };
    settings[9][column] / 2.0
}

/// Импорт YBC CSV (исправленный поток от станка).
///
/// Принимает CRLF и LF, десятичный `.` и `,` (адаптация VB `Replace(",", ".")`;
/// при `delimiter == ','` запятая остаётся разделителем колонок). Допустимы
/// 2-колоночные строки `SON`, 5-колоночные (delme/özel: col 4 — kalıp, НЕ угол)
/// и 7-колоночные (полный шаг).
///
/// kalıp: 7-я колонка 7-колоночных строк, 5-я колонка 5-колоночных
/// (delme/özel); для 2-колоночных SON — `default_mould_no` (legacy-хардкод
/// `kalıp = 3` не переносится).
///
/// Файловая система не затрагивается: исходный файл никогда не удаляется
/// (legacy `importcsv` удалял `ybc.csv` навсегда — баг не переносится).
///
/// # Errors
/// - [`ModelError::InvalidColumnCount`] — число колонок не 2/5/7;
/// - [`ModelError::InvalidYbcNumber`] — нечисловая ячейка или невалидный № строки;
/// - [`ModelError::NotYbcFormat`] — пустой файл или последняя строка не является
///   2-колоночной SON (отсекает сторонний `xyz.csv`).
pub fn import_ybc_csv(
    text: &str,
    delimiter: char,
    default_mould_no: u8,
) -> Result<YbcProgram, ModelError> {
    let mut steps = Vec::new();

    for (line_index, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let line_no = line_index + 1;

        let cells: Vec<&str> = line.split(delimiter).map(str::trim).collect();
        let numbers = parse_cells(&cells, delimiter, line_no)?;

        let row_no = to_row_no(numbers[0], line_no)?;
        let feed = numbers[1];
        let (spread, rotation, bend_angle, mould_no, is_son) = match numbers.len() {
            2 => (0.0, 0.0, None, default_mould_no, true),
            5 => {
                // Delme/özel: 5-я колонка — kalıp (НЕ угол; шапка модуля и
                // экспорт `row[1]`); legacy importcsv ошибочно клал её в
                // список углов (review P1: kalıp не теряется).
                (
                    numbers[2],
                    numbers[3],
                    None,
                    to_mould_no(numbers[4], line_no, 5)?,
                    false,
                )
            }
            _ => (
                numbers[2],
                numbers[3],
                Some(numbers[4]),
                to_mould_no(numbers[6], line_no, 7)?,
                false,
            ),
        };

        steps.push(YbcStep {
            row_no,
            feed,
            spread,
            rotation,
            bend_angle,
            mould_no,
            is_son,
        });
    }

    if steps.is_empty() {
        return Err(ModelError::NotYbcFormat {
            reason: "empty file".to_string(),
        });
    }
    if !steps.last().is_some_and(|step| step.is_son) {
        return Err(ModelError::NotYbcFormat {
            reason: "last line is not a 2-column SON row (foreign format, e.g. xyz.csv?)"
                .to_string(),
        });
    }

    Ok(YbcProgram { steps })
}

fn parse_cells(cells: &[&str], delimiter: char, line_no: usize) -> Result<Vec<f64>, ModelError> {
    let count = cells.len();
    if !matches!(count, 2 | 5 | 7) {
        return Err(ModelError::InvalidColumnCount {
            line: line_no,
            count,
        });
    }
    cells
        .iter()
        .enumerate()
        .map(|(column, cell)| {
            // Адаптация десятичного разделителя (когда запятая — не delimiter).
            let normalized = if delimiter == ',' {
                (*cell).to_string()
            } else {
                (*cell).replace(',', ".")
            };
            normalized
                .parse::<f64>()
                .map_err(|_| ModelError::InvalidYbcNumber {
                    line: line_no,
                    column: column + 1,
                    text: (*cell).to_string(),
                })
        })
        .collect()
}

fn to_row_no(value: f64, line_no: usize) -> Result<u32, ModelError> {
    if value.fract() == 0.0 && value >= 0.0 && value <= f64::from(u32::MAX) {
        Ok(value as u32)
    } else {
        Err(ModelError::InvalidYbcNumber {
            line: line_no,
            column: 1,
            text: value.to_string(),
        })
    }
}

fn to_mould_no(value: f64, line_no: usize, column: usize) -> Result<u8, ModelError> {
    if value.fract() == 0.0 && value >= 0.0 && value <= f64::from(u8::MAX) {
        Ok(value as u8)
    } else {
        Err(ModelError::InvalidYbcNumber {
            line: line_no,
            column,
            text: value.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_with_rolling() -> Vec<[f64; BUKUM_COLS]> {
        vec![
            // Bukum: kalıp 3, ilerleme 100, col6 350, döndürme 0, угол 91.
            [
                1.0, 3.0, 100.0, 0.0, 91.0, 0.0, 350.0, 0.0, 0.0, 0.0, 299.6, 90.5, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            // Rolling: yay 200, çap1 6 → угол 200*360/(6π) = 3819.7186...
            [
                2.0, 1.0, 199.0, 0.0, 5.0, 5.0, 200.0, 1.0, 299.6, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            // Son.
            [
                16.0, 3.0, 100.0, -90.0, 91.0, 0.0, 280.0, 0.0, 0.0, 78.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            // После SON не экспортируется.
            [
                32.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0,
            ],
        ]
    }

    fn settings_25_rollingli() -> [[f64; 20]; 20] {
        let mut settings = [[0.0; 20]; 20];
        settings[9] = [
            25.0, 98.0, 120.0, 120.0, 0.0, 0.0, 300.0, 300.0, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        settings
    }

    #[test]
    fn export_rolling_formula_and_son() {
        let rows = rows_with_rolling();
        let settings = settings_25_rollingli();
        let csv = export_ybc_csv(&rows, &settings, ';');
        let lines: Vec<&str> = csv.split("\r\n").collect();
        // 3 строки (SON включительно), строка после SON отброшена.
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[3], "");
        // Rolling: угол = 200*360/(6*PI).
        let expected_angle = 200.0 * 360.0 / (6.0 * std::f64::consts::PI);
        assert!((expected_angle - 3819.71863420549).abs() < 1e-9);
        let rolling_cells: Vec<&str> = lines[1].split(';').collect();
        assert_eq!(rolling_cells.len(), 7);
        let angle: f64 = rolling_cells[4].parse().unwrap();
        assert!((angle - expected_angle).abs() < 1e-9);
        assert_eq!(rolling_cells[5], "3"); // radius = 6/2
                                           // SON — 2 колонки.
        let son_cells: Vec<&str> = lines[2].split(';').collect();
        assert_eq!(son_cells.len(), 2);
        assert_eq!(son_cells[0], "3");
        assert_eq!(son_cells[1], "100");
        // CRLF в конце (как File.WriteAllLines).
        assert!(csv.ends_with("\r\n"));
    }

    #[test]
    fn export_bukum_radius_fix() {
        let mut rows = rows_with_rolling();
        // Bukum с kalıp 2: исправленный радиус = settings[9][2]/2 = 60,
        // legacy (settings[9][1]/2) = 49.
        rows[0][1] = 2.0;
        let settings = settings_25_rollingli();
        let csv = export_ybc_csv(&rows, &settings, ';');
        let first_line = csv.split("\r\n").next().unwrap();
        let cells: Vec<&str> = first_line.split(';').collect();
        let radius: f64 = cells[5].parse().unwrap();
        assert_eq!(radius, 60.0); // settings[9][2]/2 — исправление

        // kalıp вне 1..=4 (например 0) → fallback settings[9][1]/2 = 49.
        let mut rows_zero = rows_with_rolling();
        rows_zero[0][1] = 0.0;
        let csv = export_ybc_csv(&rows_zero, &settings, ';');
        let cells: Vec<&str> = csv.split("\r\n").next().unwrap().split(';').collect();
        let radius: f64 = cells[5].parse().unwrap();
        assert_eq!(radius, 49.0);

        // Дробный kalıp → fallback.
        let mut rows_frac = rows_with_rolling();
        rows_frac[0][1] = 2.5;
        let csv = export_ybc_csv(&rows_frac, &settings, ';');
        let cells: Vec<&str> = csv.split("\r\n").next().unwrap().split(';').collect();
        let radius: f64 = cells[5].parse().unwrap();
        assert_eq!(radius, 49.0);
    }

    #[test]
    fn export_delme_special_five_columns() {
        let mut rows = rows_with_rolling();
        rows[0] = [
            4.0, 2.0, 500.0, -179.0, 0.0, 0.0, 12.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        rows[1] = [
            8.0, 0.0, 10.0, 20.0, 30.0, 0.0, 40.0, 1.0, 2.0, 3.0, 4.0, 5.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        let settings = settings_25_rollingli();
        let csv = export_ybc_csv(&rows, &settings, ';');
        let lines: Vec<&str> = csv.split("\r\n").collect();
        // Delme: N;ilerleme;col6;dondurme;kalip.
        assert_eq!(lines[0], "1;500;12.5;-179;2");
        // Special: аналогично 5 колонок.
        assert_eq!(lines[1], "2;10;40;20;0");
        // SON.
        assert_eq!(lines[2].split(';').count(), 2);
    }

    #[test]
    fn export_rolling_zero_dia1_guard() {
        let mut rows = rows_with_rolling();
        rows[1][9] = 0.0; // çap1 = 0 → защита от деления на ноль.
        let settings = settings_25_rollingli();
        let csv = export_ybc_csv(&rows, &settings, ';');
        // Вторая строка — rolling (первая — büküm).
        let cells: Vec<&str> = csv.split("\r\n").nth(1).unwrap().split(';').collect();
        assert_eq!(cells[4], "0"); // угол 0 (не NaN/inf)
        assert_eq!(cells[5], "0"); // radius 0
    }

    #[test]
    fn import_real_world_csvs() {
        // «25 rollingli.csv» (реальный файл станка).
        let text = "1;100;350;0;91;49;3\r\n2;105;600;90;229.183118052329;150;1\r\n3;105;350;-90;91;49;3\r\n4;100\r\n";
        let program = import_ybc_csv(text, ';', 3).unwrap();
        assert_eq!(program.steps.len(), 4);
        let son = program.steps.last().unwrap();
        assert!(son.is_son);
        assert_eq!(son.row_no, 4);
        assert_eq!(son.feed, 100.0);
        let rolling = &program.steps[1];
        assert_eq!(rolling.feed, 105.0);
        assert_eq!(rolling.spread, 600.0);
        assert_eq!(rolling.rotation, 90.0);
        assert_eq!(rolling.bend_angle, Some(229.183118052329));
        assert_eq!(rolling.mould_no, 1); // 7-я колонка, не default
        assert!(!rolling.is_son);
    }

    #[test]
    fn import_five_column_rows_kalip_not_angle() {
        // 5-колоночная delme/özel-строка: col 4 — kalıp, НЕ угол.
        let text = "1;500;12.5;-179;2\r\n2;100\r\n";
        let program = import_ybc_csv(text, ';', 3).unwrap();
        let step = &program.steps[0];
        assert_eq!(step.feed, 500.0);
        assert_eq!(step.rotation, -179.0);
        assert_eq!(step.bend_angle, None); // col 4 не угол!
                                           // Review P1: kalıp берётся из 5-й колонки (round-trip с экспортом,
                                           // который пишет row[1]), а не подменяется default_mould_no.
        assert_eq!(step.mould_no, 2);
        assert!(!step.is_son);
        assert!(program.steps[1].is_son);
    }

    #[test]
    fn import_accepts_lf_and_decimal_comma() {
        // LF вместо CRLF и десятичная запятая при delimiter ';'.
        let text = "1;100;0,5;0;91;49;3\n2;100\n";
        let program = import_ybc_csv(text, ';', 3).unwrap();
        assert_eq!(program.steps[0].spread, 0.5);
        assert_eq!(program.steps.len(), 2);
        // При delimiter ',' запятая не подменяется точкой (она — разделитель колонок).
        let text = "1,100.5,0.5,0,91.5,49,3\r\n2,100\r\n";
        let program = import_ybc_csv(text, ',', 3).unwrap();
        assert_eq!(program.steps[0].bend_angle, Some(91.5));
        assert_eq!(program.steps[0].feed, 100.5);
    }

    #[test]
    fn import_xyz_csv_rejected() {
        // xyz.csv: 5-колоночные координаты стороннего формата, SON нет.
        let text = "1;-111.93;135.04;-178.03;78\r\n2;-111.93;0;-256;78\r\n3;150;0;-256;78\r\n4;150;0;0;0\r\n5;24.13;0;125.87;0";
        let err = import_ybc_csv(text, ';', 3).unwrap_err();
        assert!(matches!(err, ModelError::NotYbcFormat { .. }));
        // Пустой файл.
        assert!(matches!(
            import_ybc_csv("", ';', 3).unwrap_err(),
            ModelError::NotYbcFormat { .. }
        ));
    }

    #[test]
    fn import_invalid_column_count_and_numbers() {
        // 3 колонки — не допустимый формат.
        assert!(matches!(
            import_ybc_csv("1;2;3\r\n", ';', 3).unwrap_err(),
            ModelError::InvalidColumnCount { count: 3, .. }
        ));
        // Нечисловая ячейка.
        assert!(matches!(
            import_ybc_csv("1;abc;350;0;91;49;3\r\n2;100\r\n", ';', 3).unwrap_err(),
            ModelError::InvalidYbcNumber { .. }
        ));
        // Одиночная 7-колоночная строка без SON → NotYbcFormat.
        assert!(matches!(
            import_ybc_csv("1;2;3;4;5;6;7\r\n", ';', 3).unwrap_err(),
            ModelError::NotYbcFormat { .. }
        ));
        // Невалидный № строки.
        let bad = "x;2;3;4;5;6;7\r\n1;100\r\n";
        assert!(matches!(
            import_ybc_csv(bad, ';', 3).unwrap_err(),
            ModelError::InvalidYbcNumber { column: 1, .. }
        ));
    }

    #[test]
    fn export_import_round_trip_of_exported_format() {
        // Экспорт → импорт: числа сохраняются (за исключением колбэка kalıp для
        // SON-строки и вычисленного угла rolling, который импорт читает как есть).
        let rows = rows_with_rolling();
        let settings = settings_25_rollingli();
        let csv = export_ybc_csv(&rows, &settings, ';');
        let program = import_ybc_csv(&csv, ';', 3).unwrap();
        assert_eq!(program.steps.len(), 3);
        assert_eq!(program.steps[0].feed, 100.0);
        assert_eq!(program.steps[0].spread, 350.0);
        assert_eq!(program.steps[0].bend_angle, Some(91.0));
        assert_eq!(program.steps[0].mould_no, 3);
        let rolling_angle = program.steps[1].bend_angle.unwrap();
        assert!((rolling_angle - 200.0 * 360.0 / (6.0 * std::f64::consts::PI)).abs() < 1e-9);
        assert!(program.steps[2].is_son);
    }
}
