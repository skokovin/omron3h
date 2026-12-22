# TASK6 — Перенос основного окна FormMain (VB 217) в Rust: крейт cnc-hmi + визуальный порт

## Контекст

Проект: замена VB.NET HMI станка CANSA 217 CNC32R3_5x (ПЛК Omron NX102-1200) на Rust.
Продукт живёт в workspace `/home/user1/rustprojects/omron3h` (крейт `crates/cnc-hmi`,
Bevy 0.20.1 + bevy_egui 0.43.1 — как в ftd). Основной план:
`/home/user1/rustprojects/o_c_omron/PLAN.md`; база знаний:
`/home/user1/rustprojects/o_c_omron/KNOWLEDGE_BASE.md` (§5 протокол ПЛК, §7 модель
данных, §8 omron3h).

Этот таск — первый шаг переноса VB-программы: **визуальный порт основного окна
`FormMain`** (главное меню станка) в Rust/egui. Поведение кнопок (открытие форм,
языковые переключения, опрос ПЛК) в этот таск НЕ входит — кнопки рисуем, но без
действий (будущий таск).

Разведка проведена оркестратором 2026-12-22 по исходникам VB (READ-ONLY):
`"/home/user1/omron/217 CNC32R3_5x_NX1_VB/FormMain.Designer.vb"`, `FormMain.vb`,
`FormMain.resx`. Все координаты ниже — из Designer (ClientSize окна 1024×729).

## Что найдено в VB (референс для порта)

### Окно FormMain

- ClientSize **1024×729**, `FormBorderStyle = None` (киоск), BackColor InactiveCaption
  (перекрывается картинкой), BackgroundImage = **`Resources/Cansa Main_1366x768.jpg`**
  (JPEG 1366×768, md5 `e272d338548ff27cd4fdaf17faf827d8`, 78237 байт),
  ImageLayout = **Stretch** (растянуть на весь клиентская область).
- При загрузке: диалог пароля (FormPassword), подключение NxCompolet
  (192.168.250.1), запись `StartEN_psw=1`, запуск Timer1 — **в порт не переносим**.

### Правая панель кнопок (FlowLayoutPanel1 в (639, 13), размером 322×702)

10 кнопок 314×64, стопка вертикально (absolute-координаты: x=642, y=16+70·n):

| № | Контро | Текст (TR, дефолт) | Tag | Открывает (позже) |
|---|---|---|---|---|
| 1 | Button2 | Otomatik Çalışma | Otomatik | FormOtomatik |
| 2 | Button3 | Manuel Çalışma | Manuel | FormManuel |
| 3 | Button4 | Büküm Ayarları | Büküm Ayarları | FormBükümAyar |
| 4 | Button5 | Reçete Sayfası | Reçete | FormReçete |
| 5 | Button6 | Ayarlar Sayfası | Ayarlar | FormAyarlar |
| 6 | Button7 | Alarmlar | Alarmlar | FormAlarm |
| 7 | Button8 | İzleme Sayfası | İzleme | Formİzleme |
| 8 | Button9 | Şifre İşlemleri | Şifre | FormPassword/Şifreler |
| 9 | Button10 | Parametreler | Parametreler | FormParametreler |
| 10 | Button1 | Çıkış | Çıkış | выход |

- Шрифт: Microsoft Sans Serif **15.75pt Bold Italic** (на Linux — ближайший аналог,
  например DejaVu Sans Bold Italic ~21px; «примерно так же»).
- Тексты кнопок мультиязычны (GetLangString; TR/EN/RU/BG). Дефолт на экране — TR
  (тексты выше). EN/RU-тексты — в приложении 1 (для будущих тасков).
- Button9/Button10 при отсутствии прав покрываются картинкой Forbidden_BW —
  **не переносить** (логика прав — будущий таск).

### Кнопки языков (верх, слева от панели)

| Контро | Позиция (x,y) | Размер | Содержимое | Tag |
|---|---|---|---|---|
| Button19 | (373, 57) | 71×49 | картинка-флаг Турции (BMP 54×30) | 1 |
| Button18 | (450, 57) | 71×49 | текст «English» | 2 |
| Button17 | (527, 57) | 71×49 | текст «Pусский» | 3 |
| Button11 | (357, 666) | 71×49 | «български», **Visible=False** — не рисуем | 3 |

Флаг Button19 извлечён из FormMain.resx (в файлах проекта его нет — только внутри
resx): **`omron3h/agents/TASK6/flag_tr_button19.bmp`** (4974 байта, 54×30, 24 bpp).
Скопировать в assets крейта (или конвертировать в PNG — на выбор исполнителя).

### Надпись модели

- Label1 в (411, 109), текст **«217-CNC32R3-5x»**, Microsoft Sans Serif 12pt Regular,
  прозрачный фон.

### Приложение 1. Переводы кнопок (EN/RU — из SetLang, FormMain.vb:109-130)

| Тег | EN | RU |
|---|---|---|
| Otomatik | Automatic Operation | Автоматическая работа |
| Manuel | Manual Operation | Ручная работа |
| Büküm Ayarları | Bending Settings | Настройки гибки |
| Reçete | Recipe Page | Страница набора команд |
| Ayarlar | Settings Page | Страница настроек |
| Alarmlar | Alarms | История ошибок |
| İzleme | Status Page | Страница статуса |
| Şifre | Passwors Settings | Пароль Операции |
| Parametreler | Parameters | Параметры |
| Çıkış | Exit | Выход |

(Bulgarian есть в коде — не нужен для первого порта.)

## Скиллы (обязательно к прочтению перед кодом)

- `egui` — core-egui 0.36: immediate-mode, ID, repaint, таблица изменённых API 0.36
  (скачанный скилл, актуален для нашей пары bevy_egui 0.43.1 + egui 0.36.2);
- `bevy-egui` — мост к Bevy: WindowPlugin/EguiPlugin, EguiContexts, полноэкранная
  HMI-разметка (Ui во весь вьюпорт), картинки через add_image, шрифты, паттерны ftd;
- `egui-ui-design` — раскладка/визуал экрана (для Ports FormMain);
- `egui-kittest` — если будешь писать UI-тесты (опционально).

Файлы скиллов: `~/.agents/skills/{egui,bevy-egui,egui-ui-design,egui-kittest}/SKILL.md`.

## Правила (omron3h/AGENTS.md + PLAN.md §5)

- `#![forbid(unsafe_code)]`; без `.unwrap()`/`.expect()` вне тестов;
  `thiserror = "2"` в крейтах, `anyhow = "1"` в бинарнике; `Result` + `?`;
- комментарии и логи — на русском; идентификаторы — строго английские;
- **READ-ONLY**: `/home/user1/omron` (VB-исходники!), `omron_test`, `ftd`, `p3` —
  не изменять ничего (копирование файлов из них разрешено);
- кода работы с ПЛК (чтение/запись) в этом таске нет вообще — только UI;
- гейты: `cargo test`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --all -- --check` — весь workspace зелёный;
- git: коммит осмысленный, stage только своих путей; push НЕ делать;
  при index.lock — подождать и повторить;
- первая компиляция Bevy долгая (минуты) — итерации через `cargo check -p cnc-hmi`.

## Задание

1. **Крейт `crates/cnc-hmi`** (добавить в workspace members; edition 2024 в Cargo.toml
   крейта, workspace можно оставить 2021):
   - зависимости: `bevy = "0.20.1"`, `bevy_egui = "0.43.1"`, `anyhow = "1"`
     (в бинарнике), при необходимости `serde`/`toml` для конфига;
   - lib+bin структура (`src/lib.rs` + `src/main.rs`) — чтобы тесты видели модули.
2. **Окно**: ClientSize 1024×729, без decorations (borderless), нерастягиваемое;
   заголовок окна — `cnc-hmi`. (Полноэкранное масштабирование как в VB — позже.)
3. **Assets** (`crates/cnc-hmi/assets/`):
   - фон: скопировать `"/home/user1/omron/217 CNC32R3_5x_NX1_VB/Resources/Cansa
     Main_1366x768.jpg"` (проверить md5 `e272d338548ff27cd4fdaf17faf827d8`);
   - флаг: скопировать `omron3h/agents/TASK6/flag_tr_button19.bmp`.
4. **Отрисовка FormMain** (egui через bevy_egui):
   - фон растянуть на всё окно (ImageLayout.Stretch-аналог);
   - панель справа: 10 кнопок 314×64 в x=642, y=16+70·n, тексты из таблицы (TR),
     шрифт Bold Italic (~15.75pt);
   - кнопки языков: флаг (373,57,71×49), «English» (450,57), «Pусский» (527,57);
   - надпись «217-CNC32R3-5x» в (411,109), ~12pt;
   - **кнопки инертные**: клик — только лог в stdout/egui-статус (какая кнопка),
     никаких переходов и записи в ПЛК.
5. **Тесты**: хотя бы юнит-тест на структуру разметки (список кнопок: id/текст/
   rect) — чтобы разметку можно было проверять без GUI; тестов на отрисовку нет.
6. **README крейта**: запуск (`cargo run -p cnc-hmi`), состав assets, что дальше
   (поведение кнопок — следующий таск).

## Приёмка

- [x] `cargo build` и гейты (test/clippy/fmt) — зелёные, весь workspace;
- [x] окно открывается (на машине есть DISPLAY=:0) и выглядит как FormMain:
      фон-картинка на весь экран, панель из 10 кнопок справа, 3 кнопки языков,
      надпись модели; скриншот приложить в протокол (Log);
- [x] кнопки рисуются с верными размерами/позициями и TR-текстами, при клике —
      только лог, никаких действий;
- [x] Bulgarian-кнопка не рисуется (в VB она скрыта);
- [x] кода ПЛК нет; файлы из READ-ONLY источников не изменены;
- [x] протокол: Log + Итог заполнены, коммит сделан (только свои пути).

## Log

- 2026-12-22: прочитаны TASK6.md, AGENTS.md, KNOWLEDGE_BASE.md (§5/§7/§8), PLAN.md;
  загружены скиллы `bevy-egui` и `egui` (API egui 0.36.2, паттерн `EguiPrimaryContextPass`
  из ftd).
- Разведка VB (READ-ONLY, `/home/user1/omron/217 CNC32R3_5x_NX1_VB/`):
  `FormMain.Designer.vb` — ClientSize 1024×729, `FormBorderStyle.None`, BackgroundImage
  Stretch (`Resources/Cansa Main_1366x768.jpg`, md5 `e272d338548ff27cd4fdaf17faf827d8`
  подтверждён); панель FlowLayoutPanel1 — 10 кнопок 314×64 (x=642, y=16+70·n), шрифт
  MS Sans Serif 15.75pt **Bold Italic**; тексты TR и Tag'и (Button2…Button10, Button1)
  сверены с Designer; кнопки языков Button19 (флаг, BackgroundImage Stretch) / Button18
  «English» / Button17 «Pусский» (9.75pt Regular); Button11 «български» Visible=False —
  не перенесён; Label1 «217-CNC32R3-5x» (411,109) 12pt, прозрачный фон. Единственная
  картинка кнопки — флаг Button19 (извлечён из FormMain.resx).
- Создан крейт `crates/cnc-hmi` (lib+bin, edition 2024), добавлен в members workspace.
  Стек зафиксирован строго: bevy 0.20.1 (+фичи `jpeg`/`bmp` — кодеков нет в default),
  bevy_egui `=0.43.1` (пин: cargo иначе резолвит 0.43.2), egui 0.36.2 — как в ftd.
- Assets (`crates/cnc-hmi/assets/`): фон `cansa_main_1366x768.jpg`, флаг
  `flag_tr_button19.bmp`, шрифт `fonts/LiberationSans-BoldItalic.ttf` (аналог MS Sans
  Serif Bold Italic — DejaVu BoldOblique на машине нет; лицензия SIL OFL приложена).
- Реализация:
  - `layout.rs` — чистые данные разметки без GUI: константы окна/шрифтов,
    `panel_buttons()` (10 ButtonSpec: id/текст TR/Tag/rect), `language_buttons()`,
    позиция Label1; пути assets относительные + `crate_dir()`. 10 юнит-тестов
    (порядок/тексты/Tag/rect кнопок, позиции языковых кнопок, отсутствие
    Bulgarian-кнопки, уникальность id, попадание в клиентскую область, существование
    assets-файлов).
  - `form_main.rs` — отрисовка egui: Ui во весь вьюпорт, фон Stretch, кнопки через
    `ui.put` с точными rect (классический WinForms-вид: заливка RGB(212,208,200), рамка
    RGB(122,122,122), чёрный текст), флаг Stretch поверх прозрачной кнопки, шильдик
    через `painter().text`; `setup_fonts` встраивает LiberationSans-BoldItalic отдельным
    семейством `cnc_hmi_button_family`.
  - `main.rs` — Bevy-приложение: окно 1024×729 без decorations, нерастягиваемое,
    заголовок `cnc-hmi`, `WindowResolution::with_scale_factor_override(1.0)`, Camera2d
    (рендер-пасс egui), `EguiPrimaryContextPass`, `AssetPlugin::file_path` = каталог
    крейта. Кнопки инертные: клик → println! + `FormMainState::last_clicked`.
- Ошибки и решения по ходу:
  1. `Stroke::new` не const в egui 0.36 (E0015) — рамка кнопки строится функцией.
  2. Bevy 0.20 **forbids** абсолютные пути в `AssetServer` (UnapprovedPathMode::Forbid;
     `override_unapproved` при Forbid не срабатывает) — пути `load()` сделаны
     относительными (`assets/...`), корень assets задан `AssetPlugin::file_path` =
     каталог крейта (compile-time); Forbid-режим не ослаблен.
  3. Паника epaint «FontFamily::Name(...) is not bound to any fonts»:
     `Context::set_fonts` вступает в силу со следующего пасса — первый кадр системы
     отрисовки пропускается (Local-флаг `fonts_ready`).
  4. winit guessed scale factor 2 (HiDPI-экран 5504×4608): `with_scale_factor_override(1.0)`
     — egui points == пиксели окна, раскладка 1024×729 одинакова на любом экране.
  5. Bevy default-фичи без jpeg/bmp-кодеров — добавлены `features = ["jpeg", "bmp"]`.
  6. Клик по **неактивированному** окну не доставлялся (WM не шлёт button-events
     unfocused-окну): для проверки окно активируется (`wmctrl -i -a`, появляется
     `_NET_WM_STATE_FOCUSED`) — после этого клик гарантированно логируется.
- Гейты (весь workspace): `cargo fmt --all -- --check` — OK; `cargo clippy --all-targets
  -- -D warnings` — чисто; `cargo test` — все тесты зелёные (включая 10 layout-тестов
  cnc-hmi).
- Визуальная проверка (DISPLAY=:0): окно 1024×729 в (100,100); скриншот
  `agents/TASK6/screenshot_form_main.png` — фон на весь экран, панель из 10 кнопок
  справа, флаг + English + Pусский, надпись «217-CNC32R3-5x»; клик XTest по Button2 →
  лог `[FormMain] Нажата кнопка Button2: «Otomatik Çalışma» (Tag: Otomatik) — действие в
  будущих тасках`. Приложение закрыто.

## Итог

TASK6 выполнен: создан крейт `crates/cnc-hmi` (Bevy 0.20.1 + bevy_egui 0.43.1 + egui
0.36.2), реализован визуальный порт главного окна FormMain станка CANSA 217 CNC32R3_5x.

Готово:
- окно 1024×729, borderless, нерастягиваемое, заголовок `cnc-hmi`;
- FormMain нарисован 1:1 по `FormMain.Designer.vb`: фон Stretch, панель из 10 кнопок
  314×64 (TR-тексты, Bold Italic), 3 кнопки языков (флаг/English/Pусский), надпись
  модели; Bulgarian-кнопка не рисуется (в VB скрыта);
- кнопки инертные — клик только логирует id/текст/Tag, кода ПЛК нет;
- 10 юнит-тестов разметки (id/тексты/Tag/rect/позиции); гейты test/clippy/fmt — зелёные;
- README крейта; скриншот и лог клика — в протоколе.

Ограничения / будущие таски: поведение кнопок (открытие форм, смена языка, опрос ПЛК),
полноэкранное масштабирование, локализация EN/RU/BG, стратегия assets для релокации/
Windows (PLAN.md TASK17), hover-фидбек кнопок (egui: кастомный `fill` отключает on-hover
эффекты — при необходимости вернуть через тему/настройку visuals).

READ-ONLY источники (`/home/user1/omron`, omron_test, ftd, p3) не изменялись. Коммит —
только свои пути (crates/cnc-hmi, корневые Cargo.toml/Cargo.lock, agents/TASK6/), без push.
