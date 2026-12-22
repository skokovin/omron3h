//! EtherNet/IP (CIP Vol. 2): инкапсуляция, TCP-транспорт NX102-1200 поверх
//! `std::net::TcpStream` и разбор ListIdentity.
//!
//! Порт из `omron_test/src/eip.rs` с изменениями TASK1:
//! - автоинкрементный `sender_context: u64` (LE в байтах 12..20 заголовка) с
//!   проверкой эха в ответе (`EipError::ContextMismatch`);
//! - настраиваемые таймауты подключения/чтения/записи (по умолчанию 3 с / 2 с);
//! - строго READ-ONLY: только ListIdentity (0x0063) / RegisterSession (0x0065) /
//!   UnregisterSession (0x0066) / SendRRData (0x006F). Сервисов записи CIP
//!   (`0x4D`/`0x53`) и мёртвого `0x52` (NX102 rev 2.9 -> статус `0x08`) здесь нет.
//!
//! Все многобайтные поля — little-endian; заголовок инкапсуляции — ровно 24 байта.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use thiserror::Error;

/// Таймаут подключения по умолчанию.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Таймаут чтения/записи сокета по умолчанию.
pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(2);

/// Размер заголовка инкапсуляции, байт.
pub const HEADER_SIZE: usize = 24;

/// Команда ListIdentity.
pub const CMD_LIST_IDENTITY: u16 = 0x0063;
/// Команда RegisterSession.
pub const CMD_REGISTER_SESSION: u16 = 0x0065;
/// Команда UnregisterSession.
pub const CMD_UNREGISTER_SESSION: u16 = 0x0066;
/// Команда SendRRData.
pub const CMD_SEND_RR_DATA: u16 = 0x006F;

/// Тип элемента SendRRData "Null Address Item" (заполнитель адреса).
pub const ITEM_NULL_ADDRESS: u16 = 0x0000;
/// Тип элемента SendRRData "Unconnected Data Item" (данные CIP).
pub const ITEM_UNCONNECTED_DATA: u16 = 0x00B2;
/// Тип CPF-элемента ответа ListIdentity (CIP Vol.2).
pub const LIST_IDENTITY_ITEM: u16 = 0x000C;

/// Типизированные ошибки EtherNet/IP.
#[derive(Debug, Error)]
pub enum EipError {
    /// Ошибка ввода-вывода сокета.
    #[error("socket I/O error: {0}")]
    Io(#[from] io::Error),

    /// Буфер короче ожидаемой структуры.
    #[error("short buffer: need at least {expected} bytes, got {actual}")]
    ShortBuffer {
        /// Минимально необходимый размер.
        expected: usize,
        /// Фактический размер.
        actual: usize,
    },

    /// Некорректный код статуса в заголовке инкапсуляции.
    #[error("unexpected encapsulation status: {0:#010X}")]
    Status(u32),

    /// Эхо `sender_context` в ответе не совпало с отправленным (потеря/склейка
    /// кадров в TCP-потоке — ответ не от нашего запроса).
    #[error("sender context mismatch: sent {sent:#018X}, echoed {echoed:#018X}")]
    ContextMismatch {
        /// Отправленный контекст.
        sent: u64,
        /// Контекст из ответа.
        echoed: u64,
    },

    /// Нарушен формат данных (отсутствует ожидаемый элемент/поле).
    #[error("invalid format: {0}")]
    InvalidFormat(String),
}

/// Заголовок инкапсуляции EtherNet/IP: ровно 24 байта, little-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncapsulationHeader {
    /// Код команды.
    pub command: u16,
    /// Длина данных после заголовка.
    pub length: u16,
    /// Дескриптор сессии.
    pub session_handle: u32,
    /// Код статуса.
    pub status: u32,
    /// Контекст отправителя (эхо из запроса).
    pub sender_context: [u8; 8],
    /// Флаги опций.
    pub options: u32,
}

impl EncapsulationHeader {
    /// Собирает заголовок в 24-байтовый буфер (LE).
    #[must_use]
    pub fn to_bytes(&self) -> [u8; HEADER_SIZE] {
        let mut buf = [0u8; HEADER_SIZE];
        buf[0..2].copy_from_slice(&self.command.to_le_bytes());
        buf[2..4].copy_from_slice(&self.length.to_le_bytes());
        buf[4..8].copy_from_slice(&self.session_handle.to_le_bytes());
        buf[8..12].copy_from_slice(&self.status.to_le_bytes());
        buf[12..20].copy_from_slice(&self.sender_context);
        buf[20..24].copy_from_slice(&self.options.to_le_bytes());
        buf
    }

    /// Разбирает заголовок из 24-байтового буфера (LE).
    #[must_use]
    pub fn from_bytes(buf: &[u8; HEADER_SIZE]) -> Self {
        Self {
            command: u16::from_le_bytes([buf[0], buf[1]]),
            length: u16::from_le_bytes([buf[2], buf[3]]),
            session_handle: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
            status: u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
            sender_context: [
                buf[12], buf[13], buf[14], buf[15], buf[16], buf[17], buf[18], buf[19],
            ],
            options: u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]),
        }
    }

    /// `sender_context` как u64 LE.
    #[must_use]
    pub fn sender_context_u64(&self) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.sender_context);
        u64::from_le_bytes(b)
    }

    /// Заполняет байты 12..20 значением `ctx` (u64 LE).
    pub fn set_sender_context(&mut self, ctx: u64) {
        self.sender_context = ctx.to_le_bytes();
    }
}

/// Собирает заголовок запроса с указанным контекстом отправителя.
fn build_header(command: u16, length: u16, session_handle: u32, sender_context: u64) -> Vec<u8> {
    let mut header = EncapsulationHeader {
        command,
        length,
        session_handle,
        status: 0,
        sender_context: [0; 8],
        options: 0,
    };
    header.set_sender_context(sender_context);
    header.to_bytes().to_vec()
}

/// Собирает запрос ListIdentity (только заголовок, `length = 0`).
#[must_use]
pub fn build_list_identity(sender_context: u64) -> Vec<u8> {
    build_header(CMD_LIST_IDENTITY, 0, 0, sender_context)
}

/// Собирает запрос RegisterSession: `protocol_version = 1`, `options_flags = 0`.
#[must_use]
pub fn build_register_session(sender_context: u64) -> Vec<u8> {
    let mut buf = build_header(CMD_REGISTER_SESSION, 4, 0, sender_context);
    buf.extend_from_slice(&1u16.to_le_bytes()); // protocol_version
    buf.extend_from_slice(&0u16.to_le_bytes()); // options_flags
    buf
}

/// Собирает запрос UnregisterSession для заданной сессии.
///
/// Дескриптор сессии передаётся в заголовке, данные пусты (`length = 0`).
#[must_use]
pub fn build_unregister_session(session_handle: u32, sender_context: u64) -> Vec<u8> {
    build_header(CMD_UNREGISTER_SESSION, 0, session_handle, sender_context)
}

/// Минимальный размер тела SendRRData до CPF-элементов:
/// `interface_handle (4) + timeout (2) + item_count (2)` = 8 байт.
pub const SEND_RR_DATA_BODY_HEADER_LEN: usize = 8;

/// Собирает запрос SendRRData: Null Address Item + Unconnected Data Item
/// с явным полем `timeout`.
///
/// Тело запроса: `interface_handle (0u32) + timeout (u16) + item_count (2u16)`,
/// затем Item 1 — Null Address (`0x0000`, len 0) и Item 2 — Unconnected Data
/// (`0x00B2`, `cip_payload`).
///
/// Ограничение: `cip_payload` должен помещаться в один пакет EtherNet/IP
/// (для CIP-запросов чтения это всегда так); при недостижимом размере длина
/// насыщается до `u16::MAX` — в этом проекте такого размера не бывает.
#[must_use]
pub fn build_send_rr_data_with_timeout(
    session_handle: u32,
    cip_payload: &[u8],
    timeout: u16,
    sender_context: u64,
) -> Vec<u8> {
    let data_len = SEND_RR_DATA_BODY_HEADER_LEN + 4 + 4 + cip_payload.len();
    // Тело: шапка (8) + Null Address item (type+len = 4) + заголовок элемента
    // Unconnected Data (type+len = 4) + `cip_payload`.
    let mut buf = build_header(
        CMD_SEND_RR_DATA,
        u16::try_from(data_len).unwrap_or(u16::MAX),
        session_handle,
        sender_context,
    );
    buf.extend_from_slice(&0u32.to_le_bytes()); // interface_handle
    buf.extend_from_slice(&timeout.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes()); // item_count
                                                // Item 1: Null Address Item
    buf.extend_from_slice(&ITEM_NULL_ADDRESS.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    // Item 2: Unconnected Data Item
    buf.extend_from_slice(&ITEM_UNCONNECTED_DATA.to_le_bytes());
    buf.extend_from_slice(
        &u16::try_from(cip_payload.len())
            .unwrap_or(u16::MAX)
            .to_le_bytes(),
    );
    buf.extend_from_slice(cip_payload);
    buf
}

/// Собирает запрос SendRRData с `timeout = 0` (по умолчанию).
#[must_use]
pub fn build_send_rr_data(session_handle: u32, cip_payload: &[u8], sender_context: u64) -> Vec<u8> {
    build_send_rr_data_with_timeout(session_handle, cip_payload, 0, sender_context)
}

/// Извлекает CIP-payload из ответа SendRRData (Item `0x00B2`).
///
/// `data` — тело ответа после 24-байтового заголовка инкапсуляции:
/// `interface_handle (4) + timeout (2) + item_count (2) + элементы
/// (type, len, data)`. CPF-элементы начинаются с `offset = 8`.
/// Возвращает срез данных элемента `0x00B2` без копирования.
///
/// Если элемента `0x00B2` нет, в ошибке перечисляются все найденные
/// `(type_id, len)`.
pub fn extract_send_rr_payload(data: &[u8]) -> Result<&[u8], EipError> {
    if data.len() < SEND_RR_DATA_BODY_HEADER_LEN {
        return Err(EipError::ShortBuffer {
            expected: SEND_RR_DATA_BODY_HEADER_LEN,
            actual: data.len(),
        });
    }
    let item_count = usize::from(u16::from_le_bytes([data[6], data[7]]));
    let mut offset = SEND_RR_DATA_BODY_HEADER_LEN;
    let mut found: Vec<(u16, usize)> = Vec::new();
    for _ in 0..item_count {
        if data.len() - offset < 4 {
            return Err(EipError::ShortBuffer {
                expected: offset + 4,
                actual: data.len(),
            });
        }
        let item_type = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let item_len = usize::from(u16::from_le_bytes([data[offset + 2], data[offset + 3]]));
        offset += 4;
        if data.len() - offset < item_len {
            return Err(EipError::ShortBuffer {
                expected: offset + item_len,
                actual: data.len(),
            });
        }
        found.push((item_type, item_len));
        if item_type == ITEM_UNCONNECTED_DATA {
            return Ok(&data[offset..offset + item_len]);
        }
        offset += item_len;
    }
    let found_list = if found.is_empty() {
        "(none)".to_owned()
    } else {
        found
            .iter()
            .map(|(item_type, item_len)| format!("{item_type:#06X} (len {item_len})"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(EipError::InvalidFormat(format!(
        "SendRRData response: no Unconnected Data item (0x00B2); found items: {found_list}"
    )))
}

/// Идентификация устройства (ответ ListIdentity, CPF-элемент `0x000C`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityInfo {
    /// Идентификатор производителя (Omron = `0x002F`, PCAP `omron_test`).
    pub vendor_id: u16,
    /// Тип устройства.
    pub device_type: u16,
    /// Код продукта.
    pub product_code: u32,
    /// Мажор версии прошивки.
    pub revision_major: u8,
    /// Минор версии прошивки.
    pub revision_minor: u8,
    /// Серийный номер.
    pub serial_number: u32,
    /// Имя продукта (UTF-8 lossy), например `"NX102-1200"`.
    pub product_name: String,
}

impl IdentityInfo {
    /// Короткое строковое представление `"ИМЯ (rev MAJOR.MINOR)"`.
    #[must_use]
    pub fn display(&self) -> String {
        format!(
            "{} (rev {}.{}), serial {:#010X}",
            self.product_name, self.revision_major, self.revision_minor, self.serial_number
        )
    }
}

/// Разбирает тело ответа ListIdentity (после 24-байтового заголовка)
/// по стандарту CIP Vol.2 (CPF-элемент `0x000C`) — раскладка проверена
/// на живом NX102-1200 (`omron_test`, TASK6).
///
/// - `[0..2]`  `item_count` (u16 LE, >= 1);
/// - `[2..4]`  `type_id` (u16 LE, ожидается `0x000C`);
/// - `[4..6]`  `item_len` (u16 LE);
/// - `[6..8]`  `encapsulation_version` (u16 LE);
/// - `[8..24]` `sockaddr` (16 байт BE — пропускается);
/// - `[24..26]` `vendor_id` (u16 LE);
/// - `[26..28]` `device_type` (u16 LE);
/// - `[28..30]` `product_code` (u16 LE -> `u32::from`);
/// - `[30]`/`[31]` `revision_major`/`revision_minor` (u8);
/// - `[32..34]` `status` (u16 LE — пропускается);
/// - `[34..38]` `serial_number` (u32 LE);
/// - `[38]` `name_len` (u8), `[39..39+name_len]` `product_name` (UTF-8 lossy);
/// - байты после имени (`state` и т.п.) необязательны — игнорируются.
pub fn parse_list_identity(data: &[u8]) -> Result<IdentityInfo, EipError> {
    const MIN_HEADER: usize = 6; // item_count(2) + type_id(2) + item_len(2)
    if data.len() < MIN_HEADER {
        return Err(EipError::ShortBuffer {
            expected: MIN_HEADER,
            actual: data.len(),
        });
    }
    let item_count = u16::from_le_bytes([data[0], data[1]]);
    if item_count < 1 {
        return Err(EipError::InvalidFormat(format!(
            "ListIdentity: item_count = {item_count}, expected >= 1"
        )));
    }
    let type_id = u16::from_le_bytes([data[2], data[3]]);
    if type_id != LIST_IDENTITY_ITEM {
        return Err(EipError::InvalidFormat(format!(
            "ListIdentity: unexpected type_id = {type_id:#06X}, expected {LIST_IDENTITY_ITEM:#06X}"
        )));
    }
    let item_len = u16::from_le_bytes([data[4], data[5]]);
    if data.len() < MIN_HEADER + usize::from(item_len) {
        return Err(EipError::ShortBuffer {
            expected: MIN_HEADER + usize::from(item_len),
            actual: data.len(),
        });
    }

    // Фиксированная часть данных элемента после 6-байтового заголовка:
    // 2 + 16 + 2 + 2 + 2 + 1 + 1 + 2 + 4 + 1 = 33 байта (до `name_len` включительно).
    const MIN_FIXED: usize = MIN_HEADER + 33;
    if data.len() < MIN_FIXED {
        return Err(EipError::ShortBuffer {
            expected: MIN_FIXED,
            actual: data.len(),
        });
    }
    let name_len = usize::from(data[38]);
    if data.len() < MIN_FIXED + name_len {
        return Err(EipError::ShortBuffer {
            expected: MIN_FIXED + name_len,
            actual: data.len(),
        });
    }
    let product_name = String::from_utf8_lossy(&data[MIN_FIXED..MIN_FIXED + name_len]).into_owned();

    Ok(IdentityInfo {
        vendor_id: u16::from_le_bytes([data[24], data[25]]),
        device_type: u16::from_le_bytes([data[26], data[27]]),
        product_code: u32::from(u16::from_le_bytes([data[28], data[29]])),
        revision_major: data[30],
        revision_minor: data[31],
        serial_number: u32::from_le_bytes([data[34], data[35], data[36], data[37]]),
        product_name,
    })
}

/// TCP-клиент EtherNet/IP поверх `std::net::TcpStream`.
///
/// Хранит последний отправленный/принятый сырой фрейм (заголовок + тело) —
/// для TX/RX-дампов диагностики; ведёт автоинкрементный `sender_context`.
#[derive(Debug)]
pub struct EipClient {
    stream: TcpStream,
    session_handle: u32,
    sender_context: u64,
    connect_timeout: Duration,
    io_timeout: Duration,
    last_tx_frame: Vec<u8>,
    last_rx_frame: Vec<u8>,
}

impl EipClient {
    /// Подключается к ПЛК по адресу с таймаутами по умолчанию
    /// (`connect = 3s`, `io = 2s`). Сессия не зарегистрирована.
    pub fn connect(addr: impl ToSocketAddrs) -> Result<Self, EipError> {
        Self::with_timeouts(addr, DEFAULT_CONNECT_TIMEOUT, DEFAULT_IO_TIMEOUT)
    }

    /// Подключается к ПЛК с настраиваемыми таймаутами:
    /// `connect_timeout` — на TCP-connection, `io_timeout` — на read/write.
    pub fn with_timeouts(
        addr: impl ToSocketAddrs,
        connect_timeout: Duration,
        io_timeout: Duration,
    ) -> Result<Self, EipError> {
        let stream = TcpStream::connect_timeout(&to_socket_addr(addr)?, connect_timeout)?;
        stream.set_read_timeout(Some(io_timeout))?;
        stream.set_write_timeout(Some(io_timeout))?;
        Ok(Self {
            stream,
            session_handle: 0,
            sender_context: 0,
            connect_timeout,
            io_timeout,
            last_tx_frame: Vec::new(),
            last_rx_frame: Vec::new(),
        })
    }

    /// Дескриптор текущей сессии (0 до RegisterSession).
    #[must_use]
    pub fn session_handle(&self) -> u32 {
        self.session_handle
    }

    /// Таймаут TCP-подключения.
    #[must_use]
    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }

    /// Таймаут чтения/записи сокета.
    #[must_use]
    pub fn io_timeout(&self) -> Duration {
        self.io_timeout
    }

    /// Текущий `sender_context` (следующий запрос получит `+1`).
    #[must_use]
    pub fn sender_context(&self) -> u64 {
        self.sender_context
    }

    /// Последний отправленный сырой фрейм (заголовок + тело).
    #[must_use]
    pub fn last_tx_frame(&self) -> &[u8] {
        &self.last_tx_frame
    }

    /// Последний принятый сырой фрейм (заголовок 24 B + тело).
    #[must_use]
    pub fn last_rx_frame(&self) -> &[u8] {
        &self.last_rx_frame
    }

    /// ListIdentity: возвращает идентификацию устройства.
    pub fn list_identity(&mut self) -> Result<IdentityInfo, EipError> {
        let ctx = self.next_context();
        self.write_packet(&build_list_identity(ctx))?;
        let (header, body) = self.read_response(ctx)?;
        check_status(&header)?;
        parse_list_identity(&body)
    }

    /// RegisterSession: регистрирует сессию, сохраняет и возвращает её дескриптор.
    pub fn register_session(&mut self) -> Result<u32, EipError> {
        let ctx = self.next_context();
        self.write_packet(&build_register_session(ctx))?;
        let (header, _body) = self.read_response(ctx)?;
        check_status(&header)?;
        self.session_handle = header.session_handle;
        Ok(self.session_handle)
    }

    /// SendRRData: отправляет CIP-запрос (`timeout = 0`), возвращает CIP-ответ
    /// (payload элемента `0x00B2`). Требует previamente зарегистрированной сессии.
    pub fn send_rr_data(&mut self, cip_payload: &[u8]) -> Result<Vec<u8>, EipError> {
        self.send_rr_data_with_timeout(cip_payload, 0)
    }

    /// SendRRData с явным полем `timeout` запроса (тики таймаута EtherNet/IP;
    /// `0` — значение по умолчанию). Остальное — как у [`Self::send_rr_data`].
    pub fn send_rr_data_with_timeout(
        &mut self,
        cip_payload: &[u8],
        timeout: u16,
    ) -> Result<Vec<u8>, EipError> {
        let ctx = self.next_context();
        let packet =
            build_send_rr_data_with_timeout(self.session_handle, cip_payload, timeout, ctx);
        self.write_packet(&packet)?;
        let (header, body) = self.read_response(ctx)?;
        check_status(&header)?;
        Ok(extract_send_rr_payload(&body)?.to_vec())
    }

    /// UnregisterSession: закрывает сессию.
    ///
    /// Отправляет 24-байтовый фрейм и сбрасывает дескриптор; ответ НЕ читается
    /// (сервер вправе сразу закрыть соединение). Ошибки `ConnectionReset` /
    /// `BrokenPipe` считаются штатным закрытием (`Ok(())`); прочие — ошибка.
    pub fn unregister_session(&mut self) -> Result<(), EipError> {
        let ctx = self.next_context();
        let packet = build_unregister_session(self.session_handle, ctx);
        let write_result = self.write_packet(&packet);
        self.session_handle = 0;
        match write_result {
            Ok(()) => Ok(()),
            Err(EipError::Io(err))
                if matches!(
                    err.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                ) =>
            {
                Ok(())
            }
            Err(other) => Err(other),
        }
    }

    /// Следующий контекст отправителя (инкремент перед использованием).
    fn next_context(&mut self) -> u64 {
        self.sender_context = self.sender_context.wrapping_add(1);
        self.sender_context
    }

    fn write_packet(&mut self, packet: &[u8]) -> Result<(), EipError> {
        self.last_tx_frame = packet.to_vec();
        self.stream.write_all(packet)?;
        Ok(())
    }

    /// Читает заголовок ответа и `length` байт его тела; сверяет эхо
    /// `sender_context` и код статуса.
    ///
    /// `last_rx_frame` сбрасывается перед чтением и заполняется (заголовок 24 B +
    /// тело) ДО разбора — для сырых TX/RX-дампов.
    fn read_response(
        &mut self,
        expected_ctx: u64,
    ) -> Result<(EncapsulationHeader, Vec<u8>), EipError> {
        self.last_rx_frame.clear();
        let mut head = [0u8; HEADER_SIZE];
        self.stream.read_exact(&mut head)?;
        let header = EncapsulationHeader::from_bytes(&head);
        let echoed = header.sender_context_u64();
        if echoed != expected_ctx {
            self.last_rx_frame.extend_from_slice(&head);
            return Err(EipError::ContextMismatch {
                sent: expected_ctx,
                echoed,
            });
        }
        let mut body = vec![0u8; usize::from(header.length)];
        if header.length > 0 {
            self.stream.read_exact(&mut body)?;
        }
        self.last_rx_frame.extend_from_slice(&head);
        self.last_rx_frame.extend_from_slice(&body);
        Ok((header, body))
    }
}

/// Разворачивает [`ToSocketAddrs`] в первый `SocketAddr` (для
/// `TcpStream::connect_timeout`).
fn to_socket_addr(addr: impl ToSocketAddrs) -> Result<SocketAddr, EipError> {
    addr.to_socket_addrs()?
        .next()
        .ok_or_else(|| EipError::InvalidFormat("address resolution: no addresses".to_owned()))
}

/// Проверяет код статуса заголовка ответа.
fn check_status(header: &EncapsulationHeader) -> Result<(), EipError> {
    if header.status != 0 {
        Err(EipError::Status(header.status))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn header_roundtrip_is_little_endian() {
        let header = EncapsulationHeader {
            command: 0x006F,
            length: 0x1234,
            session_handle: 0xDEAD_BEEF,
            status: 0x0000_0100,
            sender_context: [1, 2, 3, 4, 5, 6, 7, 8],
            options: 0xAAAA_BBBA,
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), 24);

        // Явная проверка LE-порядка по байтам.
        assert_eq!(bytes[0..2], 0x006Fu16.to_le_bytes()); // command
        assert_eq!(bytes[2..4], 0x1234u16.to_le_bytes()); // length
        assert_eq!(bytes[4..8], 0xDEAD_BEEFu32.to_le_bytes()); // session_handle
        assert_eq!(bytes[8..12], 0x0000_0100u32.to_le_bytes()); // status
        assert_eq!(&bytes[12..20], &[1, 2, 3, 4, 5, 6, 7, 8]); // sender_context
        assert_eq!(bytes[20..24], 0xAAAA_BBBAu32.to_le_bytes()); // options

        let parsed = EncapsulationHeader::from_bytes(&bytes);
        assert_eq!(parsed, header);
        assert_eq!(
            parsed.sender_context_u64(),
            u64::from_le_bytes([1, 2, 3, 4, 5, 6, 7, 8])
        );
    }

    #[test]
    fn build_register_session_exact_bytes() {
        let expected: Vec<u8> = [
            // Encapsulation header: command=0x0065, length=4, session=0,
            // status=0, sender_context=0, options=0 (ровно 24 байта).
            0x65, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x00, // protocol_version = 1
            0x00, 0x00, // options_flags = 0
        ]
        .to_vec();
        assert_eq!(build_register_session(0), expected);
        assert_eq!(build_register_session(0).len(), 28);

        // sender_context пишется в байты 12..20 (LE u64).
        let with_ctx = build_register_session(0x0102_0304_0506_0708);
        assert_eq!(&with_ctx[12..20], &0x0102_0304_0506_0708u64.to_le_bytes());
    }

    #[test]
    fn build_send_rr_data_exact_bytes() {
        let payload = [0x01u8, 0x02, 0x03];
        let packet = build_send_rr_data(0x1122_3344, &payload, 0);

        let expected: Vec<u8> = [
            // header: command=0x006F, length=8+4+4+3=19, session=0x11223344,
            // status=0, sender_context=0, options=0
            0x6F, 0x00, 0x13, 0x00, 0x44, 0x33, 0x22, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, // interface_handle = 0
            0x00, 0x00, // timeout = 0
            0x02, 0x00, // item_count = 2
            0x00, 0x00, // item 1: Null Address, type=0x0000, len=0
            0x00, 0x00, 0xB2, 0x00, 0x03,
            0x00, // item 2: Unconnected Data, type=0x00B2, len=3
            0x01, 0x02, 0x03, // payload
        ]
        .to_vec();
        assert_eq!(packet, expected);
        assert_eq!(packet.len(), 24 + 19);
        // Тело до CPF-элементов — ровно 8 байт (interface_handle+timeout+item_count).
        assert_eq!(&packet[24..32], &[0, 0, 0, 0, 0, 0, 2, 0]);
    }

    #[test]
    fn send_rr_body_header_is_eight_bytes() {
        assert_eq!(SEND_RR_DATA_BODY_HEADER_LEN, 8);
        let packet = build_send_rr_data_with_timeout(0x0102_0304, &[], 0x000A, 7);
        // Тело: шапка (8) + item1 (4) + заголовок item2 (4) = 16 при пустом payload.
        assert_eq!(u16::from_le_bytes([packet[2], packet[3]]), 16); // length
        assert_eq!(&packet[28..30], &0x000Au16.to_le_bytes()); // timeout прокинут
    }

    #[test]
    fn extract_send_rr_payload_valid() {
        let mut body = vec![0u8; 4]; // interface_handle = 0
        body.extend_from_slice(&10u16.to_le_bytes()); // timeout = 10
        body.extend_from_slice(&2u16.to_le_bytes()); // item_count = 2
        body.extend_from_slice(&0x0000u16.to_le_bytes()); // item1 type
        body.extend_from_slice(&0u16.to_le_bytes()); // item1 len = 0
        body.extend_from_slice(&0x00B2u16.to_le_bytes()); // item2 type
        body.extend_from_slice(&3u16.to_le_bytes()); // item2 len = 3
        body.extend_from_slice(&[0xAA, 0xBB, 0xCC]); // payload

        assert_eq!(extract_send_rr_payload(&body).unwrap(), &[0xAA, 0xBB, 0xCC]);
    }

    #[test]
    fn extract_send_rr_payload_errors() {
        // Элемент 0x00B2 отсутствует: в ошибке — список найденных (type_id, len).
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&10u16.to_le_bytes());
        body.extend_from_slice(&2u16.to_le_bytes());
        body.extend_from_slice(&0x0000u16.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&0x006Fu16.to_le_bytes());
        body.extend_from_slice(&2u16.to_le_bytes());
        body.extend_from_slice(&[0x01, 0x02]);

        let err = extract_send_rr_payload(&body).unwrap_err();
        let EipError::InvalidFormat(msg) = &err else {
            panic!("expected InvalidFormat, got {err:?}");
        };
        assert!(msg.contains("no Unconnected Data item (0x00B2)"), "{msg}");
        assert!(msg.contains("0x0000 (len 0)"), "{msg}");
        assert!(msg.contains("0x006F (len 2)"), "{msg}");

        // Обрезанное тело: элемент обещает 100 байт, данных нет.
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&10u16.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&0x00B2u16.to_le_bytes());
        body.extend_from_slice(&100u16.to_le_bytes());
        body.extend_from_slice(&[0x01, 0x02]);
        assert!(matches!(
            extract_send_rr_payload(&body),
            Err(EipError::ShortBuffer { .. })
        ));

        // Слишком короткий буфер (< 8 байт).
        assert!(matches!(
            extract_send_rr_payload(&[0u8; 7]),
            Err(EipError::ShortBuffer { .. })
        ));
    }

    /// Тело ответа SendRRData с CPF-элементами для произвольного CIP-payload.
    fn send_rr_body(cip_payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0u32.to_le_bytes()); // interface_handle
        body.extend_from_slice(&0u16.to_le_bytes()); // timeout
        body.extend_from_slice(&2u16.to_le_bytes()); // item_count = 2
        body.extend_from_slice(&0x0000u16.to_le_bytes()); // item1: Null Address
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&0x00B2u16.to_le_bytes()); // item2: Unconnected Data
        body.extend_from_slice(&(cip_payload.len() as u16).to_le_bytes());
        body.extend_from_slice(cip_payload);
        body
    }

    /// Собирает кадр ответа: заголовок + тело, с эхом sender_context.
    fn frame(command: u16, session: u32, status: u32, ctx: u64, body: &[u8]) -> Vec<u8> {
        let mut header = EncapsulationHeader {
            command,
            length: u16::try_from(body.len()).unwrap_or(u16::MAX),
            session_handle: session,
            status,
            sender_context: [0; 8],
            options: 0,
        };
        header.set_sender_context(ctx);
        let mut out = header.to_bytes().to_vec();
        out.extend_from_slice(body);
        out
    }

    /// Локальный TCP-сервер: обслуживает ОДИН соединение, отвечая `handler`
    /// на каждый принятый кадр (клиент шлёт несколько кадров в одной сессии).
    fn script_server<F: FnMut(&[u8]) -> Vec<u8> + Send + 'static>(
        mut handler: F,
    ) -> (SocketAddr, mpsc::Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            loop {
                let mut head = [0u8; 24];
                if stream.read_exact(&mut head).is_err() {
                    return;
                }
                let length = u16::from_le_bytes([head[2], head[3]]) as usize;
                let mut body = vec![0u8; length];
                if length > 0 && stream.read_exact(&mut body).is_err() {
                    return;
                }
                let mut request = head.to_vec();
                request.extend_from_slice(&body);
                let _ = tx.send(request.clone());
                let response = handler(&request);
                if stream.write_all(&response).is_err() {
                    return;
                }
            }
        });
        (addr, rx)
    }

    #[test]
    fn list_identity_parses_50_byte_reply() {
        // Реальный формат NX102 (CIP Vol.2, CPF 0x000C): item_count = 1,
        // type = 0x000C, item_len = 44, имя "NX102-1200" rev 2.9 — всего 50 B.
        let mut body = Vec::new();
        body.extend_from_slice(&1u16.to_le_bytes()); // item_count = 1
        body.extend_from_slice(&0x000Cu16.to_le_bytes()); // type_id = 0x000C
        body.extend_from_slice(&44u16.to_le_bytes()); // item_len = 44
        body.extend_from_slice(&1u16.to_le_bytes()); // encapsulation_version = 1
                                                     // sockaddr (16 байт, BE): 127.0.0.1:14481 (порт 0x3891).
        body.extend_from_slice(&[
            0x00, 0x02, 0x38, 0x91, 0x7F, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ]);
        body.extend_from_slice(&0x002Fu16.to_le_bytes()); // vendor_id (Omron, PCAP)
        body.extend_from_slice(&0x000Cu16.to_le_bytes()); // device_type
        body.extend_from_slice(&0x0BBBu16.to_le_bytes()); // product_code (NX102, PCAP)
        body.push(2); // revision_major = 2
        body.push(9); // revision_minor = 9
        body.extend_from_slice(&0x0000u16.to_le_bytes()); // status
        body.extend_from_slice(&0x0012_3456u32.to_le_bytes()); // serial_number
        body.push(10); // name_len = 10
        body.extend_from_slice(b"NX102-1200"); // product_name
        body.extend_from_slice(&[0x00]); // байт state после имени

        assert_eq!(body.len(), 50);
        let info = parse_list_identity(&body).unwrap();
        assert_eq!(
            info,
            IdentityInfo {
                vendor_id: 0x002F,
                device_type: 0x000C,
                product_code: 0x0BBB,
                revision_major: 2,
                revision_minor: 9,
                serial_number: 0x0012_3456,
                product_name: "NX102-1200".to_owned(),
            }
        );
        assert_eq!(info.display(), "NX102-1200 (rev 2.9), serial 0x00123456");

        // Некорректные варианты.
        let mut bad = body.clone();
        bad[0..2].copy_from_slice(&0u16.to_le_bytes()); // item_count = 0
        assert!(matches!(
            parse_list_identity(&bad),
            Err(EipError::InvalidFormat(_))
        ));
        let mut bad = body.clone();
        bad[2..4].copy_from_slice(&0x0001u16.to_le_bytes()); // type_id != 0x000C
        assert!(matches!(
            parse_list_identity(&bad),
            Err(EipError::InvalidFormat(_))
        ));
    }

    #[test]
    fn client_increments_sender_context_and_checks_echo() {
        // Сервер эхо-возвращает ctx; клиент должен инкрементировать контекст
        // на каждый кадр (ListIdentity -> RegisterSession -> SendRRData).
        let (addr, _rx) = script_server(|req| {
            let ctx = u64::from_le_bytes(req[12..20].try_into().unwrap());
            let command = u16::from_le_bytes([req[0], req[1]]);
            match command {
                CMD_LIST_IDENTITY => {
                    // Минимальный корректный ListIdentity-ответ: item_len = 33
                    // нулевых байт (name_len = 0).
                    let mut b = Vec::new();
                    b.extend_from_slice(&1u16.to_le_bytes());
                    b.extend_from_slice(&0x000Cu16.to_le_bytes());
                    b.extend_from_slice(&33u16.to_le_bytes());
                    b.extend_from_slice(&[0u8; 33]);
                    frame(command, 0, 0, ctx, &b)
                }
                CMD_REGISTER_SESSION => frame(command, 0x0000_016F, 0, ctx, &[]),
                CMD_SEND_RR_DATA => frame(command, 0x0000_016F, 0, ctx, &send_rr_body(&[])),
                other => frame(other, 0, 0, ctx, &[]),
            }
        });

        let mut client =
            EipClient::with_timeouts(addr, Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        assert_eq!(client.sender_context(), 0);
        let info = client.list_identity().unwrap();
        assert_eq!(info.product_name, ""); // 33 нулевых байт -> name_len=0
        assert_eq!(client.sender_context(), 1);
        let session = client.register_session().unwrap();
        assert_eq!(session, 0x0000_016F);
        assert_eq!(client.sender_context(), 2);
        let reply = client.send_rr_data(&[0x4C, 0x00]).unwrap();
        assert!(reply.is_empty());
        assert_eq!(client.sender_context(), 3);
    }

    #[test]
    fn client_detects_context_mismatch() {
        // Сервер отвечает с чужим sender_context -> ContextMismatch.
        let (addr, _rx) = script_server(|req| {
            let command = u16::from_le_bytes([req[0], req[1]]);
            frame(command, 0, 0, 0xDEAD_BEEF_DEAD_BEEF, &[])
        });
        let mut client =
            EipClient::with_timeouts(addr, Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let err = client.list_identity().unwrap_err();
        assert!(
            matches!(
                err,
                EipError::ContextMismatch {
                    sent: 1,
                    echoed: 0xDEAD_BEEF_DEAD_BEEF
                }
            ),
            "unexpected: {err:?}"
        );
    }

    #[test]
    fn unregister_sends_frame_and_resets_session() {
        // UnregisterSession: кадр уходит, дескриптор сбрасывается, ответ не читается.
        let (addr, _rx) = script_server(|req| {
            let command = u16::from_le_bytes([req[0], req[1]]);
            let ctx = u64::from_le_bytes(req[12..20].try_into().unwrap());
            let session = if command == CMD_REGISTER_SESSION {
                0x0000_016F
            } else {
                0
            };
            frame(command, session, 0, ctx, &[])
        });
        let mut client =
            EipClient::with_timeouts(addr, Duration::from_secs(2), Duration::from_secs(2)).unwrap();
        let session = client.register_session().unwrap();
        assert_eq!(session, 0x0000_016F);
        assert_eq!(client.session_handle(), 0x0000_016F);
        client.unregister_session().unwrap();
        assert_eq!(client.session_handle(), 0);
    }
}
