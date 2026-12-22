# TASK12 — egui-скелет экрана «Otomatik Çalışma» (cnc-hmi) по эталону

## Контекст и решения

Эталон UI: `omron3h/docs/ui/otomatik_screen_reference.png` (v2). Структура
экрана (из разбора FormOtomatik + решение пользователя 2026-12-22):

- верхняя панель статуса: Model, Status (`AxisStatus(9,1)` + индикатор),
  Sayaç, Toplam Sayaç, Çevrim Zamanı;
- левая панель: **таблица программы** (`BukumData`): `# | Op | K | L | R | A`,
  операции цветные (Büküm лайм, Rolling синий, Delme оранжевый, Özel фиолетовый,
  Son серый), **активная строка залита лаймом** (номер = `AktifAdim`);
  вместо счётчика «N / M» (решение пользователя: таблица со строками);
- центр: панель «Önizleme 3D» — пока **заглушка** (рамка + подпись; 3D в TASK14);
- правая панель «Otomatik Mod»: 4 оси (Araba/Rotasyon/Büküm/Kalıp S/S):
  позиция, скорость % полоской, тормоз %;
- нижняя панель кнопок: Otomatik, Adım, NC, Malafa, Mengene, Reset — состояние
  **только из read-back** (`Adim_Bukum`, `Selections[0..2]`), подписи тегов.

Данные экрана — `OtomatikModel` из TASK10 (чистая логика, cnc-model).
Скелет получает модель из **статического** снимка (тест/демо); live-режим
(поллер + MockPlc) — TASK13.

## Правила

(как в TASK10; плюс: Bevy/egui-стек не менять — bevy 0.20.1 + bevy_egui
=0.43.1 + egui 0.36.2; фон/шрифты как в TASK6.)

## Задание

### Шаг 1. Модуль `otomatik_screen.rs` в cnc-hmi

- Чистая функция описания layout-спеков (стиль `layout.rs`): rects/цвета/подписи
  панелей, строки таблицы, кнопки — вынесены отдельно от отрисовки, чтобы
  тестировать геометрию без egui;
- Функция отрисовки `draw_otomatik_screen(ui, model: &OtomatikModel, ctx)` —
  egui-виджеты по спецификациям: `table` для программы (выделенная строка —
  `Row`-фон лайм), `ProgressBar`-полоски скоростей, кнопки (`Button`) с
  состоянием из `model.buttons`;
- Источник модели: трейт/enum `ScreenSource { Static(OtomatikModel), Live(...) }`
  (в TASK12 только `Static`);
- Зависимость: `cnc-hmi/Cargo.toml` добавляет `cnc-model` (path, workspace-версия);
  `cnc-plc` подключается в TASK13;
- Интеграция в `main.rs`: пункт меню FormMain «Otomatik Çalışma» (кнопка Button2,
  Tag «Otomatik») открывает экран (переключение активного экрана в состоянии
  приложения; до этого все кнопки инертны — не расширять Scope сверх экрана).

### Шаг 2. Тесты (обязательно)

- Геометрия/спеки: панели не пересекаются, вписываются в 1024×729/эталонные
  пропорции; таблица: число строк = длине программы; активная строка = индекс
  из модели;
- Кнопки: 6 спецификаций, состояния равны `model.buttons` (истинностная
  таблица из TASK10);
- Цвета операций: `ProgOp → цвет` для всех вариантов;
- `draw_otomatik_screen` вызывается headless-контекстом egui без паники
  (если возможно в текущем стеке; иначе — smoke-тест отрисовки в `bevy`
  headless-приложении как в TASK6/TASK7).

### Шаг 3. Протокол и коммит

Log + Итог; коммит «TASK12: egui-скелет экрана Otomatik (cnc-hmi)».

## Приёмка

- [x] экран соответствует эталону v2 (панели, таблица с активной строкой,
      кнопки read-back, 3D-заглушка);
- [x] данные — `OtomatikModel` (TASK10), источник — `Static`;
- [x] тесты Шага 2 зелёные; гейты зелёные;
- [x] протокол заполнен; коммит без push.

## Log

### Выполнение (2026-12-22)

1. **Шаг 1 — модуль `otomatik_screen.rs`** (cnc-hmi):
   - Двухслойная структура в стиле `layout.rs`:
     - Чистые спеки: палитра (тёмная тема по эталону v2), rect'ы панелей
       (`STATUS_BAR` 1024×36, `PROGRAM_PANEL` 252×556 @ (10,44),
       `PREVIEW_PANEL` 478×556 @ (272,44), `AXES_PANEL` 254×556 @ (760,44),
       `BUTTON_BAR` 1024×125 @ (0,604)), `PanelSpec`,
       `ProgramRowSpec`/`program_row_specs`, `BottomButtonSpec`/
       `bottom_button_specs`/`bottom_button_active`/`bottom_button_caption`,
       `op_color`/`op_label` (`ProgOp` → цвет: Büküm лайм (138,226,52),
       Rolling синий, Delme оранжевый, Özel фиолетовый, Son серый,
       İşlemsiz/Hata — собственные цвета);
     - Отрисовка `draw_otomatik_screen(ui, &ScreenSource)`: строка статуса
       (Model/Status + индикатор/Sayaç/Toplam/Çevrim + «Menü»), таблица
       программы (столбцы #/Op/K/L/R/A, активная строка — лайм-фон),
       заглушка «Önizleme 3D» (рамка + подпись + бейдж), панель осей
       (4 оси: позиция, скорость % полоской, Tork), нижняя панель из 6
       кнопок (состояние только из `model.buttons`; активные режимы —
       лайм-фон/рамка; Reset — danger-стиль), подписи тегов под кнопками.
   - `ScreenSource { Static(OtomatikModel) }` — источник модели (Live +
     поллер + MockPlc — TASK13); `demo_model()` — демо-срез по эталону:
     13 строк программы (активная 6), «Otomatik Start», Sayaç 128,
     Toplam 45210, Çevrim 34.2 с, оси Araba 125.4 мм @45% / Rotasyon 0° /
     Büküm 35° @62% / Kalıp S/S 12 мм, Adim_Bukum=True,
     Selections[0..2]=True.
   - Клики кнопок только логируются (записи в ПЛК — TASK13 вместе с
     cnc-plc).

2. **Принятые решения** (открытые вопросы закрыты исполнителем):
   - Таблица и полоски скоростей рисуются вручную через `Painter::text`/
     `rect_filled`: в стеке нет `egui_extras`, а `TableBuilder` не даёт
     построчного фона для активной строки;
   - Таблица показывает не более `PROGRAM_MAX_VISIBLE_ROWS` (18) строк,
     хвост — заметкой в футере (полный скролл + подсветка активной строки
     при прокрутке — TASK13+);
   - Возврат на FormMain — кнопка «Menü» в строке статуса (аналог
     оригинального MenuExit → FormMain);
   - У Reset нет read-back-тега в ПЛК → состояние всегда «не нажата»,
     стиль — danger (красная рамка/текст), подпись «sayaç=0»;
   - Зависимость `cnc-model = { path = "../cnc-model" }` — обычный path:
     `version.workspace = true` не поддерживается в таблицах зависимостей
     (проверено эмпирически на scratch-workspace), а корневой Cargo.toml
     менять нельзя (ограничение stage-файлов таска); версия крейта
     (= workspace 0.1.0) подтягивается по path. `Cargo.lock` обновлён как
     прямое следствие зависимости — закоммичен вместе с `crates/cnc-hmi/`
     (иначе репозиторий несогласован);
   - `draw_form_main` возвращает `ButtonSpec` (не id): диспетч навигации по
     `tag` — на вызывающей стороне (main.rs); `exit_events` передаётся как
     `&mut MessageWriter<AppExit>` (не зависим от `MessageWriter: Copy`).

3. **Шаг 2 — тесты** (12 в модуле + 1 в layout.rs):
   - Геометрия: `panels_do_not_overlap` (панели не пересекаются),
     `panels_fit_client_area` (вписываются в 1024×729), `panel_specs_titles`;
   - Таблица: `program_row_specs_follow_model` (число строк =
     `program_rows.len()`, активная = `model.active_row`, rect'ы внутри
     панели);
   - Кнопки: `bottom_button_specs_six_in_reference_order` (6 спецификаций,
     порядок Otomatik/Adım/NC/Malafa/Mengene/Reset, внутри `BUTTON_BAR`),
     `bottom_button_states_match_model_buttons` (полная истинностная
     таблица adim×selections[0..2]; Reset всегда false),
     `bottom_button_captions`;
   - Цвета: `op_colors_for_all_variants` (все 7 вариантов `ProgOp`, цвета
     попарно различны);
   - Модель/источник: `demo_model_matches_reference`,
     `screen_source_static_returns_model`;
   - Отрисовка (headless egui-контекст `Context::default()` + `run_ui`, без
     Bevy/окна): `draw_otomatik_screen_smoke_headless` (демо-модель, без
     паник, без действий при пустом вводе),
     `draw_otomatik_screen_smoke_empty_model` (пустая модель);
   - `layout.rs`: `MainButtonAction::OpenOtomatik` + `OTOMATIK_BUTTON_TAG`
     («Otomatik», Button2) + тест `button_action_otomatik_opens_screen`.

4. **Шаг 3 — интеграция (main.rs)**:
   - `Screen` — ресурс активного экрана (FormMain ↔ Otomatik, default
     FormMain); `OtomatikSource(ScreenSource::Static(demo_model()))`;
   - `app_ui_system` (EguiPrimaryContextPass): клик Button2 «Otomatik
     Çalışma» (Tag «Otomatik») → экран Otomatik; «Menü» на экране Otomatik
     → возврат на FormMain; «Çıkış» → AppExit (как раньше).

5. **Гейты** (итоговое состояние):
   - `cargo test --workspace` — **158 тестов, 0 failed**;
   - `cargo clippy --all-targets -- -D warnings` — чисто;
   - `cargo fmt --all -- --check` — чисто.

6. **Заметка о параллельном исполнении**: в ходе сессии обнаружена
   параллельная копия той же задачи (неотслеживаемый `otomatik_screen.rs`
   и правки интеграционных файлов появлялись на месте, включая одновременные
   изменения одних и тех же строк). Итоговое состояние свёрстано этим
   исполнителем: унифицирована сигнатура `&mut MessageWriter<AppExit>` в
   `draw_form_main`/`main.rs` (системный параметр объявлен `mut`); проверен
   тест `program_row_specs_follow_model` (черновик собирал 5 строк из 45
   f64 при `BUKUM_COLS = 20` → получалось только 2 строки; итоговая версия
   строит 5 полных строк); все три гейта прогнаны на финальном состоянии.
   Файлы вне `crates/cnc-hmi/` + `agents/TASK12/` (+ `Cargo.lock`) не
   изменялись.

## Итог

Таск выполнен. Добавлено в `cnc-hmi` (новая зависимость `cnc-model`):

- `crates/cnc-hmi/src/otomatik_screen.rs` — egui-скелет экрана
  «Otomatik Çalışma» (эталон v2):
  - чистые спеки (геометрия/цвета/строки/кнопки — тестируются без GUI):
    rect'ы панелей, `program_row_specs`, `bottom_button_specs`, `op_color`
    (`ProgOp` → цвет), `demo_model`, `ScreenSource { Static }`;
  - отрисовка `draw_otomatik_screen`: строка статуса, таблица программы с
    лайм-активной строкой, заглушка «Önizleme 3D», панель осей
    (позиция/скорость %-полоска/тормоз), 6 read-back-кнопок + «Menü»
    (возврат на FormMain);
- `layout.rs`: `MainButtonAction::OpenOtomatik` (Tag «Otomatik», Button2);
- `form_main.rs`: `draw_form_main` возвращает `ButtonSpec` (диспетч
  навигации по tag — на вызывающей стороне);
- `main.rs`: `Screen` (FormMain ↔ Otomatik) + `OtomatikSource` + навигация;
- `Cargo.toml`/`Cargo.lock`: зависимость `cnc-model` (path).

Тесты Шага 2 (12 + 1 в layout.rs) — зелёные; гейты: `cargo test` (158
тестов, 0 failed), `cargo clippy --all-targets -- -D warnings` (0),
`cargo fmt --all -- --check` (OK).

**Коммит** (мастер, push НЕ выполнялся):
- «TASK12: egui-скелет экрана Otomatik (cnc-hmi)» — код + протокол
  (`crates/cnc-hmi/` + `Cargo.lock` + `agents/TASK12/`);
- следующий коммит — TASK12: протокол — хэш коммита (по образцу
  TASK2/TASK3/TASK8/TASK9.9/TASK10).

Принятые решения — см. Log п. 2 (таблица через Painter без `egui_extras`;
лимит 18 строк; «Menü» как возврат; Reset без read-back; path-зависимость
без версии + `Cargo.lock`; `&mut MessageWriter`).

Открытые вопросы: нет. Замечание на будущее: записи тегов ПЛК по кликам
кнопок (Otomatik/Adım/NC/Malafa/Mengene/Reset) появятся в TASK13 вместе с
поллером (cnc-plc); в TASK12 клики только логируются.
