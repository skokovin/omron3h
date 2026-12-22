# TASK10 — Модель экрана «Otomatik Çalışma» (cnc-model) + эталон UI

## Контекст и решения

Экран «Otomatik Çalışma» (первая кнопка FormMain) разобран: см.
`o_c_omron`-документ `omron3h/docs/OTOMATIK_MODE_PARAMS.md` (полный инвентарь
параметров режима) и эталон макета `omron3h/docs/ui/otomatik_screen_reference.png`
(v2: таблица программы с активной строкой, панель осей, кнопки read-back, 3D-окно).
**Реального станка нет и связи с ним нет** — все сетевые проверки идут против
`MockPlc` (loopback), см. TASK11.

Модель экрана — чистая логика без Bevy/egui: сырые массивы ПЛК → структура,
пригодная и для UI (TASK12), и для тестов анимации (TASK13).

## Правила

- По `omron3h/AGENTS.md` и `PLAN.md` §5/§6: запуск только по одобрению;
  комментарии/логи на русском, идентификаторы английские; `#![forbid(unsafe_code)]`;
  без `.unwrap()`/`.expect()` вне тестов; гейты: `cargo test`,
  `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check`;
- READ-ONLY: `/home/user1/omron`, `omron_test`, `ftd`, `p3`; push не делать;
  stage только своих путей;
- `cnc-model` остаётся лёгким (только `thiserror`).

## Задание

### Шаг 1. Модуль `otomatik.rs` в cnc-model

Вход (сырые данные ПЛК, как их отдаёт `PlcSnapshot`, row-major):
`aktif_adim: i16`, `adim_bukum: bool`, `bukum_data: &[f64]` (50×20),
`axis_status: &[f64]` (10×10), `selections: &[bool; 32]`,
`par_settings: &[f64]` (10×20). Выход — `OtomatikModel`:

- `program_rows: Vec<ProgRow { idx, op: ProgOp, mould_no, l, r, a }>` —
  `ProgOp`: `Bukum | Rolling | Delme | Ozel | Son | NoOp | Error` (младший байт
  op-code; бит 256 — пауза/durma, хранить отдельно `durma: bool`);
- `active_row: usize` — из `aktif_adim` (клампит в диапазон программы);
- `axes: [AxisView; 4]` — Araba/Rotasyon/Büküm/Kalıp S/S: позиция
  `axis_status[a][0]`, скорость `% = value*100/par_settings[a][0]` (защита от
  деления на 0), тормоз `axis_status[a][2]`;
- `status_code: i32` — `axis_status[9][1]`; `status_text(code)` — 12 строк
  (MainModule `GetStatus`: 0 Manuel … 11 Referans Yap);
- `counter: f64` = `axis_status[9][4]`; `total_counter: f64` =
  `par_settings[5][10]`; `cycle_time: f64` = `axis_status[9][5]`;
- `buttons: ButtonStates { otomatik: bool, adim: bool, nc: bool, malafa: bool,
  mengene: bool }` — `adim = adim_bukum`, `otomatik = !adim_bukum`,
  `nc/malafa/mengene = selections[0..2]`;
- конструктор `OtomatikModel::from_plc(...)` принимает `Option`-вход (блок ещё
  не прочитан → пустая/дефолтная строка программы, активная 0).

### Шаг 2. Тесты (в каждом — обязательно)

- op-code → `ProgOp` для кодов 1/2/4/8/16/32/прочее + бит durma;
- `active_row` клампит (negative, >49, 0);
- оси: скорость в % при разных `par_settings[a][0]` (в т.ч. 0 → без паники);
- кнопки: истинностная таблица (`adim_bukum` × `selections[0..2]`);
- `status_text` для всех 12 кодов;
- `from_plc` с `None`-блоками — дефолты, без паники;
- round-trip: модель из строк, собранных вручную (фиксированный рецепт).

### Шаг 3. Протокол и коммит

Заполнить Log и Итог; коммит «TASK10: модель экрана Otomatik (cnc-model)».

## Приёмка

- [ ] `OtomatikModel` + `ProgOp` + `status_text` + `ButtonStates` в cnc-model;
- [ ] крейт лёгкий (без bevy/egui/p3/serde);
- [ ] тесты из Шага 2 зелёные; гейты зелёные;
- [ ] протокол заполнен, коммит без push.

## Log

(заполняет исполнитель)

## Итог

(заполняет исполнитель)
