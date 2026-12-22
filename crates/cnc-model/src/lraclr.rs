//! Проекция «бинарный рецепт → команды станка» ([`Lraclr`], TASK9).
//!
//! [`Lraclr`] — аналог `LRACLR` из ftd (`src/algo/cnc.rs`): одна команда станка
//! с номерами `id1`/`id2`, подачей `l`, поворотом `r`, углом гиба `a` и
//! радиусом kalıp `clr`. Поле `pipe_radius` — внешний параметр (в бинарном
//! рецепте диаметра трубы нет).
//!
//! Источник CLR/R — таблицы бинаря (рецепт самодостаточен, внешних данных нет):
//! - `R` = col 3 строки `BukumData` (`döndürme` — поворот вокруг оси трубы) —
//!   напрямую, без конверсии;
//! - `CLR` = `Settings(9, mould_no) / 2` (таблица kalıp; `mould_no` = номер
//!   kolıp = col 1 строки `BukumData`; деление на 2 — формула экспорта
//!   `SaveRecipe`, RECIPE_FORMATS §3.1; НЕ багованный экспортный вариант
//!   `Settings(9,1)` для всех kalıp);
//! - `L` = col 2 (`feed`), `A` = col 4 (`bend_angle`) — напрямую.
//!
//! Вспомогательные функции ftd (`to_array`, `save_csv`, `rotate_by_id`,
//! `reverse`/`optimize_lraclr`) НЕ копируются — мёртвый код для этого шага;
//! добавить позже по мере нужды.
//!
//! Крейт остаётся лёгким: `Reflect`/serde сюда не тащим (без bevy).

use crate::binary_recipe::BinaryRecipe;
use crate::machine::{BukumStep, SettingsView, StepOp};

/// Команда станка (аналог `LRACLR` из ftd).
///
/// Shape-совместима с ftd `LRACLR` (`{id1, id2, l, r, a, clr, pipe_radius}`),
/// но без `Reflect` (bevy) и без serde — `cnc-model` их не тянет.
#[derive(Debug, Clone, PartialEq, Copy)]
pub struct Lraclr {
    /// Номер команды: позиция в отфильтрованном Büküm-списке (`recipe_to_lraclr`).
    pub id1: i32,
    /// Номер следующей команды (`id1 + 1`) — цепочка команд, конвенция ftd.
    pub id2: i32,
    /// `L` — ilerleme (подача), col 2 строки `BukumData`.
    pub l: f64,
    /// `R` — döndürme (поворот вокруг оси трубы), col 3 строки `BukumData`.
    pub r: f64,
    /// `A` — угол гиба `Büküm_Açısı`, col 4 строки `BukumData`.
    pub a: f64,
    /// `CLR` — радиус kalıp: `Settings(9, mould_no) / 2`.
    pub clr: f64,
    /// Радиус трубы — внешний параметр (в бинаре не хранится).
    pub pipe_radius: f64,
}

impl Default for Lraclr {
    fn default() -> Self {
        Self {
            id1: 0,
            id2: 0,
            l: 0.0,
            r: 0.0,
            a: 0.0,
            clr: 0.0,
            pipe_radius: 0.0,
        }
    }
}

/// Радиус kalıp: `Settings(9, mould_no) / 2` (строка 9 `Settings` — таблица
/// kalıp; `mould_no` — номер kolıp = col 1 строки `BukumData`; деление на 2 —
/// формула экспорта `SaveRecipe`, RECIPE_FORMATS §3.1).
///
/// Колонка kalıp №`n` — `Settings(9, n)`, `n` ∈ 1..=4 (диаметры kalıp 1..4,
/// см. [`SettingsView::mould_dias`]).
///
/// Краевые случаи (документированное решение):
/// - `mould_no` не целое, NaN или вне 1..=4 → fallback на колонку 1 (kalıp №1)
///   — тот же выбор, что в исправленном экспорте `ybc_csv`;
/// - ячейка таблицы пуста/ноль (kalıp не настроен) → радиус `0.0`; вызывающий
///   код обязан проверить результат (тихой подмены значения нет).
#[must_use]
pub fn mold_radius(settings: &SettingsView, mould_no: f64) -> f64 {
    let column = if mould_no.fract() == 0.0 && (1.0..=4.0).contains(&mould_no) {
        mould_no as usize
    } else {
        1
    };
    settings.rows[9][column] / 2.0
}

/// Проекция одной строки `BukumData` в команду [`Lraclr`].
///
/// `Some` только для [`StepOp::Bukum`] (`l = feed`, `r = rotation`,
/// `a = bend_angle`, `clr = [`mold_radius`][mold_radius]`(settings, mould_no)`);
/// для остальных операций (Rolling/Delme/Special/Son/NoOp/EmptyOrUnknown) —
/// `None`.
///
/// `idx` — последовательный номер команды в итоговом списке (конвенция ftd:
/// `id1 = idx`, `id2 = idx + 1`); `pipe_radius` — внешний параметр (в бинаре
/// не хранится).
///
/// `settings` — вью таблицы `Settings` рецепта (необходима для расчёта `clr`;
/// в исходной спецификации TASK9 параметр в сигнатуре пропущен — добавлен как
/// вытекающий из формулы `clr`).
#[must_use]
pub fn step_to_lraclr(
    step: &BukumStep,
    settings: &SettingsView,
    idx: usize,
    pipe_radius: f64,
) -> Option<Lraclr> {
    match &step.op {
        StepOp::Bukum {
            mould_no,
            feed,
            rotation,
            bend_angle,
            ..
        } => Some(Lraclr {
            id1: idx as i32,
            id2: (idx + 1) as i32,
            l: *feed,
            r: *rotation,
            a: *bend_angle,
            clr: mold_radius(settings, *mould_no),
            pipe_radius,
        }),
        _ => None,
    }
}

/// Проекция всего рецепта: фильтр Büküm-строк `BukumData[0..50]` + маппинг
/// (`id1 = idx`, `id2 = idx + 1`, где `idx` — позиция в отфильтрованном
/// списке команд, конвенция ftd).
///
/// Строки 50..200 (`BinaryRecipe::extra_rows`) не обрабатываются — их не
/// загружает VB-загрузчик (в реальных 90 файлах станка они пусты). Строки
/// после `Son` — пустые (`op = 0`), в [`StepOp::EmptyOrUnknown`] → отсеиваются
/// фильтром автоматически.
#[must_use]
pub fn recipe_to_lraclr(recipe: &BinaryRecipe, pipe_radius: f64) -> Vec<Lraclr> {
    let settings = SettingsView::new(&recipe.settings);
    let mut commands = Vec::new();
    for row in &recipe.bukum_rows {
        let step = BukumStep::from_raw_row(row);
        if let Some(command) = step_to_lraclr(&step, &settings, commands.len(), pipe_radius) {
            commands.push(command);
        }
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary_recipe::BinaryRecipe;
    use crate::machine::{StepOp, BUKUM_COLS, BUKUM_ROWS, SETTINGS_COLS, SETTINGS_ROWS};

    /// Таблица kalıp как в реальном рецепте «daf x-g alt boru 24»:
    /// diametr 260/270/470 (kalıp 1..3), kalıp 4 не настроен.
    fn kalip_table() -> [[f64; SETTINGS_COLS]; SETTINGS_ROWS] {
        let mut rows = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        rows[9][0] = 60.0; // диаметр трубы
        rows[9][1] = 260.0; // kalıp 1
        rows[9][2] = 270.0; // kalıp 2
        rows[9][3] = 470.0; // kalıp 3
        rows[9][4] = 0.0; // kalıp 4 не настроен
        rows
    }

    fn bukum_step(mould_no: f64, feed: f64, rotation: f64, bend_angle: f64) -> BukumStep {
        BukumStep {
            op: StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                springback_angle: 0.0,
                col6_aux: 0.0,
                speeds: [0.0; 9],
                reserved: [0.0; 4],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        }
    }

    fn empty_recipe() -> BinaryRecipe {
        BinaryRecipe {
            bukum_rows: [[0.0; BUKUM_COLS]; BUKUM_ROWS],
            extra_rows: Vec::new(),
            settings: kalip_table(),
            selections: [false; crate::machine::BOOL32_LEN],
            truncated_tail: false,
        }
    }

    #[test]
    fn mold_radius_from_kalip_table() {
        let rows = kalip_table();
        let settings = SettingsView::new(&rows);
        // Реальные значения рецепта «daf x-g alt boru 24»: 270/2 и 470/2.
        assert_eq!(mold_radius(&settings, 2.0), 135.0);
        assert_eq!(mold_radius(&settings, 3.0), 235.0);
        assert_eq!(mold_radius(&settings, 1.0), 130.0);
        // Краевые случаи: не целое / вне диапазона / NaN → fallback kalıp №1.
        assert_eq!(mold_radius(&settings, 0.0), 130.0);
        assert_eq!(mold_radius(&settings, 5.0), 130.0);
        assert_eq!(mold_radius(&settings, -2.0), 130.0);
        assert_eq!(mold_radius(&settings, 2.5), 130.0);
        assert_eq!(mold_radius(&settings, f64::NAN), 130.0);
        // Пустая ячейка (kalıp 4 не настроен) → радиус 0.0.
        assert_eq!(mold_radius(&settings, 4.0), 0.0);
    }

    #[test]
    fn step_to_lraclr_only_for_bukum() {
        let rows = kalip_table();
        let settings = SettingsView::new(&rows);

        let step = bukum_step(3.0, 420.0, 0.0, 35.0);
        let cmd = step_to_lraclr(&step, &settings, 7, 25.0);
        assert_eq!(
            cmd,
            Some(Lraclr {
                id1: 7,
                id2: 8,
                l: 420.0,
                r: 0.0,
                a: 35.0,
                clr: 235.0,
                pipe_radius: 25.0,
            })
        );

        // Остальные операции → None (фильтр Büküm).
        let non_bukum = [
            BukumStep {
                op: StepOp::Rolling {
                    mould_no: 1.0,
                    feed: 105.0,
                    rotation: 0.0,
                    angle1: 12.5,
                    angle2: 12.5,
                    arc_length: 600.0,
                    rotation_angle: 1.0,
                    rolling_speed: 299.6,
                    dia1: 6.0,
                    dia2: 0.0,
                    pitch: 0.0,
                    tail: [0.0; 8],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::Delme {
                    mould_no: 1.0,
                    feed: 500.0,
                    rotation: -179.0,
                    raw_tail: [0.0; 16],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::Special {
                    mould_no: 0.0,
                    positions: [0.0; 5],
                    axis_codes: [1, 2, 3, 4, 5],
                    speeds: [0.0; 5],
                    tail: [0.0; 3],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::End {
                    mould_no: 3.0,
                    total_length: 420.0,
                    raw_rest: [0.0; 17],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::NoOp,
                durma: false,
                raw_opcode_extra: 0.0,
            },
        ];
        for step in &non_bukum {
            assert_eq!(
                step_to_lraclr(step, &settings, 0, 25.0),
                None,
                "op code {}",
                step.op_code()
            );
        }
    }

    #[test]
    fn recipe_to_lraclr_filters_and_maps() {
        let mut recipe = empty_recipe();
        // Строка 0 — Büküm (kalıp 3), строка 1 — Rolling, строка 2 — Büküm
        // (kalıp 2), строка 3 — Son, остальные пусты.
        recipe.bukum_rows[0] = [
            1.0, 3.0, 420.0, 0.0, 35.0, 0.0, 400.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        recipe.bukum_rows[1] = [
            2.0, 3.0, 140.0, 0.0, 25.0, 1.0, 1190.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        recipe.bukum_rows[2] = [
            1.0, 2.0, 135.0, 0.0, 7.0, 0.0, 1300.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        recipe.bukum_rows[3] = [
            16.0, 3.0, 420.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];

        let commands = recipe_to_lraclr(&recipe, 25.0);
        // Фильтр: 2 Büküm-строки → 2 команды (Rolling/Son/пустые отсеяны).
        assert_eq!(commands.len(), 2);
        // Маппинг id1/id2 — последовательные номера в отфильтрованном списке.
        assert_eq!(
            commands[0],
            Lraclr {
                id1: 0,
                id2: 1,
                l: 420.0,
                r: 0.0,
                a: 35.0,
                clr: 235.0,
                pipe_radius: 25.0,
            }
        );
        assert_eq!(
            commands[1],
            Lraclr {
                id1: 1,
                id2: 2,
                l: 135.0,
                r: 0.0,
                a: 7.0,
                clr: 135.0,
                pipe_radius: 25.0,
            }
        );
    }

    #[test]
    fn lraclr_default_is_zero() {
        let cmd = Lraclr::default();
        assert_eq!(
            cmd,
            Lraclr {
                id1: 0,
                id2: 0,
                l: 0.0,
                r: 0.0,
                a: 0.0,
                clr: 0.0,
                pipe_radius: 0.0
            }
        );
    }
}
