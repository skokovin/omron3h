//! TASK18: live-превью из программы MockPlc — труба НЕ вырожденная.
//!
//! Цепь целиком: MockPlc с `initial_arrays` из реального рецепта (как
//! `--mock` в main.rs) → poller → snapshot → `model_from_snapshot` →
//! `lraclr_from_program_rows` → `pipe_path`. Проверяем, что в трубе есть
//! дуги (гибки), а не прямая рейка/«диск» из формулы-константы.

use std::time::Duration;

use cnc_hmi::layout;
use cnc_hmi::otomatik_screen::model_from_snapshot;
use cnc_hmi::pipe_preview::{lraclr_from_program_rows, settings_table};
use cnc_hmi::recipe_list::{RecipeStatus, scan_recipe_dir};
use cnc_model::binary_recipe::parse_binary_recipe;
use cnc_model::pipe3d::{PipeSeg, pipe_path};
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::{PlcConfig, PlcPoller};
use cnc_plc::tags::{PollScreen, TAG_BUKUM_DATA, TAG_SETTINGS};

/// 2D-таблица LREAL → байты row-major (как `MockDb::arrays`).
fn flatten_lreal<const N: usize>(rows: &[[f64; N]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[test]
fn live_preview_from_mock_program_has_bends() {
    // Первый валидный рецепт каталога (как mock_program_arrays в main.rs).
    let dir = layout::default_recipe_dir();
    let scan = scan_recipe_dir(&dir);
    let entry = scan
        .entries
        .iter()
        .find(|entry| entry.status == RecipeStatus::Valid)
        .expect("валидный рецепт в assets/recipe");
    let recipe = parse_binary_recipe(&std::fs::read(&entry.path).expect("чтение рецепта"))
        .expect("рецепт парсится");

    let mut mock = MockPlc::start_with_options(
        "127.0.0.1:0",
        MockOptions {
            initial_arrays: vec![
                (TAG_BUKUM_DATA.to_owned(), flatten_lreal(&recipe.bukum_rows)),
                (TAG_SETTINGS.to_owned(), flatten_lreal(&recipe.settings)),
            ],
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
    let poller = PlcPoller::start(config).expect("запуск poller");
    poller.set_screen(PollScreen::Program);
    poller.refresh_all();

    // Ждём, пока snapshot прочитает BukumData/Settings (поллер — фон).
    let snap = {
        let mut snap = poller.snapshot();
        for _ in 0..100 {
            if snap.bukum_data.is_some() && snap.settings.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            snap = poller.snapshot();
        }
        snap
    };
    poller.shutdown();

    let model = model_from_snapshot(&snap);
    assert!(!model.program_rows.is_empty(), "строки программы прочитаны");
    // Данные-фидельность: первая строка модели = первая строка рецепта.
    assert_eq!(model.program_rows[0].l, recipe.bukum_rows[0][2]);
    assert_eq!(model.program_rows[0].r, recipe.bukum_rows[0][3]);
    assert_eq!(model.program_rows[0].a, recipe.bukum_rows[0][4]);

    let settings = settings_table(snap.settings.as_deref().expect("settings")).expect("таблица");
    let commands = lraclr_from_program_rows(&model.program_rows, Some(&settings), 30.0);
    assert!(!commands.is_empty(), "в рецепте есть операции гиба");

    let path = pipe_path(&commands);
    assert!(!path.is_empty(), "путь трубы построен");
    assert!(
        path.iter().any(|seg| matches!(seg, PipeSeg::Arc { .. })),
        "труба имеет гибки (дуги), а не прямую рейку/диск: {path:?}"
    );

    mock.shutdown();
}
