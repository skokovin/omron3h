//! Проекция «бинарь → LRACLR» на **реальном рецепте станка** (TASK9).
//!
//! Fixture — копия реального рецепта `/home/user1/omron/machine/Rolling/Recipe/
//! Adana yedek/Recipe/daf x-g alt boru 24` (26591 B; 12 Büküm-строк + Son;
//! таблица kalıp: `Settings(9,2)=270`, `Settings(9,3)=470`). Копирование из
//! READ-ONLY-источника разрешено; fixture зафиксирован в репозитории, поэтому
//! тест не зависит от доступности каталога станка.

use std::path::Path;

use cnc_model::binary_recipe::parse_binary_recipe;
use cnc_model::lraclr::{mold_radius, recipe_to_lraclr, step_to_lraclr, Lraclr};
use cnc_model::machine::{BukumStep, SettingsView, StepOp};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/daf_x-g_alt_boru_24"
);

fn load_fixture() -> cnc_model::binary_recipe::BinaryRecipe {
    let bytes = std::fs::read(Path::new(FIXTURE)).expect("fixture рецепта должен читаться");
    parse_binary_recipe(&bytes).expect("fixture должен разбираться")
}

/// Таблица kalıp реального рецепта: 270/2 = 135 (kalıp 2), 470/2 = 235 (kalıp 3).
#[test]
fn mold_radius_matches_real_recipe_table() {
    let recipe = load_fixture();
    let settings = SettingsView::new(&recipe.settings);
    // Исходные ячейки таблицы kalıp (строка 9 `Settings`).
    assert_eq!(recipe.settings[9][2], 270.0);
    assert_eq!(recipe.settings[9][3], 470.0);
    assert_eq!(mold_radius(&settings, 2.0), 135.0);
    assert_eq!(mold_radius(&settings, 3.0), 235.0);
}

/// Проекция всего рецепта: фильтр Büküm + L/R/A/CLR + цепочка id1/id2.
#[test]
fn recipe_projection_daf_x_g_alt_boru_24() {
    let recipe = load_fixture();
    let settings = SettingsView::new(&recipe.settings);

    // Фильтр: число Lraclr == числу Büküm-строк (daf → 12; Son отсеивается).
    let bukom_count = recipe
        .bukum_rows
        .iter()
        .filter(|row| ((row[0] as i64) & 0xFF) == 1)
        .count();
    assert_eq!(bukom_count, 12, "в рецепте должно быть 12 Büküm-строк");

    let commands = recipe_to_lraclr(&recipe, 25.0);
    assert_eq!(commands.len(), bukom_count);

    // Построчная сверка: l/r/a — точное совпадение с feed/rotation/bend_angle,
    // clr == mold_radius(mould_no), id1/id2 — последовательная цепочка.
    let mut idx = 0usize;
    for row in recipe.bukum_rows.iter() {
        let step = BukumStep::from_raw_row(row);
        let StepOp::Bukum {
            mould_no,
            feed,
            rotation,
            bend_angle,
            ..
        } = &step.op
        else {
            continue; // фильтр: всё кроме Büküm пропускается
        };
        let cmd = &commands[idx];
        assert_eq!(cmd.id1, idx as i32, "id1 строки {idx}");
        assert_eq!(cmd.id2, (idx + 1) as i32, "id2 строки {idx}");
        assert_eq!(cmd.l, *feed, "L строки {idx}");
        assert_eq!(cmd.r, *rotation, "R строки {idx}");
        assert_eq!(cmd.a, *bend_angle, "A строки {idx}");
        assert_eq!(
            cmd.clr,
            mold_radius(&settings, *mould_no),
            "CLR строки {idx}"
        );
        assert_eq!(cmd.pipe_radius, 25.0, "pipe_radius — сквозной параметр");
        idx += 1;
    }
    assert_eq!(idx, commands.len());

    // Точечные CLR: kalıp 2 → 135, kalıp 3 → 235 (строки 0..=2 — kalıp 3,
    // строки 3..=8 — kalıp 2, строки 9..=11 — kalıp 3).
    assert_eq!(commands[0].clr, 235.0); // kalıp 3
    assert_eq!(commands[3].clr, 135.0); // kalıp 2
    assert_eq!(commands[11].clr, 235.0); // kalıp 3

    // Прямая проекция одной строки (строка 0: kalıp 3, ilerleme 420, угол 35).
    let row0 = recipe.bukum_rows[0];
    let step0 = BukumStep::from_raw_row(&row0);
    assert_eq!(
        step_to_lraclr(&step0, &settings, 0, 25.0),
        Some(Lraclr {
            id1: 0,
            id2: 1,
            l: 420.0,
            r: 0.0,
            a: 35.0,
            clr: 235.0,
            pipe_radius: 25.0,
        })
    );
    // Son-строка (строка 12) → None.
    let son_step = BukumStep::from_raw_row(&recipe.bukum_rows[12]);
    assert!(son_step.is_end());
    assert_eq!(step_to_lraclr(&son_step, &settings, 12, 25.0), None);
}
