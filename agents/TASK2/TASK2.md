# TASK2 — крейт `cnc-model`: предметная модель станка и кодеки рецептов / CSV / `ALARMS`

## Контекст
Workspace `/home/user1/rustprojects/omron3h` содержит рабочий READ-ONLY крейт
`crates/cnc-plc` (TASK1). Создаётся независимый от сети крейт `crates/cnc-model`,
опирающийся строго на `./docs/{VB_PROTOCOL_MAP.md,RECIPE_FORMATS.md,PCAP_SUMMARY.md}`
и реальные файлы `/home/user1/omron/machine` (READ-ONLY).

Правила `AGENTS.md`:
- `#![forbid(unsafe_code)]`, без паник (`unwrap`/`expect` только в тестах);
- `thiserror = "2"` в библиотеке, `anyhow = "1"` в тестах, идиоматичный `Result` + `?`;
- не подключать `cnc-plc`, никакого сетевого кода / CIP-записи (правило 8);
- `/home/user1/omron/machine` и `/home/user1/omron/217 CNC32R3_5x_NX1_VB` — READ-ONLY;
- после выполненного таска — коммит всего проекта (правило 9).

## Шаг 0 — проверка состояния и верификация фактов (READ-ONLY)
- `git status` — чисто; `git log -n 3` — TASK1 закоммичен (`4b30ceb`).
- Факты, подтверждённые сканированием реальных файлов (скрипты Python, одноразовые):
  - бинарных рецептов **90** (4 top-level + 86 `Adana yedek/Recipe`), все ровно **26591 B**
    = 4431 полный рекорд × 6 B + хвост `False` (5 B, без завершающего NUL);
  - op-коды col 0 в реальных файлах: {0, 1, 2, 8, 16, **257**} — 257 = 1 + бит Durma (0x100);
    строк Special (op=8) — 53, коды осей cols 7..=11 во всех — {1,2,3,6,10} ⊂ 1..=12;
  - ненулевых строк `extra_rows` (50..199) — **0** во всех 90 файлах;
  - распределение `Selections` — 10 различных паттернов, `Selections[31]` (усечённый рекорд)
    во всех файлах = `False`;
  - `Settings[9]` «25 rollingli» = [25, 98, 120, 120, 0, 0, 300, 300, 300, 0] — т.е. реальный
    CSV-экспорт строил radius büküm как `Settings[9][1]/2 = 49` (legacy-баг), а не
    `Settings[9][mould]/2 = 60` — исправление радиуса зафиксировать в doc-comment и тесте;
  - HEX-файлов `Recipe hakkı` — **214**, размеры {540×19, 600×83, 660×62, 720×13, 840×16,
    900×16, 960×3, 1020×2}, все кратны 4 B; файлов с op-кодом `0004` — **17** (по одной
    строке), аномалий `4010` в строке — **2** (`A133DERECE`, `BURGER KİNG ARK AYAK`);
    пример строки `0004` (`195 BENÇ AYAK`):
    `0004 0000 1388 F902 0398 0000 1194 0AF0 003C 003C 0064 0064 0000 0000 0000`
    (kalıp=1, ilerleme=500.0, döndürme=-179.0);
  - CSV `ybc/`: 4 валидных YBC (7-колоночные строки + финальная 2-колоночная SON, все
    заканчиваются CRLF) + `xyz.csv` (5-колоночные координаты стороннего формата, **без**
    финального CRLF и **без** SON-строки);
  - `ALARMS/2026/*`: 10 файлов, все кратны 22 B, 59 записей, макс. `ANumber` = **61**;
    записи только с срабатыванием имеют `Rhour = "-" + 9 пробелов`.

## Шаг 1 — `crates/cnc-model` в workspace
- Корневой `Cargo.toml`: `"crates/cnc-model"` в `[workspace].members`.
- `crates/cnc-model/Cargo.toml`: `thiserror.workspace = true`, `[dev-dependencies]`
  `anyhow.workspace = true`; доп. крейты не нужны (`nalgebra` — для будущего `cnc-geom`).
- `src/lib.rs`: `#![forbid(unsafe_code)]`, модули + re-exports.
- Уточнение в `docs/PCAP_SUMMARY.md` про байт 3 ответа `0xCC`.

## Шаг 2 — предметная модель (`src/machine.rs`)
Размерности подтверждённого NX102-1200: `BUKUM_ROWS=50`, `BUKUM_COLS=20`,
`RECIPE_BUKUM_ROWS=200`, `SETTINGS 20×20`, `PAR_SETTINGS 10×20` (строки паролей 10 на этом
ПЛК НЕТ — legacy `psw * 1234` не переносим), `AXIS_STATUS 10×10`,
`MANUAL_SETTINGS_DEFAULT 32×5`, `BOOL32_LEN=32`.
- `StepOp` (Bukum/Rolling/Delme/Special/End/NoOp/EmptyOrUnknown) + `BukumStep
  { op, durma, raw_opcode_extra }` — lossless round-trip `from_raw_row`/`to_raw_row`
  (старшие биты и дробная часть col 0 сохраняются в `raw_opcode_extra`);
  Rolling: col 7 = `rotation_angle`, col 8 = `rolling_speed` (НЕ мёртвые константы VB);
  Bukum: скорости cols 10..=18, reserved cols {7,8,9,19};
  Special: `axis_codes: [u8; 5]` cols 7..=11, валидация 1..=12 (при невалидном коде —
  lossless-фолбэк в `EmptyOrUnknown`, без паник);
- `program_end_index`, `speed_to_percent`/`percent_to_speed` (проверка `base > 0.0`);
- вью: `AxisStatusView`, `ParSettingsView`, `SettingsView`, `SelectionsView`,
  `ParSelectionsView` (включая `delme_enabled = par_selections[20]`), `IoStatusView` +
  `axis_io_high_word(u32) -> u16` (`>> 16`, эквивалент VB `/65536`);
- `ManualSettings` — `Vec<[f64; 5]>` с проверкой границ (запас на 33×6);
- `bool32_from_u32`/`bool32_to_u32` (BOOL[32] = u32 LE bitmask по TASK1);
- НЕ переносим: `gun`/`ay`/`yil`/`bugun`, legacy-пароли.

## Шаг 3 — бинарные рецепты (`src/binary_recipe.rs`)
- Запись 6 B ASCII, NUL-дополнение; разделитель `.` (на чтении также `,`);
- `BinaryRecipe { bukum_rows[50][20], extra_rows, settings[20][20], selections[32],
  truncated_tail }`;
- парсинг 26591 B (хвост `False`/`True` без NUL → `Selections[31]`, `truncated_tail=true`)
  и 26592 B; иначе `InvalidLength`;
- исправление legacy-бага `Selections`: строго `"true"`/`"false"` (trim + регистр),
  пусто → `false`, иначе `InvalidSelection`;
- кодирование всегда 26592 B; проверка ширины поля ≤ 6 ASCII (`FieldTooWide`,
  не-конечные числа → `InvalidNumber`);
- хелперы `read_binary_recipe`/`write_binary_recipe`.

## Шаг 4 — HEX-рецепты (`src/hex_recipe.rs`)
- ТОЛЬКО импорт (экспорт SimRecipe не делаем — потеря rolling-полей и путаница kalıp 1/2);
- плоская сетка 4-символьных hex-полей, знаковый i16 (`"FC90"` → -880 → -88.0), НЕ по
  границам 60-байтовых рекордов; строка r = поля 100+15r..115+15r;
- остановка на `0x0010` (SON, строка включается как `StepOp::End`); безопасный пропуск
  20-байтового хвоста; защита от чтения за EOF (без фантомных строк VB `temarraystr`);
- `HexImportOptions { rolling_mode, delme_policy }`: `Treat0004AsDelme` (дефолт, +warning)
  / `Skip0004Legacy`; opcode `0x4010` и прочие неизвестные — warning + пропуск (Case Else),
  без паник;
- `HexHeader`: f0 kızak1, f2 kaşık, f4..=f6 kalıp1..3, f7 boru çap, f18 kızak2, f20 kızak3;
  `settings_row9()` → Settings[9][0..=3] отдельно (не перезаписывается на каждой строке).

## Шаг 5 — CSV `ybc/*.csv` (`src/ybc_csv.rs`)
- `export_ybc_csv(rows, settings, delimiter) -> String`: CRLF, точка; до `End (16)` включительно;
  SON — 2 колонки; Delme/Special (и прочие op) — 5 колонок; Rolling — угол
  `yay*360/(dia1*PI)` (защита `dia1 == 0.0` → 0.0) и радиус `dia1/2`;
  Bukum — ИСПРАВЛЕННЫЙ радиус `settings[9][mould_no]/2` при `mould_no ∈ 1..=4`, иначе
  `settings[9][1]/2` (legacy-баг VB всегда брал `[9][1]` — зафиксировано в doc-comment);
- `import_ybc_csv(text, delimiter, default_mould_no) -> Result<YbcProgram, ModelError>`:
  CRLF/LF, `.`/`,`, 2-колоночная SON и 5-колоночные строки (col 4 НЕ угол — legacy-баг),
  kalıp = 7-я колонка при наличии, иначе `default_mould_no` (без хардкода `kalıp = 3`);
  исходный файл никогда не удаляется; `xyz.csv` (нет SON-строки) → `NotYbcFormat`.

## Шаг 6 — журнал аварий (`src/alarm_log.rs`)
- `alarm_log_path`: `<base>/<YYYY>/<M>Ay/GunDD` (месяц без ведущего нуля: `1Ay..12Ay`);
- запись 22 B: `ANumber(2)` + `Ahour(10)` + `Rhour(10)`, дополнение пробелами;
- `AlarmEntry { record_index, alarm_no: u16, raised_time, reset_time }` (коды до 61+, не
  ограничивать 35); `parse_alarm_log -> (Vec<AlarmEntry>, trailing_bytes)`,
  `encode_alarm_record`, `append_alarm_entry`, `update_alarm_reset` (in-place).

## Шаг 7 — тесты и приёмка
- Юнит-тесты каждого модуля (round-trip, формулы, legacy-исправления, аномалии);
- интеграционный `tests/real_machine_files.rs` (мягкий пропуск без `/home/user1/omron/machine`):
  90 бинарных + 214 HEX + 4 CSV (+ xyz → ошибка) + 10 ALARMS;
- гейты: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`;
- итоги и статус коммита в `## Log`.

## Log

### 2026-12-22 — старт
Протокол TASK2 создан. Цели: автономный крейт `cnc-model` с предметной моделью станка
и кодеками бинарных/HEX-рецептов, `ybc/*.csv` и журнала аварий `ALARMS`. Сеть/CIP не
используются (правило 8 соблюдено по построению). `git status` чисто, TASK1 закоммичен.

### 2026-12-22 — выполнение завершено

**Создан крейт `crates/cnc-model`** (автономный: без `cnc-plc`, без сетевого кода/CIP):
- `src/error.rs` — `ModelError` (thiserror, 14 вариантов + хелпер `io`);
- `src/machine.rs` — размерности NX102-1200, `StepOp`/`BukumStep` (lossless
  round-trip `from_raw_row`/`to_raw_row`), вью (`AxisStatusView`, `ParSettingsView`,
  `SettingsView`, `SelectionsView`, `ParSelectionsView`), `ManualSettings` (32×5,
  проверка границ), `bool32_from_u32`/`bool32_to_u32`, `axis_io_high_word`,
  `speed_to_percent`/`percent_to_speed`, `program_end_index`;
- `src/binary_recipe.rs` — парсинг 26591/26592 B, строгий разбор `Selections`
  (исправление legacy-бага), `extra_rows` (50..200), кодирование всегда 26592 B,
  `FieldTooWide`/`InvalidNumber` (без тихой порчи);
- `src/hex_recipe.rs` — ТОЛЬКО импорт: плоская сетка 4-символьных полей i16/10
  (`FC90` → -88.0), остановка на SON, `DelmePolicy` (`Treat0004AsDelme`/`Skip0004Legacy`),
  защита от чтения за EOF (без фантомных строк), неизвестные opcode (0x4010) — warning + пропуск;
- `src/ybc_csv.rs` — экспорт (CRLF; исправленный радиус büküm `settings[9][mould]/2`;
  rolling-угол `yay*360/(çap1*π)` с защитой `çap1==0`; SON — 2 колонки) и импорт
  (CRLF/LF, `.`/`,`, col4 5-колоночных строк — kalıp НЕ угол, kalıp из 7-й колонки
  иначе default; `xyz.csv` → `NotYbcFormat`; файлы никогда не удаляются);
- `src/alarm_log.rs` — путь `<base>/<YYYY>/<M>Ay/GunDD`, записи 22 B
  (`ANumber(2)+Ahour(10)+Rhour(10)`), `append_alarm_entry`, `update_alarm_reset` (in-place);
- `tests/real_machine_files.rs` — 4 интеграционных теста против реальных файлов.

**Документация**: `docs/PCAP_SUMMARY.md` §2 уточнён — в ответе `0xCC` байт 3
(`additional_status_size`) = 0; в ответе `0x4C`/`0xCC` полей `pathsize`/path нет.

**Гейты (все зелёные)**:
- `cargo fmt --all -- --check` — OK;
- `cargo clippy --all-targets -- -D warnings` — OK (после 5 правок: `.write(true)`
  при `.append(true)`, derive `Default` для `HexImportOptions`, `is_multiple_of`,
  `RangeInclusive::contains`, needless_range_loop в тесте);
- `cargo test` — OK: `cnc-model` 49 юнит + 4 интеграционных; `cnc-plc` 46 + 10
  (регрессий нет).

**Интеграционные тесты против реальных файлов** (каталог станка существует — строгие
утверждения; мягкий пропуск реализован через `machine_dir() -> Option`):
- 90 бинарных рецептов: все 26591 B, хвост `False`, `extra_rows` пусты,
  encode→parse round-trip точный (макс. ширина полей реальных файлов = 6);
- 214 HEX-рецептов: все разобраны; строк `0004` — 17 в 17 файлах; без SON — 2
  (`A133DERECE`, `BURGER KİNG ARK AYAK`; в обоих строка-аномалия `4010`);
- 4 пары «бинарный рецепт ↔ CSV» совпали построчно (колонки 0–4 и 6; rolling-угол
  формулой); радиус büküm: реальный CSV = `settings[9][1]/2` (legacy-баг VB: 49, 60),
  наш экспорт = `settings[9][mould]/2` (исправление: 60, 40, 65); `xyz.csv` отклонён;
- 10 журналов аварий: 59 записей, max `ANumber` = 61, каждая запись воссоздаётся
  байт-в-байт; Gun01 rec0 = `60-11:23:43 - 11:23:46`; Gun02 `ANumber="1 "` → 1.

**Строка `0004` из «195 BENÇ AYAK»** (вывод `cargo test --test real_machine_files -- --nocapture`):
```
HEX 0004 row из «195 BENÇ AYAK» (900 B):
  raw: 0004 0000 1388 F902 0398 0000 1194 0AF0 003C 003C 0064 0064 0000 0000 0000
parsed 0004 → Delme: kalıp=1, ilerleme=500, döndürme=-179
```

**Принятые решения / отклонения от плана**:
- `ModelError` без `PartialEq`/`Clone` (вариант `Io` содержит `io::Error`); тесты
  сравнивают ошибки через `matches!`/`match`;
- инвариант `raw_opcode_extra`: не должен содержать бит `0x100` (иначе round-trip
  переносит бит в `durma`) — задокументирован в doc-comment `BukumStep`;
- `kalip_cap(no)` = поле `3+no` (f4..=f6), исправлено по тесту;
- строки 50..200 бинарного рецепта хранятся в `extra_rows` (в реальных файлах пусты).

**READ-ONLY соблюдено**: `/home/user1/omron/machine` и VB-исходники не изменялись
(только чтение в тестах/скриптах верификации).

### 2026-12-22 — коммит (правило 9)

`git log -n 2`:
```
adc4306 TASK2: крейт cnc-model — модель станка + кодеки рецептов/CSV/ALARMS
4b30ceb TASK1: workspace omron3h + READ-ONLY крейт cnc-plc (eip/cip/tags/poller/mock_plc/check)
```

Примечание: git remote в workspace НЕ настроен — коммит локальный (`master`).
Файл протокола обновлён статусом коммита отдельным коммитом (хэш выше — от
кода+документации; этот addendum не входит в `adc4306`).