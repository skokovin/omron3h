//! CIP (Common Industrial Protocol): адресация тегов NX102-1200, сервисы
//! чтения и (с TASK15) коды записи.
//!
//! Порт из `omron_test/src/cip.rs` с изменениями TASK1:
//! - добавлен сегмент `0x80 0x03` (чанковое чтение со смещением) и
//!   [`read_bytes_chunked`];
//! - добавлен сервис метаданных тега `0x4B` ([`read_tag_metadata`]);
//! - мёртвый Read Tag Fragmented (`0x52` — NX102 rev 2.9 отвечает статусом
//!   `0x08` Service not supported, чанки идут через `0x4C + 80 03`);
//! - коды типов дополнены `Udint (0x00C8)` и `Word (0x00D2)` (живой probe_log).
//!
//! Запись (TASK15, по явному разрешению таска; правило 8 `AGENTS.md`
//! соблюдается — поллер [`crate::poller`] остаётся строго READ-ONLY):
//! - сервис Write Tag `0x4D` — [`encode_write_tag_request`]/[`parse_write_reply`]/
//!   [`write_tag`], поэлементный (формат подтверждён PCAP: заголовок
//!   `[0x4D, path_words, path, data_type u16 LE, 0x0001 u16 LE, value]`,
//!   ответ `CD 00 00 00`);
//! - запись в mock-plc включается только опцией `accept_writes`
//!   ([`crate::mock_plc::MockOptions`], дефолт `false` — старое поведение
//!   отвержения `0x08` сохранено).
//!
//! Все многобайтные поля — little-endian. Сегменты CIP-пути:
//! - `0x91` — ANSI Extended Symbolic: `[0x91, len, ascii..., 0x00 если len нечётно]`;
//! - `0x28`/`0x29` — Element ID на индекс массива: 8-битный (`idx <= 255`) и
//!   16-битный (`0x29, 0x00, idx_le_lo, idx_le_hi`);
//! - `0x80 0x03` — чанк чтения (проверено по PCAP): `[0x80, 0x03, offset u32 LE,
//!   chunk_len u16 LE]` (8 байт; 3 слова пути).
//!
//! Формат запроса чтения чанком (из дампа, байт-в-байт):
//! `4C <path_words> 91 <len> <name> [00] 80 03 <off u32 LE> <chunk u16 LE> 01 00`.
//! Формат ответа (все чанки, включая continuation): `CC 00 00 00 <data_type u16 LE> <data>`
//! — поля pathsize+path отсутствуют (pathsize = 0).

use crate::eip::{EipClient, EipError};
use thiserror::Error;

/// Код сервиса CIP: Read Tag.
pub const SERVICE_READ_TAG: u8 = 0x4C;
/// Код сервиса CIP: Read Tag Metadata (Omron; запрос `4B 02 20 6A 24 00 ...`).
pub const SERVICE_READ_TAG_METADATA: u8 = 0x4B;
/// Код сервиса CIP: Write Tag (поэлементная запись; TASK15, формат PCAP).
pub const SERVICE_WRITE_TAG: u8 = 0x4D;
/// Код ответа на запись (сервис | `0x80`): `CD`.
pub const SERVICE_WRITE_TAG_REPLY: u8 = 0xCD;
/// Число записываемых элементов в поэлементной записи (PCAP: слово `01 00`
/// после типа данных во всех записях дампа).
pub const WRITE_ELEMENT_COUNT: u16 = 1;

/// Код общего статуса CIP: успех.
pub const STATUS_SUCCESS: u8 = 0x00;
/// Код общего статуса CIP: путь/атрибут недоступен (границы массива, нет тега).
pub const STATUS_PATH_DESTINATION_UNKNOWN: u8 = 0x05;
/// Код общего статуса CIP: сервис не поддерживается (`0x52` на NX102 rev 2.9,
/// а также любые `0x4D`/`0x53` в mock-plc).
pub const STATUS_SERVICE_NOT_SUPPORTED: u8 = 0x08;

/// Сегмент пути: ANSI Extended Symbolic (`0x91`).
pub const SEGMENT_ANSI_SYMBOLIC: u8 = 0x91;
/// Сегмент пути: Element ID, 8-битный индекс (`0x28`).
pub const SEGMENT_ELEMENT_8: u8 = 0x28;
/// Сегмент пути: Element ID, 16-битный индекс (`0x29`).
pub const SEGMENT_ELEMENT_16: u8 = 0x29;
/// Сегмент пути: чанк чтения, тип (`0x80`).
pub const SEGMENT_CHUNK_TYPE: u8 = 0x80;
/// Сегмент пути: чанк чтения, размер (`0x03`).
pub const SEGMENT_CHUNK_SIZE: u8 = 0x03;

/// Размер чанка чтения по умолчанию, байт (из PCAP: `EC 01` = 492).
///
/// ВАЖНО: 492 не кратно 8 — чанк режет `LREAL` посередине; склеивать нужно
/// все сырые байты и декодировать только после проверки итоговой длины.
pub const DEFAULT_CHUNK_SIZE: usize = 492;

/// Защита: максимум чанков на одно чтение (`BukumData` 8000 B -> 17 чанков).
pub const MAX_CHUNKS: usize = 64;

/// Фиксированные байты запроса метаданных после сервиса: `02 20 6A 24 00`
/// (константа во всех 395 запросах `0x4B` из PCAP).
pub const METADATA_PREFIX: [u8; 5] = [0x02, 0x20, 0x6A, 0x24, 0x00];

/// Типизированные ошибки CIP-модуля.
#[derive(Debug, Error)]
pub enum CipError {
    /// Короткий ответ CIP со статусом ошибки: `general_status` + слова
    /// `additional_status`.
    #[error("CIP status error: general_status={general_status:#04X}, additional_status={additional_status:?}")]
    Status {
        /// Код общего статуса CIP.
        general_status: u8,
        /// Слова дополнительного статуса.
        additional_status: Vec<u16>,
    },

    /// Несоответствие размера буфера (короткий ответ, нецелое число элементов
    /// декодируемого типа или чанк короче запрошенного).
    #[error("short buffer: need at least {expected} bytes, got {actual}")]
    ShortBuffer {
        /// Минимально необходимый размер.
        expected: usize,
        /// Фактический размер.
        actual: usize,
    },

    /// Превышен лимит числа чанков при потоковом чтении.
    #[error("chunk limit exceeded: {max} chunks")]
    ChunkLimitExceeded {
        /// Защита: максимум чанков на одно чтение.
        max: usize,
    },

    /// Пустой ответ чанка (защита от зацикливания/потери данных).
    #[error("empty chunk response: no data returned")]
    EmptyResponse,

    /// Нарушен формат данных (неожиданная раскладка ответа).
    #[error("invalid format: {0}")]
    InvalidFormat(String),

    /// Ошибка транспорта EtherNet/IP (см. [`EipError`]).
    #[error("transport error: {0}")]
    Transport(#[from] EipError),
}

/// Тип данных CIP из ответа чтения.
///
/// Коды типов (PCAP + живой probe_log NX102-1200): BOOL `0x00C1`, SINT `0x00C2`,
/// INT `0x00C3`, DINT `0x00C4`, UDINT `0x00C8`, REAL `0x00CA`, LREAL `0x00CB`,
/// WORD `0x00D2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CipDataType {
    /// BOOL (`0x00C1`).
    Bool,
    /// SINT (`0x00C2`).
    Sint,
    /// INT (`0x00C3`).
    Int,
    /// DINT (`0x00C4`).
    Dint,
    /// UDINT (`0x00C8`).
    Udint,
    /// REAL (`0x00CA`).
    Real,
    /// LREAL (`0x00CB`).
    Lreal,
    /// WORD (`0x00D2`).
    Word,
    /// Прочой (неизвестный) код типа.
    Unknown(u16),
}

impl CipDataType {
    /// Преобразует сырой код типа CIP в вариант перечисления.
    #[must_use]
    pub fn from_code(code: u16) -> Self {
        match code {
            0x00C1 => Self::Bool,
            0x00C2 => Self::Sint,
            0x00C3 => Self::Int,
            0x00C4 => Self::Dint,
            0x00C8 => Self::Udint,
            0x00CA => Self::Real,
            0x00CB => Self::Lreal,
            0x00D2 => Self::Word,
            other => Self::Unknown(other),
        }
    }

    /// Сырой код типа CIP.
    #[must_use]
    pub fn code(self) -> u16 {
        match self {
            Self::Bool => 0x00C1,
            Self::Sint => 0x00C2,
            Self::Int => 0x00C3,
            Self::Dint => 0x00C4,
            Self::Udint => 0x00C8,
            Self::Real => 0x00CA,
            Self::Lreal => 0x00CB,
            Self::Word => 0x00D2,
            Self::Unknown(code) => code,
        }
    }

    /// Человекочитаемое имя типа.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "BOOL",
            Self::Sint => "SINT",
            Self::Int => "INT",
            Self::Dint => "DINT",
            Self::Udint => "UDINT",
            Self::Real => "REAL",
            Self::Lreal => "LREAL",
            Self::Word => "WORD",
            Self::Unknown(_) => "UNKNOWN",
        }
    }
}

/// Разобранный ответ CIP на запрос чтения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CipReply {
    /// Код сервиса ответа (запрос | `0x80`).
    pub reply_service: u8,
    /// Код общего статуса CIP (здесь всегда `0x00` — ошибки в
    /// [`CipError::Status`]).
    pub general_status: u8,
    /// Слова дополнительного статуса.
    pub additional_status: Vec<u16>,
    /// Тип данных прочитанного значения (None, если данных нет).
    pub data_type: Option<CipDataType>,
    /// Байты данных (уже без 2-байтового `data_type` и без path).
    pub data: Vec<u8>,
}

/// Кодирует ANSI Extended Symbolic Segment (`0x91`):
/// `[0x91, len as u8, ...ascii_bytes, 0x00 если len нечётно]`.
///
/// Имя тега — ASCII-строка длиной до 255 байт; при большей длине длина
/// насыщается до 255 и данные обрезаются (без паник).
#[must_use]
pub fn encode_symbolic_segment(name: &str) -> Vec<u8> {
    let bytes = name.as_bytes();
    let len = u8::try_from(bytes.len()).unwrap_or(u8::MAX);
    let mut buf = Vec::with_capacity(2 + usize::from(len) + usize::from(len % 2));
    buf.push(SEGMENT_ANSI_SYMBOLIC);
    buf.push(len);
    buf.extend_from_slice(&bytes[..usize::from(len)]);
    if !len.is_multiple_of(2) {
        buf.push(0x00); // выравнивание сегмента по 16-битным словам
    }
    buf
}

/// Кодирует Element ID сегмент: `0x28, idx` при `idx <= 255`, иначе
/// `0x29, 0x00, idx_le_lo, idx_le_hi` (как в `omron_test`).
#[must_use]
pub fn encode_element_segment(index: u16) -> Vec<u8> {
    if index <= u8::MAX as u16 {
        vec![SEGMENT_ELEMENT_8, index as u8]
    } else {
        let mut buf = vec![SEGMENT_ELEMENT_16, 0x00];
        buf.extend_from_slice(&index.to_le_bytes());
        buf
    }
}

/// Путь тега с индексами массива `[i][j]`: символьный сегмент `0x91` +
/// на каждый индекс Element ID (`0x28`/`0x29`).
#[must_use]
pub fn encode_tag_path(name: &str, indices: &[u16]) -> Vec<u8> {
    let mut path = encode_symbolic_segment(name);
    for &index in indices {
        path.extend_from_slice(&encode_element_segment(index));
    }
    path
}

/// Кодирует сегмент чанка чтения (`0x80 0x03`):
/// `[0x80, 0x03, offset u32 LE, chunk_len u16 LE]` (8 байт).
#[must_use]
pub fn encode_chunk_segment(offset: u32, chunk_len: u16) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8);
    buf.push(SEGMENT_CHUNK_TYPE);
    buf.push(SEGMENT_CHUNK_SIZE);
    buf.extend_from_slice(&offset.to_le_bytes());
    buf.extend_from_slice(&chunk_len.to_le_bytes());
    buf
}

/// Число 16-битных слов в CIP-пути (путь обязан быть чётным; насыщение до
/// `u8::MAX` при длине > 510 байт — для реальных путей недостижимо).
#[must_use]
pub fn path_size_words(path: &[u8]) -> u8 {
    u8::try_from(path.len() / 2).unwrap_or(u8::MAX)
}

/// Собирает запрос Read Tag (`0x4C`):
/// `[0x4C, (path.len()/2) as u8, ...path, element_count_le]`.
#[must_use]
pub fn build_read_tag_request(path: &[u8], element_count: u16) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + path.len());
    buf.push(SERVICE_READ_TAG);
    buf.push(path_size_words(path));
    buf.extend_from_slice(path);
    buf.extend_from_slice(&element_count.to_le_bytes());
    buf
}

/// Собирает запрос чтения чанком (`0x4C` + сегмент `0x80 0x03`), байт-в-байт
/// как в PCAP:
/// `4C <path_words> 91 <len> <name> [00] 80 03 <off u32 LE> <chunk u16 LE> 01 00`.
#[must_use]
pub fn build_read_chunked_request(name: &str, offset: u32, chunk_len: u16) -> Vec<u8> {
    let mut path = encode_symbolic_segment(name);
    path.extend_from_slice(&encode_chunk_segment(offset, chunk_len));
    build_read_tag_request(&path, 1)
}

/// Собирает запрос метаданных тега (`0x4B`):
/// `4B 02 20 6A 24 00 <len u16 LE> <name>` — имя **не** дополняется нулём
/// (подтверждено PCAP для `StartEN_psw` = 11 B).
#[must_use]
pub fn build_read_tag_metadata_request(name: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + name.len());
    buf.push(SERVICE_READ_TAG_METADATA);
    buf.extend_from_slice(&METADATA_PREFIX);
    let name_len = u16::try_from(name.len()).unwrap_or(u16::MAX);
    buf.extend_from_slice(&name_len.to_le_bytes());
    buf.extend_from_slice(name.as_bytes());
    buf
}

// ---------------------------------------------------------------------------
// Запись тега (0x4D) — TASK15
// ---------------------------------------------------------------------------

/// Значение для поэлементной записи тега (типы PCAP: BOOL `C1`, INT `C3`,
/// LREAL `CB`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WriteValue {
    /// BOOL (`Adim_Bukum`, элементы `Selections`): на проводе — 2 байта.
    Bool(bool),
    /// INT (i16 LE).
    Int(i16),
    /// LREAL (f64 LE).
    Lreal(f64),
}

impl WriteValue {
    /// Код типа данных CIP для значения.
    #[must_use]
    pub const fn data_type(self) -> CipDataType {
        match self {
            Self::Bool(_) => CipDataType::Bool,
            Self::Int(_) => CipDataType::Int,
            Self::Lreal(_) => CipDataType::Lreal,
        }
    }

    /// Сырые байты значения (после типа и числа элементов).
    ///
    /// BOOL — 2 байта `[значение, 0x00]` (на проводе BOOL-данные всегда по
    /// 2 байта: подтверждено чтением `Adim_Bukum` и записью `StartEN_psw`
    /// в PCAP); INT — i16 LE; LREAL — f64 LE.
    #[must_use]
    pub fn to_bytes(self) -> Vec<u8> {
        match self {
            Self::Bool(v) => vec![u8::from(v), 0x00],
            Self::Int(v) => v.to_le_bytes().to_vec(),
            Self::Lreal(v) => v.to_le_bytes().to_vec(),
        }
    }
}

/// Кодирует запрос записи тега (`0x4D`) с явным числом элементов.
///
/// Формат тот же, что [`encode_write_tag_request`], но слово после типа
/// данных — [`count`]: для поэлементной записи = 1 ([`WRITE_ELEMENT_COUNT`]),
/// для чанковой записи (TASK17, стратегия A) = `chunk_len / 8` LREAL:
/// `[0x4D, path_words, path..., data_type u16 LE, count u16 LE, value...]`.
#[must_use]
pub fn encode_write_tag_request_counted(
    path: &[u8],
    data_type: CipDataType,
    count: u16,
    value: &[u8],
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(6 + path.len() + value.len());
    buf.push(SERVICE_WRITE_TAG);
    buf.push(path_size_words(path));
    buf.extend_from_slice(path);
    buf.extend_from_slice(&data_type.code().to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(value);
    buf
}

/// Кодирует запрос записи тега (`0x4D`) байт-в-байт по формату PCAP
/// (поэлементная запись):
///
/// `[0x4D, path_words, path..., data_type u16 LE, 0x0001 u16 LE, value...]`
///
/// Примеры из дампа (`omron_test/agents/PCAP/enip_raw.txt`):
/// - `StartEN_psw` (BOOL): `4D07 910B "StartEN_psw" 00 C100 0100 0100`;
/// - `gun` (LREAL): `4D03 9103 "gun" 00 CB00 0100 <8 B 111.0>`;
/// - элемент `BukumData[0][0]` (LREAL): `4D08 9109 "BukumData" 00 2800 2800
///   CB00 0100 <8 B 1.0>`.
///
/// Слово `01 00` после типа данных — число записываемых элементов
/// ([`WRITE_ELEMENT_COUNT`]; поэлементная запись всегда = 1).
#[must_use]
pub fn encode_write_tag_request(path: &[u8], data_type: CipDataType, value: &[u8]) -> Vec<u8> {
    encode_write_tag_request_counted(path, data_type, WRITE_ELEMENT_COUNT, value)
}

/// Разбирает ответ на запись тега: успех — `CD 00 00 00` (4 байта:
/// service `0xCD`, general_status, addl_size, path_size — все нулевые);
/// при `general_status != 0` — [`CipError::Status`] (в т.ч. `0x08` Service
/// not supported — mock-plc с `accept_writes = false` и NX102 на `0x53`).
pub fn parse_write_reply(raw: &[u8]) -> Result<(), CipError> {
    let reply = parse_cip_reply(raw)?;
    if reply.reply_service != SERVICE_WRITE_TAG_REPLY {
        return Err(CipError::InvalidFormat(format!(
            "write reply: expected service {SERVICE_WRITE_TAG_REPLY:#04X}, got {:#04X}",
            reply.reply_service
        )));
    }
    Ok(())
}

/// Пишет тег (поэлементная запись `0x4D`): путь из [`encode_tag_path`],
/// значение — [`WriteValue`]; возвращает [`CipError::Status`] при отказе
/// ПЛК (в т.ч. `0x08`, если запись не поддерживается).
pub fn write_tag(
    client: &mut EipClient,
    name: &str,
    indices: &[u16],
    value: WriteValue,
) -> Result<(), CipError> {
    let path = encode_tag_path(name, indices);
    let request = encode_write_tag_request(&path, value.data_type(), &value.to_bytes());
    let raw = client.send_rr_data(&request)?;
    parse_write_reply(&raw)
}

// ---------------------------------------------------------------------------
// Чанковая запись 0x4D (TASK17, стратегия A) и маска BOOL[32]
// ---------------------------------------------------------------------------

/// Строит CIP-путь чанковой записи: символьный сегмент + сегмент чанка
/// `0x80 0x03` (тот же сегмент, что в чанковом чтении; формат записи —
/// эмпирика MockPlc-стенда, RECIPE_LOAD_FLOW §11.2: PCAP дампа загрузки нет).
#[must_use]
pub fn build_write_chunk_path(name: &str, offset: u32, chunk_len: u16) -> Vec<u8> {
    let mut path = encode_symbolic_segment(name);
    path.extend_from_slice(&encode_chunk_segment(offset, chunk_len));
    path
}

/// Чанковая запись LREAL-кускового массива (`0x4D` + сегмент `0x80 0x03`):
/// `[path..., 0xCB 0x00, count u16 LE = data.len()/8, data...]`, где
/// `data.len()` — байты чанка (кратно 8, записываются по смещению `offset`).
///
/// Ошибки: `data` пуста/не кратна 8/не помещается в u16 — [`CipError::InvalidFormat`];
/// отказ ПЛК — [`CipError::Status`]; транспорт — [`CipError::Transport`].
pub fn write_tag_chunked(
    client: &mut EipClient,
    name: &str,
    offset: u32,
    data: &[u8],
) -> Result<(), CipError> {
    if data.is_empty() || !data.len().is_multiple_of(8) {
        return Err(CipError::InvalidFormat(format!(
            "write_tag_chunked: {name}: размер чанка {} не кратен 8 или пуст",
            data.len()
        )));
    }
    let count = u16::try_from(data.len() / 8)
        .map_err(|_| CipError::InvalidFormat("write_tag_chunked: чанк > 522120 B".to_owned()))?;
    let chunk_len = u16::try_from(data.len())
        .map_err(|_| CipError::InvalidFormat("write_tag_chunked: чанк > 65535 B".to_owned()))?;
    let path = build_write_chunk_path(name, offset, chunk_len);
    let request = encode_write_tag_request_counted(&path, CipDataType::Lreal, count, data);
    let raw = client.send_rr_data(&request)?;
    parse_write_reply(&raw)
}

/// Пишет маску `BOOL[32]` целиком (тег `Selections`, TASK17): заголовок
/// `[0x4D, path_words, 0x91..., 0xC1 0x00, 0x01 0x00]` + 4 байта маски u32 LE
/// (формат стенда: PCAP подтверждения записи маски не содержит — обкатка
/// на MockPlc, см. RECIPE_LOAD_FLOW §11.2 шаг 25).
pub fn write_bool32_mask(client: &mut EipClient, name: &str, mask: u32) -> Result<(), CipError> {
    let path = encode_symbolic_segment(name);
    let request =
        encode_write_tag_request_counted(&path, CipDataType::Bool, 1, &mask.to_le_bytes());
    let raw = client.send_rr_data(&request)?;
    parse_write_reply(&raw)
}

/// Разбирает ответ CIP по стандартной раскладке:
/// `[service|0x80, general_status, addl_size, addl..., path_size, path..., data]`.
///
/// На живом NX102-1200 в ответах `0xCC`/`0xCB` `path_size = 0` (path отсутствует —
/// подтверждено TASK1), данные идут сразу: `[data_type u16 LE, ...]`.
/// При `general_status != 0` возвращает [`CipError::Status`] (данные не читаются).
pub fn parse_cip_reply(raw: &[u8]) -> Result<CipReply, CipError> {
    // Раскладка ответа NX102 (CIP, ODVA vol.2, unconnected; подтверждено PCAP
    // `omron_test` и реальными ошибками `CC 00 05 00`, `CC 00 20 01 17 80`):
    // [0]=reply_service, [1]=reserved (0x00), [2]=general_status,
    // [3]=additional_status_size (в словах); поля path_size в ОТВЕТЕ нет —
    // данные идут сразу за шапкой.
    const MIN_HEADER: usize = 4;
    if raw.len() < MIN_HEADER {
        return Err(CipError::ShortBuffer {
            expected: MIN_HEADER,
            actual: raw.len(),
        });
    }
    let reply_service = raw[0];
    let general_status = raw[2];
    let additional_size_words = usize::from(raw[3]);
    let additional_end = MIN_HEADER + additional_size_words * 2;
    if raw.len() < additional_end {
        return Err(CipError::ShortBuffer {
            expected: additional_end,
            actual: raw.len(),
        });
    }
    let additional_status: Vec<u16> = raw[MIN_HEADER..additional_end]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u16::from_le_bytes(*word))
        .collect();
    if general_status != STATUS_SUCCESS {
        return Err(CipError::Status {
            general_status,
            additional_status,
        });
    }

    let rest = &raw[additional_end..];
    let (data_type, data) = if rest.len() >= 2 {
        let code = u16::from_le_bytes([rest[0], rest[1]]);
        (Some(CipDataType::from_code(code)), rest[2..].to_vec())
    } else {
        (None, rest.to_vec())
    };

    Ok(CipReply {
        reply_service,
        general_status,
        additional_status,
        data_type,
        data,
    })
}

/// Метаданные тега (ответ `0x4B`): `CB 00 00 00 6B 00 NN 00 NN 00 00 00`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagMetadata {
    /// Поле `NN` (u16 LE) — код из PCAP (например, `AxisStatus` = 0x09).
    pub nn: u16,
    /// Сырой байты ответа (диагностика).
    pub raw: Vec<u8>,
}

/// Читает метаданные тега (сервис `0x4B`).
///
/// Формат успешного ответа: `CB 00 00 00 6B 00 NN 00 NN 00 00 00` (12 B):
/// шапка NX102 (service, reserved, general_status, addl_size — все нули,
/// кроме service) + 8 байт данных: маркер `6B 00`, `NN` u16 LE (встречается
/// дважды) и два нулевых байта.
///
/// Ответы вида `CB 00 05 00` (как для тега `yil`, которого нет в таблице тегов
/// ПЛК) — [`CipError::InvalidFormat`]. В отличие от [`parse_cip_reply`] здесь
/// данные разбираются вручную: маркер `6B 00` НЕ является `data_type`.
pub fn read_tag_metadata(client: &mut EipClient, name: &str) -> Result<TagMetadata, CipError> {
    let request = build_read_tag_metadata_request(name);
    let raw = client.send_rr_data(&request)?;
    // Ответ об отсутствии метаданных тега (кейс `yil`, подтверждён PCAP:
    // `cb 00 05 00` — 4 B, без данных). Формат existente — 12 B.
    if raw.len() < 12 {
        return Err(CipError::InvalidFormat(format!(
            "metadata reply for {name:?}: tag has no metadata (raw {} B: {:02X?})",
            raw.len(),
            &raw[..raw.len().min(12)],
        )));
    }
    // Шапка (раскладка NX102): service 0xCB, reserved = 0, general_status = 0,
    // addl_size = 0.
    if raw[0] != 0xCB || raw[1] != 0x00 || raw[2] != STATUS_SUCCESS || raw[3] != 0x00 {
        return Err(CipError::InvalidFormat(format!(
            "metadata reply for {name:?}: unexpected header {:02X?} (raw {} B)",
            &raw[..4],
            raw.len(),
        )));
    }
    // Данные (8 B): маркер `6B 00`, NN u16 LE дважды, два нуля.
    let data = &raw[4..12];
    if data[0] != 0x6B || data[1] != 0x00 {
        return Err(CipError::InvalidFormat(format!(
            "metadata reply for {name:?}: unexpected data {:02X?} (raw {} B: {:02X?})",
            &data[..data.len().min(8)],
            raw.len(),
            &raw[..raw.len().min(16)],
        )));
    }
    Ok(TagMetadata {
        nn: u16::from_le_bytes([data[2], data[3]]),
        raw,
    })
}

/// Читает тег точечно (`[i][j]`): путь `0x91 + 0x28/0x29`, `count = 1`.
pub fn read_tag_element(
    client: &mut EipClient,
    name: &str,
    indices: &[u16],
) -> Result<CipReply, CipError> {
    let path = encode_tag_path(name, indices);
    let request = build_read_tag_request(&path, 1);
    let raw = client.send_rr_data(&request)?;
    parse_cip_reply(&raw)
}

/// Читает скалярный тег (без индексов): `0x4C`, `count = 1`.
pub fn read_tag_scalar(client: &mut EipClient, name: &str) -> Result<CipReply, CipError> {
    let path = encode_symbolic_segment(name);
    let request = build_read_tag_request(&path, 1);
    let raw = client.send_rr_data(&request)?;
    parse_cip_reply(&raw)
}

/// Читает весь блок байтами чанками по [`DEFAULT_CHUNK_SIZE`] (или `chunk_size`).
///
/// Цикл: `offset = 0, chunk, 2*chunk, ...`, последний чанк =
/// `min(chunk_size, total_bytes - offset)`. **Сначала склеиваются все сырые
/// байты** (чанк 492 не кратен 8 и режет `LREAL` посередине `f64`!), затем
/// проверяется итоговая длина == `total_bytes` — и только потом вызывающий код
/// декодирует массив (см. [`decode_lreal_slice`]).
///
/// Снятие 2-байтового `data_type`: по факту TASK1/PCAP он присутствует в КАЖДОМ
/// чанке (включая continuation) сразу после `CC 00 00 00` — его уже снимает
/// [`parse_cip_reply`].
///
/// Защиты: пустой чанк — [`CipError::EmptyResponse`]; превышение
/// [`MAX_CHUNKS`] — [`CipError::ChunkLimitExceeded`]; чанк короче запроса —
/// [`CipError::ShortBuffer`].
pub fn read_bytes_chunked(
    client: &mut EipClient,
    name: &str,
    total_bytes: usize,
    chunk_size: usize,
) -> Result<Vec<u8>, CipError> {
    if chunk_size == 0 {
        return Err(CipError::InvalidFormat(
            "read_bytes_chunked: chunk_size = 0".to_owned(),
        ));
    }
    let chunk_size = chunk_size.min(u16::MAX as usize);
    let mut data: Vec<u8> = Vec::with_capacity(total_bytes);
    let mut offset = 0usize;
    let mut chunks = 0usize;

    while offset < total_bytes {
        chunks += 1;
        if chunks > MAX_CHUNKS {
            return Err(CipError::ChunkLimitExceeded { max: MAX_CHUNKS });
        }
        let want = chunk_size.min(total_bytes - offset);
        let want_u16 = u16::try_from(want).map_err(|_| {
            CipError::InvalidFormat("read_bytes_chunked: chunk too large".to_owned())
        })?;
        let request = build_read_chunked_request(name, offset as u32, want_u16);
        let raw = client.send_rr_data(&request)?;
        let reply = parse_cip_reply(&raw)?;
        if reply.data.is_empty() {
            return Err(CipError::EmptyResponse);
        }
        if reply.data.len() != want {
            return Err(CipError::ShortBuffer {
                expected: want,
                actual: reply.data.len(),
            });
        }
        data.extend_from_slice(&reply.data);
        offset += want;
    }

    if data.len() != total_bytes {
        return Err(CipError::ShortBuffer {
            expected: total_bytes,
            actual: data.len(),
        });
    }
    Ok(data)
}

/// Декодирует скалярный BOOL (как `Adim_Bukum`): `bytes[0] != 0`.
pub fn decode_scalar_bool(bytes: &[u8]) -> Result<bool, CipError> {
    if bytes.is_empty() {
        return Err(CipError::ShortBuffer {
            expected: 1,
            actual: 0,
        });
    }
    Ok(bytes[0] != 0)
}

/// Декодирует `BOOL[32]` (как `Selections`/`ParSelections`/`ManualAxis`):
/// 4 байта LE `u32` -> `[bool; 32]`, бит `i` = `(mask >> i) & 1 != 0`.
///
/// Пример из PCAP: `AE 02 80 00` = `0x008002AE` -> биты `[1, 2, 3, 5, 7, 9, 23]`.
pub fn decode_bool32_mask(bytes: &[u8]) -> Result<[bool; 32], CipError> {
    if bytes.len() < 4 {
        return Err(CipError::ShortBuffer {
            expected: 4,
            actual: bytes.len(),
        });
    }
    let mask = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    Ok(std::array::from_fn(|i| (mask >> i) & 1 != 0))
}

/// Декодирует срез LREAL: по 8 байт LE на значение `f64`.
/// Длина, не кратная 8, — ошибка [`CipError::ShortBuffer`].
pub fn decode_lreal_slice(bytes: &[u8]) -> Result<Vec<f64>, CipError> {
    if !bytes.len().is_multiple_of(8) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(8) * 8,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect())
}

/// Декодирует срез INT: 2 байта LE на элемент (`i16`).
pub fn decode_int_slice(bytes: &[u8]) -> Result<Vec<i16>, CipError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(2) * 2,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| i16::from_le_bytes(*chunk))
        .collect())
}

/// Декодирует срез DINT: 4 байта LE на элемент (`i32`).
pub fn decode_dint_slice(bytes: &[u8]) -> Result<Vec<i32>, CipError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(4) * 4,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| i32::from_le_bytes(*chunk))
        .collect())
}

/// Декодирует срез SINT: 1 байт на элемент (`i8`, знаковый).
#[must_use]
pub fn decode_sint_slice(bytes: &[u8]) -> Vec<i8> {
    bytes.iter().map(|&byte| byte as i8).collect()
}

/// Декодирует срез REAL: 4 байта LE на элемент (`f32`).
pub fn decode_real_slice(bytes: &[u8]) -> Result<Vec<f32>, CipError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(4) * 4,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect())
}

/// Декодирует срез WORD: 2 байта LE на элемент (`u16`).
pub fn decode_word_slice(bytes: &[u8]) -> Result<Vec<u16>, CipError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(2) * 2,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect())
}

/// Декодирует срез UDINT: 4 байта LE на элемент (`u32`).
pub fn decode_udint_slice(bytes: &[u8]) -> Result<Vec<u32>, CipError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(CipError::ShortBuffer {
            expected: bytes.len().div_ceil(4) * 4,
            actual: bytes.len(),
        });
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn symbolic_segment_even_and_odd_names() {
        // "Settings" — 8 байт (чётная длина), pad не нужен.
        let segment = encode_symbolic_segment("Settings");
        let mut expected = vec![0x91, 0x08];
        expected.extend_from_slice(b"Settings");
        assert_eq!(segment, expected);
        assert_eq!(segment.len(), 10);

        // "ParSettings" — 11 байт (нечётная длина), в конце pad 0x00.
        let segment = encode_symbolic_segment("ParSettings");
        let mut expected = vec![0x91, 0x0B];
        expected.extend_from_slice(b"ParSettings");
        expected.push(0x00);
        assert_eq!(segment, expected);
        assert_eq!(segment.len(), 14);

        // "BukumData" — 9 байт (нечётная), pad 0x00.
        let segment = encode_symbolic_segment("BukumData");
        assert_eq!(segment[0], 0x91);
        assert_eq!(segment[1], 0x09);
        assert_eq!(segment.last(), Some(&0x00));
        assert_eq!(segment.len(), 12);
    }

    #[test]
    fn element_segments_8_and_16_bit() {
        assert_eq!(encode_element_segment(0), vec![0x28, 0x00]);
        assert_eq!(encode_element_segment(19), vec![0x28, 0x13]);
        // Индекс > 255 -> 16-битный сегмент [0x29, 0x00, lo, hi].
        assert_eq!(encode_element_segment(300), vec![0x29, 0x00, 0x2C, 0x01]);
    }

    #[test]
    fn chunk_segment_exact_bytes() {
        // offset = 492, chunk = 492: 80 03 EC 01 00 00 EC 01 (из PCAP).
        let seg = encode_chunk_segment(492, 492);
        assert_eq!(seg, vec![0x80, 0x03, 0xEC, 0x01, 0x00, 0x00, 0xEC, 0x01]);
        // offset = 0, chunk = 492: 80 03 00 00 00 00 EC 01.
        assert_eq!(
            encode_chunk_segment(0, 492),
            vec![0x80, 0x03, 0x00, 0x00, 0x00, 0x00, 0xEC, 0x01]
        );
    }

    #[test]
    fn build_read_chunked_exact_bytes_axis_status() {
        // Из PCAP: 4C0A 910A "AxisStatus" 8003 00000000 EC01 0100 (24 B).
        let request = build_read_chunked_request("AxisStatus", 0, 492);
        let mut expected = vec![0x4C, 0x0A, 0x91, 0x0A];
        expected.extend_from_slice(b"AxisStatus");
        expected.extend_from_slice(&[0x80, 0x03, 0x00, 0x00, 0x00, 0x00, 0xEC, 0x01, 0x01, 0x00]);
        assert_eq!(request, expected);
        assert_eq!(request.len(), 24);
    }

    #[test]
    fn build_read_chunked_exact_bytes_par_settings() {
        // Из PCAP: 4C0B 910B "ParSettings" 00 8003 00000000 EC01 0100 (26 B).
        let request = build_read_chunked_request("ParSettings", 0, 492);
        let mut expected = vec![0x4C, 0x0B, 0x91, 0x0B];
        expected.extend_from_slice(b"ParSettings");
        expected.push(0x00); // выравнивание нечётного имени
        expected.extend_from_slice(&[0x80, 0x03, 0x00, 0x00, 0x00, 0x00, 0xEC, 0x01, 0x01, 0x00]);
        assert_eq!(request, expected);
        assert_eq!(request.len(), 26);
    }

    #[test]
    fn build_read_chunked_exact_bytes_settings() {
        // Из PCAP: 4C09 9108 "Settings" 8003 00000000 EC01 0100 (22 B).
        let request = build_read_chunked_request("Settings", 0, 492);
        let mut expected = vec![0x4C, 0x09, 0x91, 0x08];
        expected.extend_from_slice(b"Settings");
        expected.extend_from_slice(&[0x80, 0x03, 0x00, 0x00, 0x00, 0x00, 0xEC, 0x01, 0x01, 0x00]);
        assert_eq!(request, expected);
        assert_eq!(request.len(), 22);
    }

    #[test]
    fn build_read_chunked_exact_bytes_bukum_data() {
        // Из PCAP (байт-в-байт): 4C0A 9109 "BukumData" 00 8003 00000000 EC01 0100.
        let request = build_read_chunked_request("BukumData", 0, 492);
        let expected: Vec<u8> = [
            0x4C, 0x0A, 0x91, 0x09, b'B', b'u', b'k', b'u', b'm', b'D', b'a', b't', b'a', 0x00,
            0x80, 0x03, 0x00, 0x00, 0x00, 0x00, 0xEC, 0x01, 0x01, 0x00,
        ]
        .to_vec();
        assert_eq!(request, expected);

        // Continuation-чанк (offset 492): ... 8003 EC010000 EC01 0100.
        let request = build_read_chunked_request("BukumData", 492, 492);
        assert_eq!(
            &request[14..24],
            &[0x80, 0x03, 0xEC, 0x01, 0x00, 0x00, 0xEC, 0x01, 0x01, 0x00]
        );
    }

    #[test]
    fn build_read_tag_metadata_exact_bytes() {
        // Из PCAP: 4B02206A2400 0B00 "StartEN_psw" — 19 B, без выравнивания.
        let request = build_read_tag_metadata_request("StartEN_psw");
        let mut expected = vec![0x4B, 0x02, 0x20, 0x6A, 0x24, 0x00, 0x0B, 0x00];
        expected.extend_from_slice(b"StartEN_psw");
        assert_eq!(request, expected);
        assert_eq!(request.len(), 19);
        assert_eq!(request[1..6], METADATA_PREFIX);

        // Нечётная длина (11 B) — хвостового 0x00 нет.
        assert_eq!(*request.last().unwrap(), b'w');
    }

    // --- TASK15: запись 0x4D (формат PCAP, байт-в-байт) ---

    #[test]
    fn encode_write_tag_request_exact_bytes_pcap() {
        // PCAP, StartEN_psw (BOOL): 4D07 910B "StartEN_psw" 00 C100 0100 0100.
        let path = encode_tag_path("StartEN_psw", &[]);
        let request = encode_write_tag_request(&path, CipDataType::Bool, &[0x01, 0x00]);
        let mut expected = vec![0x4D, 0x07, 0x91, 0x0B];
        expected.extend_from_slice(b"StartEN_psw");
        expected.push(0x00); // выравнивание нечётного имени
        expected.extend_from_slice(&[0xC1, 0x00, 0x01, 0x00, 0x01, 0x00]);
        assert_eq!(request, expected);

        // PCAP, gun (LREAL = 111.0): 4D03 9103 "gun" 00 CB00 0100 <8 B>.
        let path = encode_tag_path("gun", &[]);
        let request = encode_write_tag_request(&path, CipDataType::Lreal, &111.0f64.to_le_bytes());
        let mut expected = vec![0x4D, 0x03, 0x91, 0x03];
        expected.extend_from_slice(b"gun");
        expected.push(0x00);
        expected.extend_from_slice(&[0xCB, 0x00, 0x01, 0x00]);
        expected.extend_from_slice(&111.0f64.to_le_bytes());
        assert_eq!(request, expected);

        // PCAP, элемент BukumData[0][0] (LREAL = 1.0): 4D08 9109 "BukumData"
        // 00 2800 2800 CB00 0100 <8 B>.
        let path = encode_tag_path("BukumData", &[0, 0]);
        let request = encode_write_tag_request(&path, CipDataType::Lreal, &1.0f64.to_le_bytes());
        let mut expected = vec![0x4D, 0x08, 0x91, 0x09];
        expected.extend_from_slice(b"BukumData");
        expected.push(0x00);
        expected.extend_from_slice(&[0x28, 0x00, 0x28, 0x00]);
        expected.extend_from_slice(&[0xCB, 0x00, 0x01, 0x00]);
        expected.extend_from_slice(&1.0f64.to_le_bytes());
        assert_eq!(request, expected);

        // INT (i16 LE): путь "AktifAdim" + 2800, тип C300, счётчик 0100.
        let path = encode_tag_path("AktifAdim", &[0]);
        let request = encode_write_tag_request(&path, CipDataType::Int, &(-2i16).to_le_bytes());
        let mut expected = vec![0x4D];
        expected.push(path_size_words(&path));
        expected.extend_from_slice(&encode_symbolic_segment("AktifAdim"));
        expected.extend_from_slice(&[0x28, 0x00]);
        expected.extend_from_slice(&[0xC3, 0x00, 0x01, 0x00, 0xFE, 0xFF]);
        assert_eq!(request, expected);
    }

    #[test]
    fn write_value_encoding() {
        // BOOL на проводе — 2 байта (значение + 0x00), как в чтении/записи PCAP.
        assert_eq!(WriteValue::Bool(true).to_bytes(), vec![0x01, 0x00]);
        assert_eq!(WriteValue::Bool(false).to_bytes(), vec![0x00, 0x00]);
        assert_eq!(WriteValue::Int(-2).to_bytes(), vec![0xFE, 0xFF]);
        assert_eq!(
            WriteValue::Lreal(1.5).to_bytes(),
            1.5f64.to_le_bytes().to_vec()
        );
        assert_eq!(WriteValue::Bool(true).data_type(), CipDataType::Bool);
        assert_eq!(WriteValue::Int(0).data_type(), CipDataType::Int);
        assert_eq!(WriteValue::Lreal(0.0).data_type(), CipDataType::Lreal);
    }

    // --- TASK17: чанковая запись 0x4D + маска BOOL[32] ---

    #[test]
    fn build_write_chunk_path_exact_bytes() {
        // Путь: 91 09 "BukumData" 00 + 80 03 <off u32 LE> <chunk u16 LE>.
        let path = build_write_chunk_path("BukumData", 488, 488);
        let mut expected = vec![0x91, 0x09];
        expected.extend_from_slice(b"BukumData");
        expected.push(0x00); // выравнивание нечётного имени
        expected.extend_from_slice(&[0x80, 0x03, 0xE8, 0x01, 0x00, 0x00, 0xE8, 0x01]);
        assert_eq!(path, expected);
        assert_eq!(path.len(), 20);
    }

    #[test]
    fn encode_write_chunk_request_exact_bytes() {
        // Чанк 488 B = 61 LREAL: 4D <words> <path> CB00 3D00 <488 B>.
        let data = vec![0xABu8; 488];
        let path = build_write_chunk_path("BukumData", 0, 488);
        let request = encode_write_tag_request_counted(&path, CipDataType::Lreal, 61, &data);
        // Заголовок: сервис + path_words + путь (20 B) + тип + count.
        assert_eq!(request[0], 0x4D);
        assert_eq!(usize::from(request[1]) * 2, path.len());
        assert_eq!(&request[2..2 + path.len()], path.as_slice());
        let tail = &request[2 + path.len()..];
        assert_eq!(&tail[0..2], &0x00CBu16.to_le_bytes()); // LREAL
        assert_eq!(&tail[2..4], &61u16.to_le_bytes()); // 61 элемент
        assert_eq!(&tail[4..], data.as_slice());
        assert_eq!(request.len(), 2 + path.len() + 4 + 488);
    }

    #[test]
    fn encode_write_bool32_mask_exact_bytes() {
        // Selections: 4D <words=6> 91 0A "Selections" C100 0100 <mask u32 LE>
        // (2 + 12 путь + 2 тип + 2 count + 4 маска = 22 B).
        let mask = 0x0080_02AEu32;
        let path = encode_symbolic_segment("Selections");
        let request =
            encode_write_tag_request_counted(&path, CipDataType::Bool, 1, &mask.to_le_bytes());
        let mut expected = vec![0x4D, 0x06, 0x91, 0x0A];
        expected.extend_from_slice(b"Selections");
        expected.extend_from_slice(&[0xC1, 0x00, 0x01, 0x00]);
        expected.extend_from_slice(&mask.to_le_bytes());
        assert_eq!(request, expected);
        assert_eq!(request.len(), 22);
    }

    #[test]
    fn write_chunked_rejects_bad_sizes() {
        // Пустой чанк / не кратный 8 — InvalidFormat ДО отправки запроса.
        // Скриптовый сервер без RegisterSession (как в тестах чтения):
        // send_rr_data работает и с session_handle = 0.
        let received = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&received);
        let addr = spawn_scripted_server(move |_ctx, _cip| {
            flag.store(true, Ordering::SeqCst);
            send_rr_response(_ctx, &[0xCD, 0x00, 0x00, 0x00])
        });
        let mut client = EipClient::connect(addr).expect("connect");

        let err = write_tag_chunked(&mut client, "BukumData", 0, &[]).unwrap_err();
        assert!(matches!(err, CipError::InvalidFormat(_)), "{err:?}");
        let err = write_tag_chunked(&mut client, "BukumData", 0, &[0u8; 492]).unwrap_err();
        assert!(matches!(err, CipError::InvalidFormat(_)), "{err:?}");
        assert!(!received.load(Ordering::SeqCst), "запрос не должен уходить");
    }

    #[test]
    fn write_chunked_and_mask_over_loopback() {
        // Чанковая запись и маска BOOL[32] доходят до сервера байт-в-байт.
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
        let sink = std::sync::Arc::clone(&received);
        let addr = spawn_scripted_server(move |ctx, cip| {
            sink.lock().expect("lock").push(cip.to_vec());
            send_rr_response(ctx, &[0xCD, 0x00, 0x00, 0x00])
        });
        let mut client = EipClient::connect(addr).expect("connect");

        let data = vec![7u8; 488];
        write_tag_chunked(&mut client, "BukumData", 488, &data).expect("chunk write");
        write_bool32_mask(&mut client, "Selections", 0x0080_02AE).expect("mask write");

        let captured = received.lock().expect("lock");
        assert_eq!(captured.len(), 2);
        // Чанк: 4D <words> <путь 20 B> CB00 3D00 <488 B>.
        let chunk = &captured[0];
        assert_eq!(chunk[0], 0x4D);
        assert_eq!(usize::from(chunk[1]) * 2, 20);
        assert_eq!(&chunk[2 + 20..2 + 20 + 4], &[0xCB, 0x00, 0x3D, 0x00]);
        assert_eq!(&chunk[2 + 20 + 4..], data.as_slice());
        // Маска: 4D 06 91 0A "Selections" C100 0100 <mask>.
        assert_eq!(&captured[1][..6], &[0x4D, 0x06, 0x91, 0x0A, b'S', b'e']);
        assert_eq!(&captured[1][14..18], &[0xC1, 0x00, 0x01, 0x00]);
        assert_eq!(&captured[1][18..22], &0x0080_02AEu32.to_le_bytes());
    }

    #[test]
    fn parse_write_reply_ok_and_errors() {
        // Успех: CD 00 00 00 (4 B).
        assert!(parse_write_reply(&[0xCD, 0x00, 0x00, 0x00]).is_ok());

        // Статус 0x08 (Service not supported — accept_writes=false):
        // CD <reserved 00> 08 00 (раскладка NX102: [0]=svc, [1]=reserved,
        // [2]=general_status, [3]=addl_size).
        let err = parse_write_reply(&[0xCD, 0x00, 0x08, 0x00]).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x08,
                    ..
                }
            ),
            "{err:?}"
        );

        // Статус 0x05 (путь недоступен).
        let err = parse_write_reply(&[0xCD, 0x00, 0x05, 0x00]).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x05,
                    ..
                }
            ),
            "{err:?}"
        );

        // Чужой сервис (ответ чтения вместо записи) — InvalidFormat.
        let err = parse_write_reply(&[0xCC, 0x00, 0x00, 0x00]).unwrap_err();
        assert!(matches!(err, CipError::InvalidFormat(_)), "{err:?}");

        // Короткий буфер.
        assert!(matches!(
            parse_write_reply(&[0xCD, 0x00]),
            Err(CipError::ShortBuffer { .. })
        ));
    }

    #[test]
    fn parse_cip_reply_success_and_error() {
        // Успех: CC 00 00 00 + LREAL + 8 байт.
        let mut raw = vec![0xCC, 0x00, 0x00, 0x00];
        raw.extend_from_slice(&0x00CBu16.to_le_bytes());
        raw.extend_from_slice(&3.5f64.to_le_bytes());
        let reply = parse_cip_reply(&raw).unwrap();
        assert_eq!(reply.reply_service, 0xCC);
        assert_eq!(reply.general_status, STATUS_SUCCESS);
        assert!(reply.additional_status.is_empty());
        assert_eq!(reply.data_type, Some(CipDataType::Lreal));
        assert_eq!(reply.data.len(), 8);
        assert_eq!(decode_lreal_slice(&reply.data).unwrap(), vec![3.5]);

        // Статус 0x05 (границы массива) — CipError::Status.
        // Раскладка NX102: [0]=svc, [1]=reserved, [2]=general_status, [3]=addl.
        let err = parse_cip_reply(&[0xCC, 0x00, 0x05, 0x00]).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x05,
                    ..
                }
            ),
            "{err:?}"
        );

        // Статус 0x08 (Service not supported, ответ на 0x52): D2 00 08 00.
        let err = parse_cip_reply(&[0xD2, 0x00, 0x08, 0x00]).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x08,
                    ..
                }
            ),
            "{err:?}"
        );

        // Короткий буфер.
        assert!(matches!(
            parse_cip_reply(&[0xCC, 0x00]),
            Err(CipError::ShortBuffer { .. })
        ));

        // Реальный кадр ошибки NX102 (PCAP `omron_test`): status 0x20 +
        // additional status 0x8017 — должен давать CipError::Status, а не
        // ShortBuffer (регрессия TASK-review).
        let err = parse_cip_reply(&[0xCC, 0x00, 0x20, 0x01, 0x17, 0x80]).unwrap_err();
        assert!(
            matches!(&err, CipError::Status { general_status: 0x20, additional_status } if !additional_status.is_empty()),
            "{err:?}"
        );
    }

    #[test]
    fn cip_data_type_code_mapping() {
        assert_eq!(CipDataType::from_code(0x00C1), CipDataType::Bool);
        assert_eq!(CipDataType::from_code(0x00C2), CipDataType::Sint);
        assert_eq!(CipDataType::from_code(0x00C3), CipDataType::Int);
        assert_eq!(CipDataType::from_code(0x00C4), CipDataType::Dint);
        assert_eq!(CipDataType::from_code(0x00C8), CipDataType::Udint);
        assert_eq!(CipDataType::from_code(0x00CA), CipDataType::Real);
        assert_eq!(CipDataType::from_code(0x00CB), CipDataType::Lreal);
        assert_eq!(CipDataType::from_code(0x00D2), CipDataType::Word);
        assert_eq!(CipDataType::from_code(0x1234), CipDataType::Unknown(0x1234));

        assert_eq!(CipDataType::Bool.code(), 0x00C1);
        assert_eq!(CipDataType::Udint.code(), 0x00C8);
        assert_eq!(CipDataType::Word.code(), 0x00D2);
        assert_eq!(CipDataType::Unknown(0x1234).code(), 0x1234);
    }

    #[test]
    fn decode_bool32_mask_selections() {
        // Selections из PCAP: AE 02 80 00 = 0x008002AE.
        let bits = decode_bool32_mask(&[0xAE, 0x02, 0x80, 0x00]).unwrap();
        let expected: [bool; 32] = std::array::from_fn(|i| matches!(i, 1 | 2 | 3 | 5 | 7 | 9 | 23));
        assert_eq!(bits, expected);
        let enabled: Vec<usize> = (0..32).filter(|&i| bits[i]).collect();
        assert_eq!(enabled, vec![1, 2, 3, 5, 7, 9, 23]);

        // Короткий срез — ошибка.
        assert!(matches!(
            decode_bool32_mask(&[0xAE, 0x02]),
            Err(CipError::ShortBuffer { .. })
        ));
        // Нулевой массив.
        let zeros = decode_bool32_mask(&[0, 0, 0, 0]).unwrap();
        assert!(!zeros.iter().any(|&b| b));
    }

    #[test]
    fn decode_scalar_bool_variants() {
        assert!(decode_scalar_bool(&[0x01]).unwrap());
        assert!(decode_scalar_bool(&[0x01, 0x00]).unwrap()); // Adim_Bukum: 2 B
        assert!(!decode_scalar_bool(&[0x00, 0x00]).unwrap());
        assert!(decode_scalar_bool(&[0xFF]).unwrap()); // любой != 0 -> true
        assert!(matches!(
            decode_scalar_bool(&[]),
            Err(CipError::ShortBuffer { .. })
        ));
    }

    #[test]
    fn decode_numeric_slices_ok_and_misaligned() {
        // SINT: знаковый байт.
        assert_eq!(
            decode_sint_slice(&[0x00, 0x7F, 0x80, 0xFF]),
            vec![0, 127, -128, -1]
        );
        // INT: 2 байта LE.
        assert_eq!(
            decode_int_slice(&[0x34, 0x12, 0x00, 0x80]).unwrap(),
            vec![0x1234i16, -32768]
        );
        // DINT: 4 байта LE.
        assert_eq!(
            decode_dint_slice(&[0x78, 0x56, 0x34, 0x12]).unwrap(),
            vec![0x1234_5678i32]
        );
        // REAL: 4 байта LE.
        assert_eq!(
            decode_real_slice(&1.5f32.to_le_bytes()).unwrap(),
            vec![1.5f32]
        );
        // WORD: 2 байта LE.
        assert_eq!(
            decode_word_slice(&[0x62, 0x6B, 0x00, 0x80]).unwrap(),
            vec![0x6B62u16, 0x8000]
        );
        // UDINT: 4 байта LE.
        assert_eq!(
            decode_udint_slice(&[0x00, 0x00, 0x20, 0x01]).unwrap(),
            vec![0x0120_0000u32]
        );
        // LREAL: побитовая точность.
        let vals = vec![2800.001008893298f64, -0.5, f64::MAX];
        let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(decode_lreal_slice(&bytes).unwrap(), vals);

        // Пустые срезы — корректно.
        assert!(decode_sint_slice(&[]).is_empty());
        assert_eq!(decode_int_slice(&[]).unwrap(), Vec::<i16>::new());
        assert!(decode_lreal_slice(&[]).unwrap().is_empty());
        // Длина, не кратная размеру элемента, — ошибка.
        assert!(matches!(
            decode_int_slice(&[0x01]),
            Err(CipError::ShortBuffer { .. })
        ));
        assert!(matches!(
            decode_dint_slice(&[0x01, 0x02, 0x03]),
            Err(CipError::ShortBuffer { .. })
        ));
        assert!(matches!(
            decode_word_slice(&[0x01]),
            Err(CipError::ShortBuffer { .. })
        ));
        assert!(matches!(
            decode_udint_slice(&[0x01, 0x02, 0x03]),
            Err(CipError::ShortBuffer { .. })
        ));
        assert!(matches!(
            decode_lreal_slice(&[0u8; 13]),
            Err(CipError::ShortBuffer { .. })
        ));
    }

    // --- Скриптовый TCP-сервер для тестов read_bytes_chunked ---

    /// Тело+заголовок ответа SendRRData (24 B header + CPF-элементы 0x00B2),
    /// с эхом `sender_context` запроса.
    fn send_rr_response(ctx: u64, cip_payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0u32.to_le_bytes()); // interface_handle
        body.extend_from_slice(&0u16.to_le_bytes()); // timeout
        body.extend_from_slice(&2u16.to_le_bytes()); // item_count = 2
        body.extend_from_slice(&0x0000u16.to_le_bytes()); // item1: Null Address
        body.extend_from_slice(&0u16.to_le_bytes()); // item1 len = 0
        body.extend_from_slice(&0x00B2u16.to_le_bytes()); // item2: Unconnected Data
        body.extend_from_slice(&(cip_payload.len() as u16).to_le_bytes());
        body.extend_from_slice(cip_payload);

        let mut frame = vec![0u8; 24];
        frame[0..2].copy_from_slice(&0x006Fu16.to_le_bytes()); // command SendRRData
        frame[2..4].copy_from_slice(&(body.len() as u16).to_le_bytes());
        frame[12..20].copy_from_slice(&ctx.to_le_bytes());
        frame.extend_from_slice(&body);
        frame
    }

    /// Поднимает локальный TCP-сервер: на каждый кадр отвечает `responder(ctx, request_cip)`.
    fn spawn_scripted_server<F>(responder: F) -> std::net::SocketAddr
    where
        F: Fn(u64, &[u8]) -> Vec<u8> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            loop {
                let mut head = [0u8; 24];
                if stream.read_exact(&mut head).is_err() {
                    break;
                }
                let length = u16::from_le_bytes([head[2], head[3]]) as usize;
                let mut body = vec![0u8; length];
                if stream.read_exact(&mut body).is_err() {
                    break;
                }
                let ctx = u64::from_le_bytes(head[12..20].try_into().unwrap());
                // Тело SendRRData: items -> ищем 0x00B2.
                let cip = extract_cip_from_body(&body).unwrap_or_default();
                let response = responder(ctx, &cip);
                if stream.write_all(&response).is_err() {
                    break;
                }
            }
        });
        addr
    }

    fn extract_cip_from_body(body: &[u8]) -> Option<Vec<u8>> {
        if body.len() < 8 {
            return None;
        }
        let mut offset = 8usize;
        let item_count = u16::from_le_bytes([body[6], body[7]]) as usize;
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
            if item_type == 0x00B2 {
                return Some(body[offset..offset + item_len].to_vec());
            }
            offset += item_len;
        }
        None
    }

    /// Ответ Read Tag: CC 00 00 00 + data_type + data.
    fn read_reply(data_type: u16, data: &[u8]) -> Vec<u8> {
        let mut cip = vec![0xCC, 0x00, 0x00, 0x00];
        cip.extend_from_slice(&data_type.to_le_bytes());
        cip.extend_from_slice(data);
        cip
    }

    #[test]
    fn read_bytes_chunked_splices_lreal_across_chunks() {
        // 8000 B (BukumData), чанк 492: 492 не кратен 8 — LREAL режется
        // посередине; клиент обязан склеить сырые байты и только потом декодировать.
        let total = 8000usize;
        let values: Vec<f64> = (0..total / 8).map(|i| (i as f64) * 0.125 + 1.0).collect();
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let raw_for_server = raw.clone();

        let addr = spawn_scripted_server(move |ctx, cip| {
            // Ожидаем запрос 4C ... 80 03 <off u32> <chunk u16> 01 00.
            let mut off_pos = None;
            for i in 0..cip.len().saturating_sub(7) {
                if cip[i] == 0x80 && cip[i + 1] == 0x03 {
                    off_pos = Some(i);
                    break;
                }
            }
            let pos = off_pos.expect("8003 segment in request");
            let offset = u32::from_le_bytes(cip[pos + 2..pos + 6].try_into().unwrap()) as usize;
            let chunk = u16::from_le_bytes(cip[pos + 6..pos + 8].try_into().unwrap()) as usize;
            let slice = &raw_for_server[offset..offset + chunk];
            assert_eq!(slice.len(), chunk);
            send_rr_response(ctx, &read_reply(0x00CB, slice))
        });

        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let bytes =
            read_bytes_chunked(&mut client, "BukumData", total, DEFAULT_CHUNK_SIZE).unwrap();
        assert_eq!(bytes.len(), total);
        assert_eq!(bytes, raw);
        let decoded = decode_lreal_slice(&bytes).unwrap();
        assert_eq!(decoded, values);
        // Побитовая сверка f64 (включая разрезанные на границе 492 B).
        assert_eq!(decoded[61], 61.0 * 0.125 + 1.0); // байты 488..496 режутся на 492
    }

    #[test]
    fn read_bytes_chunked_empty_response_is_error() {
        let addr =
            spawn_scripted_server(|ctx, _cip| send_rr_response(ctx, &read_reply(0x00CB, &[])));
        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let err =
            read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).unwrap_err();
        assert!(matches!(err, CipError::EmptyResponse), "{err:?}");
    }

    #[test]
    fn read_bytes_chunked_status_error_propagates() {
        let addr = spawn_scripted_server(|ctx, _cip| {
            // Новая раскладка NX102: [0]=svc, [1]=reserved, [2]=general_status.
            let cip = vec![0xCC, 0x00, 0x05, 0x00];
            send_rr_response(ctx, &cip)
        });
        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let err =
            read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x05,
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn read_tag_element_and_scalar_requests() {
        // Скриптовый сервер проверяет байты запросов и отвечает заготовкой.
        let (addr, rx) = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let (tx, rx) = mpsc::channel::<Vec<u8>>();
            let tx2 = tx.clone();
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                // Сервер отвечает на два запроса; байты запросов клиент
                // сверяет через канал `rx` ниже.
                for _ in 0..2 {
                    let mut head = [0u8; 24];
                    if stream.read_exact(&mut head).is_err() {
                        break;
                    }
                    let length = u16::from_le_bytes([head[2], head[3]]) as usize;
                    let mut body = vec![0u8; length];
                    if stream.read_exact(&mut body).is_err() {
                        break;
                    }
                    let cip = extract_cip_from_body(&body).unwrap();
                    let _ = tx2.send(cip);
                    let ctx = u64::from_le_bytes(head[12..20].try_into().unwrap());
                    let response = send_rr_response(ctx, &read_reply(0x00C3, &[7, 0]));
                    if stream.write_all(&response).is_err() {
                        break;
                    }
                }
            });
            (addr, rx)
        };

        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let reply = read_tag_element(&mut client, "AxisStatus", &[0, 0]).unwrap();
        assert_eq!(reply.data_type, Some(CipDataType::Int));
        assert_eq!(decode_int_slice(&reply.data).unwrap(), vec![7]);
        // Путь: 91 0A "AxisStatus" (12 B) + 28 00 + 28 00 (4 B) = 16 B -> 8 слов.
        assert_eq!(rx.recv().unwrap(), {
            let mut v = vec![0x4C, 0x08, 0x91, 0x0A];
            v.extend_from_slice(b"AxisStatus");
            v.extend_from_slice(&[0x28, 0x00, 0x28, 0x00, 0x01, 0x00]);
            v
        });

        let reply = read_tag_scalar(&mut client, "AktifAdim").unwrap();
        assert_eq!(decode_int_slice(&reply.data).unwrap(), vec![7]);
        // "AktifAdim" = 9 байт (нечётное) -> сегмент с выравнивающим 0x00:
        // 91 09 + 9 + 00 = 12 B -> 6 слов.
        assert_eq!(rx.recv().unwrap(), {
            let mut v = vec![0x4C, 0x06, 0x91, 0x09];
            v.extend_from_slice(b"AktifAdim");
            v.push(0x00);
            v.extend_from_slice(&[0x01, 0x00]);
            v
        });
    }

    #[test]
    fn read_tag_metadata_parses_nn() {
        let addr = spawn_scripted_server(|ctx, cip| {
            assert_eq!(cip[0], 0x4B);
            assert_eq!(&cip[1..6], &METADATA_PREFIX);
            let name_len = u16::from_le_bytes([cip[6], cip[7]]) as usize;
            let name = &cip[8..8 + name_len];
            assert_eq!(name, b"AxisStatus");
            // CB 00 00 00 6B 00 09 00 09 00 00 00 (NN = 0x09 из PCAP).
            let mut reply = vec![0xCB, 0x00, 0x00, 0x00];
            reply.extend_from_slice(&[0x6B, 0x00, 0x09, 0x00, 0x09, 0x00, 0x00, 0x00]);
            send_rr_response(ctx, &reply)
        });
        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let meta = read_tag_metadata(&mut client, "AxisStatus").unwrap();
        assert_eq!(meta.nn, 0x09);
    }

    #[test]
    fn read_tag_metadata_yil_like_is_invalid() {
        // Ответ для тега без метаданных (yil): CB 00 05 00 — InvalidFormat.
        let addr =
            spawn_scripted_server(|ctx, _cip| send_rr_response(ctx, &[0xCB, 0x00, 0x05, 0x00]));
        let mut client = crate::eip::EipClient::with_timeouts(
            addr,
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap();
        let err = read_tag_metadata(&mut client, "yil").unwrap_err();
        assert!(matches!(err, CipError::InvalidFormat(_)), "{err:?}");
    }
}
