//! `cnc-plc` — строго READ-ONLY клиент EtherNet/IP/CIP для Omron NX102-1200 (rev 2.9)
//! плюс локальный имитатор `mock-plc` для интеграционных тестов.
//!
//! Правила проекта (`AGENTS.md`):
//! - `#![forbid(unsafe_code)]`;
//! - поллер (`poller`) строго READ-ONLY; коды записи CIP (`0x4D`) добавлены
//!   в TASK15 по явному разрешению таска и включаются только опцией
//!   `MockOptions.accept_writes` в mock-plc (реальный станок — в другой
//!   стране, write-path проверяется против mock-plc);
//! - `thiserror` в библиотеке, `anyhow` только в бинарниках/тестах;
//! - `nalgebra` здесь не нужен (появится позже при добавлении геометрии).
//!
//! Модули:
//! - [`eip`] — инкапсуляция EtherNet/IP (24 B заголовок, ListIdentity/RegisterSession/
//!   UnregisterSession/SendRRData, автоинкрементный `sender_context` с проверкой эха);
//! - [`cip`] — CIP-сегменты пути (0x91/0x28/0x29/0x80 0x03), чанковые чтения `0x4C`,
//!   метаданные `0x4B`, декодеры типов;
//! - [`tags`] — константы размеров/имён тегов, `PlcSnapshot`, `PollScreen`, `PlcStatus`,
//!   `RttStats`;
//! - [`poller`] — фоновый приоритизированный поллер `PlcPoller` (поток + mpsc, backoff,
//!   `Arc<RwLock<SharedState>>`);
//! - [`mock_plc`] — локальный TCP-имитатор NX102-1200 для тестов;
//! - [`check`] — логика CLI `cnc-plc-check` (вынесена в крейт для интеграционных тестов).

#![forbid(unsafe_code)]

pub mod check;
pub mod cip;
pub mod eip;
pub mod mock_plc;
pub mod poller;
pub mod tags;

pub use cip::{CipDataType, CipError, CipReply, WriteValue};
pub use eip::{EipClient, EipError, IdentityInfo};
pub use poller::{PlcConfig, PlcError, PlcPoller, SharedState};
pub use tags::{PlcSnapshot, PlcStatus, PollScreen, RttStats};
