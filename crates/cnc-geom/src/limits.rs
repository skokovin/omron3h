//! Проверка программы `BukumStep[]` против лимитов станка:
//! `Settings` (диаметры kalıp) и `ParSettings` (лимиты осей/угла).
//!
//! Семантика лимитов (docs/VB_PROTOCOL_MAP.md §5):
//! - `ParSettings(2,6)` — `MaxBükümAçı` (макс. угол гиба);
//! - `ParSettings(0,6)/(0,7)` — положительный/отрицательный лимиты каретки
//!   (диапазон ilerleme/подачи);
//! - `ParSettings(9,4)` — макс. длина гиба;
//! - `Settings[9][1..=4]` — диаметры kalıp 1..4 (должны быть > 0 для
//!   используемого номера).

use cnc_model::{BukumStep, ParSettingsView, SettingsView, StepOp, BUKUM_ROWS};

/// Одно нарушение лимита программы.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitViolation {
    /// Индекс строки программы (`None` — нарушение уровня программы).
    pub row: Option<usize>,
    /// Имя проверяемого поля (английское, по правилу 12 `AGENTS.md`).
    pub field: &'static str,
    /// Фактическое значение.
    pub value: f64,
    /// Нижняя граница (если есть).
    pub min: Option<f64>,
    /// Верхняя граница (если есть).
    pub max: Option<f64>,
    /// Человекочитаемое описание (английский, без паник).
    pub message: String,
}

/// Проверяет строку программы на нарушения лимитов; возвращает список
/// нарушений (пустой — программа допустима). Нарушения не являются
/// ошибками: вызывающий код решает, блокировать ли запуск.
///
/// Проверяется:
/// - длина программы `<= BUKUM_ROWS` (50, включая `End`);
/// - `Bukum`: `0 < bend_angle <= ParSettings(2,6)` (если `> 0`);
/// - `Bukum`/`Rolling`/`Delme`: подача против `ParSettings(0,6)/(0,7)` и
///   `ParSettings(9,4)` (лимиты применяются, когда установлены:
///   `(0,6) > 0`, `(0,7) < 0`, `(9,4) > 0`), а также `feed >= 0`;
/// - `Bukum`/`Rolling`/`Delme`: `mould_no ∈ 1..=4` (целое) и
///   `Settings[9][mould_no] > 0`.
#[must_use]
pub fn check_step_limits(
    steps: &[BukumStep],
    settings: &SettingsView,
    par: &ParSettingsView,
) -> Vec<LimitViolation> {
    let mut violations: Vec<LimitViolation> = Vec::new();

    if steps.len() > BUKUM_ROWS {
        violations.push(LimitViolation {
            row: None,
            field: "program_length",
            value: steps.len() as f64,
            min: None,
            max: Some(BUKUM_ROWS as f64),
            message: format!(
                "program has {} rows, BukumData limit is {BUKUM_ROWS}",
                steps.len()
            ),
        });
    }

    let carriage_max = par.rows[0][6];
    let carriage_min = par.rows[0][7];
    let max_bend_length = par.common(4).unwrap_or(0.0);
    let max_bend_angle = par.max_bend_angle();
    let mould_dias = settings.mould_dias();

    for (row, step) in steps.iter().enumerate() {
        match &step.op {
            StepOp::Bukum {
                feed,
                bend_angle,
                mould_no,
                ..
            } => {
                check_feed(
                    &mut violations,
                    row,
                    *feed,
                    carriage_max,
                    carriage_min,
                    max_bend_length,
                );
                check_bend_angle(&mut violations, row, *bend_angle, max_bend_angle);
                check_mould(&mut violations, row, *mould_no, &mould_dias);
            }
            StepOp::Rolling { feed, mould_no, .. } => {
                check_feed(
                    &mut violations,
                    row,
                    *feed,
                    carriage_max,
                    carriage_min,
                    max_bend_length,
                );
                check_mould(&mut violations, row, *mould_no, &mould_dias);
            }
            StepOp::Delme { feed, mould_no, .. } => {
                check_feed(
                    &mut violations,
                    row,
                    *feed,
                    carriage_max,
                    carriage_min,
                    max_bend_length,
                );
                check_mould(&mut violations, row, *mould_no, &mould_dias);
            }
            StepOp::Special { .. }
            | StepOp::End { .. }
            | StepOp::NoOp
            | StepOp::EmptyOrUnknown { .. } => {}
        }
    }

    violations
}

/// Подача (ilerleme): конечность, неотрицательность и лимиты каретки.
fn check_feed(
    violations: &mut Vec<LimitViolation>,
    row: usize,
    feed: f64,
    carriage_max: f64,
    carriage_min: f64,
    max_bend_length: f64,
) {
    if !feed.is_finite() {
        violations.push(LimitViolation {
            row: Some(row),
            field: "feed",
            value: feed,
            min: Some(0.0),
            max: None,
            message: format!("row {row}: feed is not finite ({feed})"),
        });
        return;
    }
    if feed < 0.0 {
        violations.push(LimitViolation {
            row: Some(row),
            field: "feed",
            value: feed,
            min: Some(0.0),
            max: None,
            message: format!("row {row}: negative feed {feed}"),
        });
    }
    if carriage_max > 0.0 && feed > carriage_max {
        violations.push(LimitViolation {
            row: Some(row),
            field: "feed",
            value: feed,
            min: None,
            max: Some(carriage_max),
            message: format!("row {row}: feed {feed} exceeds ParSettings(0,6) = {carriage_max}"),
        });
    }
    if carriage_min < 0.0 && feed < carriage_min {
        violations.push(LimitViolation {
            row: Some(row),
            field: "feed",
            value: feed,
            min: Some(carriage_min),
            max: None,
            message: format!("row {row}: feed {feed} below ParSettings(0,7) = {carriage_min}"),
        });
    }
    if max_bend_length > 0.0 && feed > max_bend_length {
        violations.push(LimitViolation {
            row: Some(row),
            field: "feed",
            value: feed,
            min: None,
            max: Some(max_bend_length),
            message: format!(
                "row {row}: feed {feed} exceeds ParSettings(9,4) max bend length {max_bend_length}"
            ),
        });
    }
}

/// Угол гиба: `0 < bend_angle <= ParSettings(2,6)` (если лимит > 0).
fn check_bend_angle(
    violations: &mut Vec<LimitViolation>,
    row: usize,
    bend_angle: f64,
    max_bend_angle: f64,
) {
    if !bend_angle.is_finite() || bend_angle <= 0.0 {
        violations.push(LimitViolation {
            row: Some(row),
            field: "bend_angle",
            value: bend_angle,
            min: Some(0.0),
            max: None,
            message: format!("row {row}: bend_angle must be > 0, got {bend_angle}"),
        });
        return;
    }
    if max_bend_angle > 0.0 && bend_angle > max_bend_angle {
        violations.push(LimitViolation {
            row: Some(row),
            field: "bend_angle",
            value: bend_angle,
            min: None,
            max: Some(max_bend_angle),
            message: format!(
                "row {row}: bend_angle {bend_angle} exceeds ParSettings(2,6) = {max_bend_angle}"
            ),
        });
    }
}

/// Номер kalıp: целое `1..=4` и положительный диаметр в `Settings[9][mould_no]`.
fn check_mould(
    violations: &mut Vec<LimitViolation>,
    row: usize,
    mould_no: f64,
    mould_dias: &[f64; 4],
) {
    if !mould_no.is_finite() || mould_no.fract() != 0.0 || !(1.0..=4.0).contains(&mould_no) {
        violations.push(LimitViolation {
            row: Some(row),
            field: "mould_no",
            value: mould_no,
            min: Some(1.0),
            max: Some(4.0),
            message: format!("row {row}: mould_no {mould_no} is not an integer in 1..=4"),
        });
        return;
    }
    let diameter = mould_dias[(mould_no as usize) - 1];
    if !diameter.is_finite() || diameter <= 0.0 {
        violations.push(LimitViolation {
            row: Some(row),
            field: "mould_no",
            value: diameter,
            min: Some(0.0),
            max: None,
            message: format!(
                "row {row}: mould {mould_no} diameter is not set (Settings[9][{}] = {diameter}, expected > 0)",
                (mould_no as usize) - 1
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cnc_model::{PAR_SETTINGS_COLS, PAR_SETTINGS_ROWS, SETTINGS_COLS, SETTINGS_ROWS};

    fn settings_rows() -> [[f64; SETTINGS_COLS]; SETTINGS_ROWS] {
        let mut rows = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        rows[9][1] = 100.0; // kalıp 1: clr 50
        rows[9][2] = 160.0; // kalıp 2: clr 80
        rows[9][3] = 120.0; // kalıp 3: clr 60
        rows[9][4] = 0.0; // kalıp 4 не задан
        rows
    }

    fn par_rows() -> [[f64; PAR_SETTINGS_COLS]; PAR_SETTINGS_ROWS] {
        let mut rows = [[0.0; PAR_SETTINGS_COLS]; PAR_SETTINGS_ROWS];
        rows[0][6] = 500.0; // макс. подача каретки
        rows[0][7] = -10.0; // мин. подача каретки
        rows[2][6] = 95.0; // MaxBükümAçı
        rows[9][4] = 1000.0; // макс. длина гиба
        rows
    }

    fn bukum(mould_no: f64, feed: f64, bend_angle: f64) -> BukumStep {
        BukumStep {
            op: StepOp::Bukum {
                mould_no,
                feed,
                rotation: 0.0,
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

    fn end_step() -> BukumStep {
        BukumStep {
            op: StepOp::End {
                mould_no: 1.0,
                total_length: 100.0,
                raw_rest: [0.0; 17],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        }
    }

    #[test]
    fn clean_program_has_no_violations() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        let steps = vec![bukum(1.0, 100.0, 90.0), bukum(2.0, 400.0, 10.0), end_step()];
        let violations = check_step_limits(&steps, &settings, &par);
        assert!(violations.is_empty(), "unexpected: {violations:?}");
    }

    #[test]
    fn program_length_overflow() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        let mut steps: Vec<BukumStep> = (0..50).map(|_| bukum(1.0, 10.0, 10.0)).collect();
        steps.push(end_step()); // 51 строка > BUKUM_ROWS
        let violations = check_step_limits(&steps, &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "program_length");
        assert_eq!(violations[0].row, None);
        assert_eq!(violations[0].max, Some(BUKUM_ROWS as f64));
    }

    #[test]
    fn bend_angle_over_limit() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        // 100° > MaxBükümAçı 95°.
        let violations = check_step_limits(&[bukum(1.0, 10.0, 100.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "bend_angle");
        assert_eq!(violations[0].row, Some(0));
        assert_eq!(violations[0].max, Some(95.0));
        // 90° <= 95° — чисто.
        assert!(check_step_limits(&[bukum(1.0, 10.0, 90.0)], &settings, &par).is_empty());
        // Нулевой/отрицательный угол — нарушение.
        let violations = check_step_limits(&[bukum(1.0, 10.0, 0.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "bend_angle");
    }

    #[test]
    fn feed_limits_carriage_and_bend_length() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        // 600 > (0,6) = 500.
        let violations = check_step_limits(&[bukum(1.0, 600.0, 10.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "feed");
        assert_eq!(violations[0].max, Some(500.0));
        // -20 < (0,7) = -10.
        let violations = check_step_limits(&[bukum(1.0, -20.0, 10.0)], &settings, &par);
        assert!(violations
            .iter()
            .any(|v| v.field == "feed" && v.min == Some(-10.0)));
        // Отрицательная подача — всегда нарушение.
        let violations = check_step_limits(&[bukum(1.0, -5.0, 10.0)], &settings, &par);
        assert!(violations.iter().any(|v| v.field == "feed"));
        // 1100 > (9,4) = 1000 (и > 500).
        let violations = check_step_limits(&[bukum(1.0, 1100.0, 10.0)], &settings, &par);
        assert_eq!(violations.len(), 2);
        assert!(violations.iter().all(|v| v.field == "feed"));
    }

    #[test]
    fn mould_number_and_diameter() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        // Номер вне 1..=4.
        let violations = check_step_limits(&[bukum(5.0, 10.0, 10.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "mould_no");
        // Дробный номер.
        let violations = check_step_limits(&[bukum(1.5, 10.0, 10.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "mould_no");
        // Kalıp 4 с нулевым диаметром.
        let violations = check_step_limits(&[bukum(4.0, 10.0, 10.0)], &settings, &par);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "mould_no");
        // Значение нарушения — фактический диаметр (0).
        assert_eq!(violations[0].value, 0.0);
    }

    #[test]
    fn rolling_and_delme_checked_end_and_special_not() {
        let settings_data = settings_rows();
        let par_data = par_rows();
        let settings = SettingsView::new(&settings_data);
        let par = ParSettingsView::new(&par_data);
        // Rolling с превышением подачи и битым kalıp.
        let rolling = BukumStep {
            op: StepOp::Rolling {
                mould_no: 4.0,
                feed: 900.0,
                rotation: 0.0,
                angle1: 0.0,
                angle2: 0.0,
                arc_length: 100.0,
                rotation_angle: 0.0,
                rolling_speed: 0.0,
                dia1: 50.0,
                dia2: 0.0,
                pitch: 0.0,
                tail: [0.0; 8],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        };
        let violations = check_step_limits(&[rolling], &settings, &par);
        // 900 > (0,6) = 500 -> нарушение подачи; kalıp 4 с dia 0 -> нарушение.
        // (900 < (9,4) = 1000, поэтому третье нарушение не entsteht.)
        assert_eq!(violations.len(), 2);
        assert!(violations
            .iter()
            .all(|v| v.field == "feed" || v.field == "mould_no"));
        // End/Special/NoOp/EmptyOrUnknown не проверяются по калипам.
        let special = BukumStep {
            op: StepOp::Special {
                mould_no: 9.0,
                positions: [0.0; 5],
                axis_codes: [1, 2, 3, 4, 5],
                speeds: [0.0; 5],
                tail: [0.0; 3],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        };
        let violations = check_step_limits(
            &[
                special,
                end_step(),
                BukumStep {
                    op: StepOp::NoOp,
                    durma: false,
                    raw_opcode_extra: 0.0,
                },
            ],
            &settings,
            &par,
        );
        assert!(violations.is_empty());
    }
}
