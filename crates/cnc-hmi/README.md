# cnc-hmi — HMI станка CANSA 217 CNC32R3_5x

Первый шаг переноса VB.NET HMI станка CANSA 217 CNC32R3_5x (ПЛК Omron
NX102-1200) на Rust: **визуальный порт основного окна `FormMain`**
(главное меню станка) на Bevy 0.20.1 + bevy_egui 0.43.1 (egui 0.36.2).

Протокол таска: `agents/TASK6/TASK6.md` (workspace omron3h). Основной план:
`o_c_omron/PLAN.md`.

## Запуск

```bash
cargo run -p cnc-hmi          # из корня workspace omron3h
```

Открывается киоск-окно 1024×729 без рамки (заголовок «cnc-hmi»,
`FormBorderStyle.None`-аналог), нерастягиваемое. Закрытие — Alt+F4 или
SIGTERM (кнопка «Çıkış» пока инертная — см. ниже).

Первая компиляция Bevy долгая (минуты); для итераций удобно
`cargo check -p cnc-hmi`.

## Что на экране (порт FormMain)

- фон `assets/cansa_main_1366x768.jpg` растянут на всё окно
  (VB `BackgroundImageLayout.Stretch`);
- правая панель: 10 кнопок 314×64 в x=642, y=16+70·n с TR-текстами
  (Otomatik Çalışma … Çıkış), шрифт Bold Italic ~21px;
- кнопки языков: флаг Турции (373,57,71×49), «English» (450,57),
  «Pусский» (527,57); скрытая в VB «български» (Button11) не рисуется;
- шильдик «217-CNC32R3-5x» в (411,109), ~12pt.

**Кнопки инертные**: клик — только `println!` в stdout (id/текст/Tag
кнопки) и сохранение id в `FormMainState`. Переходы на формы, смена
языка, опрос/запись ПЛК — будущие таски (PLAN.md, этапы 1–3).

## Assets (`assets/`)

| Файл | Источник | Назначение |
|---|---|---|
| `cansa_main_1366x768.jpg` | копия `"/home/user1/omron/217 CNC32R3_5x_NX1_VB/Resources/Cansa Main_1366x768.jpg"` (md5 `e272d338548ff27cd4fdaf17faf827d8`) | фон окна |
| `flag_tr_button19.bmp` | копия `agents/TASK6/flag_tr_button19.bmp` (извлечён из FormMain.resx) | флаг Турции, Button19 |
| `fonts/LiberationSans-BoldItalic.ttf` | системный шрифт (SIL OFL, лицензия в `fonts/OFL-Liberation.txt`) | Bold Italic-аналог Microsoft Sans Serif для кнопок панели |
| `fonts/OFL-Liberation.txt` | `/usr/share/doc/fonts-liberation/copyright` | лицензия шрифта |

Пути к assets — относительные (`assets/...`): Bevy 0.20 по умолчанию
**forbids** абсолютные пути в `AssetServer::load`. Корень assets задан
`AssetPlugin::file_path` = каталог крейта (абсолютный путь на этапе
компиляции, `layout::crate_dir()`), поэтому пути резолвятся при любом
способе запуска. Каталог `file_path` — approved-директория, дефолтный
`UnapprovedPathMode::Forbid` не ослабляется. Для релоказируемой/Windows-
сборки (PLAN.md TASK17) стратегию нужно пересмотреть: положить assets
рядом с exe и задавать корень относительно exe или `BEVY_ASSET_ROOT`.

## Структура

- `src/layout.rs` — чистые данные разметки FormMain (координаты из
  `FormMain.Designer.vb`), юнит-тесты проверяют id/тексты/rect кнопок
  без GUI (`cargo test -p cnc-hmi`);
- `src/form_main.rs` — отрисовка экрана в egui, assets и состояние;
- `src/main.rs` — Bevy-приложение (окно, Camera2d, системы).

Правил кода см. `AGENTS.md` workspace: `#![forbid(unsafe_code)]`, без
`unwrap`/`expect` вне тестов, `anyhow` в бинарнике, комментарии/логи —
на русском, идентификаторы — английские. Кода работы с ПЛК нет.

## Что дальше

- поведение кнопок (открытие форм, языковые переключения, выход) —
  следующий таск;
- мост к ПЛК (`cnc-plc`: чтение Snapshot → ресурсы UI) — PLAN.md;
- 3D-симуляция (`cnc-sim`, портеж из ftd) — PLAN.md этап 2;
- киоск-сборка Windows + масштабирование на 1024×768 — PLAN.md TASK17.
