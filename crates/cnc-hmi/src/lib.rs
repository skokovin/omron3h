#![forbid(unsafe_code)]

//! # cnc-hmi — HMI станка CANSA 217 CNC32R3_5x (порт VB-программы на Rust)
//!
//! Первый шаг переноса VB.NET HMI (workspace `/home/user1/rustprojects/omron3h`,
//! таск TASK6): визуальный порт основного окна `FormMain` на Bevy 0.20.1 +
//! bevy_egui 0.43.1 (egui 0.36.2), как в проекте ftd.
//!
//! Текущее состояние: экран FormMain нарисован (фон, панель из 10 кнопок,
//! кнопки языков, шильдик модели); кнопка «Çıkış» штатно завершает приложение
//! (`AppExit`), кнопка «Otomatik Çalışma» (Tag «Otomatik») открывает экран
//! [`otomatik_screen`]; остальные кнопки ИНЕРТНЫЕ — клик только логируется.
//! Поведение кнопок, языковые переключения и работа с ПЛК (cnc-plc) —
//! будущие таски (PLAN.md).
//!
//! Модули:
//! - [`layout`] — чистые данные разметки FormMain (координаты из VB-Designer),
//!   проверяются юнит-тестами без GUI;
//! - [`form_main`] — отрисовка экрана в egui и его assets/состояние;
//! - [`otomatik_screen`] — egui-скелет экрана «Otomatik Çalışma» (TASK12):
//!   чистые layout-спеки + отрисовка по [`cnc_model::otomatik::OtomatikModel`]
//!   (модель экрана из TASK10); источник модели — [`otomatik_screen::ScreenSource`]:
//!   `Static` (демо/тесты) или `Live` (TASK13: `PlcPoller` из `cnc-plc` →
//!   `PlcSnapshot` → модель, каждый кадр UI).
//! - [`pipe_preview`] — 3D-окно «Önizleme 3D» (TASK14): строки программы →
//!   `cnc_model::pipe3d` (осевая линия + свип трубы) → bevy-меш с кэшем
//!   перестроек и фиксированной камерой; отрисовка в общей 3D-сцене
//!   (egui-панель превью прозрачная).
//! - [`write_path`] — write-path (TASK15): предохранители записи кнопок
//!   (Connected-only, модальное подтверждение, read-back, откат), IO-исполнитель
//!   `0x4D` и полевой журнал `--field-log`.

pub mod form_main;
pub mod layout;
pub mod otomatik_screen;
pub mod pipe_preview;
pub mod write_path;
