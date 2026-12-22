//! Write-path (TASK15): предохранители записи кнопок экрана Otomatik,
//! подтверждение, read-back и откат + полевой журнал.
//!
//! Слои (как и в остальном HMI — чистая логика отдельно от IO):
//! - **чистые предохранители**: [`write_allowed`] (запись только при
//!   `PlcStatus::Connected`), [`button_write_for`] (кнопка → цель записи по
//!   VB-семантике `FormOtomatik.vb`), [`ConfirmationState`] (модальное
//!   подтверждение — аналог VB FormOnay), [`capture_snapshot`]/
//!   [`restore_snapshot`] (откат UI-состояния при ошибке записи),
//!   [`format_line`] (формат строки полевого журнала);
//! - **IO-исполнитель**: [`execute_button_write`] — отдельное CIP-соединение
//!   (`0x4D` + read-back через `0x4C`) к тому же адресу, что и поллер;
//!   поллер (`PlcPoller`) остаётся строго READ-ONLY (правило 8 `AGENTS.md`);
//! - **состояние UI**: [`WriteUi`] — Bevy-ресурс (подтверждение + журнал +
//!   состояние связи + откат).
//!
//! Полевой журнал ([`FieldLog`]) — единственный канал обратной связи с
//! полевым тестировщиком (станок в другой стране): логируются ВСЕ операции —
//! подключения/разрывы/смена состояния связи, запросы подтверждения, записи,
//! read-back, отказы и откаты; ротация по размеру файла.
//!
//! Ошибки ([`WriteError`]) — без `thiserror` (зависимости крейта не
//! меняются — решение зафиксировано в Log протокола TASK15): ручной
//! `Display`/`std::error::Error`.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::prelude::Resource;
use cnc_model::otomatik::{ButtonStates, OtomatikModel};
use cnc_plc::cip::{
    WriteValue, decode_bool32_mask, decode_lreal_slice, decode_scalar_bool, read_tag_element,
    read_tag_scalar, write_tag,
};
use cnc_plc::eip::EipClient;
use cnc_plc::poller::PlcConfig;
use cnc_plc::tags::{PlcStatus, TAG_ADIM_BUKUM, TAG_AXIS_STATUS, TAG_SELECTIONS, TAG_START_EN_PSW};

use crate::otomatik_screen::BottomButtonKind;

// ---------------------------------------------------------------------------
// Цель записи кнопки (VB-семантика FormOtomatik.vb)
// ---------------------------------------------------------------------------

/// Цель записи ПЛК для кнопки нижней панели экрана Otomatik.
///
/// Соответствие VB (omron_test/agents/TASK4/VB_PROTOCOL_MAP.md):
/// - «Otomatik» → `Adim_Bukum = False` (FormOtomatik.vb:404);
/// - «Adım» → `Adim_Bukum = True` (FormOtomatik.vb:409);
/// - «NC»/«Malafa»/«Mengene» → `Selections[0..2]` toggle (:417/:431/:443);
/// - «Reset» → `AxisStatus[9][4] = 0` (:450-453).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonWrite {
    /// Скаляр `Adim_Bukum` (BOOL): Otomatik = false, Adım = true.
    AdimBukum(bool),
    /// Бит `Selections[i]` (BOOL[32]): переключение NC/Malafa/Mengene.
    Selection(u8, bool),
    /// Ячейка `AxisStatus[9][4]` (LREAL) = 0 — сброс счётчика.
    ResetCounter,
}

/// Индекс строки/столбца ячейки сброса счётчика (`AxisStatus[9][4]`).
pub const RESET_ROW: u16 = 9;
/// Индекс столбца ячейки сброса счётчика.
pub const RESET_COL: u16 = 4;
/// Индексы `Selections` для кнопок NC/Malafa/Mengene (порядок VB).
pub const SELECTION_INDEX_NC: u8 = 0;
pub const SELECTION_INDEX_MALAFA: u8 = 1;
pub const SELECTION_INDEX_MENGENE: u8 = 2;

impl ButtonWrite {
    /// Имя тега ПЛК (для журнала и read-back).
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            Self::AdimBukum(_) => TAG_ADIM_BUKUM,
            Self::Selection(_, _) => TAG_SELECTIONS,
            Self::ResetCounter => TAG_AXIS_STATUS,
        }
    }

    /// Индексы пути CIP (пусто — скаляр).
    #[must_use]
    pub fn indices(&self) -> Vec<u16> {
        match self {
            Self::AdimBukum(_) => vec![],
            Self::Selection(bit, _) => vec![u16::from(*bit)],
            Self::ResetCounter => vec![RESET_ROW, RESET_COL],
        }
    }

    /// Значение для CIP-записи (`0x4D`).
    #[must_use]
    pub fn value(&self) -> WriteValue {
        match self {
            Self::AdimBukum(v) => WriteValue::Bool(*v),
            Self::Selection(_, v) => WriteValue::Bool(*v),
            Self::ResetCounter => WriteValue::Lreal(0.0),
        }
    }

    /// Человекочитаемое описание цели (для модального подтверждения и
    /// журнала): `Adim_Bukum=1`, `Selections[0]=1`, `AxisStatus[9][4]=0`.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::AdimBukum(v) => format!("{TAG_ADIM_BUKUM}={}", u8::from(*v)),
            Self::Selection(bit, v) => format!("{TAG_SELECTIONS}[{bit}]={}", u8::from(*v)),
            Self::ResetCounter => format!("{TAG_AXIS_STATUS}[{RESET_ROW}][{RESET_COL}]=0"),
        }
    }
}

/// Кнопка → цель записи по VB-семантике (read-back-состояние кнопок —
/// для toggle-выборок новое значение = инверсия текущего).
#[must_use]
pub fn button_write_for(kind: BottomButtonKind, buttons: &ButtonStates) -> ButtonWrite {
    match kind {
        BottomButtonKind::Otomatik => ButtonWrite::AdimBukum(false),
        BottomButtonKind::Adim => ButtonWrite::AdimBukum(true),
        BottomButtonKind::Nc => ButtonWrite::Selection(SELECTION_INDEX_NC, !buttons.nc),
        BottomButtonKind::Malafa => ButtonWrite::Selection(SELECTION_INDEX_MALAFA, !buttons.malafa),
        BottomButtonKind::Mengene => {
            ButtonWrite::Selection(SELECTION_INDEX_MENGENE, !buttons.mengene)
        }
        BottomButtonKind::Reset => ButtonWrite::ResetCounter,
    }
}

// ---------------------------------------------------------------------------
// Чистые предохранители
// ---------------------------------------------------------------------------

/// Разрешена ли запись: ТОЛЬКО при `PlcStatus::Connected` (предохранитель
/// TASK15; `Connecting`/`Error`/`Disconnected` — отказ).
#[must_use]
pub fn write_allowed(status: &PlcStatus) -> bool {
    matches!(status, PlcStatus::Connected { .. })
}

/// Гейт write-path (TASK16, безопасность по умолчанию): запись разрешена
/// ТОЛЬКО при двух условиях — связь `Connected` И write-path явно включён
/// (`--field-write`; дефолт запуска — read-only). Возвращает `None`, если
/// запись разрешена; иначе — причину отказа для полевого журнала/статуса UI:
/// - `"NOT_CONNECTED"` — ПЛК не в состоянии `Connected` (предохранитель TASK15);
/// - `"WRITE_DISABLED"` — связь есть, но `--field-write` не задан (TASK16).
#[must_use]
pub fn write_gate(write_enabled: bool, connected: bool) -> Option<&'static str> {
    if !connected {
        Some("NOT_CONNECTED")
    } else if !write_enabled {
        Some("WRITE_DISABLED")
    } else {
        None
    }
}

/// Короткий текст состояния связи (для журнала и сравнения «смена состояния»).
#[must_use]
pub fn status_key(status: &PlcStatus) -> String {
    match status {
        PlcStatus::Disconnected => "Disconnected".to_owned(),
        PlcStatus::Connecting => "Connecting".to_owned(),
        PlcStatus::Connected { .. } => "Connected".to_owned(),
        PlcStatus::Error(text) => format!("Error: {text}"),
    }
}

// ---------------------------------------------------------------------------
// Модальное подтверждение (аналог VB FormOnay)
// ---------------------------------------------------------------------------

/// Состояние подтверждения записи: запрос → показ модала → подтверждение/
/// отмена. Чистое состояние (без egui) — юнит-тестируемо.
#[derive(Debug, Default, Clone)]
pub struct ConfirmationState {
    pending: Option<ButtonWrite>,
}

impl ConfirmationState {
    /// Пустое состояние (ничего не подтверждается).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Запросить подтверждение записи (кнопка нажата, связь есть).
    pub fn request(&mut self, write: ButtonWrite) {
        self.pending = Some(write);
    }

    /// Подтверждение получено («Записать»): забирает цель, закрывает модал.
    pub fn confirm(&mut self) -> Option<ButtonWrite> {
        self.pending.take()
    }

    /// Отмена («Отмена» / закрытие модала): цель отброшена, записи не будет.
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// Текущая ожидающая подтверждения запись (если есть).
    #[must_use]
    pub fn pending(&self) -> Option<ButtonWrite> {
        self.pending
    }
}

// ---------------------------------------------------------------------------
// Read-back: сверка «записали = прочитали»
// ---------------------------------------------------------------------------

/// Допуск сверки LREAL (счётчик Reset: записано 0.0, прочитано ≈ 0).
pub const READBACK_LREAL_EPS: f64 = 1e-6;

/// Сверка read-back булева скаляра (`Adim_Bukum`).
#[must_use]
pub fn readback_bool_matches(expected: bool, got: bool) -> bool {
    expected == got
}

/// Сверка read-back бита маски `Selections[i]`.
#[must_use]
pub fn readback_selection_matches(mask: &[bool; 32], bit: u8, expected: bool) -> bool {
    mask.get(usize::from(bit)).copied() == Some(expected)
}

/// Сверка read-back ячейки сброса счётчика (`AxisStatus[9][4] ≈ 0`).
#[must_use]
pub fn readback_reset_matches(got: f64) -> bool {
    got.abs() <= READBACK_LREAL_EPS
}

// ---------------------------------------------------------------------------
// Откат UI-состояния при ошибке записи
// ---------------------------------------------------------------------------

/// Снимок кнопок модели для отката (TASK15: при ошибке записи/расхождении
/// read-back UI-состояние восстанавливается к значению ДО попытки).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteSnapshot {
    /// `Adim_Bukum` (кнопки Otomatik/Adim).
    pub adim_bukum: Option<bool>,
    /// Биты `Selections[0..2]` (кнопки NC/Malafa/Mengene).
    pub selections: [Option<bool>; 3],
}

/// Снимок состояния кнопок перед попыткой записи.
#[must_use]
pub fn capture_snapshot(buttons: &ButtonStates) -> WriteSnapshot {
    WriteSnapshot {
        adim_bukum: Some(buttons.adim),
        selections: [
            Some(buttons.nc),
            Some(buttons.malafa),
            Some(buttons.mengene),
        ],
    }
}

/// Откат: восстановить кнопки модели из снимка (частично — только поля,
/// которые снимает [`capture_snapshot`]).
pub fn restore_snapshot(model: &mut OtomatikModel, snap: &WriteSnapshot) {
    if let Some(adim) = snap.adim_bukum {
        model.buttons.adim = adim;
        model.buttons.otomatik = !adim;
    }
    let targets = [
        &mut model.buttons.nc,
        &mut model.buttons.malafa,
        &mut model.buttons.mengene,
    ];
    for (slot, target) in snap.selections.iter().zip(targets) {
        if let Some(value) = slot {
            *target = *value;
        }
    }
}

/// Подтвердил ли ПЛК снимок (кнопки модели совпали со снимком ДО попытки) —
/// после этого откат больше не нужен (состояние ПЛК не изменилось).
#[must_use]
pub fn snapshot_confirmed(model: &OtomatikModel, snap: &WriteSnapshot) -> bool {
    snap.adim_bukum.is_none_or(|v| model.buttons.adim == v)
        && snap
            .selections
            .iter()
            .zip([
                model.buttons.nc,
                model.buttons.malafa,
                model.buttons.mengene,
            ])
            .all(|(want, got)| want.is_none_or(|v| v == got))
}

// ---------------------------------------------------------------------------
// Ошибки write-path
// ---------------------------------------------------------------------------

/// Ошибка записи (ручной `Display`/`Error` — без `thiserror`, чтобы не
/// менять зависимости крейта; решение в Log TASK15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// Не удалось подключиться/зарегистрировать сессию (TCP/EIP).
    Connect(String),
    /// ПЛК отверг запись/чтение (статус CIP) или ответ не разобран.
    Plc(String),
    /// Read-back не совпал с записанным значением.
    ReadbackMismatch {
        /// Ожидаемое значение (цель записи).
        expected: String,
        /// Прочитанное значение.
        got: String,
    },
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(text) => write!(f, "подключение к ПЛК: {text}"),
            Self::Plc(text) => write!(f, "ПЛК: {text}"),
            Self::ReadbackMismatch { expected, got } => {
                write!(f, "read-back: ожидалось {expected}, прочитано {got}")
            }
        }
    }
}

impl std::error::Error for WriteError {}

// ---------------------------------------------------------------------------
// IO-исполнитель: запись 0x4D + read-back (отдельное соединение)
// ---------------------------------------------------------------------------

/// Выполняет запись кнопки + read-back по отдельному CIP-соединению
/// (поллер трогать нельзя — он READ-ONLY; соединение к тому же адресу).
///
/// Возвращает [`WriteError`] при любом отказе; в `Ok` — полная RTT операции
/// (для полевого журнала).
pub fn execute_button_write(
    config: &PlcConfig,
    write: &ButtonWrite,
) -> Result<Duration, WriteError> {
    let started = Instant::now();
    let mut client = EipClient::with_timeouts(
        (config.ip.as_str(), config.port),
        config.connect_timeout,
        config.io_timeout,
    )
    .map_err(|e| WriteError::Connect(e.to_string()))?;
    client
        .register_session()
        .map_err(|e| WriteError::Connect(e.to_string()))?;

    // Review P1: сессия снимается с ПЛК при ЛЮБОМ исходе (иначе NX102
    // держит handle до своего таймаута; повторные записи — утечка сессий).
    let result = run_button_write(&mut client, write, started);
    let _ = client.unregister_session();
    result
}

/// Тело записи: `0x4D` + read-back по типу цели. Вынесено из
/// [`execute_button_write`], чтобы сессия снималась на всех путях выхода.
fn run_button_write(
    client: &mut EipClient,
    write: &ButtonWrite,
    started: Instant,
) -> Result<Duration, WriteError> {
    let indices = write.indices();
    write_tag(client, write.tag(), &indices, write.value())
        .map_err(|e| WriteError::Plc(e.to_string()))?;

    // Read-back и сверка (по типу цели).
    match *write {
        ButtonWrite::AdimBukum(expected) => {
            let reply = read_tag_scalar(client, TAG_ADIM_BUKUM)
                .map_err(|e| WriteError::Plc(e.to_string()))?;
            let got =
                decode_scalar_bool(&reply.data).map_err(|e| WriteError::Plc(e.to_string()))?;
            if !readback_bool_matches(expected, got) {
                return Err(WriteError::ReadbackMismatch {
                    expected: u8::from(expected).to_string(),
                    got: u8::from(got).to_string(),
                });
            }
        }
        ButtonWrite::Selection(bit, expected) => {
            let reply = read_tag_scalar(client, TAG_SELECTIONS)
                .map_err(|e| WriteError::Plc(e.to_string()))?;
            let mask =
                decode_bool32_mask(&reply.data).map_err(|e| WriteError::Plc(e.to_string()))?;
            if !readback_selection_matches(&mask, bit, expected) {
                return Err(WriteError::ReadbackMismatch {
                    expected: format!("{TAG_SELECTIONS}[{bit}]={}", u8::from(expected)),
                    got: format!(
                        "{TAG_SELECTIONS}[{bit}]={}",
                        u8::from(mask[usize::from(bit)])
                    ),
                });
            }
        }
        ButtonWrite::ResetCounter => {
            let reply = read_tag_element(client, TAG_AXIS_STATUS, &[RESET_ROW, RESET_COL])
                .map_err(|e| WriteError::Plc(e.to_string()))?;
            let values =
                decode_lreal_slice(&reply.data).map_err(|e| WriteError::Plc(e.to_string()))?;
            let got = values.first().copied().unwrap_or_default();
            if !readback_reset_matches(got) {
                return Err(WriteError::ReadbackMismatch {
                    expected: "AxisStatus[9][4]=0".to_owned(),
                    got: format!("{TAG_AXIS_STATUS}[{RESET_ROW}][{RESET_COL}]={got}"),
                });
            }
        }
    }
    Ok(started.elapsed())
}

/// Записывает `StartEN_psw=1` при старте (полевой режим `--field-write`).
///
/// Тег разрешения пуска ([`cnc_plc::tags::TAG_START_EN_PSW`], BOOL): аналог
/// старого VB HMI (`FormMain.vb:36` — `WriteVariable("StartEN_psw", 1)` при
/// загрузке формы). Без него лестница ПЛК не разрешает физический Start
/// станка. Это системный флаг, а не действие оператора — пишется БЕЗ
/// модального подтверждения, но ВСЕГДА логируется в полевой журнал
/// (`WRITE | StartEN_psw | 1 | OK | rtt=...`). IO — отдельное CIP-соединение
/// (поллер остаётся READ-ONLY), как у [`execute_button_write`].
///
/// Возвращает RTT записи; [`WriteError::ReadbackMismatch`] — если read-back
/// не подтвердил `1`. Ошибки соединения — [`WriteError::Connect`].
pub fn write_start_en_psw(
    config: &PlcConfig,
    log: Option<&FieldLog>,
) -> Result<Duration, WriteError> {
    let started = Instant::now();
    let mut client = EipClient::with_timeouts(
        (config.ip.as_str(), config.port),
        config.connect_timeout,
        config.io_timeout,
    )
    .map_err(|e| WriteError::Connect(e.to_string()))?;
    client
        .register_session()
        .map_err(|e| WriteError::Connect(e.to_string()))?;

    // Review P1: сессия снимается с ПЛК при ЛЮБОМ исходе.
    let result = run_start_en_psw(&mut client, log, started);
    let _ = client.unregister_session();
    result
}

/// Тело записи `StartEN_psw` (write + read-back + журнал).
fn run_start_en_psw(
    client: &mut EipClient,
    log: Option<&FieldLog>,
    started: Instant,
) -> Result<Duration, WriteError> {
    write_tag(client, TAG_START_EN_PSW, &[], WriteValue::Bool(true))
        .map_err(|e| WriteError::Plc(e.to_string()))?;

    // Read-back: флаг должен читаться как 1.
    let reply =
        read_tag_scalar(client, TAG_START_EN_PSW).map_err(|e| WriteError::Plc(e.to_string()))?;
    let got = decode_scalar_bool(&reply.data).map_err(|e| WriteError::Plc(e.to_string()))?;
    let rtt = started.elapsed();
    if let Some(log) = log {
        log.log(
            FieldOp::Write,
            TAG_START_EN_PSW,
            "1",
            if got { "OK" } else { "READBACK_MISMATCH" },
            Some(rtt),
        );
    }
    if !got {
        return Err(WriteError::ReadbackMismatch {
            expected: "1".to_owned(),
            got: u8::from(got).to_string(),
        });
    }
    Ok(rtt)
}

// ---------------------------------------------------------------------------
// Полевой журнал (единственный канал обратной связи с полевым тестом)
// ---------------------------------------------------------------------------

/// Вид операции полевого журнала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldOp {
    /// Запись в ПЛК (`0x4D`).
    Write,
    /// Чтение из ПЛК (read-back).
    Read,
    /// Установка соединения.
    Connect,
    /// Разрыв/потеря соединения.
    Disconnect,
    /// Смена состояния связи.
    Status,
    /// Отказ предохранителя (запись при не-Connected).
    Reject,
    /// Отмена подтверждения.
    Cancel,
    /// Откат UI-состояния после ошибки.
    Rollback,
    /// Прочая запись (INFO).
    Info,
}

impl FieldOp {
    /// Метка операции в строке журнала.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Write => "WRITE",
            Self::Read => "READ",
            Self::Connect => "CONNECT",
            Self::Disconnect => "DISCONNECT",
            Self::Status => "STATUS",
            Self::Reject => "REJECT",
            Self::Cancel => "CANCEL",
            Self::Rollback => "ROLLBACK",
            Self::Info => "INFO",
        }
    }
}

/// Максимальный размер журнала до ротации (1 MiB).
pub const FIELD_LOG_MAX_BYTES: u64 = 1 << 20;
/// Число резервных копий при ротации (`field_log.txt.1` … `.3`).
pub const FIELD_LOG_BACKUPS: u32 = 3;

/// Полевой журнал: строки `timestamp | OP | tag | value | result [| rtt]`,
/// ротация по размеру. Писатель открывает файл на каждую запись (журнал
/// может использоваться и из разных мест процесса; ошибки IO не роняют HMI —
/// полевой журнал не критичнее кадра UI).
#[derive(Debug, Clone)]
pub struct FieldLog {
    path: PathBuf,
    max_bytes: u64,
}

impl FieldLog {
    /// Журнал в `path` с дефолтным лимитом [`FIELD_LOG_MAX_BYTES`].
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_bytes: FIELD_LOG_MAX_BYTES,
        }
    }

    /// Дефолтный путь: `field_log.txt` рядом с исполняемым файлом.
    #[must_use]
    pub fn default_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
            .map(|dir| dir.join("field_log.txt"))
            .unwrap_or_else(|| PathBuf::from("field_log.txt"))
    }

    /// Путь активного файла журнала.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Записать строку журнала (с ротацией при превышении лимита).
    pub fn log(&self, op: FieldOp, tag: &str, value: &str, result: &str, rtt: Option<Duration>) {
        self.rotate_if_needed();
        let line = Self::format_line(op, tag, value, result, rtt, SystemTime::now());
        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            Ok(mut file) => {
                // Ошибки записи журнала не фатальны (HMI продолжает работать).
                let _ = writeln!(file, "{line}");
            }
            Err(err) => eprintln!(
                "[FieldLog] не удалось открыть {}: {err}",
                self.path.display()
            ),
        }
    }

    /// Формат строки журнала (чистая функция — юнит-тестируема):
    /// `2026-12-22T14:03:05.123 | WRITE | Adim_Bukum | 1 | OK | rtt=2.4ms`
    /// (без RTT — хвост `| rtt=-` не добавляется).
    #[must_use]
    pub fn format_line(
        op: FieldOp,
        tag: &str,
        value: &str,
        result: &str,
        rtt: Option<Duration>,
        now: SystemTime,
    ) -> String {
        let timestamp = format_timestamp(now);
        let mut line = format!("{timestamp} | {} | {tag} | {value} | {result}", op.as_str());
        if let Some(rtt) = rtt {
            line.push_str(&format!(" | rtt={:.1}ms", rtt.as_secs_f64() * 1000.0));
        }
        line
    }

    /// Ротация: если файл >= лимита — сдвиг `.N` → `.N+1` (старший удаляется),
    /// активный файл → `.1`.
    fn rotate_if_needed(&self) {
        let Ok(meta) = fs::metadata(&self.path) else {
            return; // файла нет — ротировать нечего
        };
        if meta.len() < self.max_bytes {
            return;
        }
        // Старшая копия удаляется, остальные сдвигаются на 1.
        for n in (1..FIELD_LOG_BACKUPS).rev() {
            let from = Self::backup_path(&self.path, n);
            let to = Self::backup_path(&self.path, n + 1);
            if from.exists() {
                let _ = fs::rename(&from, &to);
            }
        }
        let _ = fs::rename(&self.path, Self::backup_path(&self.path, 1));
    }

    /// Путь резервной копии: `field_log.txt` → `field_log.txt.1`.
    fn backup_path(path: &Path, n: u32) -> PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(".{n}"));
        PathBuf::from(name)
    }
}

/// UTC-метка журнала `YYYY-MM-DDTHH:MM:SS.mmm` (без внешних зависимостей —
/// стек не меняем; алгоритм civil-from-days Хиннанта).
#[must_use]
pub fn format_timestamp(now: SystemTime) -> String {
    let Ok(elapsed) = now.duration_since(UNIX_EPOCH) else {
        // Дата до epoch (невозможно в поле) — нулевая метка.
        return "1970-01-01T00:00:00.000".to_owned();
    };
    let secs = elapsed.as_secs();
    let millis = elapsed.subsec_millis();
    let days = (secs / 86_400) as i64;
    let secs_of_day = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let (hh, mm, ss) = (
        secs_of_day / 3600,
        (secs_of_day / 60) % 60,
        secs_of_day % 60,
    );
    format!("{year:04}-{month:02}-{day:02}T{hh:02}:{mm:02}:{ss:02}.{millis:03}")
}

/// Civil-from-days (Howard Hinnant): дни с 1970-01-01 → (год, месяц, день).
fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + i64::from(m <= 2), m, d)
}

// ---------------------------------------------------------------------------
// Состояние write-path в UI (Bevy-ресурс)
// ---------------------------------------------------------------------------

/// Состояние write-path экрана Otomatik (Bevy-ресурс; `Send + Sync`).
#[derive(Resource)]
pub struct WriteUi {
    /// Ожидающее подтверждения запись (модал).
    pub confirmation: ConfirmationState,
    /// Конфигурация подключения (тот же адрес, что у поллера; write-path —
    /// отдельное соединение).
    pub config: PlcConfig,
    /// Полевой журнал (если включён `--field-log`).
    pub log: Option<FieldLog>,
    /// Write-path включён (`--field-write`, TASK16). Дефолт `false` —
    /// приложение работает read-only: записи в ПЛК невозможны, гейт
    /// [`write_gate`] отказывает с `"WRITE_DISABLED"`.
    pub write_enabled: bool,
    /// Последнее зарегистрированное состояние связи (для журнала смен).
    pub last_status_key: Option<String>,
    /// Откат UI-состояния после неудачной записи (до подтверждения ПЛК).
    pub rollback: Option<WriteSnapshot>,
    /// Запись в фоновом потоке (review P1): UI не блокируется на TCP-
    /// таймаутах; результат опрашивается [`WriteUi::poll_write`] каждый кадр.
    inflight: Option<InflightWrite>,
    /// Видимый баннер ошибки записи/read-back (review P1): текст + момент
    /// появления; показывается [`WriteUi::error_banner_text`] до [`ERROR_BANNER_TTL`].
    error_banner: Option<(String, Instant)>,
}

/// TTL видимого баннера ошибки записи (review P1).
pub const ERROR_BANNER_TTL: Duration = Duration::from_secs(8);

/// Исход записи в фоновом потоке (review P1): поток шлёт его в UI по каналу.
#[derive(Debug)]
pub struct WriteOutcome {
    /// Тег цели записи (для журнала).
    pub tag: String,
    /// Человекочитаемое описание цели (для журнала/баннера).
    pub describe: String,
    /// Результат записи + read-back.
    pub result: Result<Duration, WriteError>,
    /// Снимок состояния кнопок ДО записи (для отката при ошибке).
    pub rollback: Option<WriteSnapshot>,
}

/// Запись, выполняемая фоновым потоком. `rx` под `Mutex` — Bevy-ресурс
/// требует `Sync`, а `mpsc::Receiver` таковым не является.
struct InflightWrite {
    write: ButtonWrite,
    rx: std::sync::Mutex<std::sync::mpsc::Receiver<Result<Duration, WriteError>>>,
    rollback: Option<WriteSnapshot>,
}

impl WriteUi {
    /// Новый ресурс в режиме READ-ONLY (журнал — `None`, если `--field-log`
    /// не задан; записи запрещены — `write_enabled = false`, TASK16).
    #[must_use]
    pub fn new(config: PlcConfig, log: Option<FieldLog>) -> Self {
        Self {
            confirmation: ConfirmationState::new(),
            config,
            log,
            write_enabled: false,
            last_status_key: None,
            rollback: None,
            inflight: None,
            error_banner: None,
        }
    }

    /// Новый ресурс с явным состоянием write-path (TASK16: `write_enabled`
    /// — из флага `--field-write`; дефолт — read-only).
    #[must_use]
    pub fn with_write_enabled(
        config: PlcConfig,
        log: Option<FieldLog>,
        write_enabled: bool,
    ) -> Self {
        Self {
            write_enabled,
            ..Self::new(config, log)
        }
    }

    /// Зарегистрировать смену состояния связи (журнал CONNECT/DISCONNECT/
    /// STATUS); вызывается каждый кадр из отрисовки экрана.
    pub fn track_status(&mut self, status: &PlcStatus) {
        let key = status_key(status);
        if self.last_status_key.as_deref() == Some(key.as_str()) {
            return;
        }
        let old = self.last_status_key.take();
        self.last_status_key = Some(key.clone());
        let Some(log) = &self.log else {
            return;
        };
        let (op, result) = match status {
            PlcStatus::Connected { .. } => (FieldOp::Connect, "OK"),
            PlcStatus::Disconnected => (FieldOp::Disconnect, "-"),
            _ => (FieldOp::Status, "-"),
        };
        let value = match &old {
            Some(prev) => format!("{prev} -> {key}"),
            None => key.clone(),
        };
        log.log(op, "PLC", &value, result, None);
        println!("[WriteUi] связь: {value}");
    }

    /// Отправить запись в фоновый поток (review P1: UI не блокируется на
    /// TCP-таймаутах). `rollback` — снимок состояния кнопок ДО записи (для
    /// отката при ошибке). Если запись уже выполняется — игнорируется
    /// (вызывающий код обязан проверить [`WriteUi::inflight`] и отказать).
    pub fn submit_write(&mut self, write: ButtonWrite, rollback: Option<WriteSnapshot>) {
        if self.inflight.is_some() {
            return;
        }
        let config = self.config.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("plc-write".to_owned())
            .spawn(move || {
                let _ = tx.send(execute_button_write(&config, &write));
            });
        match spawned {
            Ok(_) => {
                self.inflight = Some(InflightWrite {
                    write,
                    rx: std::sync::Mutex::new(rx),
                    rollback,
                });
                println!(
                    "[WriteUi] Запись «{}» — отправлена в фоновый поток",
                    write.describe()
                );
            }
            Err(e) => {
                // Поток не запустился — ошибка сразу в видимый баннер.
                let text = format!("Не удалось начать запись: {e}");
                println!("[WriteUi] {text}");
                self.error_banner = Some((text, Instant::now()));
            }
        }
    }

    /// Идёт ли запись (индикатор «Запись…» и предохранитель от повторной).
    #[must_use]
    pub fn inflight(&self) -> bool {
        self.inflight.is_some()
    }

    /// Опрос результата фоновой записи (вызывать каждый кадр). `None` —
    /// результата ещё нет. При ошибке поднимается видимый баннер
    /// ([`WriteUi::error_banner_text`]); при успехе баннер сбрасывается.
    pub fn poll_write(&mut self) -> Option<WriteOutcome> {
        let result = {
            let inflight = self.inflight.as_ref()?;
            // Poison-стойкость: держим лок только на try_recv.
            let rx = inflight.rx.lock().unwrap_or_else(|e| e.into_inner());
            match rx.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    // Поток умер без результата (panic) — считаем ошибкой.
                    Err(WriteError::Connect("поток записи завершился".to_owned()))
                }
            }
        };
        let inflight = self.inflight.take()?;
        match &result {
            Ok(rtt) => {
                self.error_banner = None;
                println!(
                    "[WriteUi] Запись «{}» завершена ({:.1} ms)",
                    inflight.write.describe(),
                    rtt.as_secs_f64() * 1000.0
                );
            }
            Err(e) => {
                let text = format!("Ошибка записи {}: {e}", inflight.write.describe());
                println!("[WriteUi] {text}");
                self.error_banner = Some((text, Instant::now()));
            }
        }
        Some(WriteOutcome {
            tag: inflight.write.tag().to_owned(),
            describe: inflight.write.describe(),
            result,
            rollback: inflight.rollback,
        })
    }

    /// Текст видимого баннера ошибки (пока не истёк [`ERROR_BANNER_TTL`]).
    #[must_use]
    pub fn error_banner_text(&self) -> Option<&str> {
        let (text, since) = self.error_banner.as_ref()?;
        if since.elapsed() > ERROR_BANNER_TTL {
            None
        } else {
            Some(text.as_str())
        }
    }
}

// ---------------------------------------------------------------------------
// Юнит-тесты (чистые предохранители, confirmation, откат, журнал)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_gate_read_only_default_and_field_write() {
        // TASK16: дефолт — read-only: write_enabled = false, запись
        // невозможна даже при Established связи.
        let wui = WriteUi::new(cnc_plc::poller::PlcConfig::default(), None);
        assert!(!wui.write_enabled, "дефолт запуска — read-only");
        // Гейт: без --field-write состояние Connected НЕ открывает запись.
        assert_eq!(write_gate(wui.write_enabled, true), Some("WRITE_DISABLED"));
        // Нет связи — отказ раньше (предохранитель TASK15 приоритетнее).
        assert_eq!(write_gate(false, false), Some("NOT_CONNECTED"));
        assert_eq!(write_gate(true, false), Some("NOT_CONNECTED"));
        // --field-write + Connected — запись разрешена (дальше по-прежнему
        // модальное подтверждение, TASK15).
        assert_eq!(write_gate(true, true), None);
        // Конструктор с явным флагом.
        let wui = WriteUi::with_write_enabled(cnc_plc::poller::PlcConfig::default(), None, true);
        assert!(wui.write_enabled);
        assert_eq!(write_gate(wui.write_enabled, true), None);
    }

    #[test]
    fn write_allowed_only_when_connected() {
        // предохранитель: Disconnected/Connecting/Error — отказ.
        assert!(!write_allowed(&PlcStatus::Disconnected));
        assert!(!write_allowed(&PlcStatus::Connecting));
        assert!(!write_allowed(&PlcStatus::Error("boom".to_owned())));
        // Connected (с данными идентификации) — разрешено.
        let status = PlcStatus::Connected {
            identity: cnc_plc::eip::IdentityInfo {
                vendor_id: 0x0019,
                device_type: 0,
                product_code: 0,
                revision_major: 2,
                revision_minor: 9,
                serial_number: 0,
                product_name: "NX102-1200".to_owned(),
            },
            session: 1,
        };
        assert!(write_allowed(&status));
    }

    #[test]
    fn button_write_mapping_vb_semantics() {
        let buttons = ButtonStates {
            otomatik: false,
            adim: true,
            nc: false,
            malafa: true,
            mengene: false,
        };
        // Otomatik/Adim — Adim_Bukum false/true (FormOtomatik.vb:404/409).
        assert_eq!(
            button_write_for(BottomButtonKind::Otomatik, &buttons),
            ButtonWrite::AdimBukum(false)
        );
        assert_eq!(
            button_write_for(BottomButtonKind::Adim, &buttons),
            ButtonWrite::AdimBukum(true)
        );
        // NC/Malafa/Mengene — toggle Selections[0..2] (инверсия read-back).
        assert_eq!(
            button_write_for(BottomButtonKind::Nc, &buttons),
            ButtonWrite::Selection(0, true)
        );
        assert_eq!(
            button_write_for(BottomButtonKind::Malafa, &buttons),
            ButtonWrite::Selection(1, false)
        );
        assert_eq!(
            button_write_for(BottomButtonKind::Mengene, &buttons),
            ButtonWrite::Selection(2, true)
        );
        // Reset — AxisStatus[9][4] = 0.
        assert_eq!(
            button_write_for(BottomButtonKind::Reset, &buttons),
            ButtonWrite::ResetCounter
        );
        // Тега/индексы/значения целей.
        let reset = ButtonWrite::ResetCounter;
        assert_eq!(reset.tag(), TAG_AXIS_STATUS);
        assert_eq!(reset.indices(), vec![9, 4]);
        assert_eq!(reset.value(), WriteValue::Lreal(0.0));
        let sel = ButtonWrite::Selection(1, true);
        assert_eq!(sel.tag(), TAG_SELECTIONS);
        assert_eq!(sel.indices(), vec![1]);
        assert_eq!(sel.value(), WriteValue::Bool(true));
        assert_eq!(ButtonWrite::AdimBukum(true).describe(), "Adim_Bukum=1");
        assert_eq!(ButtonWrite::AdimBukum(false).describe(), "Adim_Bukum=0");
        assert_eq!(
            ButtonWrite::Selection(2, false).describe(),
            "Selections[2]=0"
        );
        assert_eq!(ButtonWrite::ResetCounter.describe(), "AxisStatus[9][4]=0");
    }

    #[test]
    fn confirmation_request_confirm_cancel() {
        let mut state = ConfirmationState::new();
        // Без запроса — подтверждать нечего (отмена ничего не делает).
        assert_eq!(state.pending(), None);
        state.cancel();
        assert_eq!(state.confirm(), None);

        // Запрос → pending виден в модале.
        let write = ButtonWrite::AdimBukum(true);
        state.request(write);
        assert_eq!(state.pending(), Some(write));
        // Отмена — записи не будет.
        state.cancel();
        assert_eq!(state.pending(), None);
        assert_eq!(state.confirm(), None);

        // Запрос → подтверждение забирает цель и закрывает модал.
        state.request(write);
        assert_eq!(state.confirm(), Some(write));
        assert_eq!(state.pending(), None);
    }

    #[test]
    fn readback_comparisons() {
        assert!(readback_bool_matches(true, true));
        assert!(!readback_bool_matches(true, false));
        let mut mask = [false; 32];
        mask[0] = true;
        mask[5] = true;
        assert!(readback_selection_matches(&mask, 0, true));
        assert!(!readback_selection_matches(&mask, 0, false));
        assert!(readback_selection_matches(&mask, 5, true));
        assert!(readback_selection_matches(&mask, 1, false));
        assert!(!readback_selection_matches(&mask, 1, true));
        // Reset: записано 0.0 — допуск 1e-6.
        assert!(readback_reset_matches(0.0));
        assert!(readback_reset_matches(1e-9));
        assert!(!readback_reset_matches(1e-3));
        assert!(!readback_reset_matches(-1.0));
    }

    #[test]
    fn snapshot_capture_restore_rollback() {
        let buttons = ButtonStates {
            otomatik: false,
            adim: true,
            nc: false,
            malafa: true,
            mengene: false,
        };
        let snap = capture_snapshot(&buttons);
        // До записи — снимок подтверждается текущим состоянием.
        let model = OtomatikModel::from_plc(
            None,
            Some(true),
            None,
            None,
            Some(&{
                let mut sel = [false; 32];
                sel[1] = true;
                sel
            }),
            None,
        );
        assert!(snapshot_confirmed(&model, &snap));

        // «Запись» изменила состояние (эмуляция успешной/неудачной записи).
        let mut changed = model.clone();
        changed.buttons.adim = false;
        changed.buttons.otomatik = true;
        changed.buttons.malafa = false;
        assert!(!snapshot_confirmed(&changed, &snap));

        // Откат восстанавливает состояние ДО попытки.
        restore_snapshot(&mut changed, &snap);
        assert_eq!(changed.buttons, buttons);
        assert!(snapshot_confirmed(&changed, &snap));
    }

    #[test]
    fn field_log_line_format() {
        // Фиксированная метка времени (не wall-clock).
        let now = SystemTime::UNIX_EPOCH
            + Duration::from_secs(1_766_498_585)
            + Duration::from_millis(123);
        let line = FieldLog::format_line(
            FieldOp::Write,
            "Adim_Bukum",
            "1",
            "OK",
            Some(Duration::from_millis(2)),
            now,
        );
        // Формат: timestamp | OP | tag | value | result | rtt (6 полей).
        assert!(line.starts_with("20"), "timestamp: {line}");
        assert!(line.contains("T") && line.contains(".123"), "{line}");
        assert!(line.ends_with("| rtt=2.0ms"), "{line}");
        let parts: Vec<&str> = line.split(" | ").collect();
        assert_eq!(parts.len(), 6);
        assert_eq!(parts[1], "WRITE");
        assert_eq!(parts[2], "Adim_Bukum");
        assert_eq!(parts[3], "1");
        assert_eq!(parts[4], "OK");

        // Без RTT — 5 полей, хвоста rtt нет.
        let line = FieldLog::format_line(FieldOp::Connect, "PLC", "Connected", "OK", None, now);
        let parts: Vec<&str> = line.split(" | ").collect();
        assert_eq!(parts.len(), 5);
        assert!(!line.contains("rtt"));

        // Все операции имеют метки.
        assert_eq!(FieldOp::Write.as_str(), "WRITE");
        assert_eq!(FieldOp::Read.as_str(), "READ");
        assert_eq!(FieldOp::Reject.as_str(), "REJECT");
        assert_eq!(FieldOp::Rollback.as_str(), "ROLLBACK");
    }

    #[test]
    fn timestamp_civil_from_days_known_dates() {
        // Epoch и известная дата (2026-12-22T00:00:00Z = 20809 дней).
        assert_eq!(format_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000");
        let j2000 = UNIX_EPOCH + Duration::from_secs(946_684_800); // 2000-01-01T00:00:00Z
        assert_eq!(format_timestamp(j2000), "2000-01-01T00:00:00.000");
        let dec22_2026 = UNIX_EPOCH + Duration::from_secs(20_809 * 86_400);
        assert_eq!(format_timestamp(dec22_2026), "2026-12-22T00:00:00.000");
        // Контрпример: следующий день — 2026-12-23.
        let dec23 = dec22_2026 + Duration::from_secs(86_400);
        assert_eq!(format_timestamp(dec23), "2026-12-23T00:00:00.000");
        // Високосный год: 2027-01-01 = 20809 + 10 дней (дек 22 -> дек 31 = 9
        // дней, +1 = 2027-01-01).
        let jan1_2027 = dec22_2026 + Duration::from_secs(10 * 86_400);
        assert_eq!(format_timestamp(jan1_2027), "2027-01-01T00:00:00.000");
    }

    #[test]
    fn field_log_rotation_by_size() {
        let dir =
            std::env::temp_dir().join(format!("cnc_hmi_fieldlog_test_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("field_log.txt");
        // Лимит 200 байт — ротация после пары строк.
        let log = FieldLog {
            path: path.clone(),
            max_bytes: 200,
        };
        for n in 0..40 {
            log.log(FieldOp::Info, "test", &format!("value-{n}"), "OK", None);
        }
        // Активный файл существует и мал; резервные копии созданы.
        assert!(path.exists());
        let backup1 = dir.join("field_log.txt.1");
        assert!(backup1.exists(), "ротация должна создать .1");
        let meta = fs::metadata(&path).expect("meta");
        assert!(
            meta.len() < 200 + 200,
            "активный файл не раздут: {}",
            meta.len()
        );
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// Интеграционный тест (TASK18): запись `StartEN_psw=1` в живой MockPlc
    /// (in-process TCP loopback) через тот же write-path, что и в поле
    /// (отдельное CIP-соединение), + read-back + строка полевого журнала.
    #[test]
    fn start_en_psw_write_and_readback_on_mock() {
        use cnc_plc::mock_plc::{MockOptions, MockPlc};
        let mut mock = MockPlc::start_with_options(
            "127.0.0.1:0",
            MockOptions {
                accept_writes: true,
                ..MockOptions::default()
            },
        )
        .expect("запуск MockPlc");
        let config = PlcConfig {
            ip: "127.0.0.1".to_owned(),
            port: mock.addr().port(),
            connect_timeout: Duration::from_secs(2),
            io_timeout: Duration::from_secs(2),
            ..PlcConfig::default()
        };

        // Полевой журнал во временный файл: проверим запись строки.
        let dir = std::env::temp_dir().join(format!("cnc_hmi_starten_test_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let log = FieldLog::new(dir.join("field_log.txt"));

        // Основная операция: запись + встроенный read-back (внутри функции).
        let rtt = write_start_en_psw(&config, Some(&log)).expect("запись StartEN_psw=1");
        assert!(rtt.as_secs() < 10, "запись должна быть быстрой: {rtt:?}");

        // В журнале — строка WRITE | StartEN_psw | 1 | OK.
        let journal = fs::read_to_string(log.path()).expect("чтение журнала");
        assert!(
            journal.contains("WRITE | StartEN_psw | 1 | OK"),
            "в журнале нет строки записи: {journal}"
        );

        // Независимая проверка: свежее соединение читает тег — должен быть 1.
        let mut client = EipClient::with_timeouts(
            (config.ip.as_str(), config.port),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .expect("второе соединение");
        client.register_session().expect("сессия");
        let reply = read_tag_scalar(&mut client, TAG_START_EN_PSW).expect("чтение тега");
        assert!(
            decode_scalar_bool(&reply.data).expect("декод BOOL"),
            "после записи тег должен читаться как 1"
        );

        mock.shutdown();
        fs::remove_dir_all(&dir).ok();
    }

    /// Опрос [`WriteUi::poll_write`] до результата (или паника по таймауту).
    fn poll_until_done(
        wui: &mut WriteUi,
        timeout: Duration,
    ) -> (String, Result<Duration, WriteError>) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(outcome) = wui.poll_write() {
                return (outcome.tag, outcome.result);
            }
            assert!(
                Instant::now() < deadline,
                "фоновая запись не завершилась вовремя"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Интеграционный тест (review P1): фоновый write-path —
    /// `submit_write` отдаёт запись потоку (UI не блокируется на TCP-
    /// таймаутах), `poll_write` забирает результат; при успехе баннера
    /// нет, при ошибке — видимый баннер. Против многопоточного MockPlc
    /// (`accept_writes`) на loopback.
    #[test]
    fn background_write_submit_poll_success_and_error_banner() {
        use cnc_plc::mock_plc::{MockOptions, MockPlc};
        let mut mock = MockPlc::start_with_options(
            "127.0.0.1:0",
            MockOptions {
                accept_writes: true,
                ..MockOptions::default()
            },
        )
        .expect("запуск MockPlc");
        let config = PlcConfig {
            ip: "127.0.0.1".to_owned(),
            port: mock.addr().port(),
            connect_timeout: Duration::from_secs(2),
            io_timeout: Duration::from_secs(2),
            ..PlcConfig::default()
        };
        let mut wui = WriteUi::with_write_enabled(config, None, true);

        // Успех: Adim_Bukum = 1 (кнопка «Adım»).
        wui.submit_write(ButtonWrite::AdimBukum(true), None);
        assert!(wui.inflight());
        // Повторная отправка во время inflight игнорируется (предохранитель).
        wui.submit_write(ButtonWrite::AdimBukum(false), None);

        let (tag, result) = poll_until_done(&mut wui, Duration::from_secs(10));
        assert!(!wui.inflight());
        assert_eq!(tag, TAG_ADIM_BUKUM);
        assert!(result.is_ok(), "результат записи: {result:?}");
        // При успехе баннер ошибки отсутствует.
        assert!(wui.error_banner_text().is_none());
        // Mock учёл ровно одну услугу записи (read-back — чтение, не запись).
        assert_eq!(mock.write_requests(), 1);

        // Ошибка: запись в мёртвый порт — ошибка соединения + видимый
        // баннер (review P1: ошибки не только println!/журнал).
        let dead = PlcConfig {
            ip: "127.0.0.1".to_owned(),
            port: 1, // зарезервированный порт — слушателя нет
            connect_timeout: Duration::from_millis(500),
            io_timeout: Duration::from_millis(500),
            ..PlcConfig::default()
        };
        let mut wui2 = WriteUi::with_write_enabled(dead, None, true);
        wui2.submit_write(ButtonWrite::ResetCounter, None);
        let (_, result) = poll_until_done(&mut wui2, Duration::from_secs(10));
        assert!(
            matches!(result, Err(WriteError::Connect(_))),
            "ожидалась ошибка соединения: {result:?}"
        );
        let banner = wui2.error_banner_text().expect("баннер ошибки");
        assert!(banner.contains("Ошибка записи"), "{banner}");

        mock.shutdown();
    }
}
