//! Экран «Otomatik Çalışma» (FormOtomatik) — модель данных (TASK10).
//!
//! Сырые массивы ПЛК (row-major, как их отдаёт `cnc_plc::PlcSnapshot`) →
//! [`OtomatikModel`]: чистая логика без Bevy/egui/сети, пригодная и для UI
//! (TASK12), и для тестов анимации (TASK13).
//!
//! Источники раскладки — `docs/OTOMATIK_MODE_PARAMS.md` и эталонный
//! `FormOtomatik.vb` / `MainModule.vb` (READ-ONLY):
//! - op-code строки `BukumData` (col 0): младший байт `255 And` — тип операции
//!   (`FormOtomatik.vb:218-239`), бит 256 — «дверма» (пауза, `:212`);
//! - статус станка: `AxisStatus(9,1)` → 12 строк `MainModule.GetStatus`
//!   (`:503-542`);
//! - панель осей: 4 оси (Araba/Rotasyon/Büküm/Kalıp S/S), скорость в % от
//!   `ParSettings(axis,0)`;
//! - кнопки с read-back: `Adim_Bukum`, `Selections[0..2]`.
//!
//! Решения (открытые вопросы закрыты исполнителем, см. протокол TASK10):
//! - код операции вне {1,2,4,8,16,32} (включая 0 — пустая строка) →
//!   [`ProgOp::Error`] — как `Case Else → LangHata` в оригинале;
//! - [`status_text`] для кодов вне 0..=11 → пустая строка (в оригинале
//!   `Select Case` без `Else` оставляет результат пустым);
//! - неполные данные не вызывают паник: обрезанный хвост строки `BukumData`
//!   игнорируется, ячейки за пределами массива → 0.0;
//! - скорость оси при `ParSettings(a,0) <= 0` → 0.0% (вью-модель без
//!   `Result`; [`crate::machine::speed_to_percent`] остаётся версией с
//!   `Result` для кода);
//! - `adim_bukum = None` → `adim = false`, `otomatik = true` (формула
//!   `otomatik = !adim` от дефолта);
//! - `active_row` клампит в 0..=49 независимо от числа разобранных строк:
//!   `AktifAdim` — индекс программы на стороне ПЛК (0..49, B.1 инвентаря).
//!
//! Вызов из poller (TASK13):
//! `OtomatikModel::from_plc(snap.aktif_adim, snap.adim_bukum,
//! snap.bukum_data.as_deref(), snap.axis_status.as_deref(),
//! snap.selections.as_ref(), snap.par_settings.as_deref())`.

use crate::machine::{
    BukumStep, AXIS_STATUS_COLS, BOOL32_LEN, BUKUM_COLS, BUKUM_ROWS, PAR_SETTINGS_COLS,
};

/// Имена 4 осей панели осей экрана Otomatik (данные экрана, Panel4
/// FormOtomatik; строки `AxisStatus` 0..3).
const AXIS_NAMES: [&str; 4] = ["Araba", "Rotasyon", "Büküm", "Kalıp S/S"];

/// Тип операции строки программы — младший байт op-code `BukumData(i,0)`
/// (`255 And`, `FormOtomatik.vb:218-239`). Бит 256 (пауза/durma) хранится
/// отдельно в [`ProgRow::durma`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgOp {
    /// `Büküm` (гиб), op = 1.
    Bukum,
    /// `Rolling` (валик), op = 2.
    Rolling,
    /// `Delme` (сверление), op = 4.
    Delme,
    /// `Özel İşlem` (специальные движения), op = 8.
    Ozel,
    /// `Son` (конец программы), op = 16.
    Son,
    /// `İşlemsiz` (без операции), op = 32.
    NoOp,
    /// Неизвестный код (включая 0 — пустая строка): в оригинале «Hata».
    Error,
}

impl ProgOp {
    /// Операция по op-code (младший байт col 0 строки `BukumData`).
    #[must_use]
    pub const fn from_op_code(code: u8) -> Self {
        match code {
            1 => ProgOp::Bukum,
            2 => ProgOp::Rolling,
            4 => ProgOp::Delme,
            8 => ProgOp::Ozel,
            16 => ProgOp::Son,
            32 => ProgOp::NoOp,
            _ => ProgOp::Error,
        }
    }
}

/// Строка программы для экрана Otomatik (таблица программы + карточка
/// активного шага). Числовые поля — как в `BukumData` (LREAL-носитель `f64`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgRow {
    /// Индекс строки (0..49).
    pub idx: usize,
    /// Тип операции (младший байт op-code).
    pub op: ProgOp,
    /// Бит 256 op-code — «дверма» (пауза, `FormOtomatik.vb:212`).
    pub durma: bool,
    /// Col 1 — № kalıp (`PD_MouldNo`).
    pub mould_no: f64,
    /// Col 2 — ilerleme (подача, `PD_PosVal1`).
    pub l: f64,
    /// Col 3 — döndürme (поворот, `PD_PosVal2`).
    pub r: f64,
    /// Col 4 — Büküm Açısı (угол гиба, `PD_PosVal3`).
    pub a: f64,
}

/// Ось на панели осей экрана Otomatik (4 оси: Araba, Rotasyon, Büküm,
/// Kalıp S/S — `FormOtomatik.vb` Panel4, инвентарь §A.3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisView {
    /// Имя оси (данные экрана: «Araba», «Rotasyon», «Büküm», «Kalıp S/S»).
    pub name: &'static str,
    /// Позиция: `AxisStatus(a, 0)` (мм или °).
    pub position: f64,
    /// Скорость в %: `AxisStatus(a, 1) * 100 / ParSettings(a, 0)`;
    /// при `ParSettings(a, 0) <= 0` → 0.0 (защита от деления на 0).
    pub speed_percent: f64,
    /// Тормоз (момент), %: `AxisStatus(a, 2)`.
    pub brake: f64,
}

/// Состояния кнопок экрана Otomatik (read-back из ПЛК, инвентарь §A.4).
///
/// В отличие от оригинала (toggle-кнопки определяют направление записи по
/// `BackColor`), состояние всегда берётся из прочитанного тега ПЛК.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonStates {
    /// «Otomatik» — активен при `Adim_Bukum = False` (полный автомат).
    pub otomatik: bool,
    /// «Adım büküm» — активен при `Adim_Bukum = True` (пошаговый режим).
    pub adim: bool,
    /// NC-гиб — `Selections[0]`.
    pub nc: bool,
    /// Malafa — `Selections[1]`.
    pub malafa: bool,
    /// Mengene — `Selections[2]`.
    pub mengene: bool,
}

/// Текст статуса станка для кода `AxisStatus(9,1)` — 12 кодов
/// (`MainModule.GetStatus`, `:503-542`). Коды вне 0..=11 → пустая строка
/// (в оригинале `Select Case` без `Else` оставляет результат пустым).
#[must_use]
pub fn status_text(code: i32) -> &'static str {
    match code {
        0 => "Manuel",
        1 => "Otomatik Stop",
        2 => "Otomatik Start",
        3 => "Arıza",
        4 => "Referans Yapıyor",
        5 => "Yarım İşlem",
        6 => "Son Boy Kısa",
        7 => "Boru Boyu Makineden Uzun",
        8 => "Acil Stop Basılı",
        9 => "Hava Yok",
        10 => "Zamanlı Otomatik Start",
        11 => "Referans Yap",
        _ => "",
    }
}

/// Модель экрана «Otomatik Çalışma» (FormOtomatik): сырые массивы ПЛК →
/// структуры для UI (TASK12) и тестов анимации (TASK13).
#[derive(Debug, Clone, PartialEq)]
pub struct OtomatikModel {
    /// Строки программы (до 50; только полные строки `BukumData`).
    pub program_rows: Vec<ProgRow>,
    /// Индекс активной строки (клампит в 0..=49).
    pub active_row: usize,
    /// 4 оси панели осей (Araba/Rotasyon/Büküm/Kalıp S/S).
    pub axes: [AxisView; 4],
    /// Статус станка: `AxisStatus(9,1)` (0..=11 — [`status_text`]).
    pub status_code: i32,
    /// Счётчик деталей: `AxisStatus(9,4)` (запись 0 = сброс).
    pub counter: f64,
    /// Общий счётчик (Toplam Sayaç): `ParSettings(5,10)`.
    pub total_counter: f64,
    /// Время цикла (Çevrim Zamanı): `AxisStatus(9,5)`.
    pub cycle_time: f64,
    /// Состояния кнопок (read-back).
    pub buttons: ButtonStates,
}

impl Default for OtomatikModel {
    /// Пустая модель: все блоки ПЛК не прочитаны (дефолты).
    fn default() -> Self {
        Self::from_plc(None, None, None, None, None, None)
    }
}

impl OtomatikModel {
    /// Построение модели из сырых данных ПЛК (row-major, `[i*cols + j]`).
    ///
    /// Каждый блок — `Option`: `None` = блок ещё не прочитан (дефолты: пустая
    /// программа, нулевые оси/счётчики, `adim = false`/`otomatik = true`).
    /// Неполные массивы не вызывают паник: обрезанный хвост строки
    /// `BukumData` игнорируется, ячейки за границей → 0.0.
    #[must_use]
    pub fn from_plc(
        aktif_adim: Option<i16>,
        adim_bukum: Option<bool>,
        bukum_data: Option<&[f64]>,
        axis_status: Option<&[f64]>,
        selections: Option<&[bool; BOOL32_LEN]>,
        par_settings: Option<&[f64]>,
    ) -> Self {
        let axis = axis_status.unwrap_or_default();
        let par = par_settings.unwrap_or_default();

        // Строки программы: только полные строки по BUKUM_COLS, не более
        // BUKUM_ROWS; обрезанный хвост (`_rest`) игнорируется. Разбор col 0
        // через BukumStep::from_raw_row — единая реализация извлечения
        // op-code/бита durma (machine.rs).
        let mut program_rows = Vec::new();
        if let Some(data) = bukum_data {
            let (chunks, _rest) = data.as_chunks::<BUKUM_COLS>();
            for (idx, row) in chunks.iter().take(BUKUM_ROWS).enumerate() {
                let step = BukumStep::from_raw_row(row);
                program_rows.push(ProgRow {
                    idx,
                    op: ProgOp::from_op_code(step.op_code()),
                    durma: step.durma,
                    mould_no: row[1],
                    l: row[2],
                    r: row[3],
                    a: row[4],
                });
            }
        }

        // Панель осей: 4 оси (Araba, Rotasyon, Büküm, Kalıp S/S).
        let axes = std::array::from_fn(|a| AxisView {
            name: AXIS_NAMES[a],
            position: cell(axis, AXIS_STATUS_COLS, a, 0),
            speed_percent: speed_percent(
                cell(axis, AXIS_STATUS_COLS, a, 1),
                cell(par, PAR_SETTINGS_COLS, a, 0),
            ),
            brake: cell(axis, AXIS_STATUS_COLS, a, 2),
        });

        let adim = adim_bukum.unwrap_or(false);
        let buttons = ButtonStates {
            otomatik: !adim,
            adim,
            nc: selections.is_some_and(|bits| bits[0]),
            malafa: selections.is_some_and(|bits| bits[1]),
            mengene: selections.is_some_and(|bits| bits[2]),
        };

        Self {
            program_rows,
            active_row: aktif_adim.unwrap_or(0).clamp(0, (BUKUM_ROWS - 1) as i16) as usize,
            axes,
            // Review P2: .round() — плавающий формат ячейки не должен
            // обрезать дробную часть при приведении к коду статуса.
            status_code: cell(axis, AXIS_STATUS_COLS, 9, 1).round() as i32,
            counter: cell(axis, AXIS_STATUS_COLS, 9, 4),
            total_counter: cell(par, PAR_SETTINGS_COLS, 5, 10),
            cycle_time: cell(axis, AXIS_STATUS_COLS, 9, 5),
            buttons,
        }
    }
}

/// Ячейка row-major массива ПЛК: 0.0, если блок не прочитан или ячейка вне
/// диапазона (защита от паник на неполных данных).
fn cell(rows: &[f64], cols: usize, row: usize, col: usize) -> f64 {
    rows.get(row * cols + col).copied().unwrap_or(0.0)
}

/// Скорость в % от базы: `value * 100 / base`; при `base <= 0` → 0.0
/// (защита от деления на 0; вью-модель без `Result`).
fn speed_percent(value: f64, base: f64) -> f64 {
    if base > 0.0 {
        value * 100.0 / base
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{AXIS_STATUS_ROWS, PAR_SETTINGS_ROWS};

    /// Индекс ячейки row-major массива: `row * cols + col` (переменные, а не
    /// литералы 0/1 — иначе clippy::identity_op/erasing_op).
    fn row_col(row: usize, col: usize, cols: usize) -> usize {
        row * cols + col
    }

    #[test]
    fn prog_op_from_op_code_known_and_unknown() {
        assert_eq!(ProgOp::from_op_code(1), ProgOp::Bukum);
        assert_eq!(ProgOp::from_op_code(2), ProgOp::Rolling);
        assert_eq!(ProgOp::from_op_code(4), ProgOp::Delme);
        assert_eq!(ProgOp::from_op_code(8), ProgOp::Ozel);
        assert_eq!(ProgOp::from_op_code(16), ProgOp::Son);
        assert_eq!(ProgOp::from_op_code(32), ProgOp::NoOp);
        // «Прочее» (включая 0 — пустая строка) → Error (Case Else в оригинале).
        for code in [0u8, 3, 5, 7, 15, 17, 31, 33, 64, 128, 255] {
            assert_eq!(ProgOp::from_op_code(code), ProgOp::Error, "код {code}");
        }
    }

    #[test]
    fn program_rows_extract_op_and_durma_bit() {
        // Строки: [op+durma, kalıp, l, r, a, ...]; бит 256 = durma.
        let mut data = vec![0.0; BUKUM_ROWS * BUKUM_COLS];
        data[row_col(0, 0, BUKUM_COLS)] = 1.0; // строка 0: Büküm без паузы
        data[row_col(1, 0, BUKUM_COLS)] = 1.0 + 256.0; // строка 1: Büküm + durma
        data[row_col(2, 0, BUKUM_COLS)] = 16.0; // строка 2: Son
        data[row_col(3, 0, BUKUM_COLS)] = 32.0 + 256.0; // строка 3: İşlemsiz + durma
        data[row_col(4, 0, BUKUM_COLS)] = 7.0; // строка 4: неизвестный код → Error
        data[row_col(0, 1, BUKUM_COLS)] = 3.0;
        data[row_col(0, 2, BUKUM_COLS)] = 100.0;
        data[row_col(0, 3, BUKUM_COLS)] = 45.0;
        data[row_col(0, 4, BUKUM_COLS)] = 91.0;
        let model = OtomatikModel::from_plc(None, None, Some(&data), None, None, None);
        assert_eq!(model.program_rows.len(), BUKUM_ROWS);
        assert_eq!(
            model.program_rows[0],
            ProgRow {
                idx: 0,
                op: ProgOp::Bukum,
                durma: false,
                mould_no: 3.0,
                l: 100.0,
                r: 45.0,
                a: 91.0,
            }
        );
        assert_eq!(model.program_rows[1].op, ProgOp::Bukum);
        assert!(model.program_rows[1].durma);
        assert_eq!(model.program_rows[2].op, ProgOp::Son);
        assert!(!model.program_rows[2].durma);
        assert_eq!(model.program_rows[3].op, ProgOp::NoOp);
        assert!(model.program_rows[3].durma);
        assert_eq!(model.program_rows[4].op, ProgOp::Error);
    }

    #[test]
    fn active_row_clamped_to_program_range() {
        // Клампит в 0..=49: negative → 0, >49 → 49, 0 → 0.
        for (raw, expected) in [
            (-1i16, 0usize),
            (0, 0),
            (1, 1),
            (49, 49),
            (50, 49),
            (1000, 49),
            (i16::MIN, 0),
            (i16::MAX, 49),
        ] {
            let model = OtomatikModel::from_plc(Some(raw), None, None, None, None, None);
            assert_eq!(model.active_row, expected, "aktif_adim = {raw}");
        }
        // Блок не прочитан → активная строка 0.
        let model = OtomatikModel::from_plc(None, None, None, None, None, None);
        assert_eq!(model.active_row, 0);
    }

    #[test]
    fn axes_speed_percent_with_zero_base_is_safe() {
        // База ParSettings(a,0) = 0 → скорость 0.0%, без паники.
        let axis_status = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
        let par_zero = vec![0.0; PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS];
        let model =
            OtomatikModel::from_plc(None, None, None, Some(&axis_status), None, Some(&par_zero));
        for axis in &model.axes {
            assert_eq!(axis.speed_percent, 0.0);
        }

        // Реальные базы: 150 * 100 / 300 = 50%; 75 * 100 / 150 = 50%.
        let mut par = vec![0.0; PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS];
        par[row_col(0, 0, PAR_SETTINGS_COLS)] = 300.0;
        par[row_col(1, 0, PAR_SETTINGS_COLS)] = 150.0;
        let mut status = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
        status[row_col(0, 0, AXIS_STATUS_COLS)] = 10.5; // позиция Araba
        status[row_col(0, 1, AXIS_STATUS_COLS)] = 150.0; // скорость Araba
        status[row_col(1, 1, AXIS_STATUS_COLS)] = 75.0; // скорость Rotasyon
        status[row_col(3, 2, AXIS_STATUS_COLS)] = 90.0; // тормоз Kalıp S/S
        let model = OtomatikModel::from_plc(None, None, None, Some(&status), None, Some(&par));
        assert_eq!(model.axes[0].name, "Araba");
        assert_eq!(model.axes[1].name, "Rotasyon");
        assert_eq!(model.axes[2].name, "Büküm");
        assert_eq!(model.axes[3].name, "Kalıp S/S");
        assert_eq!(model.axes[0].position, 10.5);
        assert_eq!(model.axes[0].speed_percent, 50.0);
        assert_eq!(model.axes[1].speed_percent, 50.0);
        assert_eq!(model.axes[2].speed_percent, 0.0); // база 0 → 0%
        assert_eq!(model.axes[3].brake, 90.0);

        // Короткие массивы и отсутствующие блоки — без паники (ячейки → 0.0).
        let short_status = vec![0.0; 5];
        let model =
            OtomatikModel::from_plc(None, None, None, Some(&short_status), None, Some(&par_zero));
        assert_eq!(model.axes[0].position, 0.0);
        assert_eq!(model.axes[3].brake, 0.0);
        assert_eq!(model.status_code, 0);
    }

    #[test]
    fn buttons_truth_table() {
        // Полная истинностная таблица: adim_bukum × selections[0..2].
        for adim in [false, true] {
            for nc in [false, true] {
                for malafa in [false, true] {
                    for mengene in [false, true] {
                        let mut sel = [false; BOOL32_LEN];
                        sel[0] = nc;
                        sel[1] = malafa;
                        sel[2] = mengene;
                        let model =
                            OtomatikModel::from_plc(None, Some(adim), None, None, Some(&sel), None);
                        assert_eq!(model.buttons.adim, adim);
                        assert_eq!(model.buttons.otomatik, !adim);
                        assert_eq!(model.buttons.nc, nc);
                        assert_eq!(model.buttons.malafa, malafa);
                        assert_eq!(model.buttons.mengene, mengene);
                    }
                }
            }
        }
        // Блоки не прочитаны: adim=false → otomatik=true, остальные false.
        let model = OtomatikModel::from_plc(None, None, None, None, None, None);
        assert!(!model.buttons.adim);
        assert!(model.buttons.otomatik);
        assert!(!model.buttons.nc);
        assert!(!model.buttons.malafa);
        assert!(!model.buttons.mengene);
    }

    #[test]
    fn status_text_all_12_codes() {
        let expected = [
            "Manuel",
            "Otomatik Stop",
            "Otomatik Start",
            "Arıza",
            "Referans Yapıyor",
            "Yarım İşlem",
            "Son Boy Kısa",
            "Boru Boyu Makineden Uzun",
            "Acil Stop Basılı",
            "Hava Yok",
            "Zamanlı Otomatik Start",
            "Referans Yap",
        ];
        for (code, text) in expected.iter().enumerate() {
            assert_eq!(status_text(code as i32), *text, "код {code}");
        }
        // Коды вне 0..=11 — пустая строка (Select Case без Else в оригинале).
        assert_eq!(status_text(-1), "");
        assert_eq!(status_text(12), "");
        assert_eq!(status_text(i32::MAX), "");
        assert_eq!(status_text(i32::MIN), "");
    }

    #[test]
    fn status_and_counters_from_plc_cells() {
        let mut status = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
        status[row_col(9, 1, AXIS_STATUS_COLS)] = 7.0; // статус станка
        status[row_col(9, 4, AXIS_STATUS_COLS)] = 42.0; // счётчик деталей
        status[row_col(9, 5, AXIS_STATUS_COLS)] = 12.34; // время цикла
        let mut par = vec![0.0; PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS];
        par[row_col(5, 10, PAR_SETTINGS_COLS)] = 100500.0; // общий счётчик
        let model = OtomatikModel::from_plc(None, None, None, Some(&status), None, Some(&par));
        assert_eq!(model.status_code, 7);
        assert_eq!(status_text(model.status_code), "Boru Boyu Makineden Uzun");
        assert_eq!(model.counter, 42.0);
        assert_eq!(model.cycle_time, 12.34);
        assert_eq!(model.total_counter, 100500.0);
    }

    #[test]
    fn from_plc_all_none_defaults() {
        let model = OtomatikModel::from_plc(None, None, None, None, None, None);
        assert!(model.program_rows.is_empty());
        assert_eq!(model.active_row, 0);
        assert_eq!(model.status_code, 0);
        assert_eq!(model.counter, 0.0);
        assert_eq!(model.total_counter, 0.0);
        assert_eq!(model.cycle_time, 0.0);
        assert_eq!(model, OtomatikModel::default());
        assert_eq!(model.axes.len(), 4);
        for axis in &model.axes {
            assert_eq!(axis.position, 0.0);
            assert_eq!(axis.speed_percent, 0.0);
            assert_eq!(axis.brake, 0.0);
        }
    }

    #[test]
    fn round_trip_fixed_recipe_rows() {
        // Фиксированный рецепт: строки BukumData собраны руками (büküm +
        // rolling + özel + son+durma), как sample_rows в binary_recipe.
        let rows: [[f64; BUKUM_COLS]; 4] = [
            [
                1.0, 3.0, 100.0, 0.0, 91.0, 0.0, 350.0, 0.0, 0.0, 0.0, 299.6, 90.5, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            [
                2.0, 1.0, 105.0, 90.0, 12.5, 12.5, 600.0, 1.0, 299.6, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0,
            ],
            [
                8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 10.0, 3.0, 6.0, 1.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0,
            ],
            [
                272.0, 3.0, 100.0, -90.0, 91.0, 0.0, 280.0, 0.0, 0.0, 78.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            ],
        ];
        let data: Vec<f64> = rows.iter().flatten().copied().collect();
        let model = OtomatikModel::from_plc(Some(2), None, Some(&data), None, None, None);

        assert_eq!(model.program_rows.len(), 4);
        assert_eq!(
            model.program_rows[0],
            ProgRow {
                idx: 0,
                op: ProgOp::Bukum,
                durma: false,
                mould_no: 3.0,
                l: 100.0,
                r: 0.0,
                a: 91.0,
            }
        );
        assert_eq!(
            model.program_rows[1],
            ProgRow {
                idx: 1,
                op: ProgOp::Rolling,
                durma: false,
                mould_no: 1.0,
                l: 105.0,
                r: 90.0,
                a: 12.5,
            }
        );
        assert_eq!(
            model.program_rows[2],
            ProgRow {
                idx: 2,
                op: ProgOp::Ozel,
                durma: false,
                mould_no: 0.0,
                l: 0.0,
                r: 0.0,
                a: 0.0,
            }
        );
        // 272 = 16 + 256: Son с битом durma.
        assert_eq!(
            model.program_rows[3],
            ProgRow {
                idx: 3,
                op: ProgOp::Son,
                durma: true,
                mould_no: 3.0,
                l: 100.0,
                r: -90.0,
                a: 91.0,
            }
        );
        assert_eq!(model.active_row, 2);
    }

    #[test]
    fn partial_data_is_tolerated() {
        // 25 элементов = 1 полная строка + обрезок → только 1 строка, без паник.
        let data = vec![1.0; 25];
        let model = OtomatikModel::from_plc(None, None, Some(&data), None, None, None);
        assert_eq!(model.program_rows.len(), 1);
        // Пустой блок → пустая программа.
        let model = OtomatikModel::from_plc(None, None, Some(&[]), None, None, None);
        assert!(model.program_rows.is_empty());
        // Лишние строки сверх 50 отбрасываются.
        let data = vec![1.0; (BUKUM_ROWS + 5) * BUKUM_COLS];
        let model = OtomatikModel::from_plc(None, None, Some(&data), None, None, None);
        assert_eq!(model.program_rows.len(), BUKUM_ROWS);
    }
}
