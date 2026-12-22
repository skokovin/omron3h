//! `cnc-geom` — прямая геометрия станка «217 CNC32R3» (TASK3 omron3h).
//!
//! Конвейер **без** промежуточного слоя `LRA/YBC`:
//!
//! - **`STEP → CenterlineSegment → BukumStep[]`**: [`step_import`] разбирает
//!   ISO 10303-21 (парсер — крейт `ruststep`, pure-Rust, без FFI) и строит
//!   осевую линию трубы; [`program::centerline_to_bukum_steps`] переводит её
//!   СТРОГО в `StepOp::Bukum` + завершающий `StepOp::End` (`Rolling`/`Delme`
//!   остаются ручными);
//! - **`BukumStep[] → PipePreview`**: [`program::bukum_steps_to_preview`]
//!   строит 3D-полилинии трубы для визуализации в `cnc-hmi`
//!   (`egui` + `wgpu`), с зеркальным режимом `Sol/Sağ Büküm`;
//! - [`limits::check_step_limits`] — проверка программы против лимитов
//!   `Settings`/`ParSettings`.
//!
//! Правила `AGENTS.md`: `#![forbid(unsafe_code)]`, вся линейная алгебра —
//! через `nalgebra` (правило 6), ошибки — `thiserror`/`Result` без паник,
//! имена функций/переменных — строго английские (правило 12).

#![forbid(unsafe_code)]

pub mod centerline;
pub mod error;
pub mod limits;
pub mod program;
pub mod step_import;

pub use centerline::{
    order_and_chain_segments, total_developed_length, Arc, BendDirection, CenterlineSegment,
    GeomTolerance, Line,
};
pub use error::GeomError;
pub use limits::{check_step_limits, LimitViolation};
pub use program::{
    bukum_steps_to_preview, bukum_steps_to_preview_with_options, centerline_to_bukum_steps,
    match_mould_for_clr, smoothstep, BukumConvertOptions, PipePreview, PreviewOpKind,
    PreviewOptions, PreviewSegment,
};
pub use step_import::{
    import_step_centerline, import_step_centerline_file, StepCurveMode, StepImportOptions,
    StepImportResult,
};
