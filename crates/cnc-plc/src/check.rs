//! Логика CLI `cnc-plc-check` (TASK1, шаг 2.6), вынесенная в крейт для
//! интеграционных тестов против [`crate::mock_plc`].
//!
//! Строго READ-ONLY: только ListIdentity/RegisterSession/UnregisterSession и
//! сервисы чтения CIP (`0x4C` чанками, `0x4B` метаданные, точечные чтения).
//!
//! Шаги проверки:
//! 1. `ListIdentity` + `RegisterSession`;
//! 2. чтение `AxisStatus`/`ParSettings`/`Settings`/`BukumData` чанками по 492 B;
//!    если чанковое чтение вернуло статус-ошибку — один повтор после `0x4B`
//!    (явно логируется, понадобился ли `0x4B`);
//! 3. `Selections`/`ParSelections`/`ManualAxis` (4 B -> список включённых битов);
//! 4. `ManualSettings`: 1280 B (32×5), при ошибке 1584 B (33×6) + точечные
//!    границы `[31][4]`, `[31][5]`, `[32][0]`, `[32][5]`;
//! 5. граничные проверки `AxisStatus[10][0]`, `ParSettings[10][0]`,
//!    `Settings[20][0]`, `BukumData[50][0]` (ожидаем статус `0x05`);
//! 6. все 14 скаляров (WORD — hex, UDINT — hex + upper16);
//! 7. бенчмарк RTT: `AxisStatus` ×20, `ParSettings` ×10, `Settings` ×10,
//!    `BukumData` ×10 (min/avg/max мс);
//! 8. `UnregisterSession`. Лог дублируется в stdout и файл с `flush()`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::cip::{self, CipError, DEFAULT_CHUNK_SIZE};
use crate::eip::EipClient;
use crate::tags::{
    RttStats, AXIS_STATUS_BYTES, BUKUM_DATA_BYTES, MANUAL_SETTINGS_DEFAULT_BYTES,
    PAR_SETTINGS_BYTES, SETTINGS_BYTES, TAG_ADIM_BUKUM, TAG_AKTIF_ADIM, TAG_ARABA_INPUTS,
    TAG_ARABA_OUTPUTS, TAG_AXIS_STATUS, TAG_BUKUM_DATA, TAG_CARPA_DURUM, TAG_KAGA_S_S_INPUTS,
    TAG_KAGA_S_S_OUTPUTS, TAG_KAGA_Y_A_INPUTS, TAG_KAGA_Y_A_OUTPUTS, TAG_MANUAL_AXIS,
    TAG_MANUAL_SETTINGS, TAG_NX_INPUT_W0, TAG_NX_OUTPUT_W0, TAG_PAR_SELECTIONS, TAG_PAR_SETTINGS,
    TAG_ROTASYON_INPUTS, TAG_ROTASYON_OUTPUTS, TAG_SELECTIONS, TAG_SETTINGS, TAG_TOPLAM_BORU_BOYU,
};

/// Ошибки проверки.
#[derive(Debug, Error)]
pub enum CheckError {
    /// Ошибка EtherNet/IP.
    #[error("eip error: {0}")]
    Eip(#[from] crate::eip::EipError),

    /// Ошибка CIP.
    #[error("cip error: {0}")]
    Cip(#[from] CipError),

    /// Не удалось открыть файл лога.
    #[error("log file error: {0}")]
    Io(#[from] std::io::Error),
}

/// Параметры запуска проверки (CLI `cnc-plc-check`).
#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// IP-адрес ПЛК.
    pub ip: String,
    /// TCP-порт EtherNet/IP.
    pub port: u16,
    /// Файл лога (дополнительно к stdout); `None` — только stdout.
    pub log_path: Option<PathBuf>,
    /// `--probe-meta`: читать `0x4B` перед каждым чанковым чтением.
    pub probe_meta: bool,
    /// Таймаут TCP-подключения.
    pub connect_timeout: Duration,
    /// Таймаут чтения/записи сокета.
    pub io_timeout: Duration,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            ip: "192.168.250.1".to_owned(),
            port: 44818,
            log_path: None,
            probe_meta: false,
            connect_timeout: Duration::from_secs(3),
            io_timeout: Duration::from_secs(2),
        }
    }
}

/// Результат одной точечной проверки границ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryResult {
    /// Описание (например, `AxisStatus[10][0]`).
    pub desc: String,
    /// Ожидаемый статус CIP (`0x05` — за границей).
    pub expected_status: u8,
    /// Фактический статус (`None` — чтение прошло успешно, статус `0x00`).
    pub actual_status: Option<u8>,
}

impl BoundaryResult {
    /// Проверка прошла (фактический статус совпал с ожидаемым).
    #[must_use]
    pub fn ok(&self) -> bool {
        self.actual_status.unwrap_or(0x00) == self.expected_status
    }
}

/// Итоги проверки (для тестов и вывода).
#[derive(Debug, Default)]
pub struct CheckReport {
    /// Строки лога (дублируются в stdout/файл).
    pub lines: Vec<String>,
    /// Идентификация устройства (`ListIdentity`).
    pub identity: Option<String>,
    /// Теги, для которых чанковое чтение succeeded только после `0x4B`.
    pub needed_metadata: Vec<String>,
    /// Итоговые размеры `ManualSettings`, подтверждённые чтением.
    pub manual_settings_dims: Option<(usize, usize)>,
    /// Точечные проверки границ.
    pub boundaries: Vec<BoundaryResult>,
    /// Скаляры: (имя, форматированное значение).
    pub scalars: Vec<(String, String)>,
    /// `BOOL[32]`: (имя тега, включённые биты).
    pub selection_bits: Vec<(String, Vec<usize>)>,
    /// RTT-бенчмарк: (имя блока, статистика).
    pub rtt: Vec<(String, RttStats)>,
    /// Количество прочитанных чанков суммарно (диагностика).
    pub chunks_read: usize,
}

impl CheckReport {
    /// Все ли граничные проверки совпали с ожиданием.
    #[must_use]
    pub fn boundaries_ok(&self) -> bool {
        !self.boundaries.is_empty() && self.boundaries.iter().all(BoundaryResult::ok)
    }
}

/// Лог: stdout + опциональный файл (с `flush()` после каждой строки).
struct Logger {
    lines: Vec<String>,
    file: Option<File>,
}

impl Logger {
    fn new(log_path: Option<&PathBuf>) -> Result<Self, CheckError> {
        let file = match log_path {
            Some(path) => Some(OpenOptions::new().create(true).append(true).open(path)?),
            None => None,
        };
        Ok(Self {
            lines: Vec::new(),
            file,
        })
    }

    fn line(&mut self, msg: &str) {
        println!("{msg}");
        self.lines.push(msg.to_owned());
        if let Some(file) = &mut self.file {
            let _ = writeln!(file, "{msg}");
            let _ = file.flush();
        }
    }
}

/// Чтение массива чанками по 492 B; при статус-ошибке — один повтор после `0x4B`.
fn read_array(
    client: &mut EipClient,
    log: &mut Logger,
    report: &mut CheckReport,
    opts: &CheckOptions,
    name: &str,
    total_bytes: usize,
) -> Result<Vec<f64>, CheckError> {
    if opts.probe_meta {
        let meta = cip::read_tag_metadata(client, name)?;
        log.line(&format!("{name}: metadata NN = {:#06X}", meta.nn));
    }
    let bytes = match cip::read_bytes_chunked(client, name, total_bytes, DEFAULT_CHUNK_SIZE) {
        Ok(bytes) => bytes,
        Err(CipError::Status { general_status, .. }) => {
            // Чанковое чтение не прошло — пробуем один раз после 0x4B.
            log.line(&format!(
                "{name}: chunk read failed (status {general_status:#04X}); retry after 0x4B"
            ));
            let meta = cip::read_tag_metadata(client, name)?;
            log.line(&format!("{name}: metadata NN = {:#06X}", meta.nn));
            report.needed_metadata.push(name.to_owned());
            cip::read_bytes_chunked(client, name, total_bytes, DEFAULT_CHUNK_SIZE)?
        }
        Err(e) => return Err(e.into()),
    };
    report.chunks_read += bytes.len().div_ceil(DEFAULT_CHUNK_SIZE);
    let values = cip::decode_lreal_slice(&bytes)?;
    log.line(&format!(
        "{name}: {total_bytes} B, {} values, first = {:.6}",
        values.len(),
        values.first().copied().unwrap_or_default()
    ));
    Ok(values)
}

/// Чтение `BOOL[32]` и список включённых битов.
fn read_bool32(
    client: &mut EipClient,
    log: &mut Logger,
    report: &mut CheckReport,
    name: &str,
) -> Result<(), CheckError> {
    let reply = cip::read_tag_scalar(client, name)?;
    let bits = cip::decode_bool32_mask(&reply.data)?;
    let mask: u32 = (0..32)
        .filter(|&i| bits[i])
        .fold(0, |acc, i| acc | (1u32 << i));
    let enabled: Vec<usize> = (0..32).filter(|&i| bits[i]).collect();
    log.line(&format!("{name}: mask = {mask:#010X}, bits = {enabled:?}"));
    report.selection_bits.push((name.to_owned(), enabled));
    Ok(())
}

/// Точечное чтение элемента; возвращает статус CIP (`None` — успех).
fn probe_element(client: &mut EipClient, name: &str, indices: &[u16]) -> Option<u8> {
    match cip::read_tag_element(client, name, indices) {
        Ok(_) => None,
        Err(CipError::Status { general_status, .. }) => Some(general_status),
        Err(_) => Some(0xFF), // прочая ошибка — фиксируем как «не 0x05»
    }
}

/// Шаг 4: `ManualSettings` — размеры и точечные границы.
fn check_manual_settings(
    client: &mut EipClient,
    log: &mut Logger,
    report: &mut CheckReport,
) -> Result<(), CheckError> {
    // Вариант 1: 32×5 = 1280 B (дефолт).
    let mut dims = None;
    match cip::read_bytes_chunked(
        client,
        TAG_MANUAL_SETTINGS,
        MANUAL_SETTINGS_DEFAULT_BYTES,
        DEFAULT_CHUNK_SIZE,
    ) {
        Ok(bytes) => {
            let values = cip::decode_lreal_slice(&bytes)?;
            dims = Some((
                crate::tags::MANUAL_SETTINGS_DEFAULT_ROWS,
                crate::tags::MANUAL_SETTINGS_DEFAULT_COLS,
            ));
            report.chunks_read += MANUAL_SETTINGS_DEFAULT_BYTES.div_ceil(DEFAULT_CHUNK_SIZE);
            log.line(&format!(
                "ManualSettings: 32x5 (1280 B) OK, {} values, first = {:.6}",
                values.len(),
                values.first().copied().unwrap_or_default()
            ));
        }
        Err(CipError::Status { general_status, .. }) => {
            log.line(&format!(
                "ManualSettings: 32x5 failed (status {general_status:#04X}); trying 33x6 (1584 B)"
            ));
            let alt_bytes =
                crate::tags::MANUAL_SETTINGS_ALT_ROWS * crate::tags::MANUAL_SETTINGS_ALT_COLS * 8;
            match cip::read_bytes_chunked(
                client,
                TAG_MANUAL_SETTINGS,
                alt_bytes,
                DEFAULT_CHUNK_SIZE,
            ) {
                Ok(bytes) => {
                    let values = cip::decode_lreal_slice(&bytes)?;
                    dims = Some((
                        crate::tags::MANUAL_SETTINGS_ALT_ROWS,
                        crate::tags::MANUAL_SETTINGS_ALT_COLS,
                    ));
                    report.chunks_read += alt_bytes.div_ceil(DEFAULT_CHUNK_SIZE);
                    log.line(&format!(
                        "ManualSettings: 33x6 (1584 B) OK, {} values, first = {:.6}",
                        values.len(),
                        values.first().copied().unwrap_or_default()
                    ));
                }
                Err(e) => {
                    log.line(&format!("ManualSettings: 33x6 failed: {e}"));
                }
            }
        }
        Err(e) => {
            log.line(&format!("ManualSettings: 32x5 failed: {e}"));
        }
    }
    report.manual_settings_dims = dims;

    // Точечные границы: при известных размерах — строгое ожидание (0x00 внутри,
    // 0x05 снаружи); при неподтверждённых размерах — только informativa.
    for (i, j) in [(31u16, 4u16), (31, 5), (32, 0), (32, 5)] {
        let status = probe_element(client, TAG_MANUAL_SETTINGS, &[i, j]);
        let desc = format!("ManualSettings[{i}][{j}]");
        match dims {
            Some((rows, cols)) => {
                let expected = if usize::from(i) < rows && usize::from(j) < cols {
                    0x00
                } else {
                    0x05
                };
                log.line(&format!(
                    "{desc}: status = {:?} (expected {expected:#04X})",
                    status.map(|s| format!("{s:#04X}"))
                ));
                report.boundaries.push(BoundaryResult {
                    desc,
                    expected_status: expected,
                    actual_status: status,
                });
            }
            None => {
                log.line(&format!(
                    "{desc}: status = {:?} (dims unknown, informational)",
                    status.map(|s| format!("{s:#04X}"))
                ));
            }
        }
    }
    Ok(())
}

/// Шаг 5: граничные проверки 2D-массивов (ожидаем `0x05`).
fn check_boundaries(client: &mut EipClient, log: &mut Logger, report: &mut CheckReport) {
    for (name, i) in [
        (TAG_AXIS_STATUS, 10u16),
        (TAG_PAR_SETTINGS, 10),
        (TAG_SETTINGS, 20),
        (TAG_BUKUM_DATA, 50),
    ] {
        let status = probe_element(client, name, &[i, 0]);
        let desc = format!("{name}[{i}][0]");
        log.line(&format!(
            "{desc}: status = {:?} (expected 0x05)",
            status.map(|s| format!("{s:#04X}"))
        ));
        report.boundaries.push(BoundaryResult {
            desc,
            expected_status: 0x05,
            actual_status: status,
        });
    }
}

/// Шаг 6: 14 скаляров (WORD — hex; UDINT — hex + upper16).
fn check_scalars(client: &mut EipClient, log: &mut Logger, report: &mut CheckReport) {
    // (имя, тип)
    let plan: &[(&str, &str)] = &[
        (TAG_AKTIF_ADIM, "INT"),
        (TAG_ADIM_BUKUM, "BOOL"),
        (TAG_TOPLAM_BORU_BOYU, "LREAL"),
        (TAG_CARPA_DURUM, "LREAL"),
        (TAG_NX_INPUT_W0, "WORD"),
        (TAG_NX_OUTPUT_W0, "WORD"),
        (TAG_ARABA_INPUTS, "UDINT"),
        (TAG_ROTASYON_INPUTS, "UDINT"),
        (TAG_KAGA_S_S_INPUTS, "UDINT"),
        (TAG_KAGA_Y_A_INPUTS, "UDINT"),
        (TAG_ARABA_OUTPUTS, "UDINT"),
        (TAG_ROTASYON_OUTPUTS, "UDINT"),
        (TAG_KAGA_S_S_OUTPUTS, "UDINT"),
        (TAG_KAGA_Y_A_OUTPUTS, "UDINT"),
    ];
    for (name, kind) in plan {
        let reply = match cip::read_tag_scalar(client, name) {
            Ok(r) => r,
            Err(e) => {
                log.line(&format!("{name}: FAILED {e}"));
                continue;
            }
        };
        let value = match *kind {
            "INT" => cip::decode_int_slice(&reply.data)
                .map(|v| format!("{}", v.first().copied().unwrap_or_default()))
                .unwrap_or_default(),
            "BOOL" => cip::decode_scalar_bool(&reply.data)
                .map(|v| format!("{v}"))
                .unwrap_or_default(),
            "LREAL" => cip::decode_lreal_slice(&reply.data)
                .map(|v| format!("{:.6}", v.first().copied().unwrap_or_default()))
                .unwrap_or_default(),
            "WORD" => cip::decode_word_slice(&reply.data)
                .map(|v| format!("{:#06X}", v.first().copied().unwrap_or_default()))
                .unwrap_or_default(),
            "UDINT" => cip::decode_udint_slice(&reply.data)
                .map(|v| {
                    let x = v.first().copied().unwrap_or_default();
                    format!("{x:#010X} (upper16 = {:04X})", x >> 16)
                })
                .unwrap_or_default(),
            _ => String::new(),
        };
        log.line(&format!("{name} ({kind}): {value}"));
        report.scalars.push((name.to_string(), value));
    }
}

/// Шаг 7: бенчмарк RTT чтения блока чанками.
fn benchmark(
    client: &mut EipClient,
    log: &mut Logger,
    report: &mut CheckReport,
    name: &str,
    total_bytes: usize,
    iterations: usize,
) {
    let mut stats = RttStats::default();
    for _ in 0..iterations {
        let start = Instant::now();
        let result = cip::read_bytes_chunked(client, name, total_bytes, DEFAULT_CHUNK_SIZE)
            .and_then(|bytes| cip::decode_lreal_slice(&bytes).map(|_| ()));
        stats.observe(start.elapsed());
        if let Err(e) = result {
            log.line(&format!("benchmark {name}: {e}"));
            return;
        }
    }
    log.line(&format!(
        "RTT {name} x{iterations}: min = {:.3} ms, avg = {:.3} ms, max = {:.3} ms",
        stats.min_ms(),
        stats.avg_ms(),
        stats.max_ms()
    ));
    report.rtt.push((name.to_owned(), stats));
}

/// Полная READ-ONLY проверка ПЛК (шаги 1–8).
pub fn run_check(opts: &CheckOptions) -> Result<CheckReport, CheckError> {
    let mut log = Logger::new(opts.log_path.as_ref())?;
    let mut report = CheckReport::default();

    log.line(&format!(
        "cnc-plc-check: {}:{} (connect {:?}, io {:?}, probe_meta = {})",
        opts.ip, opts.port, opts.connect_timeout, opts.io_timeout, opts.probe_meta
    ));

    // 1. Подключение + регистрация сессии.
    let mut client = EipClient::with_timeouts(
        (opts.ip.as_str(), opts.port),
        opts.connect_timeout,
        opts.io_timeout,
    )?;
    let identity = client.list_identity()?;
    log.line(&format!("ListIdentity: {}", identity.display()));
    report.identity = Some(identity.display());
    let session = client.register_session()?;
    log.line(&format!("RegisterSession: session = {session:#010X}"));

    // 2. Четыре массива чанками.
    for (name, total) in [
        (TAG_AXIS_STATUS, AXIS_STATUS_BYTES),
        (TAG_PAR_SETTINGS, PAR_SETTINGS_BYTES),
        (TAG_SETTINGS, SETTINGS_BYTES),
        (TAG_BUKUM_DATA, BUKUM_DATA_BYTES),
    ] {
        if let Err(e) = read_array(&mut client, &mut log, &mut report, opts, name, total) {
            log.line(&format!("{name}: FAILED {e}"));
        }
    }

    // 3. BOOL[32]-теги.
    for name in [TAG_SELECTIONS, TAG_PAR_SELECTIONS, TAG_MANUAL_AXIS] {
        if let Err(e) = read_bool32(&mut client, &mut log, &mut report, name) {
            log.line(&format!("{name}: FAILED {e}"));
        }
    }

    // 4. ManualSettings: размеры + границы.
    if let Err(e) = check_manual_settings(&mut client, &mut log, &mut report) {
        log.line(&format!("ManualSettings: FAILED {e}"));
    }

    // 5. Границы 2D-массивов.
    check_boundaries(&mut client, &mut log, &mut report);

    // 6. Скаляры.
    check_scalars(&mut client, &mut log, &mut report);

    // 7. Бенчмарк RTT.
    benchmark(
        &mut client,
        &mut log,
        &mut report,
        TAG_AXIS_STATUS,
        AXIS_STATUS_BYTES,
        20,
    );
    benchmark(
        &mut client,
        &mut log,
        &mut report,
        TAG_PAR_SETTINGS,
        PAR_SETTINGS_BYTES,
        10,
    );
    benchmark(
        &mut client,
        &mut log,
        &mut report,
        TAG_SETTINGS,
        SETTINGS_BYTES,
        10,
    );
    benchmark(
        &mut client,
        &mut log,
        &mut report,
        TAG_BUKUM_DATA,
        BUKUM_DATA_BYTES,
        10,
    );

    // 8. Закрытие сессии.
    client.unregister_session()?;
    log.line("UnregisterSession: sent");

    report.lines = log.lines;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_options_default() {
        let opts = CheckOptions::default();
        assert_eq!(opts.ip, "192.168.250.1");
        assert_eq!(opts.port, 44818);
        assert!(!opts.probe_meta);
        assert!(opts.log_path.is_none());
    }

    #[test]
    fn boundary_result_ok() {
        let b = BoundaryResult {
            desc: "AxisStatus[10][0]".to_owned(),
            expected_status: 0x05,
            actual_status: Some(0x05),
        };
        assert!(b.ok());
        let b2 = BoundaryResult {
            desc: "ok-read".to_owned(),
            expected_status: 0x00,
            actual_status: None,
        };
        assert!(b2.ok());
        let b3 = BoundaryResult {
            desc: "mismatch".to_owned(),
            expected_status: 0x05,
            actual_status: Some(0x00),
        };
        assert!(!b3.ok());
    }

    #[test]
    fn report_empty_boundaries_not_ok() {
        let report = CheckReport::default();
        assert!(!report.boundaries_ok());
    }
}
