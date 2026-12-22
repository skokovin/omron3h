//! HEX-рецепты `Rolling/Recipe/Recipe hakkı/*` — **только импорт**
//! (`RECIPE_FORMATS.md` §2 + уточнение TASK1).
//!
//! Экспорт в `SimRecipe` намеренно НЕ реализуется: он теряет rolling-поля
//! (`açı1`/`açı2`/`hız` — f8/f9/f13 не экспортируются) и путает kalıp 1/2
//! (kalıp 1 → `0001`, kalıp 2 → `0001`; реимпорт даёт kalıp 1 → 2).
//!
//! Физический формат: ASCII-текст, логическая сетка из **4-символьных полей**
//! (uppercase hex, знаковый Int16, реальная величина = значение / 10). Строки
//! НЕ выровнены по 60-байтовым рекордам чтения VB: строка r = плоские поля
//! `100 + 15*r .. 114 + 15*r` (перекрёст с рекордами) — поэтому парсер работает
//! плоской сеткой полей и не режет файл по 60-байтовым границам.
//!
//! - поля `0..100` — заголовок (f0 kızak1, f2 kaşık, f4..=f6 kalıp1..3,
//!   f7 boru çap, f18 kızak2, f20 kızak3);
//! - остановка на opcode `0x0010` (`SON`); строка SON включается в программу как
//!   [`StepOp::End`] (перед `SON` в VB выполняются общие записи f1+1/f2/f3);
//! - безопасный пропуск 20-байтового хвоста (5 полей после последней ПОЛНОЙ
//!   строки — назначение не установлено, §2.7);
//! - защита от чтения за EOF: неполная строка игнорируется с предупреждением —
//!   никаких «фантомных» строк из `Nothing`-полей VB `temarraystr` (§2.4, §6.7).
//!
//! Dispatch (с учётом уточнения TASK1: реальный hex-opcode delme в файлах =
//! `0004`, а не `0002`; ветка VB `Case 2` для этих файлов мертва):
//!
//! | opcode файла | поведение |
//! |---|---|
//! | `0001`, f1 = 0, `rolling_mode = true` | Rolling (f7..f13 → cols 6..11) |
//! | `0001`, f1 = 0, `rolling_mode = false` | Bukum (угол = f4/10) |
//! | `0001`, f1 ≠ 0 | Bukum (kalıp = f1 + 1) |
//! | `0002` | Delme (ветка VB `Case 2`; в реальных файлах не встречается) |
//! | `0004` | по [`DelmePolicy`]: `Treat0004AsDelme` (дефолт, +warning) / `Skip0004Legacy` |
//! | `0008` | Special (коды осей f7..f11, позиции f2..f6; `/10` для кодов {1,2,5,11}) |
//! | `0010` | SON — строка включается как End, импорт прекращается |
//! | прочие (0, 3, 5..15, 17.., `4010` и т.п.) | warning + пропуск строки (VB `Case Else`) |

use crate::error::ModelError;
use crate::machine::{BukumStep, StepOp};

/// Число полей заголовка (байты 0..399).
pub const HEADER_FIELDS: usize = 100;
/// Число полей в строке программы (60 байт = 15 полей × 4).
pub const ROW_FIELDS: usize = 15;
/// Opcode строки `SON` (конец программы).
pub const SON_OPCODE: u16 = 0x0010;

/// Политика обработки legacy-opcode `0004` (delme).
///
/// В 17 реальных файлах `Recipe hakkı` лежит именно `0004` (сплошное сканирование
/// 214 файлов; `0002` не встречается ни разу — уточнение TASK1). В коде VB
/// `Case 4` пуст («delme büküm !!!! kullanılmıyor») — выполнялись только общие
/// записи kalıp/ilerleme/döndürme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DelmePolicy {
    /// Трактать `0004` как Delme и писать предупреждение в `warnings`.
    #[default]
    Treat0004AsDelme,
    /// Пропускать строку `0004` (как пустой `Case 4` в legacy-коде) + warning.
    Skip0004Legacy,
}

/// Настройки импорта HEX-рецепта.
#[derive(Debug, Clone, Default)]
pub struct HexImportOptions {
    /// Трактовать `opcode = 1 && f1 == 0` как Rolling (иначе — Bukum).
    /// Аналог глобального флага `RollingPLC` из диалога FormSeçenek (VB).
    pub rolling_mode: bool,
    /// Политика обработки opcode `0004` (см. [`DelmePolicy`]).
    pub delme_policy: DelmePolicy,
}

/// Заголовок HEX-рецепта (поля 0..99) — лёгкая вью без дублирования данных.
#[derive(Debug, Clone, PartialEq)]
pub struct HexHeader {
    /// Сырые значения всех 100 полей заголовка (i16; значение = поле / 10.0).
    pub fields: [i16; HEADER_FIELDS],
}

impl HexHeader {
    /// Значение поля `idx` (i16 / 10.0); вне диапазона — 0.0.
    #[must_use]
    pub fn field(&self, idx: usize) -> f64 {
        self.fields
            .get(idx)
            .map_or(0.0, |&value| value as f64 / 10.0)
    }

    /// f0 — Kızak Boyu 1 (`Settings(9,6)`).
    #[must_use]
    pub fn kizak1(&self) -> f64 {
        self.field(0)
    }

    /// f2 — Kaşık Boyu (в экспорте всегда `0000`; в UI печатается дважды — баг VB).
    #[must_use]
    pub fn kasik(&self) -> f64 {
        self.field(2)
    }

    /// f4..=f6 — Kalıp çap 1..3 (`Settings(9,1..=3)`).
    #[must_use]
    pub fn kalip_cap(&self, no: u8) -> f64 {
        if (1..=3).contains(&no) {
            self.field(3 + no as usize)
        } else {
            0.0
        }
    }

    /// f7 — Boru çapı (`Settings(9,0)`).
    #[must_use]
    pub fn boru_cap(&self) -> f64 {
        self.field(7)
    }

    /// f18 — Kızak Boyu 2 (`Settings(9,7)`).
    #[must_use]
    pub fn kizak2(&self) -> f64 {
        self.field(18)
    }

    /// f20 — Kızak Boyu 3 (`Settings(9,8)`).
    #[must_use]
    pub fn kizak3(&self) -> f64 {
        self.field(20)
    }

    /// `Settings[9][0..=3]` = (boru çapı, kalıp çap 1..3) — так заголовок
    /// пишется в ПЛК при импорте (FormReçete.vb:994-1006). Возвращается отдельно:
    /// строки программы НЕ перезаписывают эти значения на каждой итерации
    /// (исправление избыточности legacy-цикла).
    #[must_use]
    pub fn settings_row9(&self) -> [f64; 4] {
        [
            self.boru_cap(),
            self.kalip_cap(1),
            self.kalip_cap(2),
            self.kalip_cap(3),
        ]
    }
}

/// Разобранный HEX-рецепт.
#[derive(Debug, Clone)]
pub struct HexRecipe {
    /// Заголовок (поля 0..99).
    pub header: HexHeader,
    /// Все ПОЛНЫЕ строки, прочитанные до и включая SON (до диспетчеризации).
    pub raw_rows: Vec<[i16; ROW_FIELDS]>,
    /// Типизированная программа после диспетчеризации ([`HexImportOptions`]).
    pub program: Vec<BukumStep>,
    /// Предупреждения (неизвестные opcode, хвост, отсутствие SON и т.п.).
    pub warnings: Vec<String>,
}

/// Импорт HEX-рецепта из байтов файла.
///
/// # Errors
/// - [`ModelError::InvalidHexRecipe`] — размер не кратен 4 или меньше заголовка;
/// - [`ModelError::InvalidHexField`] — поле не является 4-символьным hex-числом.
pub fn parse_hex_recipe(bytes: &[u8], options: &HexImportOptions) -> Result<HexRecipe, ModelError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(ModelError::InvalidHexRecipe {
            reason: format!("length {} is not a multiple of 4", bytes.len()),
        });
    }
    if bytes.len() < HEADER_FIELDS * 4 {
        return Err(ModelError::InvalidHexRecipe {
            reason: format!(
                "length {} is smaller than the {}-byte header",
                bytes.len(),
                HEADER_FIELDS * 4
            ),
        });
    }

    let total_fields = bytes.len() / 4;
    let mut header_fields = [0i16; HEADER_FIELDS];
    for (idx, slot) in header_fields.iter_mut().enumerate() {
        *slot = parse_field(&bytes[idx * 4..(idx + 1) * 4], idx * 4)?;
    }
    let header = HexHeader {
        fields: header_fields,
    };

    let mut raw_rows = Vec::new();
    let mut program = Vec::new();
    let mut warnings = Vec::new();
    let mut pos = HEADER_FIELDS;

    while pos + ROW_FIELDS <= total_fields {
        let start = pos * 4;
        let row = parse_row(&bytes[start..start + ROW_FIELDS * 4], start)?;
        pos += ROW_FIELDS;
        let row_index = raw_rows.len();
        raw_rows.push(row);

        let opcode = row[0] as u16;
        match opcode {
            SON_OPCODE => {
                program.push(son_step(&row));
                break;
            }
            1 => {
                if options.rolling_mode && row[1] == 0 {
                    program.push(rolling_step(&row));
                } else {
                    program.push(bukum_step(&row));
                }
            }
            2 => program.push(delme_step(&row)),
            4 => match options.delme_policy {
                DelmePolicy::Treat0004AsDelme => {
                    warnings.push(format!(
                        "row {row_index}: opcode 0004 interpreted as Delme \
                         (legacy VB: empty Case 4 \"delme büküm !!!! kullanılmıyor\", \
                         only common writes kalıp/ilerleme/döndürme)"
                    ));
                    program.push(delme_step(&row));
                }
                DelmePolicy::Skip0004Legacy => {
                    warnings.push(format!(
                        "row {row_index}: opcode 0004 skipped (DelmePolicy::Skip0004Legacy)"
                    ));
                }
            },
            8 => match special_step(&row) {
                Some(step) => program.push(step),
                None => warnings.push(format!(
                    "row {row_index}: opcode 0008 with invalid axis code — row skipped (like Case Else)"
                )),
            },
            other => warnings.push(format!(
                "row {row_index}: unknown opcode {other:#06x} — row skipped (like VB Case Else)"
            )),
        }
    }

    if raw_rows
        .last()
        .is_none_or(|row| row[0] as u16 != SON_OPCODE)
    {
        warnings.push("no SON (0x0010) row found — program ends at EOF".to_string());
    }

    // Безопасный пропуск хвоста: неполная строка (например, 20 B / 5 полей)
    // игнорируется; чтения за EOF нет (в отличие от VB temarraystr).
    let trailing_fields = total_fields - pos;
    if trailing_fields > 0 {
        warnings.push(format!(
            "incomplete trailing row: {trailing_fields} field(s) \
             ({:.1} bytes) after the last complete row — ignored (no phantom reads past EOF)",
            trailing_fields as f64 * 4.0
        ));
    }

    Ok(HexRecipe {
        header,
        raw_rows,
        program,
        warnings,
    })
}

/// 4-символьное hex-поле → знаковый i16 (`"FC90"` → -880).
fn parse_field(bytes: &[u8], offset: usize) -> Result<i16, ModelError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ModelError::InvalidHexField {
        field: String::from_utf8_lossy(bytes).into_owned(),
        offset,
    })?;
    // i16::from_str_radix отклоняет переполнение, поэтому разбираем как u16
    // и перепредаём в i16 (двоичное дополнение): "FC90" → 64656 → -880.
    let unsigned = u16::from_str_radix(text, 16).map_err(|_| ModelError::InvalidHexField {
        field: text.to_string(),
        offset,
    })?;
    Ok(unsigned as i16)
}

/// Строка из 15 полей (60 байт).
fn parse_row(bytes: &[u8], offset: usize) -> Result<[i16; ROW_FIELDS], ModelError> {
    let mut row = [0i16; ROW_FIELDS];
    for (idx, slot) in row.iter_mut().enumerate() {
        let start = idx * 4;
        *slot = parse_field(&bytes[start..start + 4], offset + start)?;
    }
    Ok(row)
}

/// Общие записи перед dispatch (FormReçete.vb:1009-1020):
/// `(kalıp = f1 + 1, ilerleme = f2/10, döndürme = f3/10)`.
fn common_values(row: &[i16; ROW_FIELDS]) -> (f64, f64, f64) {
    (
        row[1] as f64 + 1.0,
        row[2] as f64 / 10.0,
        row[3] as f64 / 10.0,
    )
}

/// Bukum-строка (opcode 1, büküm-трактовка): угол гиба = f4/10.
fn bukum_step(row: &[i16; ROW_FIELDS]) -> BukumStep {
    let (mould_no, feed, rotation) = common_values(row);
    BukumStep {
        op: StepOp::Bukum {
            mould_no,
            feed,
            rotation,
            bend_angle: row[4] as f64 / 10.0,
            springback_angle: 0.0,
            col6_aux: 0.0,
            speeds: [0.0; 9],
            reserved: [0.0; 4],
        },
        durma: false,
        raw_opcode_extra: 0.0,
    }
}

/// Rolling-строка (opcode 1, f1 = 0, rolling-трактовка).
/// Маппинг (FormReçete.vb:1028-1076): col4←f8, col5←f9, col6←f7, col7←f12,
/// col8←f13, col9←f4, col10←f5, col11←f6 (все /10).
fn rolling_step(row: &[i16; ROW_FIELDS]) -> BukumStep {
    let (mould_no, feed, rotation) = common_values(row);
    BukumStep {
        op: StepOp::Rolling {
            mould_no,
            feed,
            rotation,
            angle1: row[8] as f64 / 10.0,
            angle2: row[9] as f64 / 10.0,
            arc_length: row[7] as f64 / 10.0,
            rotation_angle: row[12] as f64 / 10.0,
            rolling_speed: row[13] as f64 / 10.0,
            dia1: row[4] as f64 / 10.0,
            dia2: row[5] as f64 / 10.0,
            pitch: row[6] as f64 / 10.0,
            tail: [0.0; 8],
        },
        durma: false,
        raw_opcode_extra: 0.0,
    }
}

/// Delme-строка (opcode 2 в коде VB / opcode 4 в реальных файлах).
fn delme_step(row: &[i16; ROW_FIELDS]) -> BukumStep {
    let (mould_no, feed, rotation) = common_values(row);
    BukumStep {
        op: StepOp::Delme {
            mould_no,
            feed,
            rotation,
            raw_tail: [0.0; 16],
        },
        durma: false,
        raw_opcode_extra: 0.0,
    }
}

/// Özelİşlem-строка (opcode 8): позиции f2..f6 (`/10` для кодов осей {1,2,5,11}),
/// коды осей f7..f11 (валидация 1..=12); speeds/tail — нули (в hex-строках не
/// передаются). `None` — невалидный код оси (caller пропускает строку с warning).
fn special_step(row: &[i16; ROW_FIELDS]) -> Option<BukumStep> {
    let mould_no = row[1] as f64 + 1.0;
    let mut positions = [0.0; 5];
    let mut axis_codes = [0u8; 5];
    for k in 0..5 {
        let code = row[7 + k];
        if !(1..=12).contains(&code) {
            return None;
        }
        axis_codes[k] = code as u8;
        positions[k] = if matches!(code, 1 | 2 | 5 | 11) {
            row[2 + k] as f64 / 10.0
        } else {
            row[2 + k] as f64
        };
    }
    Some(BukumStep {
        op: StepOp::Special {
            mould_no,
            positions,
            axis_codes,
            speeds: [0.0; 5],
            tail: [0.0; 3],
        },
        durma: false,
        raw_opcode_extra: 0.0,
    })
}

/// SON-строка (opcode 16): общие записи выполняются до остановки (kolıp/ilerleme/
/// döndürme), строка включается в программу как End, импорт прекращается.
fn son_step(row: &[i16; ROW_FIELDS]) -> BukumStep {
    let (mould_no, total_length, rotation) = common_values(row);
    let mut raw_rest = [0.0; 17];
    raw_rest[0] = rotation; // col 3 = döndürme
    BukumStep {
        op: StepOp::End {
            mould_no,
            total_length,
            raw_rest,
        },
        durma: false,
        raw_opcode_extra: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4-символьное поле из i16 (как realtohex: hex + добивка).
    fn field(value: i16) -> [u8; 4] {
        let text = format!("{:04X}", value as u16);
        let mut out = [0u8; 4];
        out.copy_from_slice(text.as_bytes());
        out
    }

    struct HexBuilder {
        bytes: Vec<u8>,
    }

    impl HexBuilder {
        fn new() -> Self {
            let mut bytes = Vec::new();
            // Заголовок: 100 полей; заполняем значимые (как в реальных файлах).
            for idx in 0..HEADER_FIELDS {
                let value = match idx {
                    0 => 0x0866_i16, // f0 kızak1 = 215.0
                    2 => 0,          // f2 kaşık
                    4 => 0x04B0,     // f4 kalıp1 = 120.0
                    5 => 0x0320,     // f5 kalıp2 = 80.0
                    6 => 0x0366,     // f6 kalıp3 = 87.0
                    7 => 0x00D2,     // f7 boru çap = 21.0
                    18 => 0x0D48,    // f18 kızak2 = 340.0
                    20 => 0x0852,    // f20 kızak3 = 213.0
                    _ => 0,
                };
                bytes.extend_from_slice(&field(value));
            }
            Self { bytes }
        }

        fn row(mut self, values: &[i16; ROW_FIELDS]) -> Self {
            for &value in values.iter() {
                self.bytes.extend_from_slice(&field(value));
            }
            self
        }

        fn tail(mut self, values: &[i16]) -> Self {
            for &value in values.iter() {
                self.bytes.extend_from_slice(&field(value));
            }
            self
        }

        fn finish(self) -> Vec<u8> {
            self.bytes
        }
    }

    fn bukum_row(
        opcode: i16,
        kalip0: i16,
        ilerleme: i16,
        dongirme: i16,
        angle: i16,
    ) -> [i16; ROW_FIELDS] {
        let mut row = [0i16; ROW_FIELDS];
        row[0] = opcode;
        row[1] = kalip0;
        row[2] = ilerleme;
        row[3] = dongirme;
        row[4] = angle;
        row
    }

    #[test]
    fn header_fields_and_settings_row9() {
        let bytes = HexBuilder::new()
            .row(&bukum_row(1, 0, 0x0E10, 0, 0x0370))
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert_eq!(recipe.header.kizak1(), 215.0);
        assert_eq!(recipe.header.kasik(), 0.0);
        assert_eq!(recipe.header.kalip_cap(1), 120.0);
        assert_eq!(recipe.header.kalip_cap(2), 80.0);
        assert_eq!(recipe.header.kalip_cap(3), 87.0);
        assert_eq!(recipe.header.boru_cap(), 21.0);
        assert_eq!(recipe.header.kizak2(), 340.0);
        assert_eq!(recipe.header.kizak3(), 213.0);
        // Settings[9][0..=3] отдельно (не перезаписывается строками программы).
        assert_eq!(recipe.header.settings_row9(), [21.0, 120.0, 80.0, 87.0]);
        assert_eq!(recipe.header.field(46), 0.0);
    }

    #[test]
    fn signed_field_fc90_is_minus_88() {
        // "FC90" → i16 -880 → -88.0 (тест из ТЗ).
        let bytes = HexBuilder::new()
            .row(&bukum_row(1, 0, 0x0E10, 0xFC90_u16 as i16, 0x0370))
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        match &recipe.program[0].op {
            StepOp::Bukum { rotation, .. } => assert_eq!(*rotation, -88.0),
            other => panic!("ожидался Bukum, получен {other:?}"),
        }
        // Прямая проверка поля: 0xFC90 → -880.
        assert_eq!(parse_field(&field(0xFC90_u16 as i16), 0).unwrap(), -880);
        assert_eq!(parse_field(&field(0x7FFF), 0).unwrap(), 32767);
        assert_eq!(parse_field(&field(0x8000_u16 as i16), 0).unwrap(), -32768);
    }

    #[test]
    fn son_stops_import_and_tail_is_skipped() {
        let bytes = HexBuilder::new()
            .row(&bukum_row(1, 0, 0x0E10, 0, 0x0370))
            .row(&bukum_row(1, 0, 0x35B6, 0, 0x0370))
            .row(&bukum_row(0x0010, 0, 0x0E10, 0xFC90_u16 as i16, 0x038E))
            // 20-байтовый хвост (5 полей) — как во всех реальных файлах.
            .tail(&[0x0001, 0x0000, 0x0A8C, 0x0000, 0x038E])
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        // Программа: 2 büküm + SON; строки за SON не читаются.
        assert_eq!(recipe.raw_rows.len(), 3);
        assert_eq!(recipe.program.len(), 3);
        assert!(recipe.program[2].is_end());
        match &recipe.program[2].op {
            StepOp::End {
                mould_no,
                total_length,
                raw_rest,
            } => {
                assert_eq!(*mould_no, 1.0); // f1 + 1
                assert_eq!(*total_length, 360.0); // f2/10
                assert_eq!(raw_rest[0], -88.0); // f3/10 (общая запись до SON)
            }
            other => panic!("ожидался End, получен {other:?}"),
        }
        // Хвост пропущен с предупреждением, паник нет.
        assert!(recipe
            .warnings
            .iter()
            .any(|w| w.contains("incomplete trailing row")));
        assert!(!recipe.warnings.iter().any(|w| w.contains("no SON")));
        assert_eq!(bytes.len(), 400 + 60 * 3 + 20);
    }

    #[test]
    fn delme_policy_0004() {
        let row = [
            4,
            0,
            0x1388,
            0xF902_u16 as i16,
            0x0398,
            0,
            0x1194,
            0x0AF0,
            0x003C,
            0x003C,
            0x0064,
            0x0064,
            0,
            0,
            0,
        ];
        let bytes = HexBuilder::new()
            .row(&row)
            .row(&bukum_row(0x0010, 0, 0, 0, 0))
            .finish();

        // Дефолт: Treat0004AsDelme + warning.
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert_eq!(recipe.program.len(), 2);
        assert!(matches!(recipe.program[0].op, StepOp::Delme { .. }));
        match &recipe.program[0].op {
            StepOp::Delme {
                mould_no,
                feed,
                rotation,
                ..
            } => {
                assert_eq!(*mould_no, 1.0);
                assert_eq!(*feed, 500.0); // 0x1388 = 5000
                assert_eq!(*rotation, -179.0); // 0xF902 = -1790
            }
            other => panic!("ожидался Delme, получен {other:?}"),
        }
        assert!(recipe.warnings.iter().any(|w| w.contains("0004")));

        // Skip0004Legacy: строка пропускается.
        let options = HexImportOptions {
            rolling_mode: false,
            delme_policy: DelmePolicy::Skip0004Legacy,
        };
        let recipe = parse_hex_recipe(&bytes, &options).unwrap();
        assert_eq!(recipe.program.len(), 1); // только SON
        assert!(recipe.program[0].is_end());
        assert!(recipe.warnings.iter().any(|w| w.contains("skipped")));
        // raw_rows содержит обе строки (диспетчеризация не влияет на чтение).
        assert_eq!(recipe.raw_rows.len(), 2);
    }

    #[test]
    fn opcode_0002_maps_to_delme() {
        // Ветва VB Case 2 (в реальных файлах не встречается).
        let bytes = HexBuilder::new()
            .row(&bukum_row(2, 1, 100, 50, 0))
            .row(&bukum_row(0x0010, 0, 0, 0, 0))
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert!(matches!(
            recipe.program[0].op,
            StepOp::Delme { mould_no: 2.0, .. }
        ));
    }

    #[test]
    fn unknown_opcode_4010_is_skipped_without_panic() {
        // Аномалия A133DERECE/BURGER KİNG ARK AYAK: строка с opcode 0x4010.
        let bytes = HexBuilder::new()
            .row(&bukum_row(1, 0, 0x0E10, 0, 0x0370))
            .row(&bukum_row(0x4010_u16 as i16, 0, 0x1388, 0, 0))
            .row(&bukum_row(0x0010, 0, 0x0E10, 0xFC90_u16 as i16, 0))
            .tail(&[0x0010, 0x0000, 0x0F0A, 0xFC90_u16 as i16, 0x038E])
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        // Строка 4010 пропущена (Case Else), SON найден, паник нет.
        assert_eq!(recipe.program.len(), 2);
        assert!(recipe.program[1].is_end());
        assert!(recipe.warnings.iter().any(|w| w.contains("4010")));
        // Хвост из 5 полей (начало «следующей строки SON») — неполная строка,
        // фантомных строк за EOF нет.
        assert!(recipe
            .warnings
            .iter()
            .any(|w| w.contains("incomplete trailing row")));
    }

    #[test]
    fn no_son_warning_and_eof_protection() {
        // Файл обрывается на полстроки, SON нет — предупреждения, без фантомов.
        let mut bytes = HexBuilder::new().row(&bukum_row(1, 0, 100, 0, 91)).finish();
        // Полстроки + 6 полей (неполная строка).
        for &value in &[1i16, 2, 3, 4, 5, 6] {
            bytes.extend_from_slice(&field(value));
        }
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert_eq!(recipe.program.len(), 1); // только büküm-строка
        assert!(recipe.warnings.iter().any(|w| w.contains("no SON")));
        assert!(recipe
            .warnings
            .iter()
            .any(|w| w.contains("incomplete trailing row")));
    }

    #[test]
    fn rolling_mode_maps_fields_correctly() {
        // Строка как в «140 ayak» row 0, но с f1 = 0 и характерными значениями.
        let row = [
            1, 0, 0x0064, 0x00C8, 0x012C, 0x00FA, 0x0014, 0x00C8, 0x0020, 0x0030, 0, 0, 0x0046,
            0x0050, 0,
        ];
        // rolling_mode = false → Bukum (угол = f4/10 = 30.0).
        let bytes = HexBuilder::new().row(&row).finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        match &recipe.program[0].op {
            StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                ..
            } => {
                assert_eq!(*mould_no, 1.0);
                assert_eq!(*feed, 10.0);
                assert_eq!(*rotation, 20.0);
                assert_eq!(*bend_angle, 30.0);
            }
            other => panic!("ожидался Bukum, получен {other:?}"),
        }

        // rolling_mode = true → Rolling: f7..f13 → cols 6..11 (без путаницы).
        let options = HexImportOptions {
            rolling_mode: true,
            delme_policy: DelmePolicy::default(),
        };
        let recipe = parse_hex_recipe(&bytes, &options).unwrap();
        match &recipe.program[0].op {
            StepOp::Rolling {
                angle1,
                angle2,
                arc_length,
                rotation_angle,
                rolling_speed,
                dia1,
                dia2,
                pitch,
                ..
            } => {
                assert_eq!(*arc_length, 20.0); // f7 = 0x00C8
                assert_eq!(*angle1, 3.2); // f8 = 0x0020
                assert_eq!(*angle2, 4.8); // f9 = 0x0030
                assert_eq!(*rotation_angle, 7.0); // f12 = 0x0046
                assert_eq!(*rolling_speed, 8.0); // f13 = 0x0050
                assert_eq!(*dia1, 30.0); // f4 = 0x012C
                assert_eq!(*dia2, 25.0); // f5 = 0x00FA
                assert_eq!(*pitch, 2.0); // f6 = 0x0014
            }
            other => panic!("ожидался Rolling, получен {other:?}"),
        }

        // f1 ≠ 0 при rolling_mode = true → всё равно Bukum (kalıp = f1 + 1).
        let mut row2 = row;
        row2[1] = 1;
        let bytes = HexBuilder::new().row(&row2).finish();
        let recipe = parse_hex_recipe(&bytes, &options).unwrap();
        match &recipe.program[0].op {
            StepOp::Bukum { mould_no, .. } => assert_eq!(*mould_no, 2.0),
            other => panic!("ожидался Bukum, получен {other:?}"),
        }
    }

    #[test]
    fn special_row_mapping() {
        // opcode 8: коды осей f7..f11 = {1, 2, 5, 11, 3}; позиции f2..f6.
        let row = [
            8, 0, 0x0064, 0x00C8, 0x012C, 0x00FA, 0x0014, 1, 2, 5, 11, 3, 0, 0, 0,
        ];
        let bytes = HexBuilder::new()
            .row(&row)
            .row(&bukum_row(0x0010, 0, 0, 0, 0))
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        match &recipe.program[0].op {
            StepOp::Special {
                positions,
                axis_codes,
                ..
            } => {
                assert_eq!(*axis_codes, [1, 2, 5, 11, 3]);
                // /10 только для кодов {1, 2, 5, 11}; код 3 (mengene) — raw.
                assert_eq!(positions[0], 10.0); // код 1: f2 = 0x0064
                assert_eq!(positions[1], 20.0); // код 2: f3 = 0x00C8
                assert_eq!(positions[2], 30.0); // код 5: f4 = 0x012C
                assert_eq!(positions[3], 25.0); // код 11: f5 = 0x00FA
                assert_eq!(positions[4], 20.0); // код 3 — raw: f6 = 0x0014
            }
            other => panic!("ожидался Special, получен {other:?}"),
        }
        // Невалидный код оси (0) → строка пропускается с warning.
        let mut bad = row;
        bad[7] = 0;
        let bytes = HexBuilder::new()
            .row(&bad)
            .row(&bukum_row(0x0010, 0, 0, 0, 0))
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert_eq!(recipe.program.len(), 1);
        assert!(recipe.program[0].is_end());
        assert!(recipe
            .warnings
            .iter()
            .any(|w| w.contains("invalid axis code")));
    }

    #[test]
    fn invalid_inputs_are_errors_not_panics() {
        // Размер не кратен 4.
        assert!(matches!(
            parse_hex_recipe(&[0u8; 5], &HexImportOptions::default()).unwrap_err(),
            ModelError::InvalidHexRecipe { .. }
        ));
        // Меньше заголовка.
        assert!(matches!(
            parse_hex_recipe(&[0u8; 396], &HexImportOptions::default()).unwrap_err(),
            ModelError::InvalidHexRecipe { .. }
        ));
        // Некорректное hex-поле.
        let mut bytes = HexBuilder::new().row(&bukum_row(1, 0, 0, 0, 0)).finish();
        bytes[100 * 4] = b'G'; // "G001" — не hex
        assert!(matches!(
            parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap_err(),
            ModelError::InvalidHexField { .. }
        ));
    }

    #[test]
    fn empty_program_with_immediate_son() {
        // Файл только из SON-строки (пустая программа).
        let bytes = HexBuilder::new()
            .row(&bukum_row(0x0010, 0, 0, 0, 0))
            .tail(&[0, 0, 0, 0, 0])
            .finish();
        let recipe = parse_hex_recipe(&bytes, &HexImportOptions::default()).unwrap();
        assert_eq!(recipe.program.len(), 1);
        assert!(recipe.program[0].is_end());
        assert!(!recipe.warnings.iter().any(|w| w.contains("no SON")));
    }
}
