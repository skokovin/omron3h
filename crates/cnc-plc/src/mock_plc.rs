//! Локальный имитатор Omron NX102-1200 (rev 2.9) на `std::net::TcpListener`.
//!
//! Назначение: интеграционные тесты `cnc-plc` без реального ПЛК и отладочный
//! бинарник `mock-plc` (CLI `--bind`, дефолт `127.0.0.1:14481`).
//!
//! Поддерживаются **чтение**-сервисы; запись `0x4D` — только при опции
//! [`MockOptions::accept_writes`] (TASK15; по умолчанию mock строго
//! READ-ONLY, правило 8 `AGENTS.md`):
//! - `0x0063` ListIdentity (50 B ответ, `"NX102-1200"` rev 2.9);
//! - `0x0065` RegisterSession (новый дескриптор сессии);
//! - `0x0066` UnregisterSession (соединение закрывается БЕЗ ответа);
//! - `0x006F` SendRRData с CIP-запросами:
//!   - `0x4B` — метаданные (`NN` из `PCAP_SUMMARY.md`); неизвестный тег
//!     (например, `yil`) -> `CB 00 05 00` (4 B, без данных);
//!   - `0x4C + 0x80 0x03` — чанковое чтение массивов точно по `offset`/`chunk`
//!     (включая разрез `LREAL` на границе 492 B); опционально
//!     `require_metadata`: чанк без предыдущего `0x4B` для этого тега в
//!     текущем соединении -> статус `0x05`;
//!   - `0x4C + 0x28/0x29` — точечные `[i][j]`; выход за границы -> `0x05`;
//!   - `0x4C` без индексов: `0x11` на 2D-массивах; `BOOL[32]` -> 4 B `u32`
//!     (`Selections = 0x008002AE`); скаляры — значения из живого `probe_log`;
//!   - `0x52` -> `0x08` (Service not supported, NX102 rev 2.9);
//!   - `0x4D`/`0x53` -> `0x08` (Service not supported), ПОКА не включена
//!     опция [`MockOptions::accept_writes`] (дефолт `false` — поведение
//!     TASK13 сохранено: mock записи не принимает).
//!
//! Приём записей (TASK15/TASK17, только против mock — реального станка нет):
//! - `accept_writes = true` — mock принимает записи `0x4D`:
//!   - поэлементную (формат PCAP: `4D <path_words> <path> <type u16 LE>
//!     <01 00> <value>`, типы BOOL/INT/LREAL; ответ `CD 00 00 00`) и хранит
//!     записанные значения (скаляры `Adim_Bukum`/`AktifAdim`, ячейки
//!     2D-массивов `AxisStatus[9][4]`, биты `Selections[0..2]`), эхоируя их
//!     при subsequent reads;
//!   - чанковую (TASK17, стратегия A: `4D <path с 80 03> <CB 00> <count>
//!     <срез LREAL>`; см. [`handle_chunk_write`]) — байтовый оверлей массива
//!     `raw_arrays`, видимый при subsequent поэлементном/чанковом чтении;
//!   - целую маску `BOOL[32]` (4-байтовый payload типа BOOL для тега
//!     `Selections` — заменяет маску целиком, TASK17);
//!
//!   `0x53` (чанковая запись fragmented) не принимается никогда — формат не
//!   подтверждён;
//! - `fault_after_writes = Some(n)` (TASK17) — симуляция обрыва связи: после
//!   n запросов сервисов записи соединение закрывается без ответа;
//! - `reject_chunked_writes = true` (TASK17) — чанковые записи `0x4D + 80 03`
//!   отвергаются `0x08` даже при `accept_writes`; поэлементные (стратегия B)
//!   принимаются — обкатка fallback-пути загрузчика рецепта;
//! - `cell_overrides` (TASK17) — оверрайд LREAL-ячеек `(тег, row, col)` при
//!   чтении (поверх базовых/динамических значений и оверлея записей): стенд
//!   для гейтов (состояние станка) без засорения write-path;
//! - счётчик `write_requests()` (TASK13) учитывает ВСЕ полученные сервисы
//!   записи `0x4D`/`0x53` (и принятые, и отвергнутые) — read-only проверка
//!   поллера остаётся валидной.
//!
//! Данные массивов детерминированы: `values[i] = i * 0.125 + 1.0`
//! (`BukumData[0][0]` по формуле и так равен `1.0`), плюс overrides значений
//! из живого `probe_log` для `[0][0]` массивов и скаляров.
//!
//! Динамический сценарий (`MockOptions.dynamic`, TASK11): значения меняются
//! от номера обработанного запроса по детерминированному расписанию (БЕЗ
//! wall-clock — два прогона с одинаковой последовательностью запросов дают
//! одинаковые ответы):
//! - `AktifAdim` — шаг `0..12`, каждый N-й запрос (N — опция, деф. 5);
//! - `AxisStatus[a][0..2]` — плавные колебания (синус от номера запроса,
//!   амплитуда/период — опции); строка 9: `(9,4)` — счётчик шагов, `(9,5)` —
//!   «время цикла», `(9,1)` — статус;
//! - `Selections` — биты 0..2 (`Selections[0..2]`) переключаются каждые M
//!   запросов (M — опция);
//! - `Adim_Bukum` — чередование по шагам `AktifAdim`;
//! - `BukumData` — НЕ меняется (программа статична, как на станке).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::cip::{WriteValue, WRITE_ELEMENT_COUNT};
use crate::tags::{
    AXIS_STATUS_COLS, AXIS_STATUS_ROWS, BUKUM_DATA_COLS, BUKUM_DATA_ROWS,
    MANUAL_SETTINGS_DEFAULT_COLS, MANUAL_SETTINGS_DEFAULT_ROWS, PAR_SETTINGS_COLS,
    PAR_SETTINGS_ROWS, SETTINGS_COLS, SETTINGS_ROWS, TAG_ADIM_BUKUM, TAG_AKTIF_ADIM,
    TAG_ARABA_INPUTS, TAG_ARABA_OUTPUTS, TAG_AXIS_STATUS, TAG_BUKUM_DATA, TAG_CARPA_DURUM,
    TAG_KAGA_S_S_INPUTS, TAG_KAGA_S_S_OUTPUTS, TAG_KAGA_Y_A_INPUTS, TAG_KAGA_Y_A_OUTPUTS,
    TAG_MANUAL_AXIS, TAG_MANUAL_SETTINGS, TAG_NX_INPUT_W0, TAG_NX_OUTPUT_W0, TAG_PAR_SELECTIONS,
    TAG_PAR_SETTINGS, TAG_ROTASYON_INPUTS, TAG_ROTASYON_OUTPUTS, TAG_SELECTIONS, TAG_SETTINGS,
    TAG_START_EN_PSW, TAG_TOPLAM_BORU_BOYU,
};

// --- Коды сервисов/статусов (только чтение; записи нет) ---

const CMD_LIST_IDENTITY: u16 = 0x0063;
const CMD_REGISTER_SESSION: u16 = 0x0065;
const CMD_UNREGISTER_SESSION: u16 = 0x0066;
const CMD_SEND_RR_DATA: u16 = 0x006F;

const ITEM_UNCONNECTED_DATA: u16 = 0x00B2;

const SVC_READ_TAG: u8 = 0x4C;
const SVC_READ_TAG_METADATA: u8 = 0x4B;
const SVC_READ_FRAGMENTED: u8 = 0x52; // мёртвый сервис -> 0x08
const SVC_WRITE_TAG: u8 = 0x4D; // запись не поддерживается -> 0x08
const SVC_WRITE_TAG_FRAGMENTED: u8 = 0x53; // запись не поддерживается -> 0x08

const ST_OK: u8 = 0x00;
const ST_PATH_DESTINATION_UNKNOWN: u8 = 0x05;
const ST_INVALID_2D_NO_INDICES: u8 = 0x11;
const ST_SERVICE_NOT_SUPPORTED: u8 = 0x08;

/// Тип данных `LREAL` (`0x00CB`) — все массивы мока.
const DT_LREAL: u16 = 0x00CB;
/// Тип данных `BOOL` (`0x00C1`) — `Adim_Bukum`, `BOOL[32]`.
const DT_BOOL: u16 = 0x00C1;
/// Тип данных `INT` (`0x00C3`) — `AktifAdim`.
const DT_INT: u16 = 0x00C3;
/// Тип данных `UDINT` (`0x00C8`) — входы/выходы.
const DT_UDINT: u16 = 0x00C8;
/// Тип данных `WORD` (`0x00D2`) — `NX_INPUT_W0`/`NX_OUTPUT_W0`.
const DT_WORD: u16 = 0x00D2;

/// Таблица `NN` метаданных (u16 LE) из `PCAP_SUMMARY.md` (§4).
const METADATA_NN: &[(&str, u16)] = &[
    ("StartEN_psw", 0x008E),
    ("ParSettings", 0x0063),
    ("ParSelections", 0x0018),
    ("AxisStatus", 0x0009),
    ("BukumData", 0x0015),
    ("gun", 0x001F),
    ("ay", 0x0115),
    ("bugun", 0x003E),
    ("Settings", 0x00DF),
    ("Selections", 0x00D1),
    ("ToplamBoruBoyu", 0x00E8),
    ("CarpmaDurum", 0x00BB),
];

/// Значение `Selections` из живого ПЛК (PCAP: `AE 02 80 00` = `0x008002AE`).
const SELECTIONS_MASK: u32 = 0x0080_02AE;
/// Биты 0..2 маски `Selections` — выборы программ `[0..2]` (переключаются
/// в динамическом сценарии каждые `selections_toggle_every` запросов).
const SELECTIONS_TOGGLE_MASK: u32 = 0b0000_0111;
/// Число шагов `AktifAdim`: `0..12` включительно (13 состояний).
const AKTIF_ADIM_STEPS: u32 = 13;
/// `ParSelections`/`ManualAxis` в PCAP как скаляры не читались —
/// детерминированные заглушки для тестов.
const PAR_SELECTIONS_MASK: u32 = 0x0000_0007;
const MANUAL_AXIS_MASK: u32 = 0x0000_0001;

/// Опции имитатора.
#[derive(Debug, Clone)]
pub struct MockOptions {
    /// Требовать `0x4B` перед каждым чанковым чтением (`0x80 03`) в рамках
    /// одного TCP-соединения; без него — статус `0x05`. Для теста `0x4B`.
    pub require_metadata: bool,
    /// Размеры `ManualSettings` (строки, столбцы); дефолт `32×5` = 1280 B.
    pub manual_settings_dims: (usize, usize),
    /// Динамический сценарий (TASK11): значения меняются от номера
    /// обработанного запроса по детерминированному расписанию (без
    /// wall-clock). Дефолт `false` — статические значения из PCAP.
    pub dynamic: bool,
    /// `AktifAdim` шагает каждый N-й запрос (дефолт 5).
    pub aktif_adim_every: usize,
    /// Амплитуда колебаний `AxisStatus` (в единицах LREAL).
    pub axis_oscillation_amplitude: f64,
    /// Период колебаний `AxisStatus` в запросах (дефолт 20).
    pub axis_oscillation_period: u64,
    /// `Selections[0..2]` (биты 0..2 маски `BOOL[32]`) переключаются каждые
    /// M запросов (дефолт 8).
    pub selections_toggle_every: usize,
    /// Принимать поэлементные записи `0x4D` (TASK15): mock хранит записанные
    /// значения тегов и эхоит их при subsequent reads. Дефолт `false` —
    /// запись отвергается статусом `0x08` (поведение TASK13).
    pub accept_writes: bool,
    /// Симуляция обрыва связи посреди записи (TASK17): после N принятых
    /// запросов сервисов записи (`0x4D`/`0x53`, принятых или отвергнутых)
    /// mock закрывает соединение БЕЗ ответа — клиент видит разрыв.
    /// Дефолт `None` — обрывов нет.
    pub fault_after_writes: Option<usize>,
    /// Отвергать ЧАНКОВЫЕ записи `0x4D + 80 03` (TASK17, стратегия A), даже
    /// при `accept_writes = true` — статус `0x08`. Поэлементные записи
    /// (стратегия B) при этом принимаются. Сценарий «ПЛК не поддерживает
    /// offset-запись» для обкатки fallback-пути. Дефолт `false`.
    pub reject_chunked_writes: bool,
    /// Оверрайд LREAL-ячеек (TASK17): `(тег, row, col) -> значение`;
    /// применяется при чтении поверх базовых/динамических значений и
    /// оверлея записанных ячеек. Стенд для гейтов (состояние станка —
    /// например `AxisStatus(9,1)=2, (9,2)=0` — гейт движения проходит) без
    /// засорения write-path. Дефолт — пусто.
    pub cell_overrides: Vec<((String, usize, usize), f64)>,
    /// Начальное содержимое 2D-массивов (TASK18): `(тег, байты массива
    /// row-major LREAL)` накладываются на базовую БД **до** запуска потока
    /// сервера (например, реальная программа рецепта в `BukumData`/`Settings`
    /// для `--mock`: live-превью Otomatik рисует настоящую трубу). Это базовое
    /// значение — последующие записи `0x4D` по-прежнему имеют приоритет при
    /// чтении (в отличие от [`Self::cell_overrides`]). Дефолт — пусто.
    pub initial_arrays: Vec<(String, Vec<u8>)>,
}

impl Default for MockOptions {
    fn default() -> Self {
        Self {
            require_metadata: false,
            manual_settings_dims: (MANUAL_SETTINGS_DEFAULT_ROWS, MANUAL_SETTINGS_DEFAULT_COLS),
            dynamic: false,
            aktif_adim_every: 5,
            axis_oscillation_amplitude: 25.0,
            axis_oscillation_period: 20,
            selections_toggle_every: 8,
            accept_writes: false,
            fault_after_writes: None,
            reject_chunked_writes: false,
            cell_overrides: Vec::new(),
            initial_arrays: Vec::new(),
        }
    }
}

/// Начальные массивы (TASK18, `MockOptions::initial_arrays`): перетирают
/// базовые байты 2D-массива, если тег существует и длина совпадает.
/// Неизвестные теги / несовпадение длины игнорируются — mock — отладочный
/// стенд, падать из-за него приложение не должно.
fn apply_initial_arrays(db: &mut MockDb, initial: &[(String, Vec<u8>)]) {
    for (tag, bytes) in initial {
        if let Some(base) = db.arrays.get_mut(tag.as_str()) {
            if base.len() == bytes.len() {
                base.copy_from_slice(bytes);
            }
        }
    }
}

/// Идентификатор производителя Omron / устройство NX102: тело ответа
/// ListIdentity (50 B, CPF-элемент `0x000C`, rev 2.9).
fn list_identity_body() -> [u8; 50] {
    let mut b = [0u8; 50];
    b[0..2].copy_from_slice(&1u16.to_le_bytes()); // item_count = 1
    b[2..4].copy_from_slice(&0x000Cu16.to_le_bytes()); // type_id = 0x000C
    b[4..6].copy_from_slice(&44u16.to_le_bytes()); // item_len = 44
    b[6..8].copy_from_slice(&1u16.to_le_bytes()); // encapsulation_version
                                                  // sockaddr (16 B, BE): 127.0.0.1:14481
    b[8] = 0x00;
    b[9] = 0x02;
    b[10] = 0x38;
    b[11] = 0x91;
    b[12] = 0x7F;
    b[13] = 0x00;
    b[14] = 0x00;
    b[15] = 0x01;
    b[24..26].copy_from_slice(&0x002Fu16.to_le_bytes()); // vendor_id (Omron, PCAP)
    b[26..28].copy_from_slice(&0x000Cu16.to_le_bytes()); // device_type
    b[28..30].copy_from_slice(&0x0BBBu16.to_le_bytes()); // product_code (NX102, PCAP)
    b[30] = 2; // revision_major
    b[31] = 9; // revision_minor
    b[32..34].copy_from_slice(&0u16.to_le_bytes()); // status
    b[34..38].copy_from_slice(&0x0012_3456u32.to_le_bytes()); // serial_number
    b[38] = 10; // name_len
    b[39..49].copy_from_slice(b"NX102-1200"); // product_name
    b[49] = 0x00; // state
    b
}

/// Значение одного скалярного тега.
#[derive(Debug, Clone, Copy)]
enum Scalar {
    /// BOOL (`Adim_Bukum`; ответ — 2 байта данных).
    Bool(bool),
    /// INT (`AktifAdim`).
    Int(i16),
    /// LREAL (`ToplamBoruBoyu`, `CarpmaDurum`).
    Lreal(f64),
    /// WORD (`NX_INPUT_W0`, `NX_OUTPUT_W0`).
    Word(u16),
    /// UDINT (входы/выходы).
    Udint(u32),
    /// `BOOL[32]` (u32 LE bitmask).
    Bool32(u32),
}

impl Scalar {
    /// Код типа CIP в ответе.
    const fn data_type(self) -> u16 {
        match self {
            Self::Bool(_) | Self::Bool32(_) => DT_BOOL,
            Self::Int(_) => DT_INT,
            Self::Lreal(_) => DT_LREAL,
            Self::Word(_) => DT_WORD,
            Self::Udint(_) => DT_UDINT,
        }
    }

    /// Сырые байты данных (после `data_type`).
    fn data(self) -> Vec<u8> {
        match self {
            Self::Bool(v) => {
                // живой probe_log: `Adim_Bukum` = BOOL с 2 байтами данных.
                vec![u8::from(v), 0]
            }
            Self::Int(v) => v.to_le_bytes().to_vec(),
            Self::Lreal(v) => v.to_le_bytes().to_vec(),
            Self::Word(v) => v.to_le_bytes().to_vec(),
            Self::Udint(v) => v.to_le_bytes().to_vec(),
            Self::Bool32(mask) => mask.to_le_bytes().to_vec(),
        }
    }
}

/// Состояние базы тегов имитатора.
struct MockDb {
    /// Имя -> сырые байты 2D-массива (row-major, LREAL).
    arrays: HashMap<String, Vec<u8>>,
    /// Имя -> (rows, cols) для 2D-массивов.
    dims: HashMap<String, (usize, usize)>,
    /// Имя -> скаляр.
    scalars: HashMap<String, Scalar>,
    /// Записанные значения (TASK15, `accept_writes`): переопределяют базовые
    /// значения и динамическое расписание при чтении.
    written: Mutex<WrittenState>,
}

/// Записанные в ПЛК значения (переопределения чтения; TASK15/TASK17).
#[derive(Default)]
struct WrittenState {
    /// Скалярные теги (`Adim_Bukum`, `AktifAdim`, маска `Selections`, ...).
    scalars: HashMap<String, Scalar>,
    /// Ячейки 2D-массивов: имя -> (row, col) -> LREAL (`AxisStatus[9][4]`).
    cells: HashMap<String, HashMap<(usize, usize), f64>>,
    /// Байтовые оверлеи массивов после ЧАНКОВЫХ записей (TASK17): имя ->
    /// весь массив (row-major LREAL). Переопределяют базовый массив при
    /// поэлементном и чанковом чтении; ячейки [`WrittenState::cells`]
    /// накладываются поверх (точечные записи `0x4D` TASK15).
    raw_arrays: HashMap<String, Vec<u8>>,
}

/// Блокировка [`MockDb::written`] с восстановлением после отравления.
fn lock_written(db: &MockDb) -> std::sync::MutexGuard<'_, WrittenState> {
    db.written.lock().unwrap_or_else(|e| e.into_inner())
}

/// Детерминированное заполнение LREAL-массива: `i * 0.125 + 1.0`.
fn lreal_array(count: usize, first_override: Option<f64>) -> Vec<u8> {
    let mut values: Vec<f64> = (0..count).map(|i| i as f64 * 0.125 + 1.0).collect();
    if let Some(v) = first_override {
        if let Some(slot) = values.first_mut() {
            *slot = v;
        }
    }
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn build_db(manual_dims: (usize, usize)) -> MockDb {
    let mut arrays: HashMap<String, Vec<u8>> = HashMap::new();
    let mut dims: HashMap<String, (usize, usize)> = HashMap::new();

    let add_array = |name: &str,
                     rows: usize,
                     cols: usize,
                     first_override: Option<f64>,
                     arrays: &mut HashMap<String, Vec<u8>>,
                     dims: &mut HashMap<String, (usize, usize)>| {
        arrays.insert(name.to_owned(), lreal_array(rows * cols, first_override));
        dims.insert(name.to_owned(), (rows, cols));
    };

    add_array(
        TAG_AXIS_STATUS,
        AXIS_STATUS_ROWS,
        AXIS_STATUS_COLS,
        Some(2800.001008893298),
        &mut arrays,
        &mut dims,
    );
    add_array(
        TAG_PAR_SETTINGS,
        PAR_SETTINGS_ROWS,
        PAR_SETTINGS_COLS,
        Some(749.0),
        &mut arrays,
        &mut dims,
    );
    add_array(
        TAG_SETTINGS,
        SETTINGS_ROWS,
        SETTINGS_COLS,
        Some(411.95),
        &mut arrays,
        &mut dims,
    );
    add_array(
        TAG_BUKUM_DATA,
        BUKUM_DATA_ROWS,
        BUKUM_DATA_COLS,
        Some(1.0),
        &mut arrays,
        &mut dims,
    );
    add_array(
        TAG_MANUAL_SETTINGS,
        manual_dims.0,
        manual_dims.1,
        Some(130.0),
        &mut arrays,
        &mut dims,
    );

    let mut scalars: HashMap<String, Scalar> = HashMap::new();
    // Значения из живого probe_log (`omron_test/logs/probe_log (1).txt`);
    // где probe не давал значений — детерминированные заглушки.
    scalars.insert(TAG_AKTIF_ADIM.to_owned(), Scalar::Int(0));
    scalars.insert(TAG_ADIM_BUKUM.to_owned(), Scalar::Bool(false));
    // Разрешение пуска (VB FormMain.vb:36 пишет 1 при старте HMI).
    scalars.insert(TAG_START_EN_PSW.to_owned(), Scalar::Bool(false));
    scalars.insert(
        TAG_TOPLAM_BORU_BOYU.to_owned(),
        Scalar::Lreal(3889.9541993333332),
    );
    scalars.insert(TAG_CARPA_DURUM.to_owned(), Scalar::Lreal(0.0));
    scalars.insert(TAG_NX_INPUT_W0.to_owned(), Scalar::Word(0x6B62));
    scalars.insert(TAG_NX_OUTPUT_W0.to_owned(), Scalar::Word(0x0000));
    scalars.insert(TAG_ARABA_INPUTS.to_owned(), Scalar::Udint(0x0000_0000));
    scalars.insert(TAG_ROTASYON_INPUTS.to_owned(), Scalar::Udint(0x0120_0000));
    scalars.insert(TAG_KAGA_S_S_INPUTS.to_owned(), Scalar::Udint(0x015C_0000));
    scalars.insert(TAG_KAGA_Y_A_INPUTS.to_owned(), Scalar::Udint(0x017B_0000));
    scalars.insert(TAG_ARABA_OUTPUTS.to_owned(), Scalar::Udint(0x0000_0000));
    scalars.insert(TAG_ROTASYON_OUTPUTS.to_owned(), Scalar::Udint(0x0001_0000));
    scalars.insert(TAG_KAGA_S_S_OUTPUTS.to_owned(), Scalar::Udint(0x0004_0000));
    scalars.insert(TAG_KAGA_Y_A_OUTPUTS.to_owned(), Scalar::Udint(0x0002_0000));
    scalars.insert(TAG_SELECTIONS.to_owned(), Scalar::Bool32(SELECTIONS_MASK));
    scalars.insert(
        TAG_PAR_SELECTIONS.to_owned(),
        Scalar::Bool32(PAR_SELECTIONS_MASK),
    );
    scalars.insert(TAG_MANUAL_AXIS.to_owned(), Scalar::Bool32(MANUAL_AXIS_MASK));

    MockDb {
        arrays,
        dims,
        scalars,
        written: Mutex::new(WrittenState::default()),
    }
}

// --- Динамический сценарий (TASK11) ---
//
// Все значения зависят только от номера обрабатываемого запроса (`request`)
// — без wall-clock: два прогона с одинаковой последовательностью запросов
// дают одинаковые ответы (воспроизводимость проверяется тестами).

/// Номер завершённого шага `AktifAdim` для запроса `request`: шаг
/// инкрементируется каждые `aktif_adim_every` запросов.
fn dynamic_step(request: u32, options: &MockOptions) -> u32 {
    let every = options.aktif_adim_every.clamp(1, u32::MAX as usize) as u32;
    request / every
}

/// `AktifAdim`: шаг `0..12`, каждый N-й запрос.
fn dynamic_aktif_adim(request: u32, options: &MockOptions) -> i16 {
    (dynamic_step(request, options) % AKTIF_ADIM_STEPS) as i16
}

/// `Adim_Bukum`: чередование по шагам `AktifAdim`.
fn dynamic_adim_bukum(request: u32, options: &MockOptions) -> bool {
    dynamic_step(request, options) % 2 == 1
}

/// `Selections`: биты 0..2 (`Selections[0..2]`) переключаются каждые
/// `selections_toggle_every` запросов; остальные биты маски сохраняются
/// (как в PCAP).
fn dynamic_selections_mask(request: u32, options: &MockOptions) -> u32 {
    let every = options.selections_toggle_every.clamp(1, u32::MAX as usize) as u32;
    if (request / every).is_multiple_of(2) {
        SELECTIONS_MASK
    } else {
        SELECTIONS_MASK ^ SELECTIONS_TOGGLE_MASK
    }
}

/// Ячейка `AxisStatus[row][col]` в динамическом сценарии:
/// - столбцы 0..2 всех строк — плавные колебания
///   `base + amplitude * sin(2π·request/period + φ)`, φ зависит от ячейки
///   (оси движутся вразнобой);
/// - строка 9: `(9,1)` — статус (меняется с шагом), `(9,4)` — счётчик шагов
///   (+1 каждые `aktif_adim_every` запросов), `(9,5)` — «время цикла»
///   (30 с на шаг, замыкается после 13 шагов).
fn dynamic_axis_cell(
    request: u32,
    row: usize,
    col: usize,
    base: f64,
    options: &MockOptions,
) -> f64 {
    if row == 9 {
        match col {
            1 => return (dynamic_step(request, options) % 3) as f64,
            4 => return dynamic_step(request, options) as f64,
            5 => return ((dynamic_step(request, options) % AKTIF_ADIM_STEPS) + 1) as f64 * 30.0,
            _ => {}
        }
    }
    if col < 3 {
        let period = options.axis_oscillation_period.clamp(1, u32::MAX as u64) as f64;
        let phase = (row * AXIS_STATUS_COLS + col) as f64 * 0.35;
        let angle = std::f64::consts::TAU * request as f64 / period + phase;
        base + options.axis_oscillation_amplitude * angle.sin()
    } else {
        base
    }
}

/// Весь массив `AxisStatus` (10×10 LREAL, row-major) в динамическом
/// сценарии: ячейки `[a][0..2]` и строка 9 — по [`dynamic_axis_cell`],
/// остальные — статический base.
fn dynamic_axis_status_bytes(request: u32, base: &[u8], options: &MockOptions) -> Vec<u8> {
    let mut out = Vec::with_capacity(base.len());
    for (idx, cell) in base.as_chunks::<8>().0.iter().enumerate() {
        let row = idx / AXIS_STATUS_COLS;
        let col = idx % AXIS_STATUS_COLS;
        let base_value = f64::from_le_bytes(*cell);
        let value = dynamic_axis_cell(request, row, col, base_value, options);
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Разобранный CIP-путь запроса `0x4C`.
#[derive(Debug, Default)]
struct CipPath {
    /// Имя тега (символьный сегмент `0x91`).
    name: Option<String>,
    /// Индексы Element ID (`0x28`/`0x29`).
    indices: Vec<u16>,
    /// Сегмент чанка `0x80 0x03`: (offset, chunk_len).
    chunk: Option<(u32, u16)>,
}

/// Разбирает путь CIP-запроса чтения (сегменты после `0x4C <path_words>`).
fn parse_cip_path(path: &[u8]) -> Result<CipPath, u8> {
    // Возвращает статус CIP-ошибки при неверном пути.
    let mut out = CipPath::default();
    let mut p = 0usize;
    let mut saw_symbolic = false;
    while p < path.len() {
        match path[p] {
            0x91 if !saw_symbolic => {
                if p + 1 >= path.len() {
                    return Err(ST_PATH_DESTINATION_UNKNOWN);
                }
                let len = usize::from(path[p + 1]);
                if p + 2 + len > path.len() {
                    return Err(ST_PATH_DESTINATION_UNKNOWN);
                }
                let name = String::from_utf8_lossy(&path[p + 2..p + 2 + len]).into_owned();
                out.name = Some(name);
                saw_symbolic = true;
                p += 2 + len;
                if !len.is_multiple_of(2) {
                    p += 1; // выравнивающий 0x00
                }
            }
            0x28 => {
                if p + 1 >= path.len() {
                    return Err(ST_PATH_DESTINATION_UNKNOWN);
                }
                out.indices.push(u16::from(path[p + 1]));
                p += 2;
            }
            0x29 => {
                if p + 3 >= path.len() {
                    return Err(ST_PATH_DESTINATION_UNKNOWN);
                }
                // 0x29 0x00 <idx u16 LE>
                out.indices
                    .push(u16::from_le_bytes([path[p + 2], path[p + 3]]));
                p += 4;
            }
            0x80 if p + 1 < path.len() && path[p + 1] == 0x03 => {
                if p + 7 >= path.len() {
                    return Err(ST_PATH_DESTINATION_UNKNOWN);
                }
                let offset =
                    u32::from_le_bytes([path[p + 2], path[p + 3], path[p + 4], path[p + 5]]);
                let chunk = u16::from_le_bytes([path[p + 6], path[p + 7]]);
                out.chunk = Some((offset, chunk));
                p += 8;
            }
            _ => return Err(ST_PATH_DESTINATION_UNKNOWN),
        }
    }
    if !saw_symbolic {
        return Err(ST_PATH_DESTINATION_UNKNOWN);
    }
    Ok(out)
}

/// Собирает ответ CIP с общим статусом ошибки. Раскладка NX102 (CIP,
/// ODVA vol.2): `[svc|0x80, reserved(0x00), general_status, addl_size(0)]`.
fn cip_status_reply(service: u8, status: u8) -> Vec<u8> {
    vec![service.wrapping_add(0x80), 0x00, status, 0x00]
}

/// Собирает успешный ответ чтения (раскладка NX102: svc, reserved, status, addl):
/// `[0xCC, 0x00, ST_OK, 0x00, data_type, data...]`.
fn cip_read_reply(data_type: u16, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xCC, 0x00, ST_OK, 0x00];
    out.extend_from_slice(&data_type.to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// Успешный ответ на запись `0x4D`: `CD 00 00 00` (4 байта; PCAP;
/// раскладка NX102: svc, reserved, status, addl).
fn cip_write_ok_reply() -> Vec<u8> {
    vec![0xCD, 0x00, ST_OK, 0x00]
}

/// Ошибка пути/данных записи: `[0xCD|0x80, 0x00, status, 0x00]`
/// (раскладка NX102; см. [`cip_status_reply`]).
fn cip_write_error_reply(status: u8) -> Vec<u8> {
    cip_status_reply(SVC_WRITE_TAG, status)
}

/// Число битов маски `BOOL[32]` (элементные записи `Selections[i]`).
const BOOL32_BITS: u16 = 32;

/// Сервис `0x4D` (поэлементная запись; TASK15, `accept_writes = true`).
///
/// Формат запроса (PCAP, байт-в-байт):
/// `4D <path_words> <path...> <data_type u16 LE> <count u16 LE> <value...>`,
/// где `count = 1` (поэлементная запись; больше — не поддерживается).
/// Типы значения: BOOL (1..=2 байта), INT (2 байта), LREAL (8 байт).
///
/// Цели записи:
/// - скаляр без индексов (`Adim_Bukum`, `AktifAdim`, ...) — тип должен
///   совпадать с типом тега;
/// - ячейка 2D-массива (`AxisStatus[9][4]`) — только LREAL, в пределах границ;
/// - элемент `BOOL[32]` (`Selections[i]`, i < 32) — устанавливает/снимает бит
///   маски (оставшиеся биты сохраняются).
///
/// Все отказы — статус `0x05` (путь/данные недоступны); успех — `CD 00 00 00`.
fn handle_write_tag(cip: &[u8], db: &MockDb, options: &MockOptions) -> Vec<u8> {
    // Шапка: 4D <path_words> <path> + минимум data_type(2) + count(2).
    if cip.len() < 6 {
        return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    }
    let path_words = usize::from(cip[1]);
    let path_end = 2 + path_words * 2;
    if cip.len() < path_end + 4 {
        return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    }
    let path = match parse_cip_path(&cip[2..path_end]) {
        Ok(p) => p,
        Err(status) => return cip_write_error_reply(status),
    };
    let name = match &path.name {
        Some(n) => n.clone(),
        None => return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN),
    };
    // Имя со скобками (например, `AxisStatus[0]`) — тег не найден.
    if name.contains('[') || name.contains(']') {
        return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    }

    let data = &cip[path_end..];
    if data.len() < 4 {
        return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    }
    let data_type = u16::from_le_bytes([data[0], data[1]]);
    let count = u16::from_le_bytes([data[2], data[3]]);
    let value = &data[4..];

    // Чанковая запись (TASK17, стратегия A): `0x4D + 80 03` — срез LREAL
    // по смещению; принимается только при `accept_writes`.
    if let Some((offset, chunk_len)) = path.chunk {
        if !path.indices.is_empty() {
            return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
        }
        return handle_chunk_write(&name, offset, chunk_len, data, db, options);
    }

    if count != WRITE_ELEMENT_COUNT {
        // Поэлементная запись — единственный подтверждённый режим (PCAP).
        return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    }

    let mut written = lock_written(db);

    // Целая маска BOOL[32] (Selections, TASK17): 4-байтовый payload
    // заменяет маску целиком (поэлементная запись — другие ветки).
    if path.indices.is_empty()
        && data_type == DT_BOOL
        && value.len() == 4
        && matches!(db.scalars.get(name.as_str()), Some(Scalar::Bool32(_)))
    {
        let mask = u32::from_le_bytes([value[0], value[1], value[2], value[3]]);
        written.scalars.insert(name, Scalar::Bool32(mask));
        return cip_write_ok_reply();
    }

    let write_value = match (data_type, value) {
        (DT_BOOL, v) if !v.is_empty() && v.len() <= 2 => WriteValue::Bool(v[0] != 0),
        (DT_INT, v) if v.len() >= 2 => WriteValue::Int(i16::from_le_bytes([v[0], v[1]])),
        (DT_LREAL, v) if v.len() >= 8 => {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&v[..8]);
            WriteValue::Lreal(f64::from_le_bytes(bytes))
        }
        _ => return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN),
    };

    if path.indices.is_empty() {
        // Скаляр без индексов: тип записываемого значения = тип тега.
        let current = match db.scalars.get(name.as_str()) {
            Some(s) => *s,
            None => return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN),
        };
        let stored = match (current, write_value) {
            (Scalar::Bool(_), WriteValue::Bool(v)) => Scalar::Bool(v),
            (Scalar::Int(_), WriteValue::Int(v)) => Scalar::Int(v),
            (Scalar::Lreal(_), WriteValue::Lreal(v)) => Scalar::Lreal(v),
            _ => return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN),
        };
        written.scalars.insert(name, stored);
    } else if db.dims.contains_key(name.as_str()) {
        // Ячейка 2D-массива: только LREAL, в пределах границ.
        if path.indices.len() != 2 || !matches!(write_value, WriteValue::Lreal(_)) {
            return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
        }
        let (rows, cols) = db.dims[name.as_str()];
        let (row, col) = (usize::from(path.indices[0]), usize::from(path.indices[1]));
        if row >= rows || col >= cols {
            return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
        }
        if let WriteValue::Lreal(v) = write_value {
            written.cells.entry(name).or_default().insert((row, col), v);
        }
    } else {
        // Элемент `BOOL[32]` (`Selections[i]`): бит маски, остальные сохраняются.
        if path.indices.len() != 1 || !matches!(write_value, WriteValue::Bool(_)) {
            return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
        }
        let bit = path.indices[0];
        if bit >= BOOL32_BITS {
            return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
        }
        // Текущая маска: записанное переопределение или базовое значение.
        let base = db.scalars.get(name.as_str());
        let mask = match written.scalars.get(name.as_str()).or(base) {
            Some(Scalar::Bool32(mask)) => *mask,
            _ => return cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN),
        };
        let mask = if matches!(write_value, WriteValue::Bool(true)) {
            mask | (1u32 << bit)
        } else {
            mask & !(1u32 << bit)
        };
        written.scalars.insert(name, Scalar::Bool32(mask));
    }
    cip_write_ok_reply()
}

/// Чанковая запись `0x4D + 0x80 0x03` (TASK17, стратегия A): срез LREAL
/// массива по смещению `offset` длиной `chunk_len` байт.
///
/// Условия приёма (иначе статус `0x05`): тип `LREAL`; `count * 8 ==
/// chunk_len` (число элементов = байты/8); тег — 2D-массив из `db.dims`;
/// `offset + chunk_len` в пределах массива. Срез применяется к ТЕКУЩЕМУ
/// оверлею (или базовому массиву) и сохраняется в `raw_arrays` — последующее
/// поэлементное и чанковое чтение возвращают записанные байты.
fn handle_chunk_write(
    name: &str,
    offset: u32,
    chunk_len: u16,
    data: &[u8],
    db: &MockDb,
    options: &MockOptions,
) -> Vec<u8> {
    // Сценарий «ПЛК отвергает offset-запись» (TASK17, стратегия B): чанковая
    // запись — 0x08, поэлементная принимается (см. dispatch `handle_cip_request`).
    if options.reject_chunked_writes {
        return cip_status_reply(SVC_WRITE_TAG, ST_SERVICE_NOT_SUPPORTED);
    }
    let reject = || cip_write_error_reply(ST_PATH_DESTINATION_UNKNOWN);
    // Тело запроса: <type u16 LE> <count u16 LE> <value...> (длина >= 4
    // проверена вызывающим `handle_write_tag`).
    let data_type = u16::from_le_bytes([data[0], data[1]]);
    let count = u16::from_le_bytes([data[2], data[3]]);
    let value = &data[4..];
    if data_type != DT_LREAL {
        return reject();
    }
    let chunk_len = usize::from(chunk_len);
    if chunk_len == 0 || count as usize * 8 != chunk_len || value.len() != chunk_len {
        return reject();
    }
    let (rows, cols) = match db.dims.get(name) {
        Some(d) => *d,
        None => return reject(),
    };
    let total = rows * cols * 8;
    let Ok(start) = usize::try_from(offset) else {
        return reject();
    };
    if start + chunk_len > total {
        return reject();
    }
    let mut written = lock_written(db);
    // Текущий оверлей, иначе базовый массив (один и тот же размер).
    let mut array = match written.raw_arrays.get(name) {
        Some(existing) if existing.len() == total => existing.clone(),
        _ => match db.arrays.get(name) {
            Some(base) if base.len() == total => base.clone(),
            _ => return reject(),
        },
    };
    array[start..start + chunk_len].copy_from_slice(&value[..chunk_len]);
    written.raw_arrays.insert(name.to_owned(), array);
    cip_write_ok_reply()
}

/// Обрабатывает CIP-запрос из SendRRData; возвращает CIP-ответ.
///
/// `probed` — теги, для которых в текущем соединении уже прочитан `0x4B`
/// (используется только при `options.require_metadata`).
/// `request_counter` — счётчик обработанных запросов имитатора (общий для
/// всех соединений); учитывается только при `options.dynamic`.
/// `write_counter` — счётчик полученных сервисов записи (`0x4D`/`0x53`)
/// (TASK13): читается [`MockPlc::write_requests`] для проверки read-only.
fn handle_cip_request(
    cip: &[u8],
    db: &MockDb,
    options: &MockOptions,
    probed: &mut HashSet<String>,
    request_counter: &AtomicU32,
    write_counter: &AtomicU64,
) -> Vec<u8> {
    if cip.is_empty() {
        return cip_status_reply(0x00, ST_PATH_DESTINATION_UNKNOWN);
    }
    // Номер обрабатываемого запроса (динамический сценарий): значение до
    // инкремента; в статическом режиме счётчик не используется.
    let request = if options.dynamic {
        request_counter.fetch_add(1, Ordering::SeqCst)
    } else {
        0
    };
    match cip[0] {
        SVC_READ_TAG_METADATA => handle_metadata(cip),
        SVC_READ_TAG => handle_read_tag(cip, db, options, probed, request),
        SVC_READ_FRAGMENTED => {
            // NX102 rev 2.9: Read Tag Fragmented не поддерживается.
            cip_status_reply(SVC_READ_FRAGMENTED, ST_SERVICE_NOT_SUPPORTED)
        }
        SVC_WRITE_TAG | SVC_WRITE_TAG_FRAGMENTED => {
            // Счётчик полученных сервисов записи учитывает ВСЕ попытки (TASK13);
            // принимается только поэлементная `0x4D` при `accept_writes`
            // (TASK15), иначе — старый ответ `0x08` (Service not supported).
            write_counter.fetch_add(1, Ordering::SeqCst);
            if options.accept_writes && cip[0] == SVC_WRITE_TAG {
                handle_write_tag(cip, db, options)
            } else {
                cip_status_reply(cip[0], ST_SERVICE_NOT_SUPPORTED)
            }
        }
        other => cip_status_reply(other, ST_SERVICE_NOT_SUPPORTED),
    }
}

/// Сервис `0x4B`: метаданные тега.
fn handle_metadata(cip: &[u8]) -> Vec<u8> {
    // Формат запроса: 4B 02 20 6A 24 00 <len u16 LE> <name>.
    if cip.len() < 8 {
        return cip_status_reply(SVC_READ_TAG_METADATA, ST_PATH_DESTINATION_UNKNOWN);
    }
    let name_len = u16::from_le_bytes([cip[6], cip[7]]) as usize;
    if cip.len() < 8 + name_len {
        return cip_status_reply(SVC_READ_TAG_METADATA, ST_PATH_DESTINATION_UNKNOWN);
    }
    let name = &cip[8..8 + name_len];
    // Имя может быть не ASCII — сравниваем как байты.
    let nn = METADATA_NN
        .iter()
        .find(|(tag, _)| tag.as_bytes() == name)
        .map(|(_, nn)| *nn);
    match nn {
        Some(nn) => {
            // `CB 00 00 00 6B 00 NN 00 NN 00 00 00` (NN встречается дважды).
            let mut out = vec![0xCB, 0x00, ST_OK, 0x00];
            out.extend_from_slice(&[0x6B, 0x00]);
            out.extend_from_slice(&nn.to_le_bytes());
            out.extend_from_slice(&nn.to_le_bytes());
            out.extend_from_slice(&[0x00, 0x00]);
            out
        }
        None => {
            // Как для `yil`: тега нет в таблице тегов ПЛК -> `CB 00 05 00`.
            vec![0xCB, ST_OK, 0x05, 0x00]
        }
    }
}

/// Сервис `0x4C`: чтение тега (чанк / элемент / скаляр).
fn handle_read_tag(
    cip: &[u8],
    db: &MockDb,
    options: &MockOptions,
    probed: &mut HashSet<String>,
    request: u32,
) -> Vec<u8> {
    if cip.len() < 2 {
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }
    let path_words = usize::from(cip[1]);
    let path_end = 2 + path_words * 2;
    if cip.len() < path_end {
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }
    let path = parse_cip_path(&cip[2..path_end]);
    let path = match path {
        Ok(p) => p,
        Err(status) => return cip_status_reply(SVC_READ_TAG, status),
    };
    let name = match &path.name {
        Some(n) => n.clone(),
        None => return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN),
    };
    // Имя со скобками (например, `AxisStatus[0]`) — тег не найден.
    if name.contains('[') || name.contains(']') {
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }

    if let Some((offset, chunk_len)) = path.chunk {
        handle_chunk_read(&name, offset, chunk_len, db, options, probed, request)
    } else if path.indices.is_empty() {
        handle_scalar_or_bool32(&name, db, options, request)
    } else {
        handle_element_read(&name, &path.indices, db, options, request)
    }
}

/// Чанковое чтение `0x4C + 0x80 0x03`: точная нарезка сырых байтов массива.
fn handle_chunk_read(
    name: &str,
    offset: u32,
    chunk_len: u16,
    db: &MockDb,
    options: &MockOptions,
    probed: &mut HashSet<String>,
    request: u32,
) -> Vec<u8> {
    if options.require_metadata && !probed.contains(name) {
        // Чанк без предшествующего 0x4B для этого тега в текущем соединении.
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }
    // Базовые байты: оверлей чанковых записей (TASK17), иначе массив из PCAP.
    let overlay = lock_written(db).raw_arrays.get(name).cloned();
    let bytes: &[u8] = match overlay
        .as_deref()
        .or_else(|| db.arrays.get(name).map(Vec::as_slice))
    {
        Some(b) => b,
        None => return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN),
    };
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let end = start.saturating_add(usize::from(chunk_len));
    if end > bytes.len() {
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }
    // data_type присутствует во ВСЕХ чанках (включая continuation) — TASK1.
    let mut out = if options.dynamic && name == TAG_AXIS_STATUS {
        // Динамический сценарий: `AxisStatus` пересобирается от номера
        // запроса; нарезка та же (чанк может резать LREAL посередине).
        let dynamic = dynamic_axis_status_bytes(request, bytes, options);
        dynamic[start..end].to_vec()
    } else {
        bytes[start..end].to_vec()
    };
    // Записанные ячейки (TASK15) переопределяют и базовые, и динамические.
    overlay_written_cells(db, name, &mut out, start);
    // Тестовые оверрайды ячеек (TASK17) — поверх всего (детерминированный
    // стенд для гейтов: состояние станка без засорения write-path).
    apply_cell_overrides(db, name, &mut out, start, options);
    cip_read_reply(DT_LREAL, &out)
}

/// Накладывает записанные ячейки 2D-массива (TASK15) на срез `out`,
/// соответствующий абсолютному смещению `start` в массиве.
///
/// Ячейка может попадать в окно [start, start+out.len()) ЧАСТИЧНО (чанк
/// чтения 492 B не кратен 8 — LREAL режется по границе чанка): копируется
/// только пересечение ячейки с окном.
fn overlay_written_cells(db: &MockDb, name: &str, out: &mut [u8], start: usize) {
    let cols = match db.dims.get(name) {
        Some((_, cols)) => *cols,
        None => return,
    };
    let written = lock_written(db);
    let Some(cells) = written.cells.get(name) else {
        return;
    };
    let win_end = start + out.len();
    for ((row, col), value) in cells {
        let offset = (row * cols + col) * 8;
        // Пересечение [offset, offset+8) и окна [start, win_end).
        let from = offset.max(start);
        let to = (offset + 8).min(win_end);
        if from < to {
            let src = from - offset;
            let dst = from - start;
            out[dst..dst + (to - from)]
                .copy_from_slice(&value.to_le_bytes()[src..src + (to - from)]);
        }
    }
}

/// Точечное чтение `[i][j]` 2D-массива; границы -> `0x05`.
fn handle_element_read(
    name: &str,
    indices: &[u16],
    db: &MockDb,
    options: &MockOptions,
    request: u32,
) -> Vec<u8> {
    let (rows, cols) = match db.dims.get(name) {
        Some(d) => *d,
        None => return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN),
    };
    if indices.len() != 2 {
        // Не 2 индекса на 2D-массиве — неясный путь.
        return cip_status_reply(SVC_READ_TAG, ST_INVALID_2D_NO_INDICES);
    }
    let (i, j) = (usize::from(indices[0]), usize::from(indices[1]));
    if i >= rows || j >= cols {
        return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN);
    }
    // Базовые байты: оверлей чанковых записей (TASK17), иначе массив из PCAP.
    let overlay = lock_written(db).raw_arrays.get(name).cloned();
    let bytes: &[u8] = match overlay
        .as_deref()
        .or_else(|| db.arrays.get(name).map(Vec::as_slice))
    {
        Some(b) => b,
        None => return cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN),
    };
    let start = (i * cols + j) * 8;
    let mut out = if options.dynamic && name == TAG_AXIS_STATUS {
        let dynamic = dynamic_axis_status_bytes(request, bytes, options);
        dynamic[start..start + 8].to_vec()
    } else {
        bytes[start..start + 8].to_vec()
    };
    // Записанная ячейка (TASK15) переопределяет значение чтения.
    overlay_written_cells(db, name, &mut out, start);
    // Тестовые оверрайды ячеек (TASK17) — поверх всего (стенд для гейтов).
    apply_cell_overrides(db, name, &mut out, start, options);
    cip_read_reply(DT_LREAL, &out)
}

/// Тестовые оверрайды LREAL-ячеек (TASK17, `MockOptions::cell_overrides`):
/// `(тег, row, col) -> значение` накладываются на срез `out` (абсолютное
/// смещение `start`) поверх базовых/динамических значений и оверлея
/// записанных ячеек.
fn apply_cell_overrides(
    db: &MockDb,
    name: &str,
    out: &mut [u8],
    start: usize,
    options: &MockOptions,
) {
    if options.cell_overrides.is_empty() {
        return;
    }
    let Some((_, cols)) = db.dims.get(name) else {
        return;
    };
    let win_end = start + out.len();
    for ((tag, row, col), value) in &options.cell_overrides {
        if tag != name {
            continue;
        }
        let offset = (row * cols + col) * 8;
        // Пересечение с окном (LREAL может резаться границей чанка).
        let from = offset.max(start);
        let to = (offset + 8).min(win_end);
        if from < to {
            let src = from - offset;
            let dst = from - start;
            out[dst..dst + (to - from)]
                .copy_from_slice(&value.to_le_bytes()[src..src + (to - from)]);
        }
    }
}

/// Чтение без индексов: `BOOL[32]` / скаляры; 2D-массив без индексов -> `0x11`.
fn handle_scalar_or_bool32(
    name: &str,
    db: &MockDb,
    options: &MockOptions,
    request: u32,
) -> Vec<u8> {
    if db.dims.contains_key(name) {
        // 2D-массив без индексов.
        return cip_status_reply(SVC_READ_TAG, ST_INVALID_2D_NO_INDICES);
    }
    // Записанное значение (TASK15) имеет приоритет над базовым и
    // динамическим расписанием.
    let written_scalar = {
        let written = lock_written(db);
        written.scalars.get(name).copied()
    };
    if let Some(scalar) = written_scalar {
        return cip_read_reply(scalar.data_type(), &scalar.data());
    }
    if options.dynamic {
        // Динамический сценарий: расписание от номера запроса.
        let scalar = match name {
            TAG_AKTIF_ADIM => Some(Scalar::Int(dynamic_aktif_adim(request, options))),
            TAG_ADIM_BUKUM => Some(Scalar::Bool(dynamic_adim_bukum(request, options))),
            TAG_SELECTIONS => Some(Scalar::Bool32(dynamic_selections_mask(request, options))),
            _ => None,
        };
        if let Some(scalar) = scalar {
            return cip_read_reply(scalar.data_type(), &scalar.data());
        }
    }
    match db.scalars.get(name) {
        Some(scalar) => cip_read_reply(scalar.data_type(), &scalar.data()),
        None => cip_status_reply(SVC_READ_TAG, ST_PATH_DESTINATION_UNKNOWN),
    }
}

/// Извлекает CIP-payload из тела ответа/запроса SendRRData (элемент `0x00B2`).
fn extract_cip_item(body: &[u8]) -> Option<&[u8]> {
    if body.len() < 8 {
        return None;
    }
    let item_count = u16::from_le_bytes([body[6], body[7]]) as usize;
    let mut offset = 8usize;
    for _ in 0..item_count {
        if body.len() < offset + 4 {
            return None;
        }
        let item_type = u16::from_le_bytes([body[offset], body[offset + 1]]);
        let item_len = u16::from_le_bytes([body[offset + 2], body[offset + 3]]) as usize;
        offset += 4;
        if body.len() < offset + item_len {
            return None;
        }
        if item_type == ITEM_UNCONNECTED_DATA {
            return Some(&body[offset..offset + item_len]);
        }
        offset += item_len;
    }
    None
}

/// Собирает кадр ответа SendRRData (заголовок 24 B + CPF-элементы).
fn send_rr_frame(session: u32, ctx: u64, cip_payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(8 + 4 + 4 + cip_payload.len());
    body.extend_from_slice(&0u32.to_le_bytes()); // interface_handle
    body.extend_from_slice(&0u16.to_le_bytes()); // timeout
    body.extend_from_slice(&2u16.to_le_bytes()); // item_count
    body.extend_from_slice(&0x0000u16.to_le_bytes()); // item1: Null Address
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&ITEM_UNCONNECTED_DATA.to_le_bytes()); // item2
    body.extend_from_slice(&(cip_payload.len() as u16).to_le_bytes());
    body.extend_from_slice(cip_payload);

    let mut frame = vec![0u8; 24];
    frame[0..2].copy_from_slice(&CMD_SEND_RR_DATA.to_le_bytes());
    frame[2..4].copy_from_slice(&(body.len() as u16).to_le_bytes());
    frame[4..8].copy_from_slice(&session.to_le_bytes());
    frame[8..12].copy_from_slice(&0u32.to_le_bytes()); // status
    frame[12..20].copy_from_slice(&ctx.to_le_bytes()); // эхо sender_context
    frame.extend_from_slice(&body);
    frame
}

/// Кадр ответа с произвольным кодом статуса инкапсуляции.
fn encapsulation_frame(command: u16, session: u32, status: u32, ctx: u64, body: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 24];
    frame[0..2].copy_from_slice(&command.to_le_bytes());
    frame[2..4].copy_from_slice(&(body.len() as u16).to_le_bytes());
    frame[4..8].copy_from_slice(&session.to_le_bytes());
    frame[8..12].copy_from_slice(&status.to_le_bytes());
    frame[12..20].copy_from_slice(&ctx.to_le_bytes());
    frame.extend_from_slice(body);
    frame
}

/// Обслуживает одно TCP-соединение до его закрытия клиентом.
fn serve_connection(
    mut stream: TcpStream,
    db: &MockDb,
    options: &MockOptions,
    session_counter: &AtomicU32,
    shutdown: &AtomicBool,
    request_counter: &AtomicU32,
    write_counter: &AtomicU64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    // Теги, для которых в этом соединении прочитан 0x4B (require_metadata).
    let mut probed: HashSet<String> = HashSet::new();
    let mut session = 0u32;

    loop {
        if shutdown.load(Ordering::Relaxed) {
            return;
        }
        let mut head = [0u8; 24];
        if stream.read_exact(&mut head).is_err() {
            return; // клиент закрыл соединение
        }
        let command = u16::from_le_bytes([head[0], head[1]]);
        let length = u16::from_le_bytes([head[2], head[3]]) as usize;
        let ctx = u64::from_le_bytes(head[12..20].try_into().unwrap_or([0; 8]));
        let mut body = vec![0u8; length];
        if length > 0 && stream.read_exact(&mut body).is_err() {
            return;
        }

        match command {
            CMD_LIST_IDENTITY => {
                let body = list_identity_body();
                let frame = encapsulation_frame(command, session, 0, ctx, &body);
                if stream.write_all(&frame).is_err() {
                    return;
                }
            }
            CMD_REGISTER_SESSION => {
                session = session_counter.fetch_add(1, Ordering::Relaxed);
                let frame = encapsulation_frame(command, session, 0, ctx, &[]);
                if stream.write_all(&frame).is_err() {
                    return;
                }
            }
            CMD_UNREGISTER_SESSION => {
                // NX закрывает соединение без ответа на UnregisterSession.
                return;
            }
            CMD_SEND_RR_DATA => {
                let cip = match extract_cip_item(&body) {
                    Some(c) => c,
                    None => {
                        let frame = encapsulation_frame(
                            command,
                            session,
                            0x0000_0100, // invalid connection parameter? -> статус
                            ctx,
                            &[],
                        );
                        let _ = stream.write_all(&frame);
                        continue;
                    }
                };
                // Отметка 0x4B для require_metadata.
                if cip[0] == SVC_READ_TAG_METADATA && cip.len() >= 8 {
                    let name_len = u16::from_le_bytes([cip[6], cip[7]]) as usize;
                    if cip.len() >= 8 + name_len {
                        probed.insert(String::from_utf8_lossy(&cip[8..8 + name_len]).into_owned());
                    }
                }
                // Симуляция обрыва связи посреди записи (TASK17): после N
                // запросов сервисов записи mock закрывает соединение без
                // ответа — клиент видит разрыв (обрыв посреди записи).
                let is_write_service =
                    cip[0] == SVC_WRITE_TAG || cip[0] == SVC_WRITE_TAG_FRAGMENTED;
                if is_write_service {
                    if let Some(n) = options.fault_after_writes {
                        if write_counter.load(Ordering::SeqCst) >= n as u64 {
                            return; // соединение закрыто без ответа
                        }
                    }
                }
                let cip_reply = handle_cip_request(
                    cip,
                    db,
                    options,
                    &mut probed,
                    request_counter,
                    write_counter,
                );
                let frame = send_rr_frame(session, ctx, &cip_reply);
                if stream.write_all(&frame).is_err() {
                    return;
                }
            }
            other => {
                let frame = encapsulation_frame(other, session, 0x0000_0001, ctx, &[]);
                if stream.write_all(&frame).is_err() {
                    return;
                }
            }
        }
    }
}

/// Локальный имитатор NX102-1200.
///
/// `MockPlc::start()` поднимает сервер на `127.0.0.1:0` (случайный порт,
/// [`Self::addr`] возвращает фактический); `MockPlc::start_at(addr)` — на
/// фиксированный адрес. Останов: [`Self::shutdown`] (или `Drop`). Повторный
/// `start_at` на том же порту после `shutdown` работает (listener закрыт,
/// `SO_REUSEADDR` у Rust по умолчанию).
pub struct MockPlc {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    /// Счётчик полученных сервисов записи `0x4D`/`0x53` (TASK13): проверка
    /// read-only режима (поллер их не посылает — счётчик обязан остаться 0).
    write_count: Arc<AtomicU64>,
}

impl MockPlc {
    /// Запуск на `127.0.0.1:0` (случайный свободный порт).
    pub fn start() -> Result<Self, std::io::Error> {
        Self::start_with_options("127.0.0.1:0", MockOptions::default())
    }

    /// Запуск на фиксированном адресе (например, для теста переподключения).
    pub fn start_at(addr: impl ToSocketAddrs) -> Result<Self, std::io::Error> {
        Self::start_with_options(addr, MockOptions::default())
    }

    /// Запуск с опциями (например, `require_metadata = true`).
    pub fn start_with_options(
        addr: impl ToSocketAddrs,
        options: MockOptions,
    ) -> Result<Self, std::io::Error> {
        let listener = TcpListener::bind(addr)?;
        let local_addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let session_counter = Arc::new(AtomicU32::new(0x0001_0000));
        // Базовая БД + начальные массивы (TASK18) — до запуска потока сервера,
        // чтобы не было гонок с читателями.
        let mut db = build_db(options.manual_settings_dims);
        apply_initial_arrays(&mut db, &options.initial_arrays);
        let db = Arc::new(db);
        let options = Arc::new(options);
        // Счётчик обработанных запросов (динамический сценарий): общий для
        // всех соединений имитатора (Arc — на соединение-поток).
        let request_counter = Arc::new(AtomicU32::new(0));
        // Счётчик сервисов записи (TASK13): read-only проверка.
        let write_count = Arc::new(AtomicU64::new(0));

        let shutdown_bg = Arc::clone(&shutdown);
        let write_bg = Arc::clone(&write_count);
        let handle = thread::Builder::new()
            .name("mock-plc".to_owned())
            .spawn(move || {
                while !shutdown_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let db = Arc::clone(&db);
                            let options = Arc::clone(&options);
                            let counter = Arc::clone(&session_counter);
                            let flag = Arc::clone(&shutdown_bg);
                            let writes = Arc::clone(&write_bg);
                            let reqs = Arc::clone(&request_counter);
                            // Один поток на соединение (review P0): поллер
                            // держит одно соединение, write_path открывает
                            // второе одновременно — при последовательном
                            // accept-цикле второе голодало бы по таймауту.
                            let _ = thread::Builder::new()
                                .name("mock-plc-conn".to_owned())
                                .spawn(move || {
                                    serve_connection(
                                        stream, &db, &options, &counter, &flag, &reqs, &writes,
                                    );
                                });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => {
                            if shutdown_bg.load(Ordering::Relaxed) {
                                break;
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
            })?;

        Ok(Self {
            addr: local_addr,
            shutdown,
            handle: Some(handle),
            write_count,
        })
    }

    /// Фактический адрес (хост:порт) запущенного имитатора.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Число полученных сервисов записи (`0x4D`/`0x53`) за всё время работы
    /// (TASK13): в read-only режиме поллер записей не делает — счётчик = 0.
    #[must_use]
    pub fn write_requests(&self) -> u64 {
        self.write_count.load(Ordering::Relaxed)
    }

    /// Остановить имитатор (закрыть listener и дождаться потока).
    pub fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MockPlc {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cip::{
        build_read_tag_request, encode_symbolic_segment, encode_tag_path, encode_write_tag_request,
        CipDataType,
    };

    #[test]
    fn lreal_array_formula_and_override() {
        let bytes = lreal_array(4, None);
        assert_eq!(bytes.len(), 32);
        // i * 0.125 + 1.0
        assert_eq!(f64::from_le_bytes(bytes[0..8].try_into().unwrap()), 1.0);
        assert_eq!(f64::from_le_bytes(bytes[8..16].try_into().unwrap()), 1.125);
        assert_eq!(f64::from_le_bytes(bytes[24..32].try_into().unwrap()), 1.375);

        let bytes = lreal_array(3, Some(42.0));
        assert_eq!(f64::from_le_bytes(bytes[0..8].try_into().unwrap()), 42.0);
        assert_eq!(f64::from_le_bytes(bytes[8..16].try_into().unwrap()), 1.125);
    }

    #[test]
    fn list_identity_body_is_50_bytes_nx102() {
        let body = list_identity_body();
        assert_eq!(body.len(), 50);
        assert_eq!(&body[2..4], &0x000Cu16.to_le_bytes());
        assert_eq!(&body[39..49], b"NX102-1200");
        assert_eq!(body[30], 2);
        assert_eq!(body[31], 9);
    }

    #[test]
    fn parse_cip_path_chunk_and_indices() {
        // AxisStatus chunk: 91 0A "AxisStatus" 80 03 EC 01 00 00 EC 01
        let mut path = vec![0x91, 0x0A];
        path.extend_from_slice(b"AxisStatus");
        path.extend_from_slice(&[0x80, 0x03, 0xEC, 0x01, 0x00, 0x00, 0xEC, 0x01]);
        let parsed = parse_cip_path(&path).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("AxisStatus"));
        assert_eq!(parsed.chunk, Some((492, 492)));
        assert!(parsed.indices.is_empty());

        // ParSettings[3][19]: 91 0B "ParSettings" 00 28 03 28 13
        let mut path = vec![0x91, 0x0B];
        path.extend_from_slice(b"ParSettings");
        path.push(0x00);
        path.extend_from_slice(&[0x28, 0x03, 0x28, 0x13]);
        let parsed = parse_cip_path(&path).unwrap();
        assert_eq!(parsed.name.as_deref(), Some("ParSettings"));
        assert_eq!(parsed.indices, vec![3, 19]);
        assert_eq!(parsed.chunk, None);

        // 16-битный индекс: 29 00 2C 01 = 300
        let path = [0x91, 0x02, b'a', b'b', 0x29, 0x00, 0x2C, 0x01];
        let parsed = parse_cip_path(&path).unwrap();
        assert_eq!(parsed.indices, vec![300]);

        // Мусорный сегмент -> ошибка.
        let path = [0x91, 0x02, b'a', b'b', 0x7F];
        assert!(parse_cip_path(&path).is_err());
    }

    #[test]
    fn metadata_table_has_pcap_n_values() {
        let find = |tag: &str| {
            METADATA_NN
                .iter()
                .find(|(t, _)| *t == tag)
                .map(|(_, nn)| *nn)
        };
        assert_eq!(find("AxisStatus"), Some(0x09));
        assert_eq!(find("BukumData"), Some(0x15));
        assert_eq!(find("ParSettings"), Some(0x63));
        assert_eq!(find("Settings"), Some(0xDF));
        assert_eq!(find("Selections"), Some(0xD1));
        assert_eq!(find("StartEN_psw"), Some(0x8E));
        assert_eq!(find("ToplamBoruBoyu"), Some(0xE8));
        assert_eq!(find("CarpmaDurum"), Some(0xBB));
        assert_eq!(find("gun"), Some(0x1F));
        assert_eq!(find("ay"), Some(0x115));
        assert_eq!(find("bugun"), Some(0x3E));
        assert_eq!(find("ParSelections"), Some(0x18));
        assert_eq!(find("yil"), None);
    }

    #[test]
    fn build_db_sizes_and_overrides() {
        let db = build_db((32, 5));
        assert_eq!(db.arrays[TAG_AXIS_STATUS].len(), 800);
        assert_eq!(db.arrays[TAG_PAR_SETTINGS].len(), 1600);
        assert_eq!(db.arrays[TAG_SETTINGS].len(), 3200);
        assert_eq!(db.arrays[TAG_BUKUM_DATA].len(), 8000);
        assert_eq!(db.arrays[TAG_MANUAL_SETTINGS].len(), 32 * 5 * 8);
        assert_eq!(db.dims[TAG_BUKUM_DATA], (50, 20));

        let first =
            |name: &str| -> f64 { f64::from_le_bytes(db.arrays[name][0..8].try_into().unwrap()) };
        assert_eq!(first(TAG_AXIS_STATUS), 2800.001008893298);
        assert_eq!(first(TAG_PAR_SETTINGS), 749.0);
        assert_eq!(first(TAG_SETTINGS), 411.95);
        assert_eq!(first(TAG_BUKUM_DATA), 1.0);
        assert_eq!(first(TAG_MANUAL_SETTINGS), 130.0);
        // Формула для остальных элементов.
        assert_eq!(
            f64::from_le_bytes(db.arrays[TAG_AXIS_STATUS][8..16].try_into().unwrap()),
            1.125
        );

        assert_eq!(db.scalars.len(), 18); // 15 скаляров + 3 BOOL[32]
        assert!(matches!(
            db.scalars[TAG_SELECTIONS],
            Scalar::Bool32(0x0080_02AE)
        ));
    }

    /// TASK18: `apply_initial_arrays` перетирает базовые ячейки 2D-массива
    /// (программа рецепта в `BukumData`), игнорирует неизвестные теги и
    /// несовпадение длины (не паникует).
    #[test]
    fn initial_arrays_replace_base_cells() {
        let mut db = build_db((32, 5));
        let cols = db.dims[TAG_BUKUM_DATA].1;
        let len = db.arrays[TAG_BUKUM_DATA].len();
        // Программа с единственной ненулевой ячейкой (3, 7) = 42.0.
        let mut program = vec![0u8; len];
        let off = (3 * cols + 7) * 8;
        program[off..off + 8].copy_from_slice(&42.0f64.to_le_bytes());

        apply_initial_arrays(&mut db, &[(TAG_BUKUM_DATA.to_owned(), program)]);

        let base = &db.arrays[TAG_BUKUM_DATA];
        assert_eq!(
            f64::from_le_bytes(base[off..off + 8].try_into().unwrap()),
            42.0
        );
        // Базовая формула больше не действует: ячейка вне инъекции — нуль.
        assert_eq!(
            f64::from_le_bytes(base[0..8].try_into().unwrap()),
            0.0,
            "вне инъекции ячейка должна быть нулевой"
        );

        // Неизвестный тег и несовпадение длины — молча игнорируются.
        apply_initial_arrays(
            &mut db,
            &[
                ("NoSuchTag".to_owned(), vec![0u8; 8]),
                (TAG_BUKUM_DATA.to_owned(), vec![0u8; 3]),
            ],
        );
        assert_eq!(
            f64::from_le_bytes(db.arrays[TAG_BUKUM_DATA][0..8].try_into().unwrap()),
            0.0
        );
    }

    #[test]
    fn cip_read_reply_layout() {
        let reply = cip_read_reply(DT_LREAL, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&reply[0..4], &[0xCC, 0x00, 0x00, 0x00]);
        assert_eq!(&reply[4..6], &DT_LREAL.to_le_bytes());
        assert_eq!(reply.len(), 14);
    }

    // --- Динамический сценарий (TASK11) ---

    /// Сравнение f64 с допуском (без `==`/`!=` у float).
    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn dynamic_schedule_is_deterministic() {
        let options = MockOptions {
            dynamic: true,
            ..MockOptions::default()
        };

        // AktifAdim: шаг каждый 5-й запрос; последовательность при 20
        // запросах повторяема (два вычисления совпадают).
        let first: Vec<i16> = (0..20).map(|n| dynamic_aktif_adim(n, &options)).collect();
        let second: Vec<i16> = (0..20).map(|n| dynamic_aktif_adim(n, &options)).collect();
        assert_eq!(first, second);
        assert_eq!(
            first,
            vec![0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3]
        );

        // Adim_Bukum чередуется по шагам.
        assert!(!dynamic_adim_bukum(0, &options));
        assert!(dynamic_adim_bukum(5, &options));
        assert!(!dynamic_adim_bukum(10, &options));
        assert!(dynamic_adim_bukum(15, &options));

        // Selections: биты 0..2 переключаются каждые 8 запросов, остальные
        // биты маски сохраняются.
        assert_eq!(dynamic_selections_mask(0, &options), SELECTIONS_MASK);
        assert_eq!(dynamic_selections_mask(7, &options), SELECTIONS_MASK);
        assert_eq!(
            dynamic_selections_mask(8, &options),
            SELECTIONS_MASK ^ SELECTIONS_TOGGLE_MASK
        );
        assert_eq!(dynamic_selections_mask(16, &options), SELECTIONS_MASK);
        assert_eq!(
            dynamic_selections_mask(8, &options) & !SELECTIONS_TOGGLE_MASK,
            SELECTIONS_MASK & !SELECTIONS_TOGGLE_MASK
        );
    }

    #[test]
    fn dynamic_axis_cells_row9_and_oscillation() {
        let options = MockOptions {
            dynamic: true,
            ..MockOptions::default()
        };

        // (9,4) — счётчик шагов: +1 каждые 5 запросов.
        assert!(approx_eq(dynamic_axis_cell(0, 9, 4, 0.0, &options), 0.0));
        assert!(approx_eq(dynamic_axis_cell(4, 9, 4, 0.0, &options), 0.0));
        assert!(approx_eq(dynamic_axis_cell(5, 9, 4, 0.0, &options), 1.0));
        assert!(approx_eq(dynamic_axis_cell(19, 9, 4, 0.0, &options), 3.0));

        // (9,5) — «время цикла»: 30 с на шаг.
        assert!(approx_eq(dynamic_axis_cell(0, 9, 5, 0.0, &options), 30.0));
        assert!(approx_eq(dynamic_axis_cell(5, 9, 5, 0.0, &options), 60.0));

        // (9,1) — статус: меняется с шагом.
        assert!(approx_eq(dynamic_axis_cell(0, 9, 1, 0.0, &options), 0.0));
        assert!(approx_eq(dynamic_axis_cell(5, 9, 1, 0.0, &options), 1.0));

        // Столбцы 0..2 (кроме (9,1)) — плавные колебания в пределах
        // base ± амплитуда; соседние запросы дают разные значения.
        let cell = dynamic_axis_cell(7, 3, 1, 100.0, &options);
        assert!((cell - 100.0).abs() <= options.axis_oscillation_amplitude + 1e-9);
        let next = dynamic_axis_cell(8, 3, 1, 100.0, &options);
        assert!((cell - next).abs() > 1e-9);

        // Столбец 3 — статический base (вне диапазона 0..2).
        assert!(approx_eq(
            dynamic_axis_cell(7, 3, 3, 100.0, &options),
            100.0
        ));
    }

    #[test]
    fn dynamic_axis_status_bytes_shape() {
        let options = MockOptions {
            dynamic: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let base = &db.arrays[TAG_AXIS_STATUS];

        let bytes = dynamic_axis_status_bytes(11, base, &options);
        assert_eq!(bytes.len(), base.len());
        // Детерминизм: тот же запрос -> те же байты.
        assert_eq!(bytes, dynamic_axis_status_bytes(11, base, &options));
        // Ячейка (3,5): столбец 3 — статический base.
        let idx = 3 * AXIS_STATUS_COLS + 5;
        assert_eq!(&bytes[idx * 8..idx * 8 + 8], &base[idx * 8..idx * 8 + 8]);
        // Ячейка (0,0): колебания — отличаются от base.
        assert_ne!(&bytes[0..8], &base[0..8]);
    }

    #[test]
    fn dynamic_handler_sequence_reproducible() {
        // Два независимых эмулятора (db + счётчик) с одной последовательностью
        // из 20 запросов AktifAdim -> идентичные CIP-ответы.
        let options = MockOptions {
            dynamic: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let request = build_read_tag_request(&encode_symbolic_segment(TAG_AKTIF_ADIM), 1);
        let run = || {
            let counter = AtomicU32::new(0);
            let writes = AtomicU64::new(0);
            let mut probed = HashSet::new();
            (0..20)
                .map(|_| {
                    handle_cip_request(&request, &db, &options, &mut probed, &counter, &writes)
                })
                .collect::<Vec<_>>()
        };
        let first = run();
        let second = run();
        assert_eq!(first, second);

        // Последовательность действительно динамическая: первый запрос даёт
        // шаг 0, последний (n = 19) — шаг 3.
        let step = |reply: &[u8]| i16::from_le_bytes([reply[6], reply[7]]);
        assert_eq!(step(&first[0]), 0);
        assert_eq!(step(&first[19]), 3);
    }

    #[test]
    fn write_service_counter_counts_only_writes() {
        // TASK13: счётчик записей (`0x4D`/`0x53`) — инкремент только на
        // сервис записи; чтения его не трогают.
        let options = MockOptions {
            dynamic: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let request_counter = AtomicU32::new(0);
        let write_counter = AtomicU64::new(0);
        let mut probed = HashSet::new();

        // Чтение: счётчик записей не растёт.
        let read_req = build_read_tag_request(&encode_symbolic_segment(TAG_AKTIF_ADIM), 1);
        handle_cip_request(
            &read_req,
            &db,
            &options,
            &mut probed,
            &request_counter,
            &write_counter,
        );
        assert_eq!(write_counter.load(Ordering::Relaxed), 0);

        // Запись 0x4D/0x53: ответ 0x08 (service not supported), счётчик +1.
        for service in [SVC_WRITE_TAG, SVC_WRITE_TAG_FRAGMENTED] {
            let reply = handle_cip_request(
                &[service, 0x00, 0x00, 0x00],
                &db,
                &options,
                &mut probed,
                &request_counter,
                &write_counter,
            );
            assert_eq!(reply[0], service.wrapping_add(0x80));
            // Раскладка NX102: [0]=svc|0x80, [1]=reserved, [2]=general_status.
            assert_eq!(reply[2], ST_SERVICE_NOT_SUPPORTED);
        }
        assert_eq!(write_counter.load(Ordering::Relaxed), 2);
    }

    // --- TASK15: приём записей (accept_writes) ---

    /// Собирает запрос поэлементной записи `0x4D` (формат PCAP).
    fn write_request(name: &str, indices: &[u16], value: WriteValue) -> Vec<u8> {
        let path = encode_tag_path(name, indices);
        encode_write_tag_request(&path, value.data_type(), &value.to_bytes())
    }

    /// Вызов обработчика с фиксированным состоянием (тесты записи).
    fn call_with(
        cip: &[u8],
        db: &MockDb,
        options: &MockOptions,
        probed: &mut HashSet<String>,
        counter: &AtomicU32,
        writes: &AtomicU64,
    ) -> Vec<u8> {
        handle_cip_request(cip, db, options, probed, counter, writes)
    }

    #[test]
    fn write_tag_accepted_and_echoed_on_reads() {
        let options = MockOptions {
            accept_writes: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let counter = AtomicU32::new(0);
        let writes = AtomicU64::new(0);
        let mut probed = HashSet::new();
        let mut call = |cip: &[u8]| call_with(cip, &db, &options, &mut probed, &counter, &writes);

        // 1. Скаляр `Adim_Bukum = true` (BOOL): запись принята, чтение эхоит.
        let reply = call(&write_request(TAG_ADIM_BUKUM, &[], WriteValue::Bool(true)));
        assert_eq!(reply, vec![0xCD, 0x00, ST_OK, 0x00]);
        let reply = call(&build_read_tag_request(
            &encode_symbolic_segment(TAG_ADIM_BUKUM),
            1,
        ));
        assert_eq!(reply[0], 0xCC);
        assert_ne!(reply[6], 0, "Adim_Bukum должен эхоить true");

        // 2. Ячейка `AxisStatus[9][4] = 0.0` (LREAL): базовое значение было
        //    94*0.125+1 = 12.75 -> после записи чтение возвращает 0.0.
        let reply = call(&write_request(
            TAG_AXIS_STATUS,
            &[9, 4],
            WriteValue::Lreal(0.0),
        ));
        assert_eq!(reply, vec![0xCD, 0x00, ST_OK, 0x00]);
        let reply = call(&build_read_tag_request(
            &encode_tag_path(TAG_AXIS_STATUS, &[9, 4]),
            1,
        ));
        let value = f64::from_le_bytes(reply[6..14].try_into().unwrap());
        assert_eq!(value, 0.0);

        // 3. Бит `Selections[0]` (BOOL[32]): базовая маска 0x008002AE (бит 0 = 0);
        //    запись ставит бит, остальные сохраняются.
        let reply = call(&write_request(TAG_SELECTIONS, &[0], WriteValue::Bool(true)));
        assert_eq!(reply, vec![0xCD, 0x00, ST_OK, 0x00]);
        let reply = call(&build_read_tag_request(
            &encode_symbolic_segment(TAG_SELECTIONS),
            1,
        ));
        let mask = u32::from_le_bytes(reply[6..10].try_into().unwrap());
        assert_eq!(mask, 0x0080_02AF);
        assert_ne!(mask & (1 << 23), 0, "старшие биты маски сохранены");

        // 4. Счётчик записей (TASK13): учтены все 3 попытки.
        assert_eq!(writes.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn write_tag_rejected_without_accept_writes() {
        // Дефолт (accept_writes = false): запись отвергается 0x08, значение
        // не меняется — поведение TASK13 сохранено.
        let options = MockOptions::default();
        let db = build_db((32, 5));
        let counter = AtomicU32::new(0);
        let writes = AtomicU64::new(0);
        let mut probed = HashSet::new();
        let mut call = |cip: &[u8]| call_with(cip, &db, &options, &mut probed, &counter, &writes);

        let reply = call(&write_request(TAG_ADIM_BUKUM, &[], WriteValue::Bool(true)));
        assert_eq!(reply, vec![0xCD, 0x00, ST_SERVICE_NOT_SUPPORTED, 0x00]);
        // Значение не изменилось (базовый false).
        let reply = call(&build_read_tag_request(
            &encode_symbolic_segment(TAG_ADIM_BUKUM),
            1,
        ));
        assert_eq!(reply[6], 0);

        // `0x53` (чанковая запись) не принимается никогда — даже при
        // accept_writes = true (формат не подтверждён PCAP).
        let options = MockOptions {
            accept_writes: true,
            ..MockOptions::default()
        };
        let reply = call_with(
            &[SVC_WRITE_TAG_FRAGMENTED, 0x00, 0x00, 0x00],
            &db,
            &options,
            &mut probed,
            &counter,
            &writes,
        );
        assert_eq!(reply, vec![0xD3, 0x00, ST_SERVICE_NOT_SUPPORTED, 0x00]);
    }

    #[test]
    fn write_tag_malformed_errors() {
        let options = MockOptions {
            accept_writes: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let counter = AtomicU32::new(0);
        let writes = AtomicU64::new(0);
        let mut probed = HashSet::new();
        let mut call = |cip: &[u8]| call_with(cip, &db, &options, &mut probed, &counter, &writes);

        let unknown = vec![0xCD, 0x00, ST_PATH_DESTINATION_UNKNOWN, 0x00];

        // Пустой путь.
        assert_eq!(call(&[SVC_WRITE_TAG, 0x00, 0x00, 0x00]), unknown);
        // Неизвестный тег.
        assert_eq!(
            call(&write_request(
                "NonexistentTag",
                &[],
                WriteValue::Bool(true)
            )),
            unknown
        );
        // Выход за границы 2D-массива.
        assert_eq!(
            call(&write_request(
                TAG_AXIS_STATUS,
                &[10, 0],
                WriteValue::Lreal(1.0)
            )),
            unknown
        );
        // Несовпадение типа значения и тега (LREAL -> BOOL-скаляр).
        assert_eq!(
            call(&write_request(TAG_ADIM_BUKUM, &[], WriteValue::Lreal(1.0))),
            unknown
        );
        // Число элементов != 1 (поэлементная запись — единственный режим).
        let path = encode_tag_path(TAG_ADIM_BUKUM, &[]);
        let mut request = encode_write_tag_request(&path, CipDataType::Bool, &[0x01, 0x00]);
        let count_offset = 2 + path.len() + 2;
        request[count_offset] = 0x02;
        assert_eq!(call(&request), unknown);
        // Индекс >= 32 у BOOL[32].
        assert_eq!(
            call(&write_request(
                TAG_SELECTIONS,
                &[32],
                WriteValue::Bool(true)
            )),
            unknown
        );
    }

    #[test]
    fn written_values_override_dynamic_schedule() {
        // Динамический сценарий + accept_writes: записанное значение имеет
        // приоритет над расписанием; детерминизм последовательностей сохранён.
        let options = MockOptions {
            dynamic: true,
            accept_writes: true,
            ..MockOptions::default()
        };
        let db = build_db((32, 5));
        let counter = AtomicU32::new(0);
        let writes = AtomicU64::new(0);
        let mut probed = HashSet::new();
        let mut call = |cip: &[u8]| call_with(cip, &db, &options, &mut probed, &counter, &writes);

        // Без записи Adim_Bukum чередуется по шагам (запрос 0 -> false).
        let read = build_read_tag_request(&encode_symbolic_segment(TAG_ADIM_BUKUM), 1);
        assert_eq!(call(&read)[6], 0);
        // Запись true -> subsequent reads эхоят true (расписание переопределено).
        call(&write_request(TAG_ADIM_BUKUM, &[], WriteValue::Bool(true)));
        for _ in 0..3 {
            assert_eq!(call(&read)[6], 1);
        }
        // Две независимые базы с одинаковой последовательностью (запись +
        // чтения) дают идентичные ответы.
        let run = || {
            let db = build_db((32, 5));
            let counter = AtomicU32::new(0);
            let writes = AtomicU64::new(0);
            let mut probed = HashSet::new();
            [
                call_with(&read, &db, &options, &mut probed, &counter, &writes),
                call_with(
                    &write_request(TAG_ADIM_BUKUM, &[], WriteValue::Bool(true)),
                    &db,
                    &options,
                    &mut probed,
                    &counter,
                    &writes,
                ),
                call_with(&read, &db, &options, &mut probed, &counter, &writes),
            ]
        };
        assert_eq!(run(), run());
    }
}
