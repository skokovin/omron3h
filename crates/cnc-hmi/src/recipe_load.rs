//! Загрузка рецепта в ПЛК (TASK17, шаг 3): «Makineye Yükle» — гейты,
//! чанковая запись `0x4D` (стратегия A) с read-back после каждого чанка и
//! одним повтором, fallback поэлементная запись (стратегия B, формат PCAP),
//! полная верификация с якорями и полевой журнал (TASK15).
//!
//! Порядок записей повторяет VB (FormReçete.vb:384→386→388):
//! `BukumData → Settings → Selections`. Предохранители, которых нет в VB
//! (решение пользователя 2026-12-22, RECIPE_LOAD_FLOW §11): гейт движения
//! станка (`AxisStatus(9,1)` ∈ {0,1,2} и `(9,2)=0`), проверка строки SON в
//! программе, модальное подтверждение, read-back, «можно нажимать Start»
//! только после успеха; обрыв посреди записи — стоп без автопродолжения.
//!
//! Слои (как в остальном HMI — чистая логика отдельно от IO):
//! - **чистые**: [`chunk_plan`] (план чанков §11.2), [`motion_gate_ok`],
//!   [`SelectionsMode::mask`], [`bukum_payload`]/[`settings_payload`],
//!   [`son_row`];
//! - **IO-исполнитель**: [`execute_recipe_load`] — отдельное CIP-соединение
//!   к тому же адресу, что и поллер (поллер остаётся строго READ-ONLY);
//! - **отчёт**: [`LoadReport`] — для строки состояния модала и журнала.

use std::time::{Duration, Instant};

use cnc_model::binary_recipe::BinaryRecipe;
use cnc_model::machine::{BUKUM_COLS, BUKUM_ROWS, SETTINGS_COLS, SETTINGS_ROWS, program_end_index};
use cnc_plc::cip::{
    CipError, DEFAULT_CHUNK_SIZE, WriteValue, build_read_chunked_request, decode_bool32_mask,
    decode_lreal_slice, parse_cip_reply, read_bytes_chunked, read_tag_element, read_tag_scalar,
    write_bool32_mask, write_tag, write_tag_chunked,
};
use cnc_plc::eip::EipClient;
use cnc_plc::poller::PlcConfig;
use cnc_plc::tags::{TAG_AXIS_STATUS, TAG_BUKUM_DATA, TAG_SELECTIONS, TAG_SETTINGS};

use crate::write_path::{FieldLog, FieldOp};

// ---------------------------------------------------------------------------
// Параметры записи (RECIPE_LOAD_FLOW §11.2)
// ---------------------------------------------------------------------------

/// Размер чанка стратегии A: 488 B = 61 LREAL (кратно 8, ≤ 492 — размер
/// чанка чтения; размер записи НЕ подтверждён PCAP — стенд MockPlc, шаг 4).
pub const WRITE_CHUNK_SIZE: usize = 488;
/// Полный размер `BukumData`: 50×20 LREAL = 8000 B.
pub const BUKUM_BYTES: usize = BUKUM_ROWS * BUKUM_COLS * 8;
/// Полный размер `Settings`: 20×20 LREAL = 3200 B.
pub const SETTINGS_BYTES: usize = SETTINGS_ROWS * SETTINGS_COLS * 8;
/// Число повторов чанка при несовпадении read-back (1 повтор, §11.2).
const CHUNK_RETRIES: u8 = 1;

/// План чанков записи массива: `(offset, len)` — чанки по [`WRITE_CHUNK_SIZE`],
/// последний — остаток (для 8000 B: 16×488 + 1×192; для 3200 B: 6×488 + 1×272).
#[must_use]
pub fn chunk_plan(total_bytes: usize) -> Vec<(u32, usize)> {
    let mut plan = Vec::new();
    let mut offset = 0usize;
    while offset < total_bytes {
        let len = WRITE_CHUNK_SIZE.min(total_bytes - offset);
        plan.push((offset as u32, len));
        offset += WRITE_CHUNK_SIZE;
    }
    plan
}

/// Рецепт → байты `BukumData`: строки 0–49, row-major, LREAL LE (8000 B).
/// Строки 50–199 файла отбрасываются (PLC-массив 50×20, §11.4).
#[must_use]
pub fn bukum_payload(recipe: &BinaryRecipe) -> Vec<u8> {
    recipe
        .bukum_rows
        .iter()
        .flat_map(|row| row.iter().flat_map(|v| v.to_le_bytes()))
        .collect()
}

/// Рецепт → байты `Settings`: 20×20, row-major, LREAL LE (3200 B).
#[must_use]
pub fn settings_payload(recipe: &BinaryRecipe) -> Vec<u8> {
    recipe
        .settings
        .iter()
        .flat_map(|row| row.iter().flat_map(|v| v.to_le_bytes()))
        .collect()
}

// ---------------------------------------------------------------------------
// Selections: честный разбор или legacy all-True (шаг 5)
// ---------------------------------------------------------------------------

/// Режим записи `Selections` (RECIPE_LOAD_FLOW §11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionsMode {
    /// Честно из файла (`True`/`False`-рекорды) — исправление legacy-бага
    /// VB Trim (дефолт).
    #[default]
    Honest,
    /// Legacy (`--legacy-selections`): все 32 бита True — старое поведение VB.
    LegacyAllTrue,
}

impl SelectionsMode {
    /// u32-маска `Selections` (бит `i` = `Selections[i]`, LE).
    #[must_use]
    pub fn mask(self, recipe: &BinaryRecipe) -> u32 {
        match self {
            Self::Honest => {
                recipe
                    .selections
                    .iter()
                    .enumerate()
                    .fold(
                        0u32,
                        |mask, (bit, &flag)| {
                            if flag { mask | (1u32 << bit) } else { mask }
                        },
                    )
            }
            Self::LegacyAllTrue => u32::MAX,
        }
    }
}

/// u32-маска → булев массив (сверка read-back).
#[must_use]
pub fn mask_to_bits(mask: u32) -> [bool; 32] {
    std::array::from_fn(|bit| (mask >> bit) & 1 != 0)
}

// ---------------------------------------------------------------------------
// Чистые гейты
// ---------------------------------------------------------------------------

/// Гейт движения станка (RECIPE_LOAD_FLOW §11.1 п.3 — в VB отсутствует,
/// добавлен как предохранитель): `AxisStatus(9,1)` ∈ {0 «Referans Yap»,
/// 1 «Manuel», 2 «Otomatik Stop»} (станок не в движении) И
/// `AxisStatus(9,2) = 0` (нет аварии). NaN/inf — отказ (сравнение даёт false).
#[must_use]
pub fn motion_gate_ok(machine_status: f64, fault_code: f64) -> bool {
    (machine_status == 0.0 || machine_status == 1.0 || machine_status == 2.0) && fault_code == 0.0
}

/// Проверка программы (RECIPE_LOAD_FLOW §11.1 п.4): индекс первой строки с
/// SON (opcode & 16) среди строк 0–49; `None` — SON нет (лестница ПЛК может
/// не считать программу завершённой → загрузка запрещена).
#[must_use]
pub fn son_row(rows: &[[f64; BUKUM_COLS]; BUKUM_ROWS]) -> Option<usize> {
    program_end_index(rows)
}

// ---------------------------------------------------------------------------
// Отчёт загрузки
// ---------------------------------------------------------------------------

/// Стратегия записи (RECIPE_LOAD_FLOW §11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStrategy {
    /// A: чанковые `0x4D` с offset-сегментом `0x80 0x03`.
    Chunked,
    /// B: поэлементная запись (формат подтверждён PCAP) — fallback при
    /// отказе ПЛК на offset-запись.
    Elementwise,
}

/// Результат загрузки рецепта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadResult {
    /// Всё записано и верифицировано («можно нажимать Start»).
    Success,
    /// Обрыв связи посреди записи: стоп, журнал подтверждённых чанков,
    /// без автопродолжения (§11.4).
    ConnectionLost,
    /// Гейт движения: станок в движении или есть авария.
    MotionGate,
    /// В программе (строки 0–49) нет строки SON.
    NoSonRow,
    /// Не удалось подключиться к ПЛК.
    ConnectFailed,
    /// Read-back не совпал с записанным (после повтора).
    ReadbackMismatch,
    /// ПЛК отверг запись (обе стратегии).
    PlcRejected,
}

/// Подтверждённый чанк (запись + read-back совпал): для отчёта и журнала
/// («журнал подтверждённых чанков» при обрыве, §11.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedChunk {
    /// Имя тега.
    pub tag: &'static str,
    /// Смещение в байтах.
    pub offset: u32,
    /// Длина чанка (байты).
    pub len: usize,
}

impl ConfirmedChunk {
    /// Короткая строка журнала: `BukumData@488+488`.
    #[must_use]
    pub fn as_str(&self) -> String {
        format!("{}@{}+{}", self.tag, self.offset, self.len)
    }
}

/// Отчёт загрузки (для строки состояния модала и полевого журнала).
#[derive(Debug, Clone)]
pub struct LoadReport {
    /// Результат.
    pub result: LoadResult,
    /// Стратегия, фактически использованная при записи.
    pub strategy: LoadStrategy,
    /// Подтверждённые чанки (пусто — ничего не записано).
    pub confirmed: Vec<ConfirmedChunk>,
    /// Сообщение оператору (человекочитаемое).
    pub message: String,
}

// ---------------------------------------------------------------------------
// Внутренние ошибки чанковой записи
// ---------------------------------------------------------------------------

/// Отказ записи чанка/элемента (исполнитель).
#[derive(Debug, Clone)]
enum ChunkFailure {
    /// Обрыв транспорта (соединение закрыто, таймаут, обрыв кабеля).
    Transport(String),
    /// ПЛК отверг запрос (статус CIP): offset-запись не поддерживается —
    /// триггер fallback на стратегию B; либо запись отвергнута и в B.
    Rejected(String),
    /// Read-back не совпал (после [`CHUNK_RETRIES`]).
    Mismatch {
        /// Что не совпало (для журнала).
        detail: String,
    },
}

/// Классификация CIP-ошибки: транспорт → [`ChunkFailure::Transport`],
/// прочее (статусы/формат) → [`ChunkFailure::Rejected`].
fn classify_cip(err: CipError) -> ChunkFailure {
    match err {
        CipError::Transport(detail) => ChunkFailure::Transport(detail.to_string()),
        other => ChunkFailure::Rejected(other.to_string()),
    }
}

fn log_write(log: Option<&FieldLog>, tag: &str, value: &str, result: &str, rtt: Duration) {
    if let Some(log) = log {
        log.log(FieldOp::Write, tag, value, result, Some(rtt));
    }
}

fn log_read(log: Option<&FieldLog>, tag: &str, value: &str, result: &str) {
    if let Some(log) = log {
        log.log(FieldOp::Read, tag, value, result, None);
    }
}

// ---------------------------------------------------------------------------
// IO-исполнитель: стратегия A (чанки) и стратегия B (поэлементно)
// ---------------------------------------------------------------------------

/// Стратегия A, один чанк: запись + read-back + побайтовое сравнение; при
/// несовпадении — [`CHUNK_RETRIES`] повторов (запись+чтение заново), далее —
/// отказ без продолжения (§11.2). Все операции — в полевой журнал.
fn write_chunk_with_retry(
    client: &mut EipClient,
    tag: &'static str,
    offset: u32,
    len: usize,
    value: &[u8],
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    let Ok(chunk_len) = u16::try_from(len) else {
        return Err(ChunkFailure::Rejected(format!(
            "{tag}: чанк {len} B не умещается в u16"
        )));
    };
    for attempt in 1..=CHUNK_RETRIES + 1 {
        // Запись чанка (`0x4D` + offset-сегмент).
        let started = Instant::now();
        if let Err(err) = write_tag_chunked(client, tag, offset, value) {
            let failure = classify_cip(err);
            log_write(
                log,
                tag,
                &format!("chunk offset={offset} len={len} #{attempt}"),
                &format!("FAIL: {failure:?}"),
                started.elapsed(),
            );
            return Err(failure);
        }
        log_write(
            log,
            tag,
            &format!("chunk offset={offset} len={len} #{attempt}"),
            "OK",
            started.elapsed(),
        );

        // Read-back чанка (`0x4C` с тем же offset) + побайтовое сравнение.
        let request = build_read_chunked_request(tag, offset, chunk_len);
        let raw = match client.send_rr_data(&request) {
            Ok(raw) => raw,
            Err(err) => {
                log_read(
                    log,
                    tag,
                    &format!("readback offset={offset} len={len}"),
                    &format!("FAIL: транспорт {err}"),
                );
                return Err(ChunkFailure::Transport(err.to_string()));
            }
        };
        match parse_cip_reply(&raw) {
            Ok(reply) if reply.data == value => {
                log_read(
                    log,
                    tag,
                    &format!("readback offset={offset} len={len}"),
                    "OK",
                );
                return Ok(());
            }
            Ok(_) => {
                log_read(
                    log,
                    tag,
                    &format!("readback offset={offset} len={len}"),
                    "FAIL: расхождение байтов",
                );
                // Несовпадение — повтор (ниже по циклу), после исчерпания
                // повторов — отказ.
            }
            Err(err) => {
                let failure = classify_cip(err);
                log_read(
                    log,
                    tag,
                    &format!("readback offset={offset} len={len}"),
                    &format!("FAIL: {failure:?}"),
                );
                return Err(failure);
            }
        }
    }
    Err(ChunkFailure::Mismatch {
        detail: format!("{tag}: read-back offset={offset} len={len} не совпал после повтора"),
    })
}

/// Стратегия A: чанковая запись всего массива; каждый подтверждённый чанк —
/// в `confirmed` (журнал при обрыве, §11.4).
fn write_array_chunked(
    client: &mut EipClient,
    tag: &'static str,
    payload: &[u8],
    confirmed: &mut Vec<ConfirmedChunk>,
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    for (offset, len) in chunk_plan(payload.len()) {
        let value = &payload[offset as usize..offset as usize + len];
        write_chunk_with_retry(client, tag, offset, len, value, log)?;
        confirmed.push(ConfirmedChunk { tag, offset, len });
    }
    Ok(())
}

/// Стратегия B: поэлементная запись массива (формат PCAP: `28 <idx>` +
/// `CB00 0100 <8 B>`); выборочный read-back — каждый 10-й элемент и границы
/// (§11.3 п.1).
fn write_array_elementwise(
    client: &mut EipClient,
    tag: &'static str,
    rows: usize,
    cols: usize,
    payload: &[u8],
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    let count = rows * cols;
    for idx in 0..count {
        let row = (idx / cols) as u16;
        let col = (idx % cols) as u16;
        let Ok(bytes) = <[u8; 8]>::try_from(&payload[idx * 8..idx * 8 + 8]) else {
            return Err(ChunkFailure::Rejected(format!(
                "{tag}: срез элемента {idx} короче 8 B"
            )));
        };
        let started = Instant::now();
        if let Err(err) = write_tag(
            client,
            tag,
            &[row, col],
            WriteValue::Lreal(f64::from_le_bytes(bytes)),
        ) {
            let failure = classify_cip(err);
            log_write(
                log,
                tag,
                &format!("element [{row}][{col}]"),
                &format!("FAIL: {failure:?}"),
                started.elapsed(),
            );
            return Err(failure);
        }
        log_write(
            log,
            tag,
            &format!("element [{row}][{col}]"),
            "OK",
            started.elapsed(),
        );

        // Выборочный read-back: каждый 10-й элемент + границы массива.
        if idx % 10 == 0 || idx + 1 == count {
            let reply = read_tag_element(client, tag, &[row, col]).map_err(classify_cip)?;
            if reply.data == bytes {
                log_read(log, tag, &format!("readback [{row}][{col}]"), "OK");
            } else {
                log_read(
                    log,
                    tag,
                    &format!("readback [{row}][{col}]"),
                    "FAIL: расхождение",
                );
                return Err(ChunkFailure::Mismatch {
                    detail: format!("{tag}[{row}][{col}]: read-back не совпал"),
                });
            }
        }
    }
    Ok(())
}

/// Запись маски `Selections` (один запрос, обе стратегии) + read-back
/// маски целиком (§11.3 п.3).
fn write_selections_mask(
    client: &mut EipClient,
    mask: u32,
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    let started = Instant::now();
    if let Err(err) = write_bool32_mask(client, TAG_SELECTIONS, mask) {
        let failure = classify_cip(err);
        log_write(
            log,
            TAG_SELECTIONS,
            &format!("mask={mask:#010x}"),
            &format!("FAIL: {failure:?}"),
            started.elapsed(),
        );
        return Err(failure);
    }
    log_write(
        log,
        TAG_SELECTIONS,
        &format!("mask={mask:#010x}"),
        "OK",
        started.elapsed(),
    );

    let reply = read_tag_scalar(client, TAG_SELECTIONS).map_err(classify_cip)?;
    let got = decode_bool32_mask(&reply.data).map_err(|e| ChunkFailure::Rejected(e.to_string()))?;
    if got == mask_to_bits(mask) {
        log_read(log, TAG_SELECTIONS, "readback mask", "OK");
        return Ok(());
    }
    log_read(
        log,
        TAG_SELECTIONS,
        "readback mask",
        "FAIL: расхождение бит",
    );
    Err(ChunkFailure::Mismatch {
        detail: format!("{TAG_SELECTIONS}: read-back маски не совпал"),
    })
}

/// Якорная точка верификации (§11.3 п.3): точечное чтение + побайтовое
/// сравнение с ожидаемыми байтами LREAL.
fn verify_anchor(
    client: &mut EipClient,
    tag: &'static str,
    indices: [u16; 2],
    expected: &[u8],
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    let reply = read_tag_element(client, tag, &indices).map_err(classify_cip)?;
    let label = format!("якорь {tag}[{}][{}]", indices[0], indices[1]);
    if reply.data == expected {
        log_read(log, tag, &label, "OK");
        return Ok(());
    }
    log_read(log, tag, &label, "FAIL: расхождение");
    Err(ChunkFailure::Mismatch {
        detail: format!("{label}: read-back не совпал"),
    })
}

/// Полная верификация (§11.3): полное чтение BukumData/Settings/Selections +
/// побайтовое сравнение + якоря (`BukumData[0][0]`, SON-строка,
/// `Settings[9][0..3]`, маска `Selections`).
fn verify_loaded(
    client: &mut EipClient,
    bukum: &[u8],
    settings: &[u8],
    mask: u32,
    son: usize,
    log: Option<&FieldLog>,
) -> Result<(), ChunkFailure> {
    // Полное чтение BukumData (17 чанков по 492 B) + сравнение.
    let read_bukum = read_bytes_chunked(client, TAG_BUKUM_DATA, BUKUM_BYTES, DEFAULT_CHUNK_SIZE)
        .map_err(classify_cip)?;
    let bukum_ok = read_bukum == bukum;
    log_read(
        log,
        TAG_BUKUM_DATA,
        &format!("полное чтение {BUKUM_BYTES} B"),
        if bukum_ok {
            "OK"
        } else {
            "FAIL: расхождение"
        },
    );
    if !bukum_ok {
        return Err(ChunkFailure::Mismatch {
            detail: format!("{TAG_BUKUM_DATA}: полное чтение не совпало"),
        });
    }

    // Полное чтение Settings (7 чанков) + сравнение.
    let read_settings =
        read_bytes_chunked(client, TAG_SETTINGS, SETTINGS_BYTES, DEFAULT_CHUNK_SIZE)
            .map_err(classify_cip)?;
    let settings_ok = read_settings == settings;
    log_read(
        log,
        TAG_SETTINGS,
        &format!("полное чтение {SETTINGS_BYTES} B"),
        if settings_ok {
            "OK"
        } else {
            "FAIL: расхождение"
        },
    );
    if !settings_ok {
        return Err(ChunkFailure::Mismatch {
            detail: format!("{TAG_SETTINGS}: полное чтение не совпало"),
        });
    }

    // Маска Selections.
    let reply = read_tag_scalar(client, TAG_SELECTIONS).map_err(classify_cip)?;
    let got = decode_bool32_mask(&reply.data).map_err(|e| ChunkFailure::Rejected(e.to_string()))?;
    let mask_ok = got == mask_to_bits(mask);
    log_read(
        log,
        TAG_SELECTIONS,
        "полное чтение маски",
        if mask_ok {
            "OK"
        } else {
            "FAIL: расхождение"
        },
    );
    if !mask_ok {
        return Err(ChunkFailure::Mismatch {
            detail: format!("{TAG_SELECTIONS}: маска не совпала"),
        });
    }

    // Якоря (§11.3 п.3).
    verify_anchor(client, TAG_BUKUM_DATA, [0, 0], &bukum[0..8], log)?;
    let son_offset = son * BUKUM_COLS * 8;
    verify_anchor(
        client,
        TAG_BUKUM_DATA,
        [son as u16, 0],
        &bukum[son_offset..son_offset + 8],
        log,
    )?;
    for col in 0..4u16 {
        let start = (9 * SETTINGS_COLS + usize::from(col)) * 8;
        verify_anchor(
            client,
            TAG_SETTINGS,
            [9, col],
            &settings[start..start + 8],
            log,
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Отчёты об отказах
// ---------------------------------------------------------------------------

/// Отчёт об отказе: результат + сообщение + журнал подтверждённых чанков
/// (§11.4: «зафиксировать, какие чанки подтверждены read-back»).
fn failure_report(
    strategy: LoadStrategy,
    confirmed: Vec<ConfirmedChunk>,
    failure: ChunkFailure,
    log: Option<&FieldLog>,
) -> LoadReport {
    let (result, message) = match failure {
        ChunkFailure::Transport(detail) => (
            LoadResult::ConnectionLost,
            format!("обрыв связи посреди записи: {detail}"),
        ),
        ChunkFailure::Rejected(detail) => (
            LoadResult::PlcRejected,
            format!("ПЛК отверг запись: {detail}"),
        ),
        ChunkFailure::Mismatch { detail } => (
            LoadResult::ReadbackMismatch,
            format!("read-back не совпал: {detail}"),
        ),
    };
    if let Some(log) = log {
        if matches!(result, LoadResult::ConnectionLost) {
            log.log(
                FieldOp::Disconnect,
                "PLC",
                "загрузка рецепта",
                &message,
                None,
            );
        }
        let chunks: Vec<String> = confirmed.iter().map(ConfirmedChunk::as_str).collect();
        log.log(
            FieldOp::Info,
            "PLC",
            "загрузка рецепта",
            &format!(
                "СТОП: {message}; подтверждённых чанков: {} [{}]",
                confirmed.len(),
                chunks.join(", ")
            ),
            None,
        );
    }
    LoadReport {
        result,
        strategy,
        confirmed,
        message,
    }
}

// ---------------------------------------------------------------------------
// Исполнитель загрузки
// ---------------------------------------------------------------------------

/// Значения гейта движения (строка 9 `AxisStatus`).
struct MotionGate {
    /// `AxisStatus(9,1)` — общий статус машины.
    machine_status: f64,
    /// `AxisStatus(9,2)` — код аварии.
    fault_code: f64,
}

/// Чтение ячеек гейта движения `AxisStatus(9,1)` и `(9,2)`.
fn read_motion_gate(client: &mut EipClient) -> Result<MotionGate, ChunkFailure> {
    let read_cell = |client: &mut EipClient, col: u16| -> Result<f64, ChunkFailure> {
        let reply = read_tag_element(client, TAG_AXIS_STATUS, &[9, col]).map_err(classify_cip)?;
        let values =
            decode_lreal_slice(&reply.data).map_err(|e| ChunkFailure::Rejected(e.to_string()))?;
        values.first().copied().ok_or_else(|| {
            ChunkFailure::Rejected(format!("{TAG_AXIS_STATUS}[9][{col}]: пустой ответ"))
        })
    };
    Ok(MotionGate {
        machine_status: read_cell(client, 1)?,
        fault_code: read_cell(client, 2)?,
    })
}

/// Выполняет загрузку рецепта в ПЛК («Makineye Yükle», TASK17 шаг 3).
///
/// Отдельное CIP-соединение к тому же адресу, что и поллер (поллер остаётся
/// READ-ONLY). Все операции — в полевой журнал ([`FieldLog`]). Success —
/// только после полной верификации с якорями; обрыв посреди записи — стоп
/// с журналом подтверждённых чанков, без автопродолжения.
pub fn execute_recipe_load(
    config: &PlcConfig,
    recipe_name: &str,
    recipe: &BinaryRecipe,
    mode: SelectionsMode,
    log: Option<&FieldLog>,
) -> LoadReport {
    // Гейт 1: SON в программе (чистая проверка — до подключения).
    let Some(son) = son_row(&recipe.bukum_rows) else {
        if let Some(log) = log {
            log.log(
                FieldOp::Reject,
                TAG_BUKUM_DATA,
                recipe_name,
                "SON-строка не найдена среди 0..49",
                None,
            );
        }
        return LoadReport {
            result: LoadResult::NoSonRow,
            strategy: LoadStrategy::Chunked,
            confirmed: Vec::new(),
            message: "Отказ: в программе (строки 0–49) нет строки SON — \
                      ПЛК может не считать программу завершённой"
                .to_owned(),
        };
    };

    // Гейт 2: подключение (отдельное соединение, как write-path TASK15).
    let mut client = match EipClient::with_timeouts(
        (config.ip.as_str(), config.port),
        config.connect_timeout,
        config.io_timeout,
    ) {
        Ok(client) => client,
        Err(err) => {
            if let Some(log) = log {
                log.log(
                    FieldOp::Connect,
                    "PLC",
                    recipe_name,
                    &format!("FAIL: {err}"),
                    None,
                );
            }
            return LoadReport {
                result: LoadResult::ConnectFailed,
                strategy: LoadStrategy::Chunked,
                confirmed: Vec::new(),
                message: format!("подключение к ПЛК: {err}"),
            };
        }
    };
    if let Err(err) = client.register_session() {
        if let Some(log) = log {
            log.log(
                FieldOp::Connect,
                "PLC",
                recipe_name,
                &format!("RegisterSession FAIL: {err}"),
                None,
            );
        }
        return LoadReport {
            result: LoadResult::ConnectFailed,
            strategy: LoadStrategy::Chunked,
            confirmed: Vec::new(),
            message: format!("регистрация сессии: {err}"),
        };
    }
    if let Some(log) = log {
        log.log(
            FieldOp::Connect,
            "PLC",
            &format!("{}:{}", config.ip, config.port),
            "OK (загрузка рецепта)",
            None,
        );
    }

    // Гейт 3: движение станка (§11.1 п.3 — в VB нет, добавлен обязательно).
    let gate = match read_motion_gate(&mut client) {
        Ok(gate) => gate,
        Err(failure) => {
            return failure_report(LoadStrategy::Chunked, Vec::new(), failure, log);
        }
    };
    if !motion_gate_ok(gate.machine_status, gate.fault_code) {
        if let Some(log) = log {
            log.log(
                FieldOp::Reject,
                TAG_AXIS_STATUS,
                recipe_name,
                &format!(
                    "MOTION_GATE: (9,1)={} (9,2)={}",
                    gate.machine_status, gate.fault_code
                ),
                None,
            );
        }
        return LoadReport {
            result: LoadResult::MotionGate,
            strategy: LoadStrategy::Chunked,
            confirmed: Vec::new(),
            message: format!(
                "Отказ: станок не в состоянии покоя \
                 (AxisStatus(9,1)={}, AxisStatus(9,2)={})",
                gate.machine_status, gate.fault_code
            ),
        };
    }
    if let Some(log) = log {
        log.log(
            FieldOp::Read,
            TAG_AXIS_STATUS,
            &format!(
                "гейт движения: (9,1)={} (9,2)={}",
                gate.machine_status, gate.fault_code
            ),
            "OK",
            None,
        );
    }

    // Данные записи (порядок VB: BukumData → Settings → Selections).
    let bukum = bukum_payload(recipe);
    let settings = settings_payload(recipe);
    let mask = mode.mask(recipe);
    let mut confirmed: Vec<ConfirmedChunk> = Vec::new();
    let mut strategy = LoadStrategy::Chunked;

    // BukumData: стратегия A; отказ ПЛК на offset-запись → стратегия B.
    match write_array_chunked(&mut client, TAG_BUKUM_DATA, &bukum, &mut confirmed, log) {
        Ok(()) => {}
        Err(ChunkFailure::Rejected(detail)) => {
            if let Some(log) = log {
                log.log(
                    FieldOp::Info,
                    TAG_BUKUM_DATA,
                    recipe_name,
                    &format!("отказ offset-записи → стратегия B (поэлементно): {detail}"),
                    None,
                );
            }
            strategy = LoadStrategy::Elementwise;
            if let Err(failure) = write_array_elementwise(
                &mut client,
                TAG_BUKUM_DATA,
                BUKUM_ROWS,
                BUKUM_COLS,
                &bukum,
                log,
            ) {
                return failure_report(strategy, confirmed, failure, log);
            }
        }
        Err(failure) => return failure_report(strategy, confirmed, failure, log),
    }

    // Settings: та же логика (A → при отказе B).
    match write_array_chunked(&mut client, TAG_SETTINGS, &settings, &mut confirmed, log) {
        Ok(()) => {}
        Err(ChunkFailure::Rejected(detail)) => {
            if let Some(log) = log {
                log.log(
                    FieldOp::Info,
                    TAG_SETTINGS,
                    recipe_name,
                    &format!("отказ offset-записи → стратегия B (поэлементно): {detail}"),
                    None,
                );
            }
            strategy = LoadStrategy::Elementwise;
            if let Err(failure) = write_array_elementwise(
                &mut client,
                TAG_SETTINGS,
                SETTINGS_ROWS,
                SETTINGS_COLS,
                &settings,
                log,
            ) {
                return failure_report(strategy, confirmed, failure, log);
            }
        }
        Err(failure) => return failure_report(strategy, confirmed, failure, log),
    }

    // Selections: маска u32 LE одним запросом (шаг 25 плана, обе стратегии).
    if let Err(failure) = write_selections_mask(&mut client, mask, log) {
        return failure_report(strategy, confirmed, failure, log);
    }

    // Полная верификация + якоря (§11.3) — «можно нажимать Start» только
    // после успеха.
    if let Err(failure) = verify_loaded(&mut client, &bukum, &settings, mask, son, log) {
        return failure_report(strategy, confirmed, failure, log);
    }

    if let Some(log) = log {
        log.log(
            FieldOp::Info,
            "PLC",
            recipe_name,
            &format!(
                "загрузка завершена, чанков подтверждено: {} — OK (можно нажимать Start)",
                confirmed.len()
            ),
            None,
        );
    }
    LoadReport {
        result: LoadResult::Success,
        strategy,
        confirmed,
        message: format!("Загружено: «{recipe_name}» — можно нажимать Start"),
    }
}

// ---------------------------------------------------------------------------
// Юнит-тесты (чистые функции) + интеграция с MockPlc
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use cnc_model::machine::BOOL32_LEN;
    use cnc_plc::cip::decode_lreal_slice;
    use cnc_plc::mock_plc::{MockOptions, MockPlc};

    /// Рецепт-образец: строка 0 — Büküm (kalıp 2), строка 3 — SON; таблица
    /// kalıp как в fixture «daf x-g alt boru 24».
    fn sample_recipe() -> BinaryRecipe {
        let mut bukum_rows = [[0.0; BUKUM_COLS]; BUKUM_ROWS];
        bukum_rows[0] = [
            1.0, 2.0, 420.0, 0.0, 35.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        bukum_rows[1] = [
            2.0, 1.0, 105.0, 90.0, 12.5, 12.5, 600.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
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
        selections[2] = true;
        BinaryRecipe {
            bukum_rows,
            extra_rows: Vec::new(),
            settings,
            selections,
            truncated_tail: false,
        }
    }

    fn recipe_without_son() -> BinaryRecipe {
        let mut recipe = sample_recipe();
        recipe.bukum_rows[3][0] = 0.0; // SON убран
        recipe
    }

    // --- чистые функции -----------------------------------------------------

    #[test]
    fn chunk_plan_matches_flow_doc() {
        // §11.2: BukumData 8000 B = 16×488 + 1×192; Settings 3200 B = 6×488 + 1×272.
        let bukum = chunk_plan(BUKUM_BYTES);
        assert_eq!(bukum.len(), 17);
        assert_eq!(bukum[0], (0, 488));
        assert_eq!(bukum[1], (488, 488));
        assert_eq!(bukum[15], (7320, 488));
        assert_eq!(bukum.last().unwrap(), &(7808, 192));
        assert_eq!(bukum.iter().map(|(_, len)| len).sum::<usize>(), BUKUM_BYTES);

        let settings = chunk_plan(SETTINGS_BYTES);
        assert_eq!(settings.len(), 7);
        assert_eq!(settings.last().unwrap(), &(2928, 272));
        assert_eq!(
            settings.iter().map(|(_, len)| len).sum::<usize>(),
            SETTINGS_BYTES
        );

        // Точное число чанков и вырожденные случаи.
        assert_eq!(chunk_plan(488), vec![(0, 488)]);
        assert_eq!(chunk_plan(0), Vec::<(u32, usize)>::new());
        // Все чанки кратны 8 (LREAL).
        for (_, len) in chunk_plan(BUKUM_BYTES)
            .into_iter()
            .chain(chunk_plan(SETTINGS_BYTES))
        {
            assert_eq!(len % 8, 0, "чанк {len} не кратен 8");
        }
    }

    #[test]
    fn motion_gate_cases() {
        // Разрешено: (9,1) ∈ {0,1,2} и (9,2)=0.
        assert!(motion_gate_ok(0.0, 0.0));
        assert!(motion_gate_ok(1.0, 0.0));
        assert!(motion_gate_ok(2.0, 0.0));
        // Запрещено: движение/авария.
        assert!(!motion_gate_ok(3.0, 0.0), "статус 3 — не покой");
        assert!(!motion_gate_ok(0.0, 1.5), "авария ≠ 0");
        assert!(!motion_gate_ok(-1.0, 0.0));
        assert!(!motion_gate_ok(f64::NAN, 0.0), "NaN — отказ");
        assert!(!motion_gate_ok(0.0, f64::NAN));
    }

    #[test]
    fn son_row_check() {
        let recipe = sample_recipe();
        assert_eq!(son_row(&recipe.bukum_rows), Some(3), "SON — строка 3");
        assert_eq!(son_row(&recipe_without_son().bukum_rows), None, "SON нет");
        // SON с доп. битами (opcode & 16): 16|32 = 48 — тоже SON.
        let mut rows = recipe.bukum_rows;
        rows[5][0] = 48.0;
        assert_eq!(son_row(&rows), Some(3), "первая SON-строка");
    }

    #[test]
    fn selections_modes() {
        let recipe = sample_recipe();
        // Честно: биты из файла (selections[1], [2]).
        let honest = SelectionsMode::Honest.mask(&recipe);
        assert_eq!(honest, 0b110);
        assert!(mask_to_bits(honest)[1], "бит 1 установлен");
        assert!(mask_to_bits(honest)[2], "бит 2 установлен");
        assert!(!mask_to_bits(honest)[0], "бит 0 сброшен");
        // Legacy: все 32 бита True (старое поведение VB).
        assert_eq!(SelectionsMode::LegacyAllTrue.mask(&recipe), u32::MAX);
        assert_eq!(SelectionsMode::default(), SelectionsMode::Honest);
    }

    #[test]
    fn payloads_row_major_lreal_le() {
        let recipe = sample_recipe();
        let bukum = bukum_payload(&recipe);
        assert_eq!(bukum.len(), BUKUM_BYTES);
        // BukumData[0][0] = 1.0 (строка 0, col 0).
        assert_eq!(f64::from_le_bytes(bukum[0..8].try_into().unwrap()), 1.0);
        // BukumData[3][0] = 16.0 (SON-строка).
        let son_off = 3 * BUKUM_COLS * 8;
        assert_eq!(
            f64::from_le_bytes(bukum[son_off..son_off + 8].try_into().unwrap()),
            16.0
        );
        let settings = settings_payload(&recipe);
        assert_eq!(settings.len(), SETTINGS_BYTES);
        // Settings[9][2] = 270.0.
        let off = (9 * SETTINGS_COLS + 2) * 8;
        assert_eq!(
            f64::from_le_bytes(settings[off..off + 8].try_into().unwrap()),
            270.0
        );
    }

    #[test]
    fn confirmed_chunk_label() {
        let chunk = ConfirmedChunk {
            tag: TAG_BUKUM_DATA,
            offset: 488,
            len: 488,
        };
        assert_eq!(chunk.as_str(), "BukumData@488+488");
    }

    // --- интеграция с MockPlc (реальный станок не трогаем) ------------------

    fn mock_config(mock: &MockPlc) -> PlcConfig {
        PlcConfig {
            ip: "127.0.0.1".to_owned(),
            port: mock.addr().port(),
            connect_timeout: Duration::from_secs(2),
            io_timeout: Duration::from_secs(2),
            ..PlcConfig::default()
        }
    }

    fn accept_writes_mock(options: MockOptions) -> MockPlc {
        MockPlc::start_with_options(
            "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
            options,
        )
        .expect("mock start")
    }

    /// Оверрайд гейта движения: `AxisStatus(9,1)=2` («Otomatik Stop») и
    /// `(9,2)=0` (нет аварии) — гейт проходит детерминированно (базовые
    /// значения мока 12.375/12.5 гейт не проходят).
    fn gate_overrides() -> Vec<((String, usize, usize), f64)> {
        vec![
            (("AxisStatus".to_owned(), 9, 1), 2.0),
            (("AxisStatus".to_owned(), 9, 2), 0.0),
        ]
    }

    #[test]
    fn full_load_success_strategy_a() {
        // Полный цикл: BukumData (17 чанков) + Settings (7) + маска;
        // верификация с якорями — успех.
        let mock = accept_writes_mock(MockOptions {
            accept_writes: true,
            cell_overrides: gate_overrides(),
            ..MockOptions::default()
        });
        let recipe = sample_recipe();

        let report = execute_recipe_load(
            &mock_config(&mock),
            "test_recipe",
            &recipe,
            SelectionsMode::Honest,
            None,
        );

        assert_eq!(report.result, LoadResult::Success, "{}", report.message);
        assert_eq!(report.strategy, LoadStrategy::Chunked);
        // 17 чанков BukumData + 7 Settings = 24 подтверждённых чанка.
        assert_eq!(report.confirmed.len(), 24);
        assert_eq!(report.confirmed[0].tag, TAG_BUKUM_DATA);
        assert_eq!(report.confirmed[16].tag, TAG_BUKUM_DATA);
        assert_eq!(report.confirmed[16].offset, 7808);
        assert_eq!(report.confirmed[16].len, 192);
        assert_eq!(report.confirmed[17].tag, TAG_SETTINGS);
        assert!(report.message.contains("Start"), "{}", report.message);
    }

    #[test]
    fn full_load_legacy_selections_writes_all_true_mask() {
        // `--legacy-selections`: маска u32::MAX записана и прочитана.
        let mock = accept_writes_mock(MockOptions {
            accept_writes: true,
            cell_overrides: gate_overrides(),
            ..MockOptions::default()
        });
        let recipe = sample_recipe();

        let report = execute_recipe_load(
            &mock_config(&mock),
            "legacy_recipe",
            &recipe,
            SelectionsMode::LegacyAllTrue,
            None,
        );
        assert_eq!(report.result, LoadResult::Success, "{}", report.message);

        // Маска в ПЛК — все 32 бита True.
        let mut client = EipClient::with_timeouts(
            ("127.0.0.1", mock.addr().port()),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .expect("connect");
        client.register_session().expect("session");
        let reply = cnc_plc::cip::read_tag_scalar(&mut client, TAG_SELECTIONS).expect("read mask");
        let bits = cnc_plc::cip::decode_bool32_mask(&reply.data).expect("decode mask");
        assert!(bits.iter().all(|&bit| bit), "все биты True (legacy)");
    }

    #[test]
    fn connection_lost_mid_write_stops_with_confirmed_chunks() {
        // Обрыв посреди записи: fault_after_writes=2 — два чанка BukumData
        // принимаются, третий закрывает соединение. Стоп, журнал
        // подтверждённых чанков, без автопродолжения.
        let mock = accept_writes_mock(MockOptions {
            accept_writes: true,
            fault_after_writes: Some(2),
            cell_overrides: gate_overrides(),
            ..MockOptions::default()
        });
        let recipe = sample_recipe();

        let report = execute_recipe_load(
            &mock_config(&mock),
            "fault_recipe",
            &recipe,
            SelectionsMode::Honest,
            None,
        );

        assert_eq!(
            report.result,
            LoadResult::ConnectionLost,
            "{}",
            report.message
        );
        assert_eq!(report.confirmed.len(), 2, "подтверждены 2 чанка");
        assert_eq!(
            report.confirmed[0],
            ConfirmedChunk {
                tag: TAG_BUKUM_DATA,
                offset: 0,
                len: 488
            }
        );
        assert_eq!(
            report.confirmed[1],
            ConfirmedChunk {
                tag: TAG_BUKUM_DATA,
                offset: 488,
                len: 488
            }
        );
    }

    #[test]
    fn strategy_b_fallback_when_plc_rejects_offset_writes() {
        // ПЛК отвергает offset-запись (reject_chunked_writes) → автоматический
        // откат на стратегию B (поэлементно, формат PCAP) — успех.
        let mock = accept_writes_mock(MockOptions {
            accept_writes: true,
            reject_chunked_writes: true,
            cell_overrides: gate_overrides(),
            ..MockOptions::default()
        });
        let recipe = sample_recipe();

        let report = execute_recipe_load(
            &mock_config(&mock),
            "fallback_recipe",
            &recipe,
            SelectionsMode::Honest,
            None,
        );

        assert_eq!(report.result, LoadResult::Success, "{}", report.message);
        assert_eq!(report.strategy, LoadStrategy::Elementwise);
        // Стратегия B чанков не подтверждает — подтверждений нет.
        assert!(report.confirmed.is_empty());

        // Данные в ПЛК: BukumData[3][0] = 16.0 (SON-строка записана).
        let mut client = EipClient::with_timeouts(
            ("127.0.0.1", mock.addr().port()),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .expect("connect");
        client.register_session().expect("session");
        let reply = cnc_plc::cip::read_tag_element(&mut client, TAG_BUKUM_DATA, &[3, 0])
            .expect("read element");
        assert_eq!(
            decode_lreal_slice(&reply.data).expect("decode"),
            vec![16.0f64]
        );
    }

    #[test]
    fn plc_rejecting_all_writes_is_not_a_silent_success() {
        // accept_writes=false: и чанк, и поэлементная запись отвергнуты →
        // PlcRejected (не Success); гейт при этом проходит (оверрайд).
        let mock = accept_writes_mock(MockOptions {
            cell_overrides: gate_overrides(),
            ..MockOptions::default()
        });
        let recipe = sample_recipe();

        let report = execute_recipe_load(
            &mock_config(&mock),
            "reject_recipe",
            &recipe,
            SelectionsMode::Honest,
            None,
        );
        assert_eq!(report.result, LoadResult::PlcRejected, "{}", report.message);
        assert!(report.confirmed.is_empty());
    }

    #[test]
    fn no_son_row_rejected_before_any_write() {
        // Рецепт без SON — отказ до подключения (ничего не записано).
        let recipe = recipe_without_son();
        let config = PlcConfig::default();
        let report = execute_recipe_load(&config, "no_son", &recipe, SelectionsMode::Honest, None);
        assert_eq!(report.result, LoadResult::NoSonRow);
        assert!(report.confirmed.is_empty());
    }

    #[test]
    fn motion_gate_rejects_moving_machine() {
        // Станок «в движении» ((9,1)=5) — отказ по гейту, записи нет.
        let mock = accept_writes_mock(MockOptions {
            accept_writes: true,
            cell_overrides: vec![(("AxisStatus".to_owned(), 9, 1), 5.0)],
            ..MockOptions::default()
        });
        let recipe = sample_recipe();
        let report = execute_recipe_load(
            &mock_config(&mock),
            "moving",
            &recipe,
            SelectionsMode::Honest,
            None,
        );
        assert_eq!(report.result, LoadResult::MotionGate, "{}", report.message);
        assert!(report.confirmed.is_empty());
    }
}
