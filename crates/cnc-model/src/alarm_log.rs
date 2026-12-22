//! Журнал аварий `Rolling/ALARMS/<YYYY>/<M>Ay/GunDD` (`RECIPE_FORMATS.md` §4).
//!
//! Дерево каталогов (`SetDir`, FormAlarm.vb:134-160): год `2026`; месяц —
//! `Mid(Str(Month), 2, Len-1)` → **без ведущего нуля** (`1Ay` для января — quirk;
//! на станке наблюдены `11Ay`, `12Ay`); файл — `Gun` + день **с ведущим нулём**
//! (`Gun01`..`Gun31`).
//!
//! Запись (`AlarmRec`, MainModule.vb:146-150) — **22 байта ASCII** с пробельным
//! дополнением (0x20; в отличие от NUL в бинарных рецептах):
//! `ANumber(2)` + `Ahour(10)` + `Rhour(10)`:
//! - срабатывание: `Ahour = "-" & TimeOfDay` (напр. `-11:23:43` + пробел),
//!   `Rhour = "-"` (1 + 9 пробелов);
//! - сброс: `Rhour = "- " & TimeOfDay` (10 символов точно), запись in-place в тот
//!   же рекорд (`AlarmRecNo`), плюс `WriteVariable("Err_Reset_Bit", True)`.
//!
//! Коды аварий — `u16`: реальные файлы содержат до 61 (>35 из TASK4; >75 не
//! встречено). Парсер толерантен к битым полям (`ANumber` → 0), кодировщик —
//! строг (`FieldTooWide`).

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::ModelError;

/// Размер записи журнала (ANumber 2 + Ahour 10 + Rhour 10).
pub const RECORD_SIZE: usize = 22;

/// Одна запись журнала аварий.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmEntry {
    /// Индекс записи в файле (0-based; `AlarmRecNo = LOF/22 + 1` в VB).
    pub record_index: usize,
    /// Номер аварии (`ANumber`, u16 — реальные файлы до 61).
    pub alarm_no: u16,
    /// Время срабатывания (`Ahour`, trim; напр. `-11:23:43`).
    pub raised_time: String,
    /// Время сброса (`Rhour`, trim; `None` — авария ещё не сброшена).
    pub reset_time: Option<String>,
}

/// Путь файла журнала `<base>/<YYYY>/<M>Ay/GunDD` (месяц без ведущего нуля,
/// день с ведущим нулём — как в старых файлах станка).
#[must_use]
pub fn alarm_log_path(base_dir: &Path, year: i32, month: u32, day: u32) -> PathBuf {
    base_dir
        .join(format!("{year}"))
        .join(format!("{month}Ay"))
        .join(format!("Gun{day:02}"))
}

/// Разбор журнала: записи по 22 байта + число «хвостовых» байт (не кратно 22).
///
/// Битые `ANumber` не приводят к ошибке (ноль) — журнал станка может содержать
/// артефакты; `raised_time`/`reset_time` — поля после trim пробелов/NUL
/// (`Rhour = "-"` или пусто → `reset_time = None`).
#[must_use]
pub fn parse_alarm_log(bytes: &[u8]) -> (Vec<AlarmEntry>, usize) {
    let record_count = bytes.len() / RECORD_SIZE;
    let trailing = bytes.len() % RECORD_SIZE;
    let entries = (0..record_count)
        .map(|index| {
            let record = &bytes[index * RECORD_SIZE..(index + 1) * RECORD_SIZE];
            let anumber = field_str(&record[0..2]);
            let ahour = field_str(&record[2..12]);
            let rhour = field_str(&record[12..22]);
            let alarm_no = anumber.parse::<u16>().unwrap_or(0);
            let reset_time = if rhour == "-" || rhour.is_empty() {
                None
            } else {
                Some(rhour)
            };
            AlarmEntry {
                record_index: index,
                alarm_no,
                raised_time: ahour,
                reset_time,
            }
        })
        .collect();
    (entries, trailing)
}

/// Кодирование записи в 22 байта (дополнение — пробелы).
///
/// # Errors
/// [`ModelError::FieldTooWide`] — поле шире отведённого (`ANumber` > 2 байт,
/// `Ahour`/`Rhour` > 10 байт).
pub fn encode_alarm_record(entry: &AlarmEntry) -> Result<[u8; RECORD_SIZE], ModelError> {
    let mut out = [b' '; RECORD_SIZE];

    let anumber = entry.alarm_no.to_string();
    if anumber.len() > 2 {
        return Err(ModelError::FieldTooWide {
            context: "ANumber".to_string(),
            value: anumber,
            max_len: 2,
        });
    }
    out[..anumber.len()].copy_from_slice(anumber.as_bytes());

    if entry.raised_time.len() > 10 {
        return Err(ModelError::FieldTooWide {
            context: "Ahour".to_string(),
            value: entry.raised_time.clone(),
            max_len: 10,
        });
    }
    out[2..2 + entry.raised_time.len()].copy_from_slice(entry.raised_time.as_bytes());

    match &entry.reset_time {
        Some(reset) => {
            if reset.len() > 10 {
                return Err(ModelError::FieldTooWide {
                    context: "Rhour".to_string(),
                    value: reset.clone(),
                    max_len: 10,
                });
            }
            out[12..12 + reset.len()].copy_from_slice(reset.as_bytes());
        }
        None => {
            // Авария не сброшена: Rhour = "-" + 9 пробелов (FormAlarm.vb:102-121).
            out[12] = b'-';
        }
    }

    Ok(out)
}

/// Дозаписать новую запись аварии в конец файла (создавая его при необходимости).
///
/// Индекс записи вычисляется как `существующая_длина / 22` (аналог
/// `AlarmRecNo = LOF(10)/22 + 1` в `Timer1_Tick`).
///
/// # Errors
/// - [`ModelError::AlarmFileMisaligned`] — длина файла не кратна 22;
/// - [`ModelError::FieldTooWide`] — поля шире 22-байтного рекорда;
/// - [`ModelError::Io`] — ошибки файловой системы.
pub fn append_alarm_entry(
    path: &Path,
    alarm_no: u16,
    raised_time: &str,
) -> Result<AlarmEntry, ModelError> {
    let existing_len = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let existing_len = usize::try_from(existing_len).unwrap_or(usize::MAX);
    if existing_len % RECORD_SIZE != 0 {
        return Err(ModelError::AlarmFileMisaligned { len: existing_len });
    }
    let entry = AlarmEntry {
        record_index: existing_len / RECORD_SIZE,
        alarm_no,
        raised_time: raised_time.to_string(),
        reset_time: None,
    };
    let record = encode_alarm_record(&entry)?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| ModelError::io(Some(path), e))?;
    file.write_all(&record)
        .map_err(|e| ModelError::io(Some(path), e))?;
    Ok(entry)
}

/// In-place обновление времени сброса записи `record_index` (аналог
/// `Button2_Click`: `FilePut` в тот же рекорд).
///
/// # Errors
/// - [`ModelError::AlarmRecordOutOfRange`] — записи с таким индексом нет;
/// - [`ModelError::FieldTooWide`], [`ModelError::Io`] — см. [`encode_alarm_record`].
pub fn update_alarm_reset(
    path: &Path,
    record_index: usize,
    reset_time: &str,
) -> Result<AlarmEntry, ModelError> {
    let bytes = fs::read(path).map_err(|e| ModelError::io(Some(path), e))?;
    let record_count = bytes.len() / RECORD_SIZE;
    if record_index >= record_count {
        return Err(ModelError::AlarmRecordOutOfRange {
            index: record_index,
            count: record_count,
        });
    }
    let (entries, _) = parse_alarm_log(&bytes);
    let old = &entries[record_index];
    let updated = AlarmEntry {
        record_index,
        alarm_no: old.alarm_no,
        raised_time: old.raised_time.clone(),
        reset_time: Some(reset_time.to_string()),
    };
    let record = encode_alarm_record(&updated)?;

    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| ModelError::io(Some(path), e))?;
    file.seek(SeekFrom::Start((record_index * RECORD_SIZE) as u64))
        .map_err(|e| ModelError::io(Some(path), e))?;
    file.write_all(&record)
        .map_err(|e| ModelError::io(Some(path), e))?;
    file.flush().map_err(|e| ModelError::io(Some(path), e))?;

    Ok(updated)
}

/// Текстовое поле без завершающих пробелов/NUL (lossy — журнал может содержать
/// не-ASCII артефакты; паник быть не должно).
fn field_str(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_matches(|c: char| c == ' ' || c == '\0' || c == '\t' || c == '\r' || c == '\n')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Реальные 22 байта `ALARMS/2026/12Ay/Gun01`, рекорд 1 (RECIPE_FORMATS §4.3):
    /// `36 30 | 2D 31 31 3A 32 33 3A 34 33 20 | 2D 20 31 31 3A 32 33 3A 34 36`.
    const REAL_GUN01_RECORD: &[u8] = b"60-11:23:43 - 11:23:46";

    fn unique_temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "cnc-model-alarm-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn alarm_log_path_format() {
        let base = Path::new("/base");
        // Месяц без ведущего нуля, день с ведущим нулём.
        assert_eq!(
            alarm_log_path(base, 2026, 12, 1),
            Path::new("/base/2026/12Ay/Gun01")
        );
        assert_eq!(
            alarm_log_path(base, 2026, 1, 5),
            Path::new("/base/2026/1Ay/Gun05")
        );
        assert_eq!(
            alarm_log_path(base, 2026, 11, 30),
            Path::new("/base/2026/11Ay/Gun30")
        );
        assert_eq!(
            alarm_log_path(base, 2027, 9, 15),
            Path::new("/base/2027/9Ay/Gun15")
        );
    }

    #[test]
    fn parse_real_gun01_record_exact_bytes() {
        assert_eq!(REAL_GUN01_RECORD.len(), RECORD_SIZE);
        let (entries, trailing) = parse_alarm_log(REAL_GUN01_RECORD);
        assert_eq!(trailing, 0);
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.record_index, 0);
        assert_eq!(entry.alarm_no, 60);
        assert_eq!(entry.raised_time, "-11:23:43");
        assert_eq!(entry.reset_time.as_deref(), Some("- 11:23:46"));

        // Кодирование воспроизводит байты точно.
        let encoded = encode_alarm_record(entry).unwrap();
        assert_eq!(&encoded[..], REAL_GUN01_RECORD);
    }

    #[test]
    fn parse_anumber_with_trailing_space() {
        // Gun02: `31 20 | -14:35:13 | - 14:35:46` → ANumber = "1 " → 1.
        let record: &[u8] = b"1 -14:35:13 - 14:35:46";
        assert_eq!(record.len(), RECORD_SIZE);
        let (entries, _) = parse_alarm_log(record);
        assert_eq!(entries[0].alarm_no, 1);
        let encoded = encode_alarm_record(&entries[0]).unwrap();
        assert_eq!(&encoded[..], record);
    }

    #[test]
    fn parse_unreset_alarm_has_no_reset_time() {
        // Gun25: `22-14:04:07 -         ` — Rhour = "-" + 9 пробелов.
        let record: &[u8] = b"22-14:04:07 -         ";
        assert_eq!(record.len(), RECORD_SIZE);
        let (entries, _) = parse_alarm_log(record);
        assert_eq!(entries[0].alarm_no, 22);
        assert_eq!(entries[0].raised_time, "-14:04:07");
        assert_eq!(entries[0].reset_time, None);
        let encoded = encode_alarm_record(&entries[0]).unwrap();
        assert_eq!(&encoded[..], record);
    }

    #[test]
    fn parse_trailing_bytes_and_broken_anumber() {
        // 25 байт = 1 запись + 3 хвостовых.
        let mut bytes = REAL_GUN01_RECORD.to_vec();
        bytes.extend_from_slice(b"abc");
        let (entries, trailing) = parse_alarm_log(&bytes);
        assert_eq!(entries.len(), 1);
        assert_eq!(trailing, 3);
        // Битый ANumber → 0 (tolerant, без паник).
        let broken: &[u8] = b"xx-11:23:43 - 11:23:46";
        let (entries, _) = parse_alarm_log(broken);
        assert_eq!(entries[0].alarm_no, 0);
        // Пустой журнал.
        let (entries, trailing) = parse_alarm_log(&[]);
        assert!(entries.is_empty());
        assert_eq!(trailing, 0);
    }

    #[test]
    fn alarm_no_u16_range() {
        // Реальные файлы содержат до 61 (>35 из TASK4); тип u16 допускает коды
        // до 65535, но поле ANumber — 2 байта, поэтому кодирование — только до 99.
        let entry = AlarmEntry {
            record_index: 1,
            alarm_no: 61,
            raised_time: "-16:34:14".to_string(),
            reset_time: Some("- 16:34:17".to_string()),
        };
        let encoded = encode_alarm_record(&entry).unwrap();
        assert_eq!(&encoded[..2], b"61");
        let (entries, _) = parse_alarm_log(&encoded);
        assert_eq!(entries[0].alarm_no, 61);
        // 100+ не умещается в 2 байта → явная ошибка.
        let wide = AlarmEntry {
            alarm_no: 100,
            ..entry.clone()
        };
        assert!(matches!(
            encode_alarm_record(&wide).unwrap_err(),
            ModelError::FieldTooWide { context, .. } if context == "ANumber"
        ));
        // Широкое время → ошибка (11 байт > 10).
        let wide_time = AlarmEntry {
            raised_time: "12345678901".to_string(),
            ..entry
        };
        assert!(matches!(
            encode_alarm_record(&wide_time).unwrap_err(),
            ModelError::FieldTooWide { context, .. } if context == "Ahour"
        ));
    }

    #[test]
    fn append_and_update_in_place() {
        let path = unique_temp_path("append");
        // Новый файл: две записи.
        let first = append_alarm_entry(&path, 60, "-11:23:43").unwrap();
        assert_eq!(first.record_index, 0);
        let second = append_alarm_entry(&path, 1, "-14:35:13").unwrap();
        assert_eq!(second.record_index, 1);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 2 * RECORD_SIZE);
        let (entries, trailing) = parse_alarm_log(&bytes);
        assert_eq!(trailing, 0);
        assert_eq!(entries[0].alarm_no, 60);
        assert_eq!(entries[0].reset_time, None);
        assert_eq!(entries[1].alarm_no, 1);

        // In-place сброс первой записи.
        let updated = update_alarm_reset(&path, 0, "- 11:23:46").unwrap();
        assert_eq!(updated.alarm_no, 60);
        assert_eq!(updated.raised_time, "-11:23:43");
        assert_eq!(updated.reset_time.as_deref(), Some("- 11:23:46"));
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..RECORD_SIZE], REAL_GUN01_RECORD);
        // Вторая запись не тронута.
        assert_eq!(&bytes[RECORD_SIZE..], b"1 -14:35:13 -         ");

        // Вне диапазона → ошибка (не паника).
        assert!(matches!(
            update_alarm_reset(&path, 5, "- 00:00:00").unwrap_err(),
            ModelError::AlarmRecordOutOfRange { index: 5, count: 2 }
        ));
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn append_rejects_misaligned_file() {
        let path = unique_temp_path("misaligned");
        fs::write(&path, b"60-11:23:43 - 11:23:46xxx").unwrap(); // 25 байт
        let err = append_alarm_entry(&path, 1, "-00:00:00").unwrap_err();
        assert!(matches!(err, ModelError::AlarmFileMisaligned { len: 25 }));
        fs::remove_file(&path).unwrap();
    }
}
