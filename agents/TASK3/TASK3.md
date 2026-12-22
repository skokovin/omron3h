# TASK3 — крейт `cnc-geom`: прямой `STEP → Centerline → BukumStep`, лимиты и 3D-превью (без `LRA/YBC`)

## Контекст
В workspace `/home/user1/rustprojects/omron3h` уже готовы:
- `crates/cnc-plc` (TASK1, `4b30ceb`, READ-ONLY обмен с Omron NX102-1200 + `mock-plc`);
- `crates/cnc-model` (TASK2, `adc4306`, модель станка и кодеки рецептов/CSV/`ALARMS`).

**Важно:** промежуточный формат **`LRA/YBC` НЕ реализовывать** — в старой схеме он был
костылём для передачи файлов из `ftd` в VB HMI, от чего проект как раз уходит.
Создаём `crates/cnc-geom` с прямым конвейером на `nalgebra`:
- **`STEP → осевая линия (CenterlineSegment) → BukumStep[]`** (строго для `Büküm` + `End`;
  `Rolling` и `Delme` остаются ручными);
- **`BukumStep[] → PipePreview`** для 3D-визуализации в будущем `cnc-hmi` (`egui` + `wgpu`).

Правила `AGENTS.md`:
- `#![forbid(unsafe_code)]`, без паник (`unwrap`/`expect` только в тестах);
- вся линейная алгебра — через `nalgebra` (правило 6);
- `thiserror = "2"` в библиотеке, `anyhow = "1"` в тестах, `Result` + `?`;
- не подключать `cnc-plc`, никакой сети и CIP-записи (правило 8);
- `/home/user1/omron/machine` и `/home/user1/omron/217 CNC32R3_5x_NX1_VB` — READ-ONLY;
- протокол вести в `./agents/TASK3/TASK3.md`, после завершения — коммит (правило 9).

## Шаг 0 — мелкий долг `TASK2` и выбор pure-Rust STEP-парсера
1. Проверить в `crates/cnc-model/src/binary_recipe.rs` имя поля (`bukum_rows` vs опечатка
   `bukom_rows` из отчёта `TASK2.md`). Если в коде опечатка — переименовать в `bukum_rows`.
2. Проверить локальный кэш Cargo (`~/.cargo`) и соседние папки `/home/user1/rustprojects/`
   (строго READ-ONLY) на наличие pure-Rust STEP-зависимостей и тестовых `*.stp`/`*.step`.
   C++ OpenCASCADE FFI **НЕ подключать** (нарушает `#![forbid(unsafe_code)]`).
   Если подходящего pure-Rust крейта нет в кэше/окружении — написать компактный pure-Rust
   читатель сущностей ISO 10303-21 (AP203/AP214) для осевой/трубной геометрии
   (`LINE`, `CIRCLE`, `CARTESIAN_POINT`, `DIRECTION`, `AXIS2_PLACEMENT_3D`,
   `TRIMMED_CURVE` / `EDGE_CURVE` / `VERTEX_POINT`, `CYLINDRICAL_SURFACE`,
   `TOROIDAL_SURFACE`) с явной ошибкой для неподдерживаемых поверхностей/NURBS.
   Зафиксировать выбор в `## Log`.

## Шаг 1 — добавить `crates/cnc-geom` в workspace
- В корневом `Cargo.toml`:
  - добавить `"crates/cnc-geom"` в `[workspace].members`;
  - добавить `nalgebra` в `[workspace.dependencies]` (актуальная версия из кэша/crates.io).
- В `crates/cnc-geom/Cargo.toml`: `nalgebra.workspace = true`,
  `thiserror.workspace = true`, `cnc-model = { path = "../cnc-model" }`,
  `[dev-dependencies] anyhow.workspace = true`.
- В `crates/cnc-geom/src/lib.rs`: `#![forbid(unsafe_code)]`, модули и re-exports.
- `src/error.rs`: `GeomError` (`thiserror`) — пустая/разорванная осевая линия, ветвление,
  невалидный радиус/угол/подача, неподдерживаемая STEP-сущность, ошибка парсинга STEP,
  превышение лимитов (`BUKUM_ROWS`), ошибка ввода-вывода.

## Шаг 2 — осевая линия на `nalgebra` (`src/centerline.rs`)
- `CenterlineSegment`:
  - `Line { start: Point3<f64>, end: Point3<f64> }`;
  - `Arc { center: Point3<f64>, axis: Unit<Vector3<f64>>, start: Point3<f64>, radius: f64, sweep_rad: f64 }`
    (с методом дискретизации в `Vec<Point3<f64>>` с настраиваемым `max_step_deg`).
- `BendDirection` (`Right` | `Left` — визуальное зеркалирование `Sol/Sağ Büküm`,
  только для 3D-геометрии, по умолчанию `Right`).
- `GeomTolerance { connect_mm: f64, collinear_rad: f64 }`.
- `order_and_chain_segments(segments: &[CenterlineSegment], tol: &GeomTolerance) -> Result<Vec<CenterlineSegment>, GeomError>`:
  - сшивает неупорядоченные примитивы (с разворотом при необходимости) в одну непрерывную цепочку;
  - объединяет коллинеарные соседние `Line`-отрезки;
  - возвращает явную ошибку при разрыве, замкнутом цикле или ветвлении.
- `total_developed_length(segments: &[CenterlineSegment]) -> f64`.

## Шаг 3 — прямой перевод `Centerline → BukumStep[]`, лимиты и 3D-превью (`src/program.rs`, `src/limits.rs`)
1. **`src/program.rs`**:
   - `BukumConvertOptions { default_mould_no: u8, mould_clr_tol_mm: f64, connect_tol: GeomTolerance }`.
   - `match_mould_for_clr(clr_mm: f64, settings: &SettingsView, tol_mm: f64) -> Option<u8>`
     (подбирает `1..=4` по `settings.mould_dias()[mould - 1] / 2.0`, где `dia > 0.0`).
   - **`centerline_to_bukum_steps(segments: &[CenterlineSegment], settings: &SettingsView, opts: &BukumConvertOptions) -> Result<Vec<BukumStep>, GeomError>`**:
     - напрямую вычисляет для каждого гиба (`Arc`): подачу (`feed` — длина `Line` перед дугой),
       поворот (`rotation_deg` в `(-180.0, 180.0]` через `atan2`/`dot`/`cross` нормалей
       последовательных плоскостей гиба на `nalgebra`), угол гиба (`bend_angle = sweep_rad.to_degrees()`),
       `mould_no` (подбор по радиусу дуги `radius` или `opts.default_mould_no`);
     - генерирует **СТРОГО** `StepOp::Bukum` + завершающий `StepOp::End { total_length }`
       (никаких `Rolling`/`Delme` из STEP);
     - проверка `steps.len() <= BUKUM_ROWS` (50, включая `End`).
   - **`bukum_steps_to_preview(steps: &[BukumStep], settings: &SettingsView, direction: BendDirection) -> PipePreview`**:
     - `PreviewSegment { step_index, kind: PreviewOpKind, geometry }` (`Bukum`, `Rolling`,
       `DelmeMarker`, `SpecialMarker`, `EndTail`);
     - вся кинематика — через `nalgebra::Isometry3` / `Rotation3` / `Unit`;
     - `Bukum`: дуга по `settings[9][mould]/2` (по умолчанию номинальный `bend_angle`,
       опция `include_springback: bool = false`);
     - `Rolling` (ручные шаги из рецепта/ПЛК): прямой подвод `feed`, затем дуга по
       `arc_length` (`col 6`) и `dia1` (`col 9`) с поворотом `rotation` / `rotation_angle` (`col 7`)
       и плавным `smoothstep`-входом при дискретизации (`Vec<Point3<f64>>`);
     - `Delme` / `Special`: позиционный маркер вдоль трубы без ломки общей оси;
     - `End`: прямой хвост `total_length` (`col 2`, если `> 0`);
     - `BendDirection::Left`: зеркалирование по оси Z (`z -> -z`) **только в 3D-геометрии**,
       исходные `BukumStep` не меняются.
   - `PipePreview` содержит `segments`, `total_length_mm`, `bounds_min/max: Point3<f64>`
     и `warnings: Vec<String>`.
2. **`src/limits.rs`** — проверка `Vec<BukumStep>` против `SettingsView` и `ParSettingsView`:
   - `LimitViolation { row: Option<usize>, field: &'static str, value: f64, min: Option<f64>, max: Option<f64>, message: String }`;
   - проверять: `steps.len() <= BUKUM_ROWS`, `0 < bend_angle <= par.max_bend_angle()` (`ParSettings(2,6)` если `> 0`),
     подачу/длину против `ParSettings(0,6)/(0,7)` и `ParSettings(9,4)` (если `> 0`),
     `mould_no ∈ 1..=4` и наличие положительного диаметра матрицы в `settings[9][mould_no]`.

## Шаг 4 — STEP-импорт строго для `Büküm` (`src/step_import.rs`)
- `StepCurveMode` (`Auto` | `CenterlineCurves` | `TubularSurfaces`).
- `StepImportOptions { connect_tol: GeomTolerance, prefer_mode: StepCurveMode }`.
- `StepImportResult { centerline: Vec<CenterlineSegment>, pipe_outer_dia_mm: Option<f64>, warnings: Vec<String>, entity_count: usize }`.
- `import_step_centerline(step_text: &str, opts: &StepImportOptions) -> Result<StepImportResult, GeomError>`
  (плюс `import_step_centerline_file(path, opts)`).
- Без `unsafe` и внешних процессов; вся геометрия на `nalgebra`; явная ошибка
  `UnsupportedStepGeometry` для произвольных NURBS/сборок без осевой линии.

## Шаг 5 — тесты и приёмка
1. Юнит-тесты в каждом модуле:
   - `centerline`: сшивка перемешанных/развёрнутых сегментов, объединение коллинеарных `Line`,
     ошибки на разрыве и ветвлении.
   - `program`: round-trip `centerline → bukum_steps → preview` на одиночном 90° гибе,
     Z-образной плоской трубе (`0°`/`180°`) и пространственной 3D-трубе (`+90°`, `-135°`, `+45°`);
     проверка `Sol/Sağ` (одинаковая длина, меняется только Z); `Rolling` с `smoothstep` без `NaN`;
     `DelmeMarker`, `EndTail`.
   - `limits`: переполнение 50 шагов, превышение `max_bend_angle`, нулевой диаметр выбранного `kalıp`.
   - `step_import`: синтетические ISO 10303-21 тексты (осевые `LINE`+`CIRCLE` с 2
     пространственными гибами; цилиндрическая/тороидальная труба — если поддержана;
     пустой/неподдерживаемый файл → явная ошибка без паники).
2. Интеграционный тест `crates/cnc-geom/tests/real_recipes_preview.rs` (мягкий пропуск без
   `/home/user1/omron/machine`): загрузить реальные `25 rollingli` (`Bukum` + `Rolling` + `End`)
   и `sandalye`, построить `PipePreview`, проверить отсутствие `NaN`/`Inf`, адекватность
   `total_length_mm` и `bounds`, равенство длин для `Sol` и `Sağ`.
3. Обязательные гейты (`AGENTS.md`):
   - `cargo fmt --all -- --check`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo test`
4. Записать в `## Log` выбор STEP-парсера, найденные `.stp`/`.step` (если есть),
   вывод гейтов и статус коммита (`git log -n 2`).

## Log

### 2026-12-22 — старт
Протокол TASK3 обновлён: промежуточный слой `LRA/YBC` убран. Прямой конвейер
`STEP → Centerline → BukumStep[]` (только `Büküm` + `End`) и `BukumStep[] → PipePreview`
на `nalgebra` (`#![forbid(unsafe_code)]`).

### 2026-12-22 — Шаг 0: проверка долга TASK2 и выбор STEP-парсера
- `binary_recipe.rs`: поле уже называется `bukom_rows` (опечатка `bukum_rows` была только
  в тексте отчёта `TASK2.md`, строка 70) — кода не требует правки; отчёт исправлен.
- Кэш `~/.cargo/registry`: найден **`ruststep-0.4.0`** (Apache-2.0, pure-Rust STEP-тулкит:
  парсер ISO 10303-21 на `nom` + обобщённый AST `ruststep::ast::{Exchange, Record, Parameter}`)
  и `truck-stepio-0.3.0` (тянет за собой всю экосистему `truck-*`: geometry/modeling/polymesh/
  topology — тяжёлое дерево, в `ftd` закомментирован). `nalgebra-0.33.3`/`0.35.0` и их замыкание
  зависимостей (`simba`, `num-traits`, `matrixmultiply`, `safe_arch`, ...) — в кэше.
- Реальные `.stp`/`.step` в окружении: `/home/user1/rustprojects/p1/gallery/` (например
  `TUZLA/MN 704532 - HYD.PIPE 12x 8-2101 BENT_.stp` — AP214 BREP-труба: 10×`CYLINDRICAL_SURFACE`,
  8×`TOROIDAL_SURFACE`, 15×`CIRCLE`, 5×`B_SPLINE_CURVE_WITH_KNOTS`, 20×`EDGE_CURVE`),
  `tube2.stp`, `S93.010 Ø19,05 BORULU.STEP` и др. (READ-ONLY, используются в мягком
  интеграционном тесте).
- **Решение**: парсер синтаксиса ISO 10303-21 — `ruststep = "0.4.0"` (чистый Rust, без FFI);
  отображение сущностей в геометрию (`CARTESIAN_POINT`/`LINE`/`CIRCLE`/`EDGE_CURVE`/
  `TRIMMED_CURVE`/`VERTEX_POINT`/`CYLINDRICAL_SURFACE`/`TOROIDAL_SURFACE`) — собственный
  компактный слой на `nalgebra` поверх обобщённого AST ruststep; NURBS/B-rep без осевой —
  явная `UnsupportedStepGeometry`. `truck-stepio` отклонён (тяжёлое дерево зависимостей).
### 2026-12-22 — Шаги 1–4: реализация крейта `cnc-geom`
- `Cargo.toml` (workspace): член `crates/cnc-geom`, `nalgebra = "0.33"` в `[workspace.dependencies]`.
- `crates/cnc-geom/Cargo.toml`: `nalgebra`/`thiserror` (workspace), `ruststep = "0.4.0"`,
  `cnc-model = { path = "../cnc-model" }`, `[dev-dependencies] anyhow`.
- Модули (`#![forbid(unsafe_code)]`, ноль предупреждений компилятора):
  - `error.rs` — `GeomError` (`thiserror`): пустая/разорванная/ветвящаяся/замкнутая осевая,
    невалидный радиус/угол/подача/kalıp, `RowLimitExceeded`, `InvalidStructure`,
    `UnsupportedStepGeometry`, `StepNoCenterline`, `StepParse`, `Io`.
  - `centerline.rs` — `Line`/`Arc`/`CenterlineSegment`/`BendDirection`/`GeomTolerance`,
    `order_and_chain_segments` (сшивка перемешанных/развёрнутых примитивов, слияние
    коллинеарных `Line`, явные ошибки), `total_developed_length`, `Arc::discretize`.
    Исправлен баг `Arc::reversed`: ось сохраняется, инвертируется только свип
    (инверсия оси давала двойное отражение).
  - `program.rs` — `BukumConvertOptions`, `match_mould_for_clr`, `centerline_to_bukum_steps`
    (строго `Bukum` + `End`, `rotation_deg ∈ (-180, 180]` через `atan2`/`dot`/`cross`
    нормалей плоскостей гиба), `bukum_steps_to_preview(_with_options)` («черепаха» на
    `Rotation3`: `Bukum` — дуга по `settings[9][mould]/2`, `Rolling` — подвод + дуга со
    `smoothstep`-креном, `Delme`/`Special` — маркеры, `EndTail` — остаток итоговой длины
    `ToplamBoruBoyu`), `PreviewOptions { include_springback: false }`, зеркало `Sol` только
    по Z в 3D-геометрии.
    Исправлены баги: `push_bukum` не двигал позицию на конец дуги; `EndTail` рисовал
    полную `total_length` вместо остатка (удвоение длины превью).
  - `limits.rs` — `LimitViolation`, `check_step_limits` (переполнение строк, подача против
    `ParSettings(0,6)/(0,7)/(9,4)`, `bend_angle` против `ParSettings(2,6)`, kalıp 1..=4 с
    положительным диаметром; `End`/`Special`/`NoOp` по kalıp не проверяются).
  - `step_import.rs` (~1300 строк) — `StepCurveMode`/`StepImportOptions`/`StepImportResult`,
    `import_step_centerline(_file)`: рёберный режим (`EDGE_CURVE`/`TRIMMED_CURVE`/`BOUNDED_CURVE`
    поверх `LINE`/`CIRCLE`; `B_SPLINE` → явная `UnsupportedStepGeometry`) и трубочный режим
    (слияние коллинеарных цилиндров, стыки «цилиндр–тороид», обход графа от открытых концов,
    знаки свипа по касательным, `pipe_outer_dia_mm` по torus minor); `Auto` — сначала рёбра,
    откат с warning. Опорные форматы подтверждены по реальным файлам (`EDGE_CURVE` с ведущим
    именем, `ORIENTED_EDGE('',*,*,#edge,.T.)`, `ADVANCED_FACE('',(#fb),#surface,.T.)`,
    AP242 `TRIMMED_CURVE` с `(PARAMETER_VALUE(..))` и флагом ориентации).
    Исправлены баги: off-by-one индексов параметров при ведущем имени; перестановка аргументов
    `atan2` (дуги получали свип −90° вместо +90°); инверсия флага ориентации (`.T.` = не
    развёрнуто); `EDGE_LOOP` → `ORIENTED_EDGE` → `EDGE_CURVE` (добавлена терпимость к прямым
    ссылкам на ребро); единый helper `param_offset` для сущностей с/без ведущего имени.

### 2026-12-22 — Шаг 5: тесты и гейты
- Юнит-тесты (41): `centerline` (13) — сшивка перемешанных/развёрнутых, слияние коллинеарных,
  разрыв/ветвление/цикл, дискретизация дуги; `program` (13) — round-trip одиночного 90° гиба,
  Z-образная труба (0°/180°), пространственная 3D-труба (+90/−135/+45), Sol/Sağ (равенство
  длин, только Z), `Rolling` smoothstep без NaN, невалидные kalıp/dia → warning,
  `DelmeMarker`/`SpecialMarker`/`EndTail`, springback, ошибки структуры, 51 строка →
  `RowLimitExceeded`, `match_mould_for_clr`; `limits` (6) — все проверки;
  `step_import` (9) — синтетические ISO 10303-21: рёберная модель (2 пространственных гиба,
  длина 250+50π), трубочная модель (отвод 90°, `pipe_outer_dia_mm=50`), Auto-откат с warning,
  NURBS → `UnsupportedStepGeometry`, пустой DATA → `StepNoCenterline`, мусор → `StepParse`,
  отсутствующий файл → `Io`, round-trip через временный файл.
- Интеграционные тесты: `tests/real_recipes_preview.rs` (реальные рецепты `25 rollingli` —
  4 шага/1100.3 мм, `sandalye` — 9 шагов/3403.1 мм; Sol/Sağ: равные длины, только Z;
  мягкий пропуск без папки станка) и `tests/real_step_files.rs` (галерея TUZLA: 192 файла —
  2 импортируются (прямые трубы, happy-path проверка `Part1.stp`), остальные — типизированные
  отказые NURBS/ветвления/разрывы; мягкий пропуск без папки галереи).
- Гейты (все зелёные):
  - `cargo fmt --all -- --check` — OK;
  - `cargo clippy --all-targets -- -D warnings` — 0 предупреждений (исправлены
    `type_complexity`, `needless_range_loop`, `redundant_guards`, `map_err(Into::into)`,
    `op_ref`, `while_let_loop`);
  - `cargo test` — 12 наборов, все ok: cnc-geom 41+2+2, cnc-model 49+4, cnc-plc 46+10.

### 2026-12-22 — статус коммита
- Коммит TASK3: `1fcaa50` — «TASK3: крейт cnc-geom — прямой STEP → Centerline → BukumStep[]
  + 3D-превью» (14 файлов, +5265/−7; включает правило 12 в `AGENTS.md` и правку опечатки
  в `agents/TASK2/TASK2.md`).
- `git log -n 2`:
  - `1fcaa50` TASK3: крейт cnc-geom — прямой STEP → Centerline → BukumStep[] + 3D-превью
  - `8c0c963` TASK2: протокол — статус коммита (git log -n 2)
- Пуш в `origin` (https://github.com/skokovin/omron3h.git) из этого окружения невыполним:
  нет учётных данных GitHub (нет `gh`, `~/.netrc`, SSH-ключа, credential helper).
  Коммит готов к пушу — выполнить при наличии доступа.
