//! `cnc-model` — предметная модель станка «217 CNC32R3» и кодеки рецептов
//! (TASK2 omron3h). Крейт полностью автономен: **никакого сетевого кода, CIP и
//! зависимости от `cnc-plc`** (правило 8 `AGENTS.md`).
//!
//! Правила проекта:
//! - `#![forbid(unsafe_code)]`;
//! - без паник (`unwrap`/`expect` только в тестах), идиоматичный `Result` + `?`;
//! - типизированные ошибки через `thiserror` ([`ModelError`]).
//!
//! Модули:
//! - [`error`] — [`ModelError`];
//! - [`machine`] — размерности подтверждённого NX102-1200, [`machine::BukumStep`]
//!   (типизированный шаг `BukumData` с lossless round-trip), вью по осям/настройкам/
//!   выборкам, пересчёт скоростей в проценты;
//! - [`otomatik`] — модель экрана «Otomatik Çalışma» (FormOtomatik, TASK10):
//!   [`otomatik::OtomatikModel`]/[`otomatik::ProgOp`]/[`otomatik::status_text`]
//!   из сырых массивов ПЛК (кнопки, оси, статус, программа);
//! - [`binary_recipe`] — парсер/кодировщик бинарных рецептов `Rolling/Recipe/*`
//!   (записи по 6 ASCII-байт, `True`/`False`-исправление legacy-бага `Selections`);
//! - [`hex_recipe`] — импорт HEX-рецептов `Rolling/Recipe/Recipe hakkı/*`
//!   (плоская сетка 4-символьных полей, знаковый i16/10);
//! - [`ybc_csv`] — экспорт/импорт CSV `ybc/*.csv` (исправленный выбор радиуса kalıp);
//! - [`alarm_log`] — журнал аварий `Rolling/ALARMS/<YYYY>/<M>Ay/GunDD` (записи 22 B);
//! - [`lraclr`] — проекция «бинарный рецепт → команды станка» (`Lraclr`,
//!   аналог `LRACLR` из ftd; TASK9).
//! - [`pipe3d`] — 3D-геометрия трубы из команд станка: [`pipe_path`] (путь из
//!   прямых/дуг, кинематика ftd) и [`tube_mesh`] (watertight-сетка трубы с
//!   внешними нормалями для 3D-рендера; TASK14).
//!
//! Источник истины по форматам — `./docs/RECIPE_FORMATS.md`, `./docs/VB_PROTOCOL_MAP.md`,
//! `./docs/PCAP_SUMMARY.md` и реальные файлы `/home/user1/omron/machine` (READ-ONLY).

#![forbid(unsafe_code)]

pub mod alarm_log;
pub mod binary_recipe;
pub mod error;
pub mod hex_recipe;
pub mod lraclr;
pub mod machine;
pub mod otomatik;
pub mod pipe3d;
pub mod ybc_csv;

pub use alarm_log::{alarm_log_path, AlarmEntry};
pub use binary_recipe::BinaryRecipe;
pub use error::ModelError;
pub use hex_recipe::{DelmePolicy, HexHeader, HexImportOptions, HexRecipe};
pub use lraclr::{mold_radius, recipe_to_lraclr, step_to_lraclr, Lraclr};
pub use machine::{
    axis_io_high_word, bool32_from_u32, bool32_to_u32, percent_to_speed, program_end_index,
    speed_to_percent, AxisRow, AxisStatusView, BukumStep, IoStatusView, ManualSettings,
    ParSelectionsView, ParSettingsView, SelectionsView, SettingsView, StepOp, AXIS_STATUS_COLS,
    AXIS_STATUS_ROWS, BOOL32_LEN, BUKUM_COLS, BUKUM_ROWS, MANUAL_SETTINGS_DEFAULT_COLS,
    MANUAL_SETTINGS_DEFAULT_ROWS, PAR_SETTINGS_COLS, PAR_SETTINGS_ROWS, RECIPE_BUKUM_ROWS,
    SETTINGS_COLS, SETTINGS_ROWS,
};
pub use otomatik::{status_text, AxisView, ButtonStates, OtomatikModel, ProgOp, ProgRow};
pub use pipe3d::{path_length, pipe_path, tube_mesh, PipeSeg, TubeMesh, DEFAULT_BEND_RADIUS};
pub use ybc_csv::{YbcProgram, YbcStep};
