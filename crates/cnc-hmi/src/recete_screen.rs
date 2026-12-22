//! Экран «Reçete Sayfası» (TASK17): список рецептов с диска (замена VB
//! `FileListBox1`), 3D-превью выбранного рецепта + таблица программы и
//! загрузка в ПЛК «Makineye Yükle» ([`crate::recipe_load`]).
//!
//! Порядок загрузок повторяет VB (FormReçete.vb:384→386→388:
//! `BukumData → Settings → Selections`) с предохранителями TASK17
//! (RECIPE_LOAD_FLOW §11): гейт движения станка, проверка строки SON,
//! модальное подтверждение (имя + число строк + предупреждение о
//! перезаписи), read-back после каждого чанка, полная верификация с
//! якорями, полевой журнал (TASK15). Обрыв посреди записи — стоп, журнал
//! подтверждённых чанков, без автопродолжения.
//!
//! 3D-превью: при выборе рецепта экран поднимает ресурс
//! [`RecipePreviewData`] (см. main.rs) — `pipe_preview_system` рисует трубу
//! рецепта вместо live-модели; при выходе с экрана ресурс снимается.
//! Превью — только просмотр выбранного рецепта (live 3D — экран Otomatik).
//!
//! Загрузка выполняется синхронно в потоке UI (как `ReadRecipe` в VB —
//! оператор видит блокировку до конца записи; обкатка на MockPlc-стенде).

use std::path::PathBuf;

use bevy::prelude::Resource;
use bevy_egui::egui;

use cnc_model::binary_recipe::BinaryRecipe;
use cnc_model::machine::program_end_index;
use cnc_model::otomatik::OtomatikModel;

use crate::layout::LayoutRect;
use crate::otomatik_screen::{
    BG, BTN_DARK, BTN_GREEN, DANGER_RED, LIME, PANEL_BG, PANEL_BORDER, PROGRAM_COLUMNS,
    PROGRAM_MAX_VISIBLE_ROWS, PROGRAM_ROW_HEIGHT, STATUS_BAR, ScreenSource, TEXT, TEXT_DIM,
    TITLE_GREEN, link_indicator, op_color, op_label,
};
use crate::recipe_list::{RecipeListScan, RecipeStatus, load_selected_recipe, scan_recipe_dir};
use crate::recipe_load::{LoadResult, SelectionsMode, execute_recipe_load, son_row};
use crate::write_path::{FieldOp, WriteUi, write_allowed, write_gate};

// ---------------------------------------------------------------------------
// Разметка экрана (киоск 1024×729; панели как на экране Otomatik)
// ---------------------------------------------------------------------------

/// Панель списка рецептов (левая).
pub const RECIPE_PANEL: LayoutRect = LayoutRect::new(10.0, 44.0, 300.0, 556.0);

/// Панель 3D-превью рецепта (центральная): рамка + заголовок, середина
/// прозрачная — 3D-сцена (`pipe_preview_system`) просвечивает под egui.
pub const RECIPE_PREVIEW_PANEL: LayoutRect = LayoutRect::new(320.0, 44.0, 440.0, 556.0);

/// Панель таблицы программы рецепта (правая).
pub const RECIPE_PROGRAM_PANEL: LayoutRect = LayoutRect::new(770.0, 44.0, 244.0, 556.0);

/// Кнопка загрузки «Makineye Yükle» (нижняя панель).
pub const LOAD_BUTTON: LayoutRect = LayoutRect::new(16.0, 612.0, 220.0, 64.0);

/// Кнопка повторного сканирования каталога рецептов.
pub const REFRESH_BUTTON: LayoutRect = LayoutRect::new(252.0, 612.0, 150.0, 64.0);

/// Кнопка «Menü» в строке статуса (возврат на FormMain).
pub const RECIPE_MENU_BUTTON: LayoutRect = LayoutRect::new(946.0, 7.0, 68.0, 22.0);

/// Высота строки списка рецептов.
pub const RECIPE_ROW_HEIGHT: f32 = 26.0;

/// Максимум строк списка рецептов за один раз (хвост — кнопки прокрутки).
pub const RECIPE_MAX_VISIBLE: usize = 17;

/// Заголовок кнопки загрузки (TR, как в VB FormReçete Button2).
pub const LOAD_BUTTON_LABEL: &str = "Makineye Yükle";

/// Заголовок кнопки обновления списка.
pub const REFRESH_BUTTON_LABEL: &str = "Yenile";

/// Подпись панели списка рецептов.
pub const RECIPE_LIST_TITLE: &str = "Reçeteler";

/// Подпись панели превью.
pub const RECIPE_PREVIEW_TITLE: &str = "Önizleme 3D (reçete)";

/// Подпись панели программы.
pub const RECIPE_PROGRAM_TITLE: &str = "Program (seçili reçete)";

/// Предупреждение о перезаписи в модальном подтверждении (TASK17 §11.1 п.5).
pub const OVERWRITE_WARNING: &str = "ВНИМАНИЕ: текущая программа станка будет перезаписана!";

/// Действие экрана Reçete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceteAction {
    /// Возврат на FormMain (кнопка «Menü»).
    BackToMain,
}

// ---------------------------------------------------------------------------
// Чистые хелперы (юнит-тесты без egui/Bevy/ПЛАК)
// ---------------------------------------------------------------------------

/// Выбранный рецепт: имя + распарсенные данные + модель для превью.
#[derive(Debug, Clone)]
pub struct SelectedRecipe {
    /// Имя рецепта (имя файла).
    pub name: String,
    /// Распарсенный рецепт с диска.
    pub recipe: BinaryRecipe,
    /// Модель программы (`OtomatikModel::from_plc`, активная строка = SON:
    /// превью показывает всю программу до конца).
    pub model: OtomatikModel,
    /// Индекс SON-строки среди 0–49 (конец программы).
    pub son_row: usize,
}

/// Число строк программы до SON включительно (для модального подтверждения:
/// «имя рецепта + число строк + предупреждение о перезаписи»).
/// `None` — SON-строки нет (программа не завершена).
#[must_use]
pub fn program_rows_count(recipe: &BinaryRecipe) -> Option<usize> {
    program_end_index(&recipe.bukum_rows).map(|son| son + 1)
}

/// Рецепт → [`SelectedRecipe`]: модель программы для превью (активная
/// строка = SON) + индекс SON. `None` — SON-строки нет: загрузка запрещена
/// (гейт [`crate::recipe_load::son_row`]), рецепт в список превью не берём.
#[must_use]
pub fn selected_recipe_model(name: &str, recipe: &BinaryRecipe) -> Option<SelectedRecipe> {
    let son = son_row(&recipe.bukum_rows)?;
    // Строки BukumData row-major (50×20) — вход `OtomatikModel::from_plc`.
    let flat: Vec<f64> = recipe.bukum_rows.iter().flatten().copied().collect();
    let model = OtomatikModel::from_plc(
        Some(son as i16),
        None,
        Some(&flat),
        None,
        Some(&recipe.selections),
        None,
    );
    Some(SelectedRecipe {
        name: name.to_owned(),
        recipe: recipe.clone(),
        model,
        son_row: son,
    })
}

/// Кнопка «Makineye Yükle» активна: рецепт выбран И связь Connected
/// (предохранитель TASK15/17: запись только при установленной сессии).
#[must_use]
pub fn load_button_enabled(selection: Option<&SelectedRecipe>, connected: bool) -> bool {
    selection.is_some() && connected
}

// ---------------------------------------------------------------------------
// Состояние экрана (ресурс Bevy)
// ---------------------------------------------------------------------------

/// Ожидающая подтверждения загрузка (данные для модала).
#[derive(Debug, Clone)]
pub struct PendingLoad {
    /// Имя рецепта.
    pub name: String,
    /// Число строк программы до SON включительно.
    pub rows: usize,
}

/// Состояние экрана Reçete (ресурс Bevy).
#[derive(Resource)]
pub struct ReceteUi {
    /// Каталог рецептов (`--recipe-dir`; по умолчанию `C:\Rolling\Recipe`).
    recipe_dir: PathBuf,
    /// Результат сканирования каталога.
    scan: RecipeListScan,
    /// Индекс выбранного рецепта в списке.
    selected: Option<usize>,
    /// Выбранный рецепт (распарсенный + модель превью).
    selection: Option<SelectedRecipe>,
    /// Ожидающее подтверждения загрузки (модал).
    pending: Option<PendingLoad>,
    /// Строка статуса (результат последней операции).
    status: String,
    /// Верхняя граница видимого окна списка (прокрутка).
    list_top: usize,
    /// Режим записи `Selections` (`--legacy-selections`).
    selections_mode: SelectionsMode,
}

impl ReceteUi {
    /// Новый ресурс: скан каталога рецептов + режим Selections.
    #[must_use]
    pub fn new(recipe_dir: PathBuf, selections_mode: SelectionsMode) -> Self {
        let scan = scan_recipe_dir(&recipe_dir);
        let status = match &scan.dir_error {
            Some(err) => err.clone(),
            None if scan.entries.is_empty() => "Каталог рецептов пуст".to_owned(),
            None => "Выберите рецепт из списка".to_owned(),
        };
        Self {
            recipe_dir,
            scan,
            selected: None,
            selection: None,
            pending: None,
            status,
            list_top: 0,
            selections_mode,
        }
    }

    /// Каталог рецептов (для статуса/заголовков).
    #[must_use]
    pub fn recipe_dir(&self) -> &std::path::Path {
        &self.recipe_dir
    }

    /// Режим записи Selections (для исполнения загрузки).
    #[must_use]
    pub fn selections_mode(&self) -> SelectionsMode {
        self.selections_mode
    }

    /// Повторное сканирование каталога (кнопка «Yenile»): список и статус
    /// обновляются; выбор сбрасывается (файлы могли измениться).
    pub fn refresh(&mut self) {
        self.scan = scan_recipe_dir(&self.recipe_dir);
        self.selected = None;
        self.selection = None;
        self.pending = None;
        self.list_top = 0;
        self.status = match &self.scan.dir_error {
            Some(err) => err.clone(),
            None if self.scan.entries.is_empty() => "Каталог рецептов пуст".to_owned(),
            None => "Выберите рецепт из списка".to_owned(),
        };
    }

    /// Выбрать рецепт по индексу списка: парсинг файла + модель превью.
    /// Битый файл или ошибка чтения — статус с ошибкой, UI не падает
    /// (приёмка TASK17: «битый рецепт помечен, не роняет UI»).
    pub fn select(&mut self, index: usize) {
        let Some(entry) = self.scan.entries.get(index) else {
            return;
        };
        // Копия данных записи — дальше `self` мутация не конфликтует.
        let name = entry.name.clone();
        let path = entry.path.clone();
        let status = entry.status.clone();
        self.selected = Some(index);
        self.clamp_list_top();
        match status {
            RecipeStatus::Valid => match load_selected_recipe(&path) {
                Ok(recipe) => match selected_recipe_model(&name, &recipe) {
                    Some(selection) => {
                        let rows = program_rows_count(&recipe).unwrap_or(0);
                        self.selection = Some(selection);
                        self.status = format!("Выбран: «{name}» — строк программы: {rows}");
                    }
                    None => {
                        self.selection = None;
                        self.status = format!(
                            "«{name}»: в программе (строки 0–49) нет строки SON — загрузка запрещена"
                        );
                    }
                },
                Err(err) => {
                    self.selection = None;
                    self.status = format!("«{name}»: {err}");
                }
            },
            RecipeStatus::Broken(reason) => {
                self.selection = None;
                self.status = format!("«{name}»: битый рецепт — {reason}");
            }
        }
    }

    /// Запросить загрузку выбранного рецепта: модальное подтверждение
    /// (имя + число строк + предупреждение о перезаписи). Записей нет.
    pub fn request_load(&mut self) {
        let Some(selection) = &self.selection else {
            return;
        };
        let Some(rows) = program_rows_count(&selection.recipe) else {
            return;
        };
        self.pending = Some(PendingLoad {
            name: selection.name.clone(),
            rows,
        });
        self.status = format!("Ожидает подтверждения: «{}»", selection.name);
    }

    /// Подтверждение получено («Yükle»): забрать цель загрузки (модал
    /// закрыт; исполнитель вызывается отрисовкой экрана).
    #[must_use]
    pub fn confirm_load(&mut self) -> Option<PendingLoad> {
        self.pending.take()
    }

    /// Отмена («İptal»): цель отброшена, записей не будет.
    pub fn cancel_load(&mut self) {
        self.pending = None;
        self.status = "Отменено оператором — запись не выполнена".to_owned();
    }

    /// Ожидающее подтверждение (для модала/тестов).
    #[must_use]
    pub fn pending(&self) -> Option<&PendingLoad> {
        self.pending.as_ref()
    }

    /// Выбранный рецепт (для превью/таблицы/тестов).
    #[must_use]
    pub fn selection(&self) -> Option<&SelectedRecipe> {
        self.selection.as_ref()
    }

    /// Строка статуса.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Строк списка рецептов.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.scan.entries.len()
    }

    /// Индекс рецепта с данным именем в списке (`None` — нет в списке).
    #[must_use]
    pub fn find_entry(&self, name: &str) -> Option<usize> {
        self.scan.entries.iter().position(|e| e.name == name)
    }

    /// Ошибка каталога (если есть).
    #[must_use]
    pub fn dir_error(&self) -> Option<&str> {
        self.scan.dir_error.as_deref()
    }

    /// Выбранная строка не уходит из видимого окна списка.
    fn clamp_list_top(&mut self) {
        if let Some(sel) = self.selected
            && sel >= self.list_top + RECIPE_MAX_VISIBLE
        {
            self.list_top = sel + 1 - RECIPE_MAX_VISIBLE;
        }
    }

    /// Прокрутка списка: вверх (`false`) / вниз (`true`) на страницу.
    pub fn scroll_list(&mut self, down: bool) {
        let max_top = self.scan.entries.len().saturating_sub(RECIPE_MAX_VISIBLE);
        self.list_top = if down {
            self.list_top
                .saturating_add(RECIPE_MAX_VISIBLE)
                .min(max_top)
        } else {
            self.list_top.saturating_sub(RECIPE_MAX_VISIBLE)
        };
        self.clamp_list_top();
    }
}

// ---------------------------------------------------------------------------
// Отрисовка экрана
// ---------------------------------------------------------------------------

fn egui_rect(rect: LayoutRect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(rect.x, rect.y),
        egui::vec2(rect.width, rect.height),
    )
}

fn draw_panel(ui: &egui::Ui, rect: LayoutRect) {
    let rect = egui_rect(rect);
    ui.painter().rect_filled(rect, 6.0, PANEL_BG);
    ui.painter().rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, PANEL_BORDER),
        egui::epaint::StrokeKind::Middle,
    );
}

fn draw_text(
    ui: &egui::Ui,
    x: f32,
    y: f32,
    anchor: egui::Align2,
    size: f32,
    color: egui::Color32,
    text: &str,
) {
    ui.painter().text(
        egui::pos2(x, y),
        anchor,
        text,
        egui::FontId::proportional(size),
        color,
    );
}

fn fmt_num(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}")
    }
}

/// Кнопка панели (заливка + рамка + текст), как `draw_panel_button` в
/// form_main (киоск: абсолютные координаты).
fn panel_button(ui: &mut egui::Ui, rect: LayoutRect, label: &str, enabled: bool) -> bool {
    let rect = egui_rect(rect);
    let (fill, text_color) = if enabled {
        (BTN_GREEN, TEXT)
    } else {
        (BTN_DARK, TEXT_DIM)
    };
    let button = egui::Button::new(egui::RichText::new(label).size(15.0).color(text_color))
        .min_size(rect.size())
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, PANEL_BORDER));
    ui.put(rect, button).clicked()
}

/// Запись в полевой журнал (если включён `--field-log`).
fn log(write_ui: &WriteUi, op: FieldOp, tag: &str, value: &str, result: &str) {
    if let Some(log) = &write_ui.log {
        log.log(op, tag, value, result, None);
    }
}

/// Отрисовка всего экрана Reçete (каждый кадр). Возвращает
/// [`ReceteAction::BackToMain`] при клике «Menü».
///
/// `write_ui` — конфигурация write-path (адрес ПЛК) + полевой журнал;
/// `source` — источник связи (индикатор + предохранитель Connected).
pub fn draw_recete_screen(
    ui: &mut egui::Ui,
    state: &mut ReceteUi,
    write_ui: &mut WriteUi,
    source: &ScreenSource,
) -> Option<ReceteAction> {
    // Фон и строка статуса.
    ui.painter().rect_filled(egui_rect(STATUS_BAR), 0.0, BG);
    draw_text(
        ui,
        10.0,
        STATUS_BAR.center().1,
        egui::Align2::LEFT_CENTER,
        16.0,
        TITLE_GREEN,
        "Reçete Sayfası",
    );

    // Индикатор связи (как на экране Otomatik) + предохранитель Connected.
    let status = source.plc_status();
    let (link_color, link_text) = match &status {
        Some(plc_status) => link_indicator(plc_status, source.plc_rtt()),
        None => (TEXT_DIM, "нет связи".to_owned()),
    };
    let connected = status.as_ref().is_some_and(write_allowed);
    draw_text(
        ui,
        700.0,
        STATUS_BAR.center().1,
        egui::Align2::RIGHT_CENTER,
        12.0,
        link_color,
        &link_text,
    );

    // Кнопка «Menü» (возврат на FormMain).
    if panel_button(ui, RECIPE_MENU_BUTTON, "Menü", true) {
        return Some(ReceteAction::BackToMain);
    }

    // --- Панель списка рецептов -------------------------------------------
    draw_panel(ui, RECIPE_PANEL);
    draw_text(
        ui,
        RECIPE_PANEL.x + 10.0,
        RECIPE_PANEL.y + 8.0,
        egui::Align2::LEFT_TOP,
        14.0,
        TITLE_GREEN,
        RECIPE_LIST_TITLE,
    );
    draw_text(
        ui,
        RECIPE_PANEL.right() - 10.0,
        RECIPE_PANEL.y + 8.0,
        egui::Align2::RIGHT_TOP,
        10.0,
        TEXT_DIM,
        &format!("{}", state.entry_count()),
    );

    let rows_y = RECIPE_PANEL.y + 32.0;
    let visible = RECIPE_MAX_VISIBLE.min(state.entry_count());
    for n in 0..visible {
        let index = state.list_top + n;
        let Some(entry) = state.scan.entries.get(index) else {
            break;
        };
        let row_rect = LayoutRect::new(
            RECIPE_PANEL.x + 8.0,
            rows_y + n as f32 * RECIPE_ROW_HEIGHT,
            RECIPE_PANEL.width - 16.0,
            RECIPE_ROW_HEIGHT - 2.0,
        );
        let is_selected = state.selected == Some(index);
        let broken = matches!(entry.status, RecipeStatus::Broken(_));
        let fill = if is_selected {
            crate::otomatik_screen::BAR_BG
        } else {
            PANEL_BG
        };
        let rect = egui_rect(row_rect);
        ui.painter().rect_filled(rect, 3.0, fill);
        let color = if broken {
            DANGER_RED
        } else if is_selected {
            LIME
        } else {
            TEXT
        };
        let marker = if broken { "✗ " } else { "" };
        let size_kb = entry.size as f64 / 1024.0;
        draw_text(
            ui,
            row_rect.x + 6.0,
            row_rect.center().1,
            egui::Align2::LEFT_CENTER,
            12.0,
            color,
            &format!("{marker}{} ({size_kb:.0} KB)", entry.name),
        );
        // Клик по валидной строке — выбор рецепта (битые не выбираются).
        if !broken
            && ui
                .put(
                    rect,
                    egui::Button::new("")
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE),
                )
                .clicked()
        {
            state.select(index);
        }
    }
    // Прокрутка списка (страницами).
    if state.list_top > 0
        && panel_button(
            ui,
            LayoutRect::new(
                RECIPE_PANEL.x + 8.0,
                RECIPE_PANEL.bottom() - 30.0,
                40.0,
                24.0,
            ),
            "▲",
            true,
        )
    {
        state.scroll_list(false);
    }
    if state.list_top + RECIPE_MAX_VISIBLE < state.entry_count()
        && panel_button(
            ui,
            LayoutRect::new(
                RECIPE_PANEL.right() - 48.0,
                RECIPE_PANEL.bottom() - 30.0,
                40.0,
                24.0,
            ),
            "▼",
            true,
        )
    {
        state.scroll_list(true);
    }

    // --- Панель 3D-превью (прозрачная середина — 3D-сцена под egui) --------
    // Рамка и заголовок; середина НЕ закрашивается (pipe_preview_system
    // рисует трубу рецепта в 3D-сцене за этим экраном).
    let preview = RECIPE_PREVIEW_PANEL;
    ui.painter().rect_stroke(
        egui_rect(preview),
        6.0,
        egui::Stroke::new(1.0, PANEL_BORDER),
        egui::epaint::StrokeKind::Middle,
    );
    draw_text(
        ui,
        preview.x + 10.0,
        preview.y + 8.0,
        egui::Align2::LEFT_TOP,
        14.0,
        TITLE_GREEN,
        RECIPE_PREVIEW_TITLE,
    );
    if let Some(selection) = state.selection() {
        draw_text(
            ui,
            preview.x + 10.0,
            preview.bottom() - 24.0,
            egui::Align2::LEFT_BOTTOM,
            12.0,
            TEXT_DIM,
            &format!(
                "«{}» — строк до SON: {}, SON-строка: {}",
                selection.name,
                program_rows_count(&selection.recipe).unwrap_or(0),
                selection.son_row
            ),
        );
    }

    // --- Панель таблицы программы ------------------------------------------
    draw_panel(ui, RECIPE_PROGRAM_PANEL);
    draw_text(
        ui,
        RECIPE_PROGRAM_PANEL.x + 10.0,
        RECIPE_PROGRAM_PANEL.y + 8.0,
        egui::Align2::LEFT_TOP,
        13.0,
        TITLE_GREEN,
        RECIPE_PROGRAM_TITLE,
    );
    let inner_x = RECIPE_PROGRAM_PANEL.x + 10.0;
    let cols_y = RECIPE_PROGRAM_PANEL.y + 32.0;
    for (name, dx) in PROGRAM_COLUMNS {
        draw_text(
            ui,
            inner_x + dx,
            cols_y,
            egui::Align2::LEFT_TOP,
            11.0,
            TEXT_DIM,
            name,
        );
    }
    if let Some(selection) = state.selection() {
        let rows_y = RECIPE_PROGRAM_PANEL.y + 52.0;
        let visible_rows = PROGRAM_MAX_VISIBLE_ROWS.min(selection.model.program_rows.len());
        for (n, row) in selection
            .model
            .program_rows
            .iter()
            .enumerate()
            .take(visible_rows)
        {
            let y = rows_y + n as f32 * PROGRAM_ROW_HEIGHT;
            // Строка SON (конец программы) — фон-подсветка.
            if n == selection.son_row {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(inner_x - 4.0, y - 2.0),
                        egui::vec2(RECIPE_PROGRAM_PANEL.width - 12.0, PROGRAM_ROW_HEIGHT),
                    ),
                    2.0,
                    crate::otomatik_screen::BAR_BG,
                );
            }
            let cells = [
                format!("{}", row.idx),
                op_label(row.op).to_owned(),
                fmt_num(row.mould_no),
                fmt_num(row.l),
                fmt_num(row.r),
                fmt_num(row.a),
            ];
            for (n, ((_, dx), value)) in PROGRAM_COLUMNS.iter().zip(cells).enumerate() {
                let color = if n == 1 { op_color(row.op) } else { TEXT };
                draw_text(
                    ui,
                    inner_x + dx,
                    y,
                    egui::Align2::LEFT_TOP,
                    11.0,
                    color,
                    &value,
                );
            }
        }
        if selection.model.program_rows.len() > PROGRAM_MAX_VISIBLE_ROWS {
            draw_text(
                ui,
                inner_x,
                RECIPE_PROGRAM_PANEL.bottom() - 20.0,
                egui::Align2::LEFT_BOTTOM,
                11.0,
                TEXT_DIM,
                &format!(
                    "…ещё {}",
                    selection.model.program_rows.len() - PROGRAM_MAX_VISIBLE_ROWS
                ),
            );
        }
    }

    // --- Нижняя панель: загрузка + статус -----------------------------------
    // TASK16: загрузка рецепта в ПЛК — часть write-path: доступна только при
    // явном `--field-write` (дефолт запуска — read-only).
    let gate = write_gate(write_ui.write_enabled, connected);
    let load_enabled = load_button_enabled(state.selection(), connected) && gate.is_none();
    if panel_button(ui, LOAD_BUTTON, LOAD_BUTTON_LABEL, load_enabled)
        && load_enabled
        && state.pending().is_none()
    {
        state.request_load();
        // Запрос подтверждения — в полевой журнал (TASK15: все операции).
        if let Some(pending) = state.pending() {
            log(
                write_ui,
                FieldOp::Info,
                "PLC",
                "загрузка рецепта",
                &format!("REQUESTED: «{}» (строк: {})", pending.name, pending.rows),
            );
        }
        println!(
            "[Recete] Запрошено подтверждение загрузки «{}»",
            state.pending().map(|p| p.name.as_str()).unwrap_or("")
        );
    }
    if panel_button(ui, REFRESH_BUTTON, REFRESH_BUTTON_LABEL, true) {
        state.refresh();
        println!("[Recete] Список рецептов обновлён");
    }
    draw_text(
        ui,
        LOAD_BUTTON.right() + 20.0,
        LOAD_BUTTON.center().1,
        egui::Align2::LEFT_CENTER,
        12.0,
        TEXT,
        state.status(),
    );
    // TASK16: в read-only-режиме при выбранном рецепте и связи — объясняем,
    // почему кнопка «Makineye Yükle» неактивна.
    if gate == Some("WRITE_DISABLED") && state.selection().is_some() && connected {
        draw_text(
            ui,
            LOAD_BUTTON.right() + 20.0,
            LOAD_BUTTON.center().1 - 18.0,
            egui::Align2::LEFT_CENTER,
            11.0,
            TEXT_DIM,
            "read-only: запись в ПЛК запрещена (--field-write не задан)",
        );
    }

    // --- Модальное подтверждение загрузки (TASK17 §11.1 п.5) ----------------
    let mut confirmed = false;
    if state.pending().is_some() {
        egui::Modal::new(egui::Id::new("recete_load_confirm")).show(ui.ctx(), |ui| {
            ui.add_space(10.0);
            ui.strong("Подтверждение загрузки рецепта в ПЛК");
            ui.add_space(6.0);
            if let Some(pending) = state.pending() {
                ui.label(format!("Рецепт: «{}»", pending.name));
                ui.label(format!("Строк программы: {}", pending.rows));
            }
            ui.add_space(4.0);
            ui.colored_label(DANGER_RED, OVERWRITE_WARNING);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Yükle (Загрузить)").clicked() {
                    confirmed = true;
                }
                if ui.button("İptal (Отмена)").clicked() {
                    state.cancel_load();
                    log(
                        write_ui,
                        FieldOp::Cancel,
                        "PLC",
                        "загрузка рецепта",
                        "USER_CANCEL",
                    );
                    println!("[Recete] Подтверждение загрузки отменено оператором");
                }
            });
            ui.add_space(4.0);
        });
    }

    // --- Исполнение подтверждённой загрузки (синхронно, как VB ReadRecipe) --
    if confirmed
        && let (Some(pending), Some(selection)) = (state.confirm_load(), state.selection().cloned())
    {
        let report = execute_recipe_load(
            &write_ui.config,
            &pending.name,
            &selection.recipe,
            state.selections_mode,
            write_ui.log.as_ref(),
        );
        state.status = report.message.clone();
        println!("[Recete] {:?}: {}", report.result, report.message);
        if report.result == LoadResult::Success {
            log(
                write_ui,
                FieldOp::Info,
                "PLC",
                "загрузка рецепта",
                &format!("OK: {}", report.message),
            );
        }
    }

    None
}

// ---------------------------------------------------------------------------
// Юнит-тесты (чистые хелперы + состояние + headless-отрисовка)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use cnc_model::binary_recipe::write_binary_recipe;
    use cnc_model::machine::{BOOL32_LEN, BUKUM_COLS, BUKUM_ROWS, SETTINGS_COLS, SETTINGS_ROWS};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Рецепт-образец: строка 0 — Büküm (kalıp 2), строка 3 — SON.
    fn sample_recipe() -> BinaryRecipe {
        let mut bukum_rows = [[0.0; BUKUM_COLS]; BUKUM_ROWS];
        bukum_rows[0] = [
            1.0, 2.0, 420.0, 0.0, 35.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        bukum_rows[3] = [
            16.0, 0.0, 980.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        let mut settings = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        settings[9][0] = 60.0;
        settings[9][1] = 260.0;
        settings[9][2] = 270.0;
        settings[9][3] = 470.0;
        let mut selections = [false; BOOL32_LEN];
        selections[1] = true;
        BinaryRecipe {
            bukum_rows,
            extra_rows: Vec::new(),
            settings,
            selections,
            truncated_tail: false,
        }
    }

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cnc_hmi_recete_screen_{name}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Каталог с валидным и битым рецептами.
    fn temp_catalog(name: &str) -> PathBuf {
        let dir = unique_temp_dir(name);
        write_binary_recipe(&dir.join("good_recipe"), &sample_recipe()).expect("write");
        fs::write(dir.join("broken_recipe"), vec![0xFFu8; 26592]).expect("write broken");
        dir
    }

    #[test]
    fn program_rows_count_counts_rows_up_to_son() {
        let recipe = sample_recipe();
        assert_eq!(
            program_rows_count(&recipe),
            Some(4),
            "SON — строка 3 → 4 строки"
        );
        let mut no_son = sample_recipe();
        no_son.bukum_rows[3][0] = 0.0;
        assert_eq!(
            program_rows_count(&no_son),
            None,
            "SON нет — программа не завершена"
        );
    }

    #[test]
    fn selected_recipe_model_sets_active_row_to_son() {
        let recipe = sample_recipe();
        let selection = selected_recipe_model("test", &recipe).expect("SON есть");
        assert_eq!(selection.name, "test");
        assert_eq!(selection.son_row, 3);
        assert_eq!(selection.model.active_row, 3, "активная строка = SON");
        assert_eq!(selection.model.program_rows.len(), BUKUM_ROWS);
        assert_eq!(
            selection.model.program_rows[3].op,
            cnc_model::otomatik::ProgOp::Son
        );
        // Рецепт без SON — в превью не берём (гейт загрузки).
        let mut no_son = sample_recipe();
        no_son.bukum_rows[3][0] = 0.0;
        assert!(selected_recipe_model("x", &no_son).is_none());
    }

    #[test]
    fn load_button_requires_selection_and_connection() {
        let recipe = sample_recipe();
        let selection = selected_recipe_model("test", &recipe);
        assert!(!load_button_enabled(None, true), "нет рецепта");
        assert!(!load_button_enabled(None, false));
        assert!(
            load_button_enabled(selection.as_ref(), true),
            "рецепт + связь"
        );
        assert!(!load_button_enabled(selection.as_ref(), false), "нет связи");
    }

    #[test]
    fn recete_ui_select_marks_broken_without_crash() {
        let dir = temp_catalog("select");
        let mut ui = ReceteUi::new(dir.clone(), SelectionsMode::Honest);
        assert_eq!(ui.entry_count(), 2);
        assert!(ui.dir_error().is_none());

        // Валидный рецепт выбирается: модель + статус.
        let good = ui.find_entry("good_recipe").expect("валидный в списке");
        ui.select(good);
        assert!(ui.selection().is_some(), "выбран валидный рецепт");
        assert!(ui.status().contains("good_recipe"), "{}", ui.status());

        // Битый рецепт: не роняет UI, статус с ошибкой, выбора нет.
        let broken = ui.find_entry("broken_recipe").expect("битый в списке");
        ui.select(broken);
        assert!(ui.selection().is_none(), "битый не выбирается");
        assert!(ui.status().contains("битый"), "{}", ui.status());

        // Refresh сбрасывает выбор и перечитывает каталог.
        ui.select(good);
        ui.refresh();
        assert!(ui.selection().is_none());
        assert_eq!(ui.entry_count(), 2);
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn pending_load_flow_confirm_and_cancel() {
        let dir = temp_catalog("pending");
        let mut ui = ReceteUi::new(dir.clone(), SelectionsMode::LegacyAllTrue);
        let good = ui.find_entry("good_recipe").expect("валидный");
        ui.select(good);

        // Запрос подтверждения: имя + число строк (модал).
        ui.request_load();
        let pending = ui.pending().expect("ожидает подтверждения");
        assert_eq!(pending.name, "good_recipe");
        assert_eq!(pending.rows, 4);

        // Подтверждение забирает цель (исполнитель — в отрисовке).
        let taken = ui.confirm_load().expect("цель");
        assert_eq!(taken.name, "good_recipe");
        assert!(ui.pending().is_none(), "модал закрыт");

        // Отмена: цели нет, статус — отмена (записей не было).
        ui.request_load();
        ui.cancel_load();
        assert!(ui.pending().is_none());
        assert!(ui.status().contains("Отменено"), "{}", ui.status());
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn missing_dir_shows_error_not_crash() {
        let ui = ReceteUi::new(
            PathBuf::from("/nonexistent/recipe/dir/xyz"),
            SelectionsMode::Honest,
        );
        assert!(ui.dir_error().is_some(), "ошибка каталога — в статусе");
        assert_eq!(ui.entry_count(), 0);
    }

    #[test]
    fn draw_recete_screen_headless_no_panic() {
        // Headless egui (без Bevy/окна): экран рисуется со списком, выбором
        // и модалом подтверждения — без паник; IO не выполняется.
        let ctx = egui::Context::default();
        crate::form_main::setup_fonts(&ctx);
        let source = ScreenSource::Static(Box::new(crate::otomatik_screen::demo_model()));
        let mut write_ui = WriteUi::new(cnc_plc::poller::PlcConfig::default(), None);

        let dir = temp_catalog("draw");
        let mut state = ReceteUi::new(dir.clone(), SelectionsMode::Honest);
        let good = state.find_entry("good_recipe").expect("валидный");
        state.select(good);
        state.request_load();

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let action = draw_recete_screen(ui, &mut state, &mut write_ui, &source);
            assert!(action.is_none(), "RawInput без клика — действий нет");
        });
        output.textures_delta.clear();

        // Модал отрисован, подтверждение всё ещё ожидает (кнопок не нажимали).
        assert!(state.pending().is_some());
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
