//! Экран «Otomatik Çalışma» — egui-скелет (TASK12) по эталону
//! `docs/ui/otomatik_screen_reference.png` (v2): тёмная тема, панели
//! (строка статуса / таблица программы / 3D-превью TASK14 / панель осей /
//! панель кнопок).
//!
//! Модуль двухслойный:
//! - **чистые спеки** (rects/цвета/строки таблицы/кнопки — геометрия без
//!   виджетов egui, стиль `layout.rs`): юнит-тесты прогоняются без GUI;
//! - **отрисовка** [`draw_otomatik_screen`]: egui-виджеты по спецификациям
//!   (цвета — `egui::Color32`, тоже чистые данные).
//!
//! Модель экрана — [`cnc_model::otomatik::OtomatikModel`] (TASK10); источник
//! модели — [`ScreenSource`]: `Static(OtomatikModel)` (TASK12, демо/тесты) или
//! `Live { poller }` (TASK13: `PlcSnapshot` поллера → [`model_from_snapshot`]
//! → модель — каждый кадр UI читает последний снимок, без блокировок в кадре).
//!
//! Решения (фиксированы в Log протокола TASK12):
//! - таблица программы и полоски скоростей рисуются вручную через
//!   `Painter::text`/`rect_filled` (в стеке нет `egui_extras`, а
//!   `TableBuilder` не даёт построчного фона для активной строки);
//! - возврат на FormMain — кнопка «Menü» в правом верхнем углу строки
//!   статуса (аналог оригинального MenuExit → FormMain);
//! - таблица показывает не более [`PROGRAM_MAX_VISIBLE_ROWS`] строк
//!   (хвост — заметкой в футере; полный скролл/подсветка активной строки
//!   при прокрутке — TASK13+);
//! - у кнопки Reset нет read-back-тега в ПЛК → состояние всегда «не нажата»,
//!   стиль — danger (красная рамка/текст).
//!
//! Решения TASK13 (индикатор связи): точка + короткий текст («Connected»,
//! «Error», …) в строке статуса справа от счётчиков; RTT-средний — тем же
//! текстом; для `Static` индикатор не рисуется (источника связи нет).

use std::sync::Arc;

use bevy::prelude::Resource;
use bevy_egui::egui;
use cnc_model::machine::{
    AXIS_STATUS_COLS, AXIS_STATUS_ROWS, BOOL32_LEN, BUKUM_COLS, PAR_SETTINGS_COLS,
    PAR_SETTINGS_ROWS,
};
use cnc_model::otomatik::{ButtonStates, OtomatikModel, ProgOp, status_text};
use cnc_plc::poller::{PlcConfig, PlcPoller};
use cnc_plc::tags::{PlcSnapshot, PlcStatus, RttStats};

use crate::layout::LayoutRect;
use crate::write_path::{
    FieldOp, WriteUi, button_write_for, capture_snapshot, restore_snapshot, write_allowed,
    write_gate,
};

// ---------------------------------------------------------------------------
// Палитра (эталон v2 — тёмная тема)
// ---------------------------------------------------------------------------

/// Фон всего экрана.
pub const BG: egui::Color32 = egui::Color32::from_rgb(18, 18, 18);
/// Фон панелей.
pub const PANEL_BG: egui::Color32 = egui::Color32::from_rgb(28, 28, 28);
/// Рамки панелей.
pub const PANEL_BORDER: egui::Color32 = egui::Color32::from_rgb(64, 64, 64);
/// Заголовки панелей (зелёный, как в эталоне).
pub const TITLE_GREEN: egui::Color32 = egui::Color32::from_rgb(110, 190, 110);
/// Основной текст.
pub const TEXT: egui::Color32 = egui::Color32::from_rgb(235, 235, 235);
/// Вторичный текст (подписи, теги).
pub const TEXT_DIM: egui::Color32 = egui::Color32::from_rgb(140, 140, 140);
/// Модель станка в строке статуса (золотой).
pub const TEXT_GOLD: egui::Color32 = egui::Color32::from_rgb(212, 160, 23);
/// Индикатор статуса «в работе» (зелёная точка).
pub const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(80, 200, 80);
/// Лайм: активная строка таблицы, кнопка режима Adım, операция Büküm.
pub const LIME: egui::Color32 = egui::Color32::from_rgb(138, 226, 52);
/// Операция Rolling (синий).
pub const OP_ROLLING: egui::Color32 = egui::Color32::from_rgb(86, 156, 255);
/// Операция Delme (оранжевый).
pub const OP_DELME: egui::Color32 = egui::Color32::from_rgb(232, 160, 60);
/// Операция Özel (фиолетовый).
pub const OP_OZEL: egui::Color32 = egui::Color32::from_rgb(197, 134, 224);
/// Операция Son (серый).
pub const OP_SON: egui::Color32 = egui::Color32::from_rgb(158, 158, 158);
/// Операция İşlemsiz (без операции).
pub const OP_NOOP: egui::Color32 = egui::Color32::from_rgb(140, 170, 190);
/// Операция с неизвестным кодом («Hata»).
pub const OP_ERROR: egui::Color32 = egui::Color32::from_rgb(224, 82, 82);
/// Неактивная кнопка режима (серая).
pub const BTN_GRAY: egui::Color32 = egui::Color32::from_rgb(120, 120, 120);
/// Активная кнопка NC/Malafa/Mengene (зелёная).
pub const BTN_GREEN: egui::Color32 = egui::Color32::from_rgb(74, 139, 60);
/// Тёмная заливка кнопок/бэкграундов.
pub const BTN_DARK: egui::Color32 = egui::Color32::from_rgb(40, 40, 40);
/// Красный (Reset, ошибки).
pub const DANGER_RED: egui::Color32 = egui::Color32::from_rgb(224, 82, 82);

/// Фон баннера ошибки записи (review P1).
pub const WRITE_ERROR_BG: egui::Color32 = egui::Color32::from_rgb(122, 26, 26);
/// Фон баннера «Запись…» (review P1).
pub const WRITE_BUSY_BG: egui::Color32 = egui::Color32::from_rgb(96, 76, 12);
/// Y-координата баннера состояния записи (под строкой статуса).
pub const WRITE_BANNER_Y: f32 = STATUS_BAR.bottom() + 2.0;
/// Высота баннера состояния записи.
pub const WRITE_BANNER_H: f32 = 20.0;
/// Фон полоски скорости.
pub const BAR_BG: egui::Color32 = egui::Color32::from_rgb(50, 50, 50);
/// Заполнение полоски скорости.
pub const BAR_FILL: egui::Color32 = egui::Color32::from_rgb(120, 200, 60);

// ---------------------------------------------------------------------------
// Геометрия панелей (клиентская область 1024×729, пропорции эталона)
// ---------------------------------------------------------------------------

/// Ширина клиентской области экрана (как FormMain).
pub const SCREEN_WIDTH: f32 = 1024.0;
/// Высота клиентской области экрана (как FormMain).
pub const SCREEN_HEIGHT: f32 = 729.0;

/// Верхняя строка статуса.
pub const STATUS_BAR: LayoutRect = LayoutRect::new(0.0, 0.0, 1024.0, 36.0);
/// Левая панель — таблица программы.
pub const PROGRAM_PANEL: LayoutRect = LayoutRect::new(10.0, 44.0, 252.0, 556.0);
/// Центр — панель «Önizleme 3D»: прозрачная (внутри 3D-сцена bevy, TASK14).
pub const PREVIEW_PANEL: LayoutRect = LayoutRect::new(272.0, 44.0, 478.0, 556.0);
/// Правая панель — «Otomatik Mod» (4 оси).
pub const AXES_PANEL: LayoutRect = LayoutRect::new(760.0, 44.0, 254.0, 556.0);
/// Нижняя панель кнопок.
pub const BUTTON_BAR: LayoutRect = LayoutRect::new(0.0, 604.0, 1024.0, 125.0);

/// Кнопка возврата на FormMain (аналог MenuExit) в строке статуса.
pub const MENU_BUTTON: LayoutRect = LayoutRect::new(946.0, 7.0, 68.0, 22.0);
/// Подпись кнопки возврата.
pub const MENU_BUTTON_LABEL: &str = "Menü";

/// Заголовок левой панели.
pub const PROGRAM_TITLE: &str = "Program (BükümData)";
/// Заголовок центральной панели.
pub const PREVIEW_TITLE: &str = "Önizleme 3D";
/// Заголовок правой панели.
pub const AXES_TITLE: &str = "Otomatik Mod";

/// Прямоугольник панели с заголовком (чистый спек).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSpec {
    /// Уникальный id панели (для тестов/отладки).
    pub id: &'static str,
    /// Заголовок панели.
    pub title: &'static str,
    /// Прямоугольник на клиентской области.
    pub rect: LayoutRect,
}

/// Три именованные панели (таблица / превью / оси); строка статуса и панель
/// кнопок описаны константами [`STATUS_BAR`] / [`BUTTON_BAR`].
#[must_use]
pub fn panel_specs() -> [PanelSpec; 3] {
    [
        PanelSpec {
            id: "program",
            title: PROGRAM_TITLE,
            rect: PROGRAM_PANEL,
        },
        PanelSpec {
            id: "preview",
            title: PREVIEW_TITLE,
            rect: PREVIEW_PANEL,
        },
        PanelSpec {
            id: "axes",
            title: AXES_TITLE,
            rect: AXES_PANEL,
        },
    ]
}

/// Прямоугольники фона экрана: всё КРОМЕ панели «Önizleme 3D» — в области
/// панели просвечивает 3D-сцена bevy (TASK14: камера за egui-пассом, панель
/// рисуется без заливки). Четыре прямоугольника вокруг [`PREVIEW_PANEL`].
#[must_use]
pub fn background_rects() -> [LayoutRect; 4] {
    let p = PREVIEW_PANEL;
    [
        // Сверху от панели.
        LayoutRect::new(0.0, 0.0, SCREEN_WIDTH, p.y),
        // Снизу от панели.
        LayoutRect::new(0.0, p.bottom(), SCREEN_WIDTH, SCREEN_HEIGHT - p.bottom()),
        // Слева от панели.
        LayoutRect::new(0.0, p.y, p.x, p.height),
        // Справа от панели.
        LayoutRect::new(p.right(), p.y, SCREEN_WIDTH - p.right(), p.height),
    ]
}

// ---------------------------------------------------------------------------
// Таблица программы
// ---------------------------------------------------------------------------

/// Цвет индикатора статуса станка по коду [`status_text`] (review P2:
/// раньше точка была всегда зелёной). Аварии/аварийный стоп/нет воздуха/
/// короткие-длинные заготовки — красный; процессы (референс/частичная
/// операция) — золотой; штат (Manuel/Otomatik Stop/Start) — зелёный.
#[must_use]
pub fn status_indicator_color(code: i32) -> egui::Color32 {
    match code {
        // 3 Arıza, 6 Son Boy Kısa, 7 Boru Boyu Makineden Uzun,
        // 8 Acil Stop Basılı, 9 Hava Yok.
        3 | 6 | 7 | 8 | 9 => DANGER_RED,
        // 4 Referans Yapıyor, 5 Yarım İşlem, 11 Referans Yap.
        4 | 5 | 11 => TEXT_GOLD,
        // 0 Manuel, 1 Otomatik Stop, 2 Otomatik Start, 10 Zamanlı Otomatik Start.
        _ => STATUS_GREEN,
    }
}

/// Высота строки таблицы.
pub const PROGRAM_ROW_HEIGHT: f32 = 24.0;
/// Строк таблицы, visibles за раз (хвост — заметкой в футере).
pub const PROGRAM_MAX_VISIBLE_ROWS: usize = 18;
/// Столбцы таблицы: (#, Op, K, L, R, A) — заголовок + смещение x внутри панели.
pub const PROGRAM_COLUMNS: [(&str, f32); 6] = [
    ("#", 0.0),
    ("Op", 26.0),
    ("K", 92.0),
    ("L", 128.0),
    ("R", 176.0),
    ("A", 210.0),
];
/// Подпись-футер левой панели.
pub const PROGRAM_FOOTER: &str = "активная строка — AktifAdim из ПЛК";
/// Подпись активной строки при переполнении (хвост строк).
pub const PROGRAM_OVERFLOW_PREFIX: &str = "…ещё ";

/// Строка таблицы программы в спеках (цвет операции — через [`op_color`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgramRowSpec {
    /// Индекс строки программы (`ProgRow::idx`).
    pub idx: usize,
    /// Тип операции.
    pub op: ProgOp,
    /// Строка активна (`idx == model.active_row`) — лайм-фон.
    pub active: bool,
    /// № kalıp (колонка K).
    pub mould_no: f64,
    /// ilerleme (колонка L).
    pub l: f64,
    /// döndürme (колонка R).
    pub r: f64,
    /// büküm açısı (колонка A).
    pub a: f64,
    /// Прямоугольник строки.
    pub rect: LayoutRect,
}

/// Спеки строк таблицы: по одной на каждую строку модели, активная — та, что
/// `model.active_row`.
#[must_use]
pub fn program_row_specs(model: &OtomatikModel) -> Vec<ProgramRowSpec> {
    let inner_x = PROGRAM_PANEL.x + 10.0;
    let inner_w = PROGRAM_PANEL.width - 20.0;
    let rows_y = PROGRAM_PANEL.y + 56.0;
    model
        .program_rows
        .iter()
        .enumerate()
        .map(|(n, row)| ProgramRowSpec {
            idx: row.idx,
            op: row.op,
            active: row.idx == model.active_row,
            mould_no: row.mould_no,
            l: row.l,
            r: row.r,
            a: row.a,
            rect: LayoutRect::new(
                inner_x,
                rows_y + n as f32 * PROGRAM_ROW_HEIGHT,
                inner_w,
                PROGRAM_ROW_HEIGHT,
            ),
        })
        .collect()
}

/// Имя операции для ячейки «Op» (данные экрана, как в оригинале).
#[must_use]
pub const fn op_label(op: ProgOp) -> &'static str {
    match op {
        ProgOp::Bukum => "Büküm",
        ProgOp::Rolling => "Rolling",
        ProgOp::Delme => "Delme",
        ProgOp::Ozel => "Özel",
        ProgOp::Son => "Son",
        ProgOp::NoOp => "İşlemsiz",
        ProgOp::Error => "Hata",
    }
}

/// Цвет ячейки операции: Büküm лайм, Rolling синий, Delme оранжевый,
/// Özel фиолетовый, Son серый (эталон v2).
#[must_use]
pub const fn op_color(op: ProgOp) -> egui::Color32 {
    match op {
        ProgOp::Bukum => LIME,
        ProgOp::Rolling => OP_ROLLING,
        ProgOp::Delme => OP_DELME,
        ProgOp::Ozel => OP_OZEL,
        ProgOp::Son => OP_SON,
        ProgOp::NoOp => OP_NOOP,
        ProgOp::Error => OP_ERROR,
    }
}

// ---------------------------------------------------------------------------
// Кнопки нижней панели (read-back из model.buttons)
// ---------------------------------------------------------------------------

/// Вид нижней кнопки (порядок — как в эталоне, слева направо).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomButtonKind {
    /// Полный автомат (`Adim_Bukum = False`).
    Otomatik,
    /// Пошаговый режим (`Adim_Bukum = True`).
    Adim,
    /// NC-гиб (`Selections[0]`).
    Nc,
    /// Malafa (`Selections[1]`).
    Malafa,
    /// Mengene (`Selections[2]`).
    Mengene,
    /// Сброс счётчика (запись `AxisStatus[9][4] = 0`; read-back нет).
    Reset,
}

/// Спек нижней кнопки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BottomButtonSpec {
    /// Вид кнопки.
    pub kind: BottomButtonKind,
    /// Текст на кнопке.
    pub label: &'static str,
    /// Имя тега ПЛК под кнопкой (подпись состояния).
    pub tag: &'static str,
    /// Прямоугольник кнопки.
    pub rect: LayoutRect,
}

/// (вид, подпись, тег) — порядок слева направо, как в эталоне.
const BOTTOM_BUTTONS: [(BottomButtonKind, &str, &str); 6] = [
    (BottomButtonKind::Otomatik, "Otomatik", "Adim_Bukum"),
    (BottomButtonKind::Adim, "Adım", "Adim_Bukum"),
    (BottomButtonKind::Nc, "NC", "Sel[0]"),
    (BottomButtonKind::Malafa, "Malafa", "Sel[1]"),
    (BottomButtonKind::Mengene, "Mengene", "Sel[2]"),
    (BottomButtonKind::Reset, "Reset", "sayaç"),
];

/// X первой кнопки нижней панели.
pub const BOTTOM_BUTTON_X_START: f32 = 16.0;
/// Вертикальный шаг кнопок (= ширина + зазор).
pub const BOTTOM_BUTTON_STEP_X: f32 = 150.0;
/// Y кнопок нижней панели.
pub const BOTTOM_BUTTON_Y: f32 = 612.0;
/// Ширина кнопок.
pub const BOTTOM_BUTTON_WIDTH: f32 = 140.0;
/// Высота кнопок.
pub const BOTTOM_BUTTON_HEIGHT: f32 = 64.0;
/// Y подписи тега под кнопкой.
pub const BOTTOM_BUTTON_CAPTION_Y: f32 = 682.0;
/// Правая кромка клиентской области — для заметки о тегах.
pub const BUTTON_NOTE_RIGHT: f32 = 1014.0;
/// Заметка справа от кнопок (происхождение состояний).
pub const BUTTON_NOTE_TEXT: &str = "активные кнопки — по тегам ПЛК (100 мс)";

/// Шесть спецификаций нижней панели (геометрия — из констант выше).
#[must_use]
pub fn bottom_button_specs() -> [BottomButtonSpec; 6] {
    std::array::from_fn(|n| {
        let (kind, label, tag) = BOTTOM_BUTTONS[n];
        BottomButtonSpec {
            kind,
            label,
            tag,
            rect: LayoutRect::new(
                BOTTOM_BUTTON_X_START + BOTTOM_BUTTON_STEP_X * n as f32,
                BOTTOM_BUTTON_Y,
                BOTTOM_BUTTON_WIDTH,
                BOTTOM_BUTTON_HEIGHT,
            ),
        }
    })
}

/// Состояние кнопки из read-back-модели: режимы/выборки — из
/// [`ButtonStates`], Reset read-back не имеет (всегда false).
#[must_use]
pub const fn bottom_button_active(kind: BottomButtonKind, buttons: &ButtonStates) -> bool {
    match kind {
        BottomButtonKind::Otomatik => buttons.otomatik,
        BottomButtonKind::Adim => buttons.adim,
        BottomButtonKind::Nc => buttons.nc,
        BottomButtonKind::Malafa => buttons.malafa,
        BottomButtonKind::Mengene => buttons.mengene,
        BottomButtonKind::Reset => false,
    }
}

/// Подпись тега под кнопкой (как в эталоне: «Adim_Bukum=0», «Sel[1]=1», …).
/// Для режимов — значение, которое кнопка пишет в ПЛК; для выборок — текущий
/// read-back бит; Reset — цель записи (0).
#[must_use]
pub fn bottom_button_caption(kind: BottomButtonKind, buttons: &ButtonStates) -> String {
    match kind {
        BottomButtonKind::Otomatik => "Adim_Bukum=0".to_owned(),
        BottomButtonKind::Adim => "Adim_Bukum=1".to_owned(),
        BottomButtonKind::Nc => format!("Sel[0]={}", u8::from(buttons.nc)),
        BottomButtonKind::Malafa => format!("Sel[1]={}", u8::from(buttons.malafa)),
        BottomButtonKind::Mengene => format!("Sel[2]={}", u8::from(buttons.mengene)),
        BottomButtonKind::Reset => "sayaç=0".to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Источник модели экрана
// ---------------------------------------------------------------------------

/// Источник данных экрана Otomatik.
///
/// `Static` — статический срез модели (TASK12: демо/тесты);
/// `Live` — поллер ПЛК (TASK13): каждый кадр UI читает последний снимок
/// ([`PlcPoller::snapshot`] — `Arc<RwLock<_>>`, чтение без блокировок в кадре)
/// и строит [`OtomatikModel`] через [`model_from_snapshot`].
///
/// `Resource` — чтобы храниться в Bevy-ресурсах (Send + Sync: внутри
/// `Arc<PlcPoller>`).
#[derive(Clone, Resource)]
pub enum ScreenSource {
    /// Статический срез модели (TASK12). Бокс — выравнивание размера
    /// вариантов (`clippy::large_enum_variant`).
    Static(Box<OtomatikModel>),
    /// Живой источник (TASK13): `PlcSnapshot` → [`model_from_snapshot`].
    Live {
        /// Поллер ПЛК (фон-поток, `Arc<RwLock<SharedState>>` внутри);
        /// `Send + Sync` — может храниться в ресурсе Bevy.
        poller: Arc<PlcPoller>,
    },
}

impl ScreenSource {
    /// Срез модели для отрисовки (владеющий): `Static` — копия,
    /// `Live` — модель из последнего снимка поллера.
    #[must_use]
    pub fn model(&self) -> OtomatikModel {
        match self {
            Self::Static(model) => (**model).clone(),
            Self::Live { poller } => model_from_snapshot(&poller.snapshot()),
        }
    }

    /// Статус связи ПЛК (TASK13 — индикатор в строке статуса);
    /// `None` для [`ScreenSource::Static`] (источника связи нет).
    #[must_use]
    pub fn plc_status(&self) -> Option<PlcStatus> {
        match self {
            Self::Static(_) => None,
            Self::Live { poller } => Some(poller.status()),
        }
    }

    /// RTT-статистика быстрого цикла опроса (TASK13); `None` для `Static`.
    #[must_use]
    pub fn plc_rtt(&self) -> Option<RttStats> {
        match self {
            Self::Static(_) => None,
            Self::Live { poller } => Some(poller.rtt()),
        }
    }

    /// Конфигурация подключения (TASK15: write-path строит отдельное
    /// CIP-соединение к тому же адресу; поллер остаётся READ-ONLY);
    /// `None` для [`ScreenSource::Static`].
    #[must_use]
    pub fn config(&self) -> Option<PlcConfig> {
        match self {
            Self::Static(_) => None,
            Self::Live { poller } => Some(poller.config()),
        }
    }
}

/// Сборка [`OtomatikModel`] из снимка поллера (TASK13 — склейка cnc-plc →
/// cnc-model).
///
/// Каждый блок — `Option` (как в [`PlcSnapshot`]): `None` = блок ещё не
/// прочитан → модель получает дефолты ([`OtomatikModel::default`]-ветки
/// [`OtomatikModel::from_plc`]); UI не падает до первого полного снимка.
#[must_use]
pub fn model_from_snapshot(snap: &PlcSnapshot) -> OtomatikModel {
    OtomatikModel::from_plc(
        snap.aktif_adim,
        snap.adim_bukum,
        snap.bukum_data.as_deref(),
        snap.axis_status.as_deref(),
        snap.selections.as_ref(),
        snap.par_settings.as_deref(),
    )
}

// ---------------------------------------------------------------------------
// Индикатор связи (TASK13)
// ---------------------------------------------------------------------------

/// Центр точки индикатора связи (строка статуса).
pub const LINK_DOT_X: f32 = 806.0;
/// Y центра точки индикатора связи.
pub const LINK_DOT_Y: f32 = 18.0;
/// Радиус точки индикатора связи.
pub const LINK_DOT_RADIUS: f32 = 4.5;
/// X текста индикатора связи.
pub const LINK_TEXT_X: f32 = 816.0;
/// Максимальная длина текста индикатора в символах (обрезка с «…»).
pub const LINK_LABEL_MAX_CHARS: usize = 20;

/// Число/текст индикатора связи: цвет + короткий лейбл (чистые данные —
/// юнит-тесты без GUI). RTT-средний добавляется, только если есть замеры.
#[must_use]
pub fn link_indicator(status: &PlcStatus, rtt: Option<RttStats>) -> (egui::Color32, String) {
    let rtt_part = match rtt {
        Some(stats) if stats.count > 0 => format!(", RTT {:.1}ms", stats.avg_ms()),
        _ => String::new(),
    };
    let label = match status {
        PlcStatus::Connected { .. } => format!("Connected{rtt_part}"),
        PlcStatus::Connecting => format!("Connecting{rtt_part}"),
        PlcStatus::Disconnected => "Disconnected".to_owned(),
        PlcStatus::Error(message) => truncate_label(&format!("Error: {message}")),
    };
    let color = match status {
        PlcStatus::Connected { .. } => STATUS_GREEN,
        PlcStatus::Connecting => TEXT_GOLD,
        PlcStatus::Disconnected => BTN_GRAY,
        PlcStatus::Error(_) => DANGER_RED,
    };
    (color, label)
}

/// Обрезка лейбла до [`LINK_LABEL_MAX_CHARS`] символов с многоточием
/// (счёт по символам, не байтам).
fn truncate_label(label: &str) -> String {
    if label.chars().count() <= LINK_LABEL_MAX_CHARS {
        return label.to_owned();
    }
    let mut out: String = label.chars().take(LINK_LABEL_MAX_CHARS - 1).collect();
    out.push('…');
    out
}

/// Демо-модель, повторяющая эталон v2: 13 строк программы (активная 6),
/// статус «Otomatik Start», счётчики 128/45210, время цикла 34.2 с, оси
/// Araba 125.4 мм @45%, Rotasyon 0°, Büküm 35° @62%, Kalıp S/S 12 мм,
/// Adim_Bukum = True, Selections[0..2] = True.
#[must_use]
pub fn demo_model() -> OtomatikModel {
    // (op-code, kalıp, ilerleme, döndürme, büküm açısı) — строки эталона.
    let rows: [(u8, f64, f64, f64, f64); 13] = [
        (1, 2.0, 420.0, 0.0, 35.0),
        (1, 3.0, 180.0, 90.0, 45.0),
        (2, 1.0, 260.0, 0.0, 0.0),
        (1, 2.0, 350.0, 45.0, 30.0),
        (4, 1.0, 210.0, 180.0, 60.0),
        (1, 3.0, 210.0, 180.0, 0.0),
        (1, 2.0, 420.0, 0.0, 35.0),
        (8, 1.0, 0.0, 0.0, 0.0),
        (1, 3.0, 150.0, 270.0, 45.0),
        (2, 1.0, 300.0, 0.0, 0.0),
        (1, 3.0, 240.0, 90.0, 30.0),
        (1, 3.0, 180.0, 0.0, 90.0),
        (16, 0.0, 980.0, 0.0, 0.0),
    ];
    // Буфер — ровно под строки демо-модели (иначе from_plc добавит пустые
    // «хвостовые» строки до BUKUM_ROWS).
    let mut bukum_data = vec![0.0; rows.len() * BUKUM_COLS];
    for (n, (op, k, l, r, a)) in rows.into_iter().enumerate() {
        let base = n * BUKUM_COLS;
        bukum_data[base] = op as f64;
        bukum_data[base + 1] = k;
        bukum_data[base + 2] = l;
        bukum_data[base + 3] = r;
        bukum_data[base + 4] = a;
    }

    let mut axis_status = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
    // Ось 0 Araba: позиция 125.4 мм, скорость 45%, тормоз 12%.
    axis_status[0] = 125.4;
    axis_status[1] = 45.0;
    axis_status[2] = 12.0;
    // Ось 2 Büküm: 35.0°, 62%, 18%.
    axis_status[2 * AXIS_STATUS_COLS] = 35.0;
    axis_status[2 * AXIS_STATUS_COLS + 1] = 62.0;
    axis_status[2 * AXIS_STATUS_COLS + 2] = 18.0;
    // Ось 3 Kalıp S/S: 12.0 мм, 0%, 5%.
    axis_status[3 * AXIS_STATUS_COLS] = 12.0;
    axis_status[3 * AXIS_STATUS_COLS + 2] = 5.0;
    // Строка 9: статус «Otomatik Start» (2), счётчик 128, время цикла 34.2.
    axis_status[9 * AXIS_STATUS_COLS + 1] = 2.0;
    axis_status[9 * AXIS_STATUS_COLS + 4] = 128.0;
    axis_status[9 * AXIS_STATUS_COLS + 5] = 34.2;

    // Базы скоростей 100 → скорость в % равна значению AxisStatus(a,1).
    let mut par_settings = vec![0.0; PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS];
    for a in 0..4 {
        par_settings[a * PAR_SETTINGS_COLS] = 100.0;
    }
    par_settings[5 * PAR_SETTINGS_COLS + 10] = 45210.0; // общий счётчик

    let mut selections = [false; BOOL32_LEN];
    selections[0] = true;
    selections[1] = true;
    selections[2] = true;

    OtomatikModel::from_plc(
        Some(6),
        Some(true),
        Some(&bukum_data),
        Some(&axis_status),
        Some(&selections),
        Some(&par_settings),
    )
}

// ---------------------------------------------------------------------------
// Отрисовка
// ---------------------------------------------------------------------------

/// Действие экрана (навигация). Возврат на FormMain — аналог оригинального
/// MenuExit → FormMain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtomatikScreenAction {
    /// Кнопка «Menü»: вернуться на FormMain.
    BackToMain,
}

/// LayoutRect → egui::Rect.
fn egui_rect(rect: LayoutRect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(rect.x, rect.y),
        egui::vec2(rect.width, rect.height),
    )
}

/// Панель: заливка + рамка.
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

/// Текст с якорем.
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

/// Число для ячеек таблицы: целые — без дробной части, остальные — 1 знак.
fn fmt_num(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}")
    }
}

/// Отрисовка всего экрана Otomatik (каждый кадр): строка статуса, таблица
/// программы, заглушка 3D-превью, панель осей, кнопки. Возвращает
/// [`OtomatikScreenAction::BackToMain`] при клике «Menü».
///
/// `write_ui` (TASK15) — состояние write-path (подтверждение + полевой
/// журнал + откат). `None` — статический источник (демо/тесты/harness):
/// клики кнопок только логируются (поведение TASK12/13), записей нет.
pub fn draw_otomatik_screen(
    ui: &mut egui::Ui,
    source: &ScreenSource,
    mut write_ui: Option<&mut WriteUi>,
) -> Option<OtomatikScreenAction> {
    let mut model = source.model();

    // Результат фоновой записи (review P1): опрос каждый кадр. При ошибке —
    // журнал + откат; видимый баннер поднимает сам `WriteUi`.
    if let Some(wui) = write_ui.as_mut()
        && let Some(outcome) = wui.poll_write()
    {
        match outcome.result {
            Ok(rtt) => {
                if let Some(log) = &wui.log {
                    log.log(
                        FieldOp::Write,
                        &outcome.tag,
                        &outcome.describe,
                        "OK",
                        Some(rtt),
                    );
                    log.log(FieldOp::Read, &outcome.tag, "read-back", "OK", Some(rtt));
                }
                println!(
                    "[Otomatik] Записано {} — read-back OK ({:.1} ms)",
                    outcome.describe,
                    rtt.as_secs_f64() * 1000.0
                );
            }
            Err(err) => {
                // Откат UI-состояния + запись в полевой журнал.
                wui.rollback = outcome.rollback;
                if let Some(log) = &wui.log {
                    log.log(
                        FieldOp::Write,
                        &outcome.tag,
                        &outcome.describe,
                        &format!("ERROR: {err}"),
                        None,
                    );
                    log.log(
                        FieldOp::Rollback,
                        &outcome.tag,
                        &outcome.describe,
                        "RESTORED",
                        None,
                    );
                }
                println!(
                    "[Otomatik] ОШИБКА записи {}: {err} — откат выполнен",
                    outcome.describe
                );
            }
        }
    }

    // Откат (TASK15): после неудачной записи UI-состояние восстанавливается
    // к снимку ДО записи (на один кадр; следующий кадр — истина из ПЛК
    // через поллер).
    if let Some(wui) = write_ui.as_mut()
        && let Some(snap) = wui.rollback.take()
    {
        restore_snapshot(&mut model, &snap);
    }
    let mut action = None;

    // Фон экрана: непрозрачные прямоугольники вокруг панели «Önizleme 3D» —
    // в её области просвечивает 3D-сцена (TASK14).
    for rect in background_rects() {
        ui.painter().rect_filled(egui_rect(rect), 0.0, BG);
    }

    // --- Строка статуса -----------------------------------------------------
    ui.painter()
        .rect_filled(egui_rect(STATUS_BAR), 0.0, BTN_DARK);
    draw_text(
        ui,
        12.0,
        9.0,
        egui::Align2::LEFT_TOP,
        16.0,
        TEXT_GOLD,
        "CANSA 217-CNC32R3-5x",
    );
    draw_text(
        ui,
        212.0,
        11.0,
        egui::Align2::LEFT_TOP,
        12.0,
        TEXT_DIM,
        "Model: CNC32R3-5x",
    );
    ui.painter().add(egui::epaint::CircleShape::filled(
        egui::pos2(330.0, 18.0),
        5.0,
        status_indicator_color(model.status_code),
    ));
    draw_text(
        ui,
        342.0,
        11.0,
        egui::Align2::LEFT_TOP,
        13.0,
        TEXT,
        &format!("Status: {}", status_text(model.status_code)),
    );
    draw_text(
        ui,
        470.0,
        11.0,
        egui::Align2::LEFT_TOP,
        13.0,
        TEXT_DIM,
        &format!("Sayaç: {:.0}", model.counter),
    );
    draw_text(
        ui,
        585.0,
        11.0,
        egui::Align2::LEFT_TOP,
        13.0,
        TEXT_DIM,
        &format!("Toplam: {:.0}", model.total_counter),
    );
    draw_text(
        ui,
        700.0,
        11.0,
        egui::Align2::LEFT_TOP,
        13.0,
        TEXT_DIM,
        &format!("Çevrim: {:.1} s", model.cycle_time),
    );

    // Индикатор связи (TASK13): только для live-источника — цветная точка +
    // короткий статус (Connected/Connecting/Disconnected/Error + RTT).
    if let Some(status) = source.plc_status() {
        let (color, label) = link_indicator(&status, source.plc_rtt());
        ui.painter().add(egui::epaint::CircleShape::filled(
            egui::pos2(LINK_DOT_X, LINK_DOT_Y),
            LINK_DOT_RADIUS,
            color,
        ));
        draw_text(
            ui,
            LINK_TEXT_X,
            11.0,
            egui::Align2::LEFT_TOP,
            11.0,
            color,
            &label,
        );
    }

    // Review P1: видимое уведомление состояния записи — «Запись…» пока
    // фоновый поток выполняет запись в ПЛК и красный баннер при ошибке
    // (раньше ошибка была видна только в консоли и полевом журнале).
    if let Some(wui) = write_ui.as_ref() {
        let banner_rect = egui::Rect::from_min_size(
            egui::pos2(0.0, WRITE_BANNER_Y),
            egui::vec2(SCREEN_WIDTH, WRITE_BANNER_H),
        );
        if let Some(text) = wui.error_banner_text() {
            ui.painter().rect_filled(banner_rect, 0.0, WRITE_ERROR_BG);
            draw_text(
                ui,
                SCREEN_WIDTH / 2.0,
                WRITE_BANNER_Y + 3.5,
                egui::Align2::CENTER_TOP,
                12.0,
                egui::Color32::WHITE,
                text,
            );
        } else if wui.inflight() {
            ui.painter().rect_filled(banner_rect, 0.0, WRITE_BUSY_BG);
            draw_text(
                ui,
                SCREEN_WIDTH / 2.0,
                WRITE_BANNER_Y + 3.5,
                egui::Align2::CENTER_TOP,
                12.0,
                TEXT_GOLD,
                "Запись в ПЛК…",
            );
        }
    }

    // Кнопка возврата на FormMain (аналог MenuExit).
    let menu_clicked = ui
        .put(
            egui_rect(MENU_BUTTON),
            egui::Button::new(
                egui::RichText::new(MENU_BUTTON_LABEL)
                    .size(12.0)
                    .color(TEXT),
            )
            .min_size(egui_rect(MENU_BUTTON).size())
            .fill(BTN_GRAY)
            .stroke(egui::Stroke::new(1.0, PANEL_BORDER)),
        )
        .clicked();
    if menu_clicked {
        action = Some(OtomatikScreenAction::BackToMain);
    }

    // --- Левая панель: таблица программы ------------------------------------
    draw_panel(ui, PROGRAM_PANEL);
    draw_text(
        ui,
        PROGRAM_PANEL.x + 10.0,
        PROGRAM_PANEL.y + 8.0,
        egui::Align2::LEFT_TOP,
        15.0,
        TITLE_GREEN,
        PROGRAM_TITLE,
    );
    let inner_x = PROGRAM_PANEL.x + 10.0;
    for (name, dx) in PROGRAM_COLUMNS {
        draw_text(
            ui,
            inner_x + dx,
            PROGRAM_PANEL.y + 34.0,
            egui::Align2::LEFT_TOP,
            12.0,
            TEXT_DIM,
            name,
        );
    }
    let rows = program_row_specs(&model);
    let visible = rows.len().min(PROGRAM_MAX_VISIBLE_ROWS);
    for spec in rows.iter().take(visible) {
        let rect = egui_rect(spec.rect);
        if spec.active {
            // Активная строка — лайм-фон (эталон v2).
            ui.painter().rect_filled(rect, 2.0, LIME);
        }
        let text_color = if spec.active {
            egui::Color32::BLACK
        } else {
            TEXT
        };
        draw_text(
            ui,
            spec.rect.x,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            text_color,
            &spec.idx.to_string(),
        );
        draw_text(
            ui,
            spec.rect.x + PROGRAM_COLUMNS[1].1,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            if spec.active {
                text_color
            } else {
                op_color(spec.op)
            },
            op_label(spec.op),
        );
        draw_text(
            ui,
            spec.rect.x + PROGRAM_COLUMNS[2].1,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            text_color,
            &fmt_num(spec.mould_no),
        );
        draw_text(
            ui,
            spec.rect.x + PROGRAM_COLUMNS[3].1,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            text_color,
            &fmt_num(spec.l),
        );
        draw_text(
            ui,
            spec.rect.x + PROGRAM_COLUMNS[4].1,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            text_color,
            &fmt_num(spec.r),
        );
        draw_text(
            ui,
            spec.rect.x + PROGRAM_COLUMNS[5].1,
            spec.rect.y + 4.0,
            egui::Align2::LEFT_TOP,
            12.0,
            text_color,
            &fmt_num(spec.a),
        );
    }
    if rows.len() > visible {
        draw_text(
            ui,
            inner_x,
            PROGRAM_PANEL.y + 56.0 + visible as f32 * PROGRAM_ROW_HEIGHT,
            egui::Align2::LEFT_TOP,
            11.0,
            TEXT_DIM,
            &format!("{}{} строк", PROGRAM_OVERFLOW_PREFIX, rows.len() - visible),
        );
    }
    draw_text(
        ui,
        inner_x,
        PROGRAM_PANEL.bottom() - 20.0,
        egui::Align2::LEFT_TOP,
        11.0,
        TEXT_DIM,
        PROGRAM_FOOTER,
    );

    // --- Центр: 3D-превью «Önizleme 3D» (TASK14) -----------------------------
    // Панель без заливки: рамка по периметру, внутри — 3D-сцена (Camera3d
    // за egui-пассом; фон за панелью вырезан в `background_rects`).
    ui.painter().rect_stroke(
        egui_rect(PREVIEW_PANEL),
        6.0,
        egui::Stroke::new(1.0, PANEL_BORDER),
        egui::epaint::StrokeKind::Middle,
    );
    draw_text(
        ui,
        PREVIEW_PANEL.x + 10.0,
        PREVIEW_PANEL.y + 8.0,
        egui::Align2::LEFT_TOP,
        15.0,
        TITLE_GREEN,
        PREVIEW_TITLE,
    );
    let frame = LayoutRect::new(
        PREVIEW_PANEL.x + 10.0,
        PREVIEW_PANEL.y + 34.0,
        PREVIEW_PANEL.width - 20.0,
        PREVIEW_PANEL.height - 58.0,
    );
    let frame_rect = egui_rect(frame);
    ui.painter().rect_stroke(
        frame_rect,
        4.0,
        egui::Stroke::new(1.5, PANEL_BORDER),
        egui::epaint::StrokeKind::Middle,
    );
    // Бейдж «3D» в правом нижнем углу рамки.
    let badge = egui::Rect::from_min_size(
        egui::pos2(frame.right() - 36.0, frame.bottom() - 28.0),
        egui::vec2(28.0, 20.0),
    );
    ui.painter().rect_filled(badge, 2.0, BTN_DARK);
    draw_text(
        ui,
        badge.center().x,
        badge.center().y,
        egui::Align2::CENTER_CENTER,
        12.0,
        TEXT_GOLD,
        "3D",
    );

    // --- Правая панель: 4 оси -------------------------------------------------
    draw_panel(ui, AXES_PANEL);
    draw_text(
        ui,
        AXES_PANEL.x + 10.0,
        AXES_PANEL.y + 8.0,
        egui::Align2::LEFT_TOP,
        15.0,
        TITLE_GREEN,
        AXES_TITLE,
    );
    for (i, axis) in model.axes.iter().enumerate() {
        let y = AXES_PANEL.y + 36.0 + i as f32 * 118.0;
        let left = AXES_PANEL.x + 12.0;
        let right = AXES_PANEL.right() - 12.0;
        draw_text(ui, left, y, egui::Align2::LEFT_TOP, 16.0, TEXT, axis.name);
        // Позиция: оси 1..=2 в градусах, остальные в мм (инвентарь §A.3).
        let unit = if i == 1 || i == 2 { "°" } else { "mm" };
        draw_text(
            ui,
            right,
            y,
            egui::Align2::RIGHT_TOP,
            14.0,
            TEXT,
            &format!("{:.1} {}", axis.position, unit),
        );
        // Полоска скорости (%).
        let bar = egui::Rect::from_min_size(egui::pos2(left, y + 30.0), egui::vec2(150.0, 10.0));
        ui.painter().rect_filled(bar, 2.0, BAR_BG);
        let percent = (axis.speed_percent.clamp(0.0, 100.0)) as f32;
        let filled = egui::Rect::from_min_size(
            bar.min,
            egui::vec2(bar.width() * percent / 100.0, bar.height()),
        );
        ui.painter().rect_filled(filled, 2.0, BAR_FILL);
        draw_text(
            ui,
            left + 160.0,
            y + 27.0,
            egui::Align2::LEFT_TOP,
            12.0,
            TEXT_DIM,
            &format!("{percent:.0} %"),
        );
        draw_text(
            ui,
            right,
            y + 27.0,
            egui::Align2::RIGHT_TOP,
            12.0,
            TEXT_DIM,
            &format!("Tork {:.0} %", axis.brake),
        );
    }
    draw_text(
        ui,
        AXES_PANEL.x + 10.0,
        AXES_PANEL.bottom() - 20.0,
        egui::Align2::LEFT_TOP,
        11.0,
        TEXT_DIM,
        "Оси 4-9 скрыты (как в оригинале).",
    );

    // --- Нижняя панель кнопок ------------------------------------------------
    for spec in bottom_button_specs() {
        let active = bottom_button_active(spec.kind, &model.buttons);
        let rect = egui_rect(spec.rect);
        let (fill, stroke_color, text_color) = match spec.kind {
            BottomButtonKind::Reset => (BTN_DARK, DANGER_RED, DANGER_RED),
            BottomButtonKind::Otomatik | BottomButtonKind::Adim if active => {
                (LIME, LIME, egui::Color32::BLACK)
            }
            BottomButtonKind::Otomatik | BottomButtonKind::Adim => (BTN_GRAY, PANEL_BORDER, TEXT),
            _ if active => (BTN_GREEN, BTN_GREEN, TEXT),
            _ => (BTN_DARK, PANEL_BORDER, TEXT_DIM),
        };
        let clicked = ui
            .put(
                rect,
                egui::Button::new(egui::RichText::new(spec.label).size(20.0).color(text_color))
                    .min_size(rect.size())
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.5, stroke_color)),
            )
            .clicked();
        if clicked {
            // TASK15: клик кнопки — через write-path (предохранители +
            // подтверждение + запись + read-back). `None` (статический
            // источник) — только лог, как в TASK13.
            let write = button_write_for(spec.kind, &model.buttons);
            let connected = source
                .plc_status()
                .is_some_and(|status| write_allowed(&status));
            match write_ui.as_deref_mut() {
                None => println!(
                    "[Otomatik] Нажата кнопка «{}» ({}), active={} — write-path нет (статический источник)",
                    spec.label, spec.tag, active
                ),
                Some(wui) => {
                    // Гейт TASK16: запись только при Connected И включённом
                    // write-path (`--field-write`); дефолт — read-only.
                    match write_gate(wui.write_enabled, connected) {
                        None => {
                            // Запрос подтверждения (модал рисуется ниже).
                            wui.confirmation.request(write);
                            if let Some(log) = &wui.log {
                                log.log(
                                    FieldOp::Info,
                                    write.tag(),
                                    &write.describe(),
                                    "REQUESTED",
                                    None,
                                );
                            }
                            println!(
                                "[Otomatik] Кнопка «{}»: запрошено подтверждение записи {}",
                                spec.label,
                                write.describe()
                            );
                        }
                        Some(reason) => {
                            // Отказ: причины — нет связи (TASK15) или
                            // read-only-дефолт без --field-write (TASK16).
                            let (result, message) = match reason {
                                "NOT_CONNECTED" => (
                                    "NOT_CONNECTED",
                                    format!(
                                        "[Otomatik] Кнопка «{}»: запись ОТКЛОНЕНА — ПЛК не подключён",
                                        spec.label
                                    ),
                                ),
                                _ => (
                                    "WRITE_DISABLED",
                                    format!(
                                        "[Otomatik] Кнопка «{}»: запись ОТКЛОНЕНА — read-only (--field-write не задан)",
                                        spec.label
                                    ),
                                ),
                            };
                            if let Some(log) = &wui.log {
                                log.log(
                                    FieldOp::Reject,
                                    write.tag(),
                                    &write.describe(),
                                    result,
                                    None,
                                );
                            }
                            println!("{message}");
                        }
                    }
                }
            }
        }
        draw_text(
            ui,
            spec.rect.center().0,
            BOTTOM_BUTTON_CAPTION_Y,
            egui::Align2::CENTER_TOP,
            11.0,
            TEXT_DIM,
            &bottom_button_caption(spec.kind, &model.buttons),
        );
    }
    draw_text(
        ui,
        BUTTON_NOTE_RIGHT,
        BOTTOM_BUTTON_Y + 20.0,
        egui::Align2::RIGHT_TOP,
        11.0,
        TEXT_DIM,
        BUTTON_NOTE_TEXT,
    );

    // --- Модальное подтверждение записи (TASK15, аналог VB FormOnay) -------
    let mut confirmed: Option<crate::write_path::ButtonWrite> = None;
    if let Some(wui) = write_ui.as_mut()
        && let Some(write) = wui.confirmation.pending()
    {
        egui::Modal::new(egui::Id::new("write_confirm")).show(ui.ctx(), |ui| {
            ui.add_space(10.0);
            ui.strong("Подтверждение записи в ПЛК");
            ui.add_space(6.0);
            ui.label(format!("Цель: {}", write.describe()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Записать").clicked() {
                    confirmed = wui.confirmation.confirm();
                }
                if ui.button("Отмена").clicked() {
                    wui.confirmation.cancel();
                    if let Some(log) = &wui.log {
                        log.log(
                            FieldOp::Cancel,
                            write.tag(),
                            &write.describe(),
                            "USER_CANCEL",
                            None,
                        );
                    }
                    println!(
                        "[Otomatik] Подтверждение записи отменено: {}",
                        write.describe()
                    );
                }
            });
            ui.add_space(4.0);
        });
    }

    // --- Исполнение подтверждённой записи (TASK15; review P1 — фоновый
    // поток: UI не блокируется на TCP-таймаутах записи в ПЛК) --------------
    if let Some(write) = confirmed
        && let Some(wui) = write_ui.as_mut()
    {
        if wui.inflight() {
            // Предыдущая запись ещё выполняется — отказ (предохранитель).
            if let Some(log) = &wui.log {
                log.log(
                    FieldOp::Reject,
                    write.tag(),
                    &write.describe(),
                    "BUSY",
                    None,
                );
            }
            println!(
                "[Otomatik] Запись «{}» отклонена: предыдущая запись ещё выполняется",
                write.describe()
            );
        } else {
            // Снимок кнопок ДО записи — для отката при ошибке.
            let snap = capture_snapshot(&model.buttons);
            wui.submit_write(write, Some(snap));
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все панели экрана (для проверок пересечений/вписывания).
    fn all_panels() -> Vec<(&'static str, LayoutRect)> {
        vec![
            ("status", STATUS_BAR),
            ("program", PROGRAM_PANEL),
            ("preview", PREVIEW_PANEL),
            ("axes", AXES_PANEL),
            ("buttons", BUTTON_BAR),
        ]
    }

    fn intersects(a: LayoutRect, b: LayoutRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn panels_do_not_overlap() {
        let panels = all_panels();
        for (i, (name_a, rect_a)) in panels.iter().enumerate() {
            for (name_b, rect_b) in &panels[i + 1..] {
                assert!(
                    !intersects(*rect_a, *rect_b),
                    "панели {name_a} и {name_b} пересекаются"
                );
            }
        }
    }

    #[test]
    fn panels_fit_client_area() {
        for (name, rect) in all_panels() {
            assert!(rect.x >= 0.0 && rect.y >= 0.0, "{name}: левый верхний угол");
            assert!(rect.right() <= SCREEN_WIDTH, "{name}: правая граница");
            assert!(rect.bottom() <= SCREEN_HEIGHT, "{name}: нижняя граница");
        }
    }

    #[test]
    fn panel_specs_titles() {
        let specs = panel_specs();
        assert_eq!(specs[0].title, "Program (BükümData)");
        assert_eq!(specs[1].title, "Önizleme 3D");
        assert_eq!(specs[2].title, "Otomatik Mod");
        assert_eq!(specs[0].rect, PROGRAM_PANEL);
        assert_eq!(specs[1].rect, PREVIEW_PANEL);
        assert_eq!(specs[2].rect, AXES_PANEL);
    }

    #[test]
    fn program_row_specs_follow_model() {
        // 5 строк: op-коды 1, 2, 4, 8, 16; активная — 2.
        let mut data = vec![0.0; 5 * BUKUM_COLS];
        for (n, op) in [1.0, 2.0, 4.0, 8.0, 16.0].into_iter().enumerate() {
            data[n * BUKUM_COLS] = op;
        }
        let model = OtomatikModel::from_plc(Some(2), None, Some(&data), None, None, None);
        let specs = program_row_specs(&model);
        assert_eq!(specs.len(), model.program_rows.len());
        assert_eq!(specs.len(), 5);
        let active: Vec<usize> = specs.iter().filter(|s| s.active).map(|s| s.idx).collect();
        assert_eq!(active, vec![2]);
        for (n, spec) in specs.iter().enumerate() {
            assert_eq!(spec.idx, n);
            assert_eq!(spec.rect.height, PROGRAM_ROW_HEIGHT);
            assert!(spec.rect.x >= PROGRAM_PANEL.x);
            assert!(spec.rect.right() <= PROGRAM_PANEL.right());
        }
    }

    #[test]
    fn bottom_button_specs_six_in_reference_order() {
        let specs = bottom_button_specs();
        assert_eq!(specs.len(), 6);
        let labels: Vec<&str> = specs.iter().map(|s| s.label).collect();
        assert_eq!(
            labels,
            vec!["Otomatik", "Adım", "NC", "Malafa", "Mengene", "Reset"]
        );
        for spec in &specs {
            assert!(spec.rect.x >= BUTTON_BAR.x);
            assert!(spec.rect.y >= BUTTON_BAR.y);
            assert!(spec.rect.right() <= BUTTON_BAR.right());
            assert!(spec.rect.bottom() <= BUTTON_BAR.bottom());
        }
    }

    #[test]
    fn bottom_button_states_match_model_buttons() {
        // Полная истинностная таблица (как buttons_truth_table в TASK10).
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
                        assert_eq!(
                            bottom_button_active(BottomButtonKind::Otomatik, &model.buttons),
                            !adim
                        );
                        assert_eq!(
                            bottom_button_active(BottomButtonKind::Adim, &model.buttons),
                            adim
                        );
                        assert_eq!(
                            bottom_button_active(BottomButtonKind::Nc, &model.buttons),
                            nc
                        );
                        assert_eq!(
                            bottom_button_active(BottomButtonKind::Malafa, &model.buttons),
                            malafa
                        );
                        assert_eq!(
                            bottom_button_active(BottomButtonKind::Mengene, &model.buttons),
                            mengene
                        );
                        // Reset read-back не имеет — всегда неактивна.
                        assert!(!bottom_button_active(
                            BottomButtonKind::Reset,
                            &model.buttons
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn bottom_button_captions() {
        let buttons = ButtonStates {
            otomatik: false,
            adim: true,
            nc: false,
            malafa: true,
            mengene: false,
        };
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Otomatik, &buttons),
            "Adim_Bukum=0"
        );
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Adim, &buttons),
            "Adim_Bukum=1"
        );
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Nc, &buttons),
            "Sel[0]=0"
        );
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Malafa, &buttons),
            "Sel[1]=1"
        );
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Mengene, &buttons),
            "Sel[2]=0"
        );
        assert_eq!(
            bottom_button_caption(BottomButtonKind::Reset, &buttons),
            "sayaç=0"
        );
    }

    #[test]
    fn op_colors_for_all_variants() {
        assert_eq!(op_color(ProgOp::Bukum), LIME);
        assert_eq!(op_color(ProgOp::Rolling), OP_ROLLING);
        assert_eq!(op_color(ProgOp::Delme), OP_DELME);
        assert_eq!(op_color(ProgOp::Ozel), OP_OZEL);
        assert_eq!(op_color(ProgOp::Son), OP_SON);
        // İşlemsiz и Hata — тоже определённые цвета (в эталоне не показаны).
        assert_eq!(op_color(ProgOp::NoOp), OP_NOOP);
        assert_eq!(op_color(ProgOp::Error), OP_ERROR);
        // Цвета операций различны (сравнение по каналам RGBA).
        let colors = [
            op_color(ProgOp::Bukum),
            op_color(ProgOp::Rolling),
            op_color(ProgOp::Delme),
            op_color(ProgOp::Ozel),
            op_color(ProgOp::Son),
            op_color(ProgOp::NoOp),
            op_color(ProgOp::Error),
        ];
        let mut unique: Vec<(u8, u8, u8, u8)> = colors
            .iter()
            .map(|c| (c.r(), c.g(), c.b(), c.a()))
            .collect();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 7);
        // Лайм операции Büküm совпадает с лайм-фоновым.
        assert_eq!(op_color(ProgOp::Bukum), LIME);
    }

    #[test]
    fn demo_model_matches_reference() {
        let model = demo_model();
        assert_eq!(model.program_rows.len(), 13);
        assert_eq!(model.active_row, 6);
        assert_eq!(model.program_rows[6].op, ProgOp::Bukum);
        assert_eq!(status_text(model.status_code), "Otomatik Start");
        assert_eq!(model.counter, 128.0);
        assert_eq!(model.total_counter, 45210.0);
        assert_eq!(model.cycle_time, 34.2);
        assert_eq!(model.axes[0].name, "Araba");
        assert_eq!(model.axes[0].position, 125.4);
        assert_eq!(model.axes[0].speed_percent, 45.0);
        assert_eq!(model.axes[2].speed_percent, 62.0);
        assert!(model.buttons.adim);
        assert!(!model.buttons.otomatik);
        assert!(model.buttons.nc && model.buttons.malafa && model.buttons.mengene);
    }

    #[test]
    fn screen_source_static_returns_model() {
        let model = demo_model();
        let source = ScreenSource::Static(Box::new(model.clone()));
        assert_eq!(source.model(), model);
        // Статический источник не имеет связи (TASK13 — индикатор только у Live).
        assert_eq!(source.plc_status(), None);
        assert_eq!(source.plc_rtt(), None);
    }

    // --- TASK13: сборка модели из снимка поллера ---

    #[test]
    fn model_from_snapshot_all_none_is_default() {
        // Пока поллер не прочитал ни одного блока — модель дефолтная,
        // UI не падает (ветки `None` из [`OtomatikModel::from_plc`]).
        let snap = PlcSnapshot::new();
        let model = model_from_snapshot(&snap);
        assert_eq!(model, OtomatikModel::default());
        assert!(model.program_rows.is_empty());
        assert_eq!(model.active_row, 0);
        assert!(model.buttons.otomatik);
        assert!(!model.buttons.adim);
        assert!(!model.buttons.nc && !model.buttons.malafa && !model.buttons.mengene);
    }

    #[test]
    fn model_from_snapshot_partial_blocks() {
        // Прочитан только axis_status: оси заполнены, программа пуста,
        // кнопки — дефолты (Adim_Bukum/Selections ещё не прочитаны).
        let mut snap = PlcSnapshot::new();
        let mut axis = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
        axis[0] = 12.5; // позиция Araba
        snap.axis_status = Some(axis);
        let model = model_from_snapshot(&snap);
        assert!(model.program_rows.is_empty());
        assert_eq!(model.axes[0].position, 12.5);
        // par_settings = None → база скорости 0 → 0% (защита от деления).
        assert_eq!(model.axes[0].speed_percent, 0.0);
        assert!(model.buttons.otomatik);
        assert_eq!(model.active_row, 0);
    }

    #[test]
    fn model_from_snapshot_full_blocks() {
        let mut snap = PlcSnapshot::new();
        snap.aktif_adim = Some(3);
        snap.adim_bukum = Some(true);
        let mut bukum = vec![0.0; 2 * BUKUM_COLS];
        bukum[0] = 1.0; // строка 0: Büküm
        bukum[BUKUM_COLS] = 16.0; // строка 1: Son
        snap.bukum_data = Some(bukum);
        let mut axis = vec![0.0; AXIS_STATUS_ROWS * AXIS_STATUS_COLS];
        axis[0] = 100.0; // позиция Araba (AxisStatus(0,0))
        axis[1] = 100.0; // скорость Araba (AxisStatus(0,1))
        axis[9 * AXIS_STATUS_COLS + 1] = 2.0; // статус «Otomatik Start»
        snap.axis_status = Some(axis);
        let mut selections = [false; BOOL32_LEN];
        selections[0] = true;
        selections[2] = true;
        snap.selections = Some(selections);
        let mut par = vec![0.0; PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS];
        par[0] = 200.0; // база скорости Araba
        par[5 * PAR_SETTINGS_COLS + 10] = 777.0; // общий счётчик
        snap.par_settings = Some(par);

        let model = model_from_snapshot(&snap);
        assert_eq!(model.program_rows.len(), 2);
        assert_eq!(model.program_rows[0].op, ProgOp::Bukum);
        assert_eq!(model.program_rows[1].op, ProgOp::Son);
        assert_eq!(model.active_row, 3);
        assert_eq!(model.axes[0].position, 100.0);
        assert_eq!(model.axes[0].speed_percent, 50.0); // 100 * 100 / 200
        assert_eq!(model.status_code, 2);
        assert_eq!(status_text(model.status_code), "Otomatik Start");
        assert_eq!(model.total_counter, 777.0);
        assert!(model.buttons.adim);
        assert!(!model.buttons.otomatik);
        assert!(model.buttons.nc && !model.buttons.malafa && model.buttons.mengene);
    }

    // --- TASK13: индикатор связи ---

    /// Тестовая идентификация NX102 (как отвечает ListIdentity мока).
    fn test_identity() -> cnc_plc::eip::IdentityInfo {
        cnc_plc::eip::IdentityInfo {
            vendor_id: 0x0019,
            device_type: 0x000C,
            product_code: 1000,
            revision_major: 2,
            revision_minor: 9,
            serial_number: 0x0012_3456,
            product_name: "NX102-1200".to_owned(),
        }
    }

    #[test]
    fn link_indicator_variants() {
        let connected = PlcStatus::Connected {
            identity: test_identity(),
            session: 1,
        };
        // Connected без RTT-статистики — только текст статуса.
        let (color, label) = link_indicator(&connected, None);
        assert_eq!(color, STATUS_GREEN);
        assert_eq!(label, "Connected");

        // Connected + RTT: средний из двух замеров (10 + 30) / 2 = 20 мс.
        let mut rtt = RttStats::default();
        rtt.observe(std::time::Duration::from_millis(10));
        rtt.observe(std::time::Duration::from_millis(30));
        let (color, label) = link_indicator(&connected, Some(rtt));
        assert_eq!(color, STATUS_GREEN);
        assert_eq!(label, "Connected, RTT 20.0ms");

        // Connecting — жёлтый; Disconnected — серый; Error — красный.
        let (color, label) = link_indicator(&PlcStatus::Connecting, None);
        assert_eq!(color, TEXT_GOLD);
        assert_eq!(label, "Connecting");
        let (color, label) = link_indicator(&PlcStatus::Disconnected, Some(rtt));
        assert_eq!(color, BTN_GRAY);
        assert_eq!(label, "Disconnected");
        let (color, label) = link_indicator(&PlcStatus::Error("boom".to_owned()), None);
        assert_eq!(color, DANGER_RED);
        assert_eq!(label, "Error: boom");
    }

    #[test]
    fn status_indicator_color_by_code() {
        // Review P2: цвет индикатора зависит от status_code, а не всегда
        // зелёный.
        // Штат — зелёный.
        assert_eq!(status_indicator_color(0), STATUS_GREEN); // Manuel
        assert_eq!(status_indicator_color(1), STATUS_GREEN); // Otomatik Stop
        assert_eq!(status_indicator_color(2), STATUS_GREEN); // Otomatik Start
        assert_eq!(status_indicator_color(10), STATUS_GREEN); // Zamanlı Otomatik
        // Процессы — золотой.
        assert_eq!(status_indicator_color(4), TEXT_GOLD); // Referans Yapıyor
        assert_eq!(status_indicator_color(5), TEXT_GOLD); // Yarım İşlem
        assert_eq!(status_indicator_color(11), TEXT_GOLD); // Referans Yap
        // Аварии — красный.
        assert_eq!(status_indicator_color(3), DANGER_RED); // Arıza
        assert_eq!(status_indicator_color(6), DANGER_RED); // Son Boy Kısa
        assert_eq!(status_indicator_color(7), DANGER_RED); // Boru Uzun
        assert_eq!(status_indicator_color(8), DANGER_RED); // Acil Stop
        assert_eq!(status_indicator_color(9), DANGER_RED); // Hava Yok
        // Неизвестный код — зелёный (штатное поведение по умолчанию).
        assert_eq!(status_indicator_color(99), STATUS_GREEN);
    }

    #[test]
    fn link_indicator_error_label_truncated() {
        let long = "x".repeat(100);
        let (_, label) = link_indicator(&PlcStatus::Error(long), None);
        assert_eq!(label.chars().count(), LINK_LABEL_MAX_CHARS);
        assert!(label.starts_with("Error: "));
        assert!(label.ends_with('…'));
        // Короткий лейбл не обрезается.
        let (_, label) = link_indicator(&PlcStatus::Error("boom".to_owned()), None);
        assert_eq!(label, "Error: boom");
    }

    #[test]
    fn draw_otomatik_screen_smoke_headless() {
        // Headless egui-контекст (без Bevy/окна): отрисовка всех панелей по
        // спецификациям не паникует.
        let ctx = egui::Context::default();
        crate::form_main::setup_fonts(&ctx);
        let source = ScreenSource::Static(Box::new(demo_model()));
        let mut action_seen = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(OtomatikScreenAction::BackToMain) = draw_otomatik_screen(ui, &source, None)
            {
                action_seen = true;
            }
        });
        // Headless: GPU-делты текстур (атлас шрифтов) не применялись —
        // сбрасываем, как делает бэкенд (bevy_egui drain'ит их).
        output.textures_delta.clear();
        assert!(!action_seen); // RawInput без клика — действий нет.
    }

    #[test]
    fn draw_otomatik_screen_smoke_empty_model() {
        // Пустая модель (дефолт): без строк и без паник.
        let ctx = egui::Context::default();
        crate::form_main::setup_fonts(&ctx);
        let source = ScreenSource::Static(Box::<OtomatikModel>::default());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = draw_otomatik_screen(ui, &source, None);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn draw_otomatik_screen_write_ui_modal_no_panic() {
        // TASK15: ожидающее подтверждение + Static-источник — модал рисуется,
        // паник нет (IO не выполняется: подтверждение не нажимается).
        let ctx = egui::Context::default();
        crate::form_main::setup_fonts(&ctx);
        let source = ScreenSource::Static(Box::new(demo_model()));
        let mut write_ui = WriteUi::new(cnc_plc::poller::PlcConfig::default(), None);
        write_ui
            .confirmation
            .request(crate::write_path::ButtonWrite::AdimBukum(true));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = draw_otomatik_screen(ui, &source, Some(&mut write_ui));
        });
        output.textures_delta.clear();
        // Подтверждение всё ещё ожидает (модал отрисован, кнопок не нажимали).
        assert_eq!(
            write_ui.confirmation.pending(),
            Some(crate::write_path::ButtonWrite::AdimBukum(true))
        );
    }
}
