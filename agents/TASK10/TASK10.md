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

### 2026-12-22 — модуль `otomatik.rs` (Шаг 1)

1. Прочитаны: `TASK10.md`, `AGENTS.md`, `machine.rs`/`binary_recipe.rs`
   (контекст), `docs/OTOMATIK_MODE_PARAMS.md`; сверено с READ-ONLY эталоном
   `/home/user1/omron/217 CNC32R3_5x_NX1_VB/` (только чтение):
   - `FormOtomatik.vb:212` — `DurmaVar = 256 And BukumData(AktifAdim, PD_OpCode)`;
   - `FormOtomatik.vb:218-239` — `Select Case (255 And op)`: 1=Büküm, 2=Rolling,
     4=Delme, 8=Özel, 16=Son, 32=İşlemsiz, **Case Else → LangHata**;
   - `MainModule.vb:503-542` — `GetStatus`: 12 кодов 0..11, `Select Case` без
     `Else` (для неизвестного кода результат остаётся пустым).
2. Создан `crates/cnc-model/src/otomatik.rs` (~580 строк, комментарии на русском,
   идентификаторы английские):
   - `ProgOp` (`Bukum|Rolling|Delme|Ozel|Son|NoOp|Error`) + `ProgOp::from_op_code`;
   - `ProgRow { idx, op, durma, mould_no, l, r, a }` (col 1/2/3/4 строки
     `BukumData` — № kalıp, ilerleme, döndürme, Büküm Açısı);
   - `AxisView { name, position, speed_percent, brake }` — 4 оси
     Araba/Rotasyon/Büküm/Kalıp S/S;
   - `ButtonStates { otomatik, adim, nc, malafa, mengene }`;
   - `status_text(code) -> &'static str` — 12 строк `GetStatus`;
   - `OtomatikModel { program_rows, active_row, axes, status_code, counter,
     total_counter, cycle_time, buttons }` + `OtomatikModel::from_plc(...)`
     (6 `Option`-входов, row-major slice) + `Default`.
   Регистрация в `lib.rs` (`pub mod otomatik;` + re-export типов); крейт
   остался лёгким (Cargo.toml не менялся: только `thiserror`).
3. Разбор col 0 строки `BukumData` переиспользует `BukumStep::from_raw_row`
   (единая реализация извлечения op-code `& 0xFF` / бита durma `& 0x100` —
   без дублирования логики); строки режутся через `as_chunks::<BUKUM_COLS>()`
   (требование clippy 1.100: `chunks_exact_to_as_chunks`).

### 2026-12-22 — принятые решения (открытые вопросы закрыты исполнителем)

1. **Операция 0 / неизвестный op-code → `ProgOp::Error`** — как `Case Else →
   LangHata` в оригинале (0 = пустая строка программы, не «İşlemsiz»).
2. **`status_text` вне 0..=11 → пустая строка** — faithfully к `GetStatus`
   (`Select Case` без `Else`). UI (TASK12) покажет пустой статус, как в VB.
3. **Сигнатура `from_plc` — slice-входы** (`Option<&[f64]>`,
   `Option<&[bool; BOOL32_LEN]>`): `PlcSnapshot` хранит `Option<Vec<f64>>`/
   `Option<[bool; 32]>`, вызывающий код (TASK13) передаёт `as_deref()`/
   `as_ref()`; зависимость cnc-model от cnc-plc НЕ добавляется (крейт автономен).
4. **Скорость оси при `ParSettings(a,0) <= 0` → 0.0%** (без паники). Вью-модель
   не возвращает `Result`; `machine::speed_to_percent` остаётся версией с
   `Result` для кода (не конфликт: приватный `speed_percent` в otomatik.rs).
5. **`adim_bukum = None` → `adim = false`, `otomatik = true`** — формула
   `otomatik = !adim` от дефолта (читаемость: «полный автомат по умолчанию»).
6. **`active_row` клампит в 0..=49** независимо от числа разобранных строк:
   `AktifAdim` — индекс программы на стороне ПЛК (0..49, инвентарь §B.1);
   `negative → 0`, `>49 → 49`, `None → 0`.
7. **`bukum_data = None` → `program_rows` пуст** (инвентарь «пустая/дефолтная
   строка программы»); обрезанный хвост строки (< 20 элементов) игнорируется,
   лишние строки сверх 50 отбрасываются; ячейки за границей любого массива →
   0.0 (никаких паник на неполных данных — тест `partial_data_is_tolerated`).
8. **Имена осей и тексты статусов — турецкие строки как ДАННЫЕ экрана**
   («Araba», «Arıza», …); идентификаторы кода строго английские (правило 12).
9. **`OtomatikModel: Default`** = `from_plc` со всеми `None` — инвариант
   закреплён тестом `from_plc_all_none_defaults`.

### 2026-12-22 — тесты (Шаг 2) и гейты

10 тестов в `otomatik::tests` (все зелёные):
    - `prog_op_from_op_code_known_and_unknown` — коды 1/2/4/8/16/32 + прочее;
    - `program_rows_extract_op_and_durma_bit` — op + бит 256 (durma) через from_plc;
    - `active_row_clamped_to_program_range` — negative/0/>49/i16::MIN/i16::MAX/None;
    - `axes_speed_percent_with_zero_base_is_safe` — % при разных базах и базе 0
      (без паники), короткие массивы;
    - `buttons_truth_table` — полная таблица adim_bukum × selections[0..2] (16
      комбинаций) + None-дефолты;
    - `status_text_all_12_codes` — все 12 кодов + вне диапазона;
    - `status_and_counters_from_plc_cells` — status/counter/total_counter/cycle_time;
    - `from_plc_all_none_defaults` — дефолты без паник, равенство с `Default`;
    - `round_trip_fixed_recipe_rows` — фиксированный рецепт (строки BukumData
      руками: büküm/rolling/özel/son+durma 272) → модель;
    - `partial_data_is_tolerated` — обрезок/пустой блок/лишние строки.

    Гейты (все зелёные, 2026-12-22):
    - `cargo fmt --all -- --check` — OK;
    - `cargo clippy --all-targets -- -D warnings` — 0 предупреждений (по пути
      исправлены `chunks_exact_to_as_chunks` (lib) и `identity_op`/`erasing_op`
      в тестах — хелпер `row_col`);
    - `cargo test` — все ok: cnc-model 63 (lib; 10 новых) + 2 + 4 (integration),
      cnc-hmi 14, cnc-plc 46 + 10 (integration) — итого 139 тестов, 0 failed.
    - `unwrap`/`expect` вне тестов в новом модуле нет (только `unwrap_or*`);
      `#![forbid(unsafe_code)]` не тронут.

### 2026-12-22 — статус коммита

- Коммит TASK10: см. «Итог» (хэш зафиксирован в следующем коммите протокола —
  по образцу TASK2/TASK3/TASK8/TASK9.9: хэш не может содержать сам себя).
- Stage: только `crates/cnc-model/` и `agents/TASK10/`; push НЕ выполнялся.
- READ-ONLY источники (`/home/user1/omron`, `omron_test`, `ftd`, `p3`) не
  изменялись.

## Итог

Таск выполнен. Добавлено в `cnc-model` (крейт лёгкий, только `thiserror`):

- `crates/cnc-model/src/otomatik.rs` — модель экрана «Otomatik Çalışma»:
  - типы: `ProgOp` (7 вариантов + `from_op_code`), `ProgRow`, `AxisView`,
    `ButtonStates`, `OtomatikModel` (+ `Default`);
  - функции: `OtomatikModel::from_plc` (6 `Option`-входов из `PlcSnapshot`),
    `status_text` (12 кодов `GetStatus`);
  - поля модели: `program_rows` (до 50 строк: op/durma/mould_no/l/r/a),
    `active_row` (клампит 0..=49), `axes[4]` (имя/позиция/скорость %/тормоз),
    `status_code`, `counter`, `total_counter`, `cycle_time`, `buttons`;
- `lib.rs`: `pub mod otomatik;` + re-export (`status_text`, `AxisView`,
  `ButtonStates`, `OtomatikModel`, `ProgOp`, `ProgRow`).

Тесты Шага 2 (10 шт.) — зелёные; гейты: `cargo test` (139 тестов, 0 failed),
`cargo clippy --all-targets -- -D warnings` (0), `cargo fmt --all -- --check`
(OK).

**Коммит** (мастер, push НЕ выполнялся):
- `1dafd90` — TASK10: модель экрана Otomatik (cnc-model)
  (`crates/cnc-model/src/otomatik.rs` + `lib.rs` + этот протокол);
- следующий коммит — TASK10: протокол — хэш коммита (по образцу TASK2/TASK3/
  TASK8/TASK9.9).

Принятые решения — см. Log п. «принятые решения» (9 пунктов: op 0/unknown →
Error; status_text вне 0..=11 → ""; slice-входы from_plc; скорость 0% при базе
<= 0; None-дефолты кнопок; клампит active_row 0..=49; пустая программа при
None; турецкие строки как данные; Default = from_plc(None)).

Открытые вопросы: нет. Замечание на будущее:
фактическая семантика `AxisStatus(9,5)` (время цикла) и `ParSettings(5,10)`
(общий счётчик) подтверждена только инвентарём/VB-кодом — проверка на живом
ПЛК невозможна (станка нет); модель берёт значения как есть.

