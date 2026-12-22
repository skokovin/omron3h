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
//! - [`recipe_list`] — список рецептов с диска (TASK17, шаг 1): метаданные
//!   файлов (имя, размер, статус парсинга); битые помечаются, не роняют UI.
//! - [`recipe_load`] — загрузка рецепта в ПЛК «Makineye Yükle» (TASK17, шаг 3):
//!   гейты (движение/SON), чанковая запись `0x4D` (стратегия A) с read-back и
//!   повтором, fallback поэлементно (стратегия B), верификация с якорями.
//! - [`recete_screen`] — экран «Reçete Sayfası» (TASK17, шаги 1–3): список
//!   рецептов с диска (замена `FileListBox1`), 3D-превью выбранного рецепта +
//!   таблица программы, модальное подтверждение и загрузка в ПЛК.

pub mod form_main;
pub mod layout;
pub mod otomatik_screen;
pub mod pipe_preview;
pub mod recete_screen;
pub mod recipe_list;
pub mod recipe_load;
pub mod write_path;
