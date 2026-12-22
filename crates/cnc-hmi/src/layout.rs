//! Разметка главного окна FormMain — порт абсолютных координат из VB-Designer
//! (`217 CNC32R3_5x_NX1_VB/FormMain.Designer.vb`, ClientSize 1024×729).
//!
//! Модуль содержит только чистые данные (без GUI и Bevy), поэтому разметку
//! можно проверять юнит-тестами без запуска egui/Bevy. Координаты — пиксели
//! клиентской области, начало — левый верхний угол.

/// Клиентская область FormMain (VB: `ClientSize = 1024×729`).
pub const WINDOW_WIDTH: f32 = 1024.0;
pub const WINDOW_HEIGHT: f32 = 729.0;

/// Заголовок окна приложения (киоск, FormBorderStyle.None в VB).
pub const WINDOW_TITLE: &str = "cnc-hmi";

/// Текст шильдика модели (VB Label1).
pub const MODEL_LABEL_TEXT: &str = "217-CNC32R3-5x";

/// Позиция левого верхнего угла шильдика модели (VB Label1.Location).
pub const MODEL_LABEL_POS: (f32, f32) = (411.0, 109.0);

/// Размер шильдика модели в VB (Label1.Size = 134×20).
pub const MODEL_LABEL_SIZE: (f32, f32) = (134.0, 20.0);

/// Кегль шильдика: Microsoft Sans Serif 12pt Regular ≈ 16px (96 DPI).
pub const MODEL_LABEL_FONT_SIZE: f32 = 16.0;

/// Кегль кнопок правой панели: Microsoft Sans Serif 15.75pt Bold Italic ≈ 21px.
pub const PANEL_BUTTON_FONT_SIZE: f32 = 21.0;

/// Кегль текстовых кнопок языков: Microsoft Sans Serif 9.75pt Regular ≈ 13px.
pub const LANG_BUTTON_FONT_SIZE: f32 = 13.0;

/// Относительный путь к фону внутри крейта (копия
/// `Resources/Cansa Main_1366x768.jpg` из VB-проекта, md5
/// `e272d338548ff27cd4fdaf17faf827d8`). Загружается относительно корня
/// assets = каталог крейта (`AssetPlugin::file_path` в main.rs).
pub const BACKGROUND_ASSET: &str = "assets/cansa_main_1366x768.jpg";

/// Относительный путь к флагу Турции внутри крейта (копия
/// `agents/TASK6/flag_tr_button19.bmp`, извлечён из FormMain.resx).
pub const FLAG_ASSET: &str = "assets/flag_tr_button19.bmp";

/// Каталог крейта (прошивается на этапе компиляции): база для проверок до
/// запуска и fallback-корень assets при запуске с места сборки.
pub fn crate_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// Корень assets (TASK16, полевая поставка): приоритет — каталог исполняемого
/// файла, если рядом с ним лежит подкаталог `assets/` (бандл `cnc-hmi-field`:
/// `cnc-hmi.exe` + `assets/` в одной папке — иначе `CARGO_MANIFEST_DIR`
/// указывал бы на Linux-путь машины сборки). Иначе — каталог крейта (запуск
/// с места сборки, отладка).
#[must_use]
pub fn asset_root() -> std::path::PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join(BACKGROUND_ASSET).is_file()
    {
        return dir.to_path_buf();
    }
    crate_dir()
}

/// Абсолютный путь к asset внутри корня assets (для проверок до запуска и тестов).
pub fn asset_file_path(relative: &str) -> std::path::PathBuf {
    asset_root().join(relative)
}

/// Каталог рецептов по умолчанию (фикс пустого листа Reçete).
///
/// Порядок кандидатов — первый **существующий** каталог:
/// 1. `assets/recipe` рядом с корнем assets (разработка — каталог крейта;
///    полевой бандл `cnc-hmi-field` — каталог исполняемого файла). Реальные
///    рецепты кладутся именно туда (`crates/cnc-hmi/assets/recipe/…`);
/// 2. `assets/recipes` — вариант имени на случай раскладки;
/// 3. `C:\Rolling\Recipe` — путь HMI-ПК станка (Windows-киоск).
///
/// Если не найден ни один — возвращается первый кандидат (путь разработки), а экран
/// Reçete покажет `dir_error` (битый/недоступный каталог не роняет UI).
#[must_use]
pub fn default_recipe_dir() -> std::path::PathBuf {
    let candidates = [
        asset_root().join("assets").join("recipe"),
        asset_root().join("assets").join("recipes"),
        std::path::PathBuf::from(r"C:\Rolling\Recipe"),
    ];
    candidates
        .iter()
        .find(|candidate| candidate.is_dir())
        .unwrap_or(&candidates[0])
        .clone()
}

/// Прямоугольник виджета в координатах клиентской области (пиксели).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LayoutRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Правая граница (x + width).
    pub const fn right(self) -> f32 {
        self.x + self.width
    }

    /// Нижняя граница (y + height).
    pub const fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Центр прямоугольника: (x + width / 2, y + height / 2).
    pub const fn center(self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Кнопка разметки FormMain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonSpec {
    /// Имя контрола из VB (Button2, Button19, …) — уникальный id.
    pub id: &'static str,
    /// Текст на кнопке (TR — язык экрана по умолчанию).
    /// Пустая строка — картинка (только Button19: флаг Турции).
    pub label: &'static str,
    /// Значение VB Tag (используется мультиязыковой подменой и будущими действиями).
    pub tag: &'static str,
    /// Кнопка-картинка (рискуется изображением, а не текстом).
    pub is_image: bool,
    /// Прямоугольник на клиентской области.
    pub rect: LayoutRect,
}

// ---------------------------------------------------------------------------
// Правая панель (VB FlowLayoutPanel1 в (639, 13); кнопки — абсолютные
// координаты x=642, y=16+70·n, размер 314×64).
// ---------------------------------------------------------------------------

/// X правой панели кнопок.
pub const PANEL_BUTTON_X: f32 = 642.0;

/// Y первой кнопки правой панели.
pub const PANEL_BUTTON_Y_START: f32 = 16.0;

/// Вертикальный шаг кнопок правой панели.
pub const PANEL_BUTTON_STEP_Y: f32 = 70.0;

/// Ширина кнопок правой панели.
pub const PANEL_BUTTON_WIDTH: f32 = 314.0;

/// Высота кнопок правой панели.
pub const PANEL_BUTTON_HEIGHT: f32 = 64.0;

/// Кнопки правой панели: (id, текст TR, Tag) — порядок сверху вниз,
/// как в FormMain.Designer.vb (Button2…Button10, затем Button1 «Çıkış»).
const PANEL_BUTTONS: [(&str, &str, &str); 10] = [
    ("Button2", "Otomatik Çalışma", "Otomatik"),
    ("Button3", "Manuel Çalışma", "Manuel"),
    ("Button4", "Büküm Ayarları", "Büküm Ayarları"),
    ("Button5", "Reçete Sayfası", "Reçete"),
    ("Button6", "Ayarlar Sayfası", "Ayarlar"),
    ("Button7", "Alarmlar", "Alarmlar"),
    ("Button8", "İzleme Sayfası", "İzleme"),
    ("Button9", "Şifre İşlemleri", "Şifre"),
    ("Button10", "Parametreler", "Parametreler"),
    ("Button1", "Çıkış", EXIT_BUTTON_TAG),
];

/// 10 кнопок правой панели (вертикальная стопка 314×64).
pub fn panel_buttons() -> [ButtonSpec; 10] {
    std::array::from_fn(|n| {
        let (id, label, tag) = PANEL_BUTTONS[n];
        ButtonSpec {
            id,
            label,
            tag,
            is_image: false,
            rect: LayoutRect::new(
                PANEL_BUTTON_X,
                PANEL_BUTTON_Y_START + PANEL_BUTTON_STEP_Y * n as f32,
                PANEL_BUTTON_WIDTH,
                PANEL_BUTTON_HEIGHT,
            ),
        }
    })
}

// ---------------------------------------------------------------------------
// Кнопки языков (верх экрана). Button11 («български», (357, 666)) в VB имеет
// Visible=False — не переносится (не рисуется).
// ---------------------------------------------------------------------------

/// Флаг Турции Button19 (VB: BackgroundImage, ImageLayout.Stretch).
pub const LANG_FLAG_BUTTON: ButtonSpec = ButtonSpec {
    id: "Button19",
    label: "",
    tag: "1",
    is_image: true,
    rect: LayoutRect::new(373.0, 57.0, 71.0, 49.0),
};

/// Кнопка «English» (Button18).
pub const LANG_ENGLISH_BUTTON: ButtonSpec = ButtonSpec {
    id: "Button18",
    label: "English",
    tag: "2",
    is_image: false,
    rect: LayoutRect::new(450.0, 57.0, 71.0, 49.0),
};

/// Кнопка «Pусский» (Button17; в VB первая буква — латинская P).
pub const LANG_RUSSIAN_BUTTON: ButtonSpec = ButtonSpec {
    id: "Button17",
    label: "Pусский",
    tag: "3",
    is_image: false,
    rect: LayoutRect::new(527.0, 57.0, 71.0, 49.0),
};

/// Три видимые кнопки языков: флаг (TR), «English», «Pусский».
/// Скрытая в VB кнопка «български» (Button11) сюда не входит.
pub fn language_buttons() -> [ButtonSpec; 3] {
    [LANG_FLAG_BUTTON, LANG_ENGLISH_BUTTON, LANG_RUSSIAN_BUTTON]
}

// ---------------------------------------------------------------------------
// Действия кнопок (TASK7): чистое отображение Tag → действие.
// ---------------------------------------------------------------------------

/// Tag кнопки «Çıkış» (Button1) — штатное завершение приложения.
pub const EXIT_BUTTON_TAG: &str = "Çıkış";

/// Tag кнопки «Otomatik Çalışma» (Button2) — переход на экран Otomatik
/// (TASK12).
pub const OTOMATIK_BUTTON_TAG: &str = "Otomatik";

/// Tag кнопки «Reçete Sayfası» (Button5) — переход на экран Reçete
/// (TASK17: список рецептов, 3D-превью, загрузка «Makineye Yükle»).
pub const RECETE_BUTTON_TAG: &str = "Reçete";

/// Действие кнопки FormMain. Два действия: штатное завершение приложения
/// (`AppExit::Success`), переход на экран Otomatik (TASK12) и переход на
/// экран Reçete (TASK17); действия остальных кнопок появятся в будущих
/// тасках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainButtonAction {
    /// Закрыть окно и завершить приложение.
    Exit,
    /// Открыть экран «Otomatik Çalışma» (TASK12).
    OpenOtomatik,
    /// Открыть экран «Reçete Sayfası» (TASK17).
    OpenRecete,
}

/// Отображение Tag кнопки (VB Tag) в действие.
/// Tag «Çıkış» → [`MainButtonAction::Exit`], тег «Otomatik» →
/// [`MainButtonAction::OpenOtomatik`], тег «Reçete» →
/// [`MainButtonAction::OpenRecete`], все остальные теги (7 кнопок панели
/// и языковые «1»/«2»/«3») → `None` — кнопка инертна (клик только
/// логируется).
pub fn button_action(tag: &str) -> Option<MainButtonAction> {
    if tag == EXIT_BUTTON_TAG {
        Some(MainButtonAction::Exit)
    } else if tag == OTOMATIK_BUTTON_TAG {
        Some(MainButtonAction::OpenOtomatik)
    } else if tag == RECETE_BUTTON_TAG {
        Some(MainButtonAction::OpenRecete)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все кнопки разметки (панель + языки).
    fn all_buttons() -> Vec<ButtonSpec> {
        let mut all: Vec<ButtonSpec> = panel_buttons().to_vec();
        all.extend(language_buttons());
        all
    }

    #[test]
    fn panel_has_ten_buttons_in_vb_order() {
        let buttons = panel_buttons();
        assert_eq!(buttons.len(), 10);
        let ids: Vec<&str> = buttons.iter().map(|b| b.id).collect();
        assert_eq!(
            ids,
            vec![
                "Button2", "Button3", "Button4", "Button5", "Button6", "Button7", "Button8",
                "Button9", "Button10", "Button1",
            ]
        );
    }

    #[test]
    fn panel_button_labels_are_default_turkish() {
        let buttons = panel_buttons();
        let labels: Vec<&str> = buttons.iter().map(|b| b.label).collect();
        assert_eq!(
            labels,
            vec![
                "Otomatik Çalışma",
                "Manuel Çalışma",
                "Büküm Ayarları",
                "Reçete Sayfası",
                "Ayarlar Sayfası",
                "Alarmlar",
                "İzleme Sayfası",
                "Şifre İşlemleri",
                "Parametreler",
                "Çıkış",
            ]
        );
    }

    #[test]
    fn panel_button_rects_match_designer() {
        // Designer: кнопки 314×64, x=642, y=16+70·n (FlowLayoutPanel1 в (639,13)
        // + отступ (3,3) + шаг 70).
        for (n, button) in panel_buttons().into_iter().enumerate() {
            assert_eq!(button.rect.x, PANEL_BUTTON_X, "{}: x", button.id);
            assert_eq!(
                button.rect.y,
                PANEL_BUTTON_Y_START + PANEL_BUTTON_STEP_Y * n as f32,
                "{}: y",
                button.id
            );
            assert_eq!(button.rect.width, 314.0, "{}: width", button.id);
            assert_eq!(button.rect.height, 64.0, "{}: height", button.id);
        }
    }

    #[test]
    fn panel_button_tags_match_designer() {
        let tags: Vec<&str> = panel_buttons().iter().map(|b| b.tag).collect();
        assert_eq!(
            tags,
            vec![
                "Otomatik",
                "Manuel",
                "Büküm Ayarları",
                "Reçete",
                "Ayarlar",
                "Alarmlar",
                "İzleme",
                "Şifre",
                "Parametreler",
                "Çıkış",
            ]
        );
    }

    #[test]
    fn language_buttons_positions_and_sizes() {
        // Designer: Button19 (373,57,71×49) — флаг; Button18 (450,57,71×49);
        // Button17 (527,57,71×49).
        let flag = LANG_FLAG_BUTTON;
        assert_eq!(flag.id, "Button19");
        assert!(flag.is_image);
        assert_eq!(flag.rect, LayoutRect::new(373.0, 57.0, 71.0, 49.0));

        let english = LANG_ENGLISH_BUTTON;
        assert_eq!(english.id, "Button18");
        assert!(!english.is_image);
        assert_eq!(english.label, "English");
        assert_eq!(english.rect, LayoutRect::new(450.0, 57.0, 71.0, 49.0));

        let russian = LANG_RUSSIAN_BUTTON;
        assert_eq!(russian.id, "Button17");
        assert_eq!(russian.label, "Pусский");
        assert_eq!(russian.rect, LayoutRect::new(527.0, 57.0, 71.0, 49.0));
    }

    #[test]
    fn bulgarian_button_not_present() {
        // В VB Button11 («български», (357,666)) Visible=False — не рисуем.
        let hidden = all_buttons()
            .iter()
            .any(|b| b.id == "Button11" || b.label == "български");
        assert!(!hidden);
    }

    #[test]
    fn button_ids_unique() {
        let mut ids: Vec<&str> = all_buttons().iter().map(|b| b.id).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), total);
    }

    #[test]
    fn all_buttons_inside_client_area() {
        for button in all_buttons() {
            assert!(button.rect.x >= 0.0, "{}: x >= 0", button.id);
            assert!(button.rect.y >= 0.0, "{}: y >= 0", button.id);
            assert!(
                button.rect.right() <= WINDOW_WIDTH,
                "{}: правая граница {}",
                button.id,
                button.rect.right()
            );
            assert!(
                button.rect.bottom() <= WINDOW_HEIGHT,
                "{}: нижняя граница {}",
                button.id,
                button.rect.bottom()
            );
        }
    }

    #[test]
    fn model_label_constants() {
        assert_eq!(MODEL_LABEL_TEXT, "217-CNC32R3-5x");
        assert_eq!(MODEL_LABEL_POS, (411.0, 109.0));
        // Шильдик должен попадать в клиентскую область (review P2: по высоте
        // сверялся SIZE.0 вместо SIZE.1).
        assert!(MODEL_LABEL_POS.0 + MODEL_LABEL_SIZE.0 <= WINDOW_WIDTH);
        assert!(MODEL_LABEL_POS.1 + MODEL_LABEL_SIZE.1 <= WINDOW_HEIGHT);
    }

    #[test]
    fn asset_root_falls_back_to_crate_dir_without_bundled_assets() {
        // Тестовый исполняемый файл лежит в target/<profile>/deps — каталога
        // assets рядом с ним нет, значит asset_root() = каталог крейта.
        assert_eq!(asset_root(), crate_dir());
        for relative in [BACKGROUND_ASSET, FLAG_ASSET] {
            assert!(
                asset_root().join(relative).is_file(),
                "нет asset в корне: {}",
                asset_root().join(relative).display()
            );
        }
    }

    #[test]
    fn asset_paths_point_to_existing_files() {
        // Пути assets относительные (Bevy 0.20 запрещает абсолютные по
        // умолчанию), абсолютные проверяются через CARGO_MANIFEST_DIR.
        assert!(!BACKGROUND_ASSET.starts_with('/'));
        assert!(!FLAG_ASSET.starts_with('/'));
        assert!(
            std::path::Path::new(&asset_file_path(BACKGROUND_ASSET)).is_file(),
            "нет фона: {}",
            asset_file_path(BACKGROUND_ASSET).display()
        );
        assert!(
            std::path::Path::new(&asset_file_path(FLAG_ASSET)).is_file(),
            "нет флага: {}",
            asset_file_path(FLAG_ASSET).display()
        );
    }

    // --- Действия кнопок (TASK7) -------------------------------------------

    #[test]
    fn button_action_exit_only_for_cikis_tag() {
        // Tag «Çıkış» — единственное действие: Exit.
        assert_eq!(button_action(EXIT_BUTTON_TAG), Some(MainButtonAction::Exit));
        assert_eq!(button_action("Çıkış"), Some(MainButtonAction::Exit));
    }

    #[test]
    fn button_action_none_for_other_panel_tags() {
        // Остальные 7 тегов панели — инертные кнопки (действие появится позже).
        for tag in [
            "Manuel",
            "Büküm Ayarları",
            "Ayarlar",
            "Alarmlar",
            "İzleme",
            "Şifre",
            "Parametreler",
        ] {
            assert_eq!(button_action(tag), None, "тег панели: {}", tag);
        }
    }

    #[test]
    fn button_action_recete_opens_screen() {
        // Tag «Reçete» (Button5, TASK17) — переход на экран Reçete.
        assert_eq!(
            button_action(RECETE_BUTTON_TAG),
            Some(MainButtonAction::OpenRecete)
        );
        // Тег не совпадает с тегами выхода/Otomatik.
        assert_ne!(RECETE_BUTTON_TAG, EXIT_BUTTON_TAG);
        assert_ne!(RECETE_BUTTON_TAG, OTOMATIK_BUTTON_TAG);
    }

    #[test]
    fn button_action_otomatik_opens_screen() {
        // Tag «Otomatik» (Button2, TASK12) — переход на экран Otomatik.
        assert_eq!(
            button_action(OTOMATIK_BUTTON_TAG),
            Some(MainButtonAction::OpenOtomatik)
        );
        // Теги не совпадают с тегом выхода.
        assert_ne!(OTOMATIK_BUTTON_TAG, EXIT_BUTTON_TAG);
    }

    #[test]
    fn button_action_none_for_language_tags() {
        // Языковые кнопки («1» — флаг TR, «2» — English, «3» — Pусский)
        // инертны: смена языка — будущий таск (решение пользователя).
        for tag in ["1", "2", "3"] {
            assert_eq!(button_action(tag), None, "языковой тег: {}", tag);
        }
    }

    #[test]
    fn button_action_covers_all_thirteen_tags() {
        // Все 13 тегов кнопок (10 панели + 3 языковых): Exit только у «Çıkış».
        let tags: Vec<&str> = panel_buttons()
            .iter()
            .map(|b| b.tag)
            .chain(language_buttons().iter().map(|b| b.tag))
            .collect();
        assert_eq!(tags.len(), 13);
        let exits: Vec<&str> = tags
            .iter()
            .filter(|tag| button_action(tag) == Some(MainButtonAction::Exit))
            .copied()
            .collect();
        assert_eq!(exits, vec!["Çıkış"]);
    }

    #[test]
    fn default_recipe_dir_points_at_assets_recipe() {
        // Фикс пустого листа Reçete: по умолчанию рецепты читаются из
        // `assets/recipe` (рядом с крейтом в dev / рядом с exe в бандле), а не
        // из виндового `C:\Rolling\Recipe` (на Linux его нет → пустой список).
        // Виндовый фолбэк на Linux никогда не существует, поэтому резолв в
        // dev-окружении детерминированно даёт путь крейта.
        let dir = default_recipe_dir();
        let expected = asset_root().join("assets").join("recipe");
        assert_eq!(dir, expected);
        assert!(
            dir.is_dir(),
            "assets/recipe должен существовать (рецепты пользователя): {}",
            dir.display()
        );
    }
}
