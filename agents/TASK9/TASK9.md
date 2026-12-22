# TASK9 — Модернизация cnc-model: LRACLR + проекция «бинарный рецепт → LRACLR»

## Решение и контекст

Решения пользователя (2026-12-22):
- **Новый крейт (cnc-core) НЕ создаём** — модернизируем `cnc-model`; он становится доменным
  ядром (хаб), связывающим бинарный рецепт (старое VB) и LRACLR (команды станка).
- **p3 ОТЛОЖЕН**: для `бинарь → LRACLR` он не нужен. Проверено по ftd: деформация трубы
  (меш) потребляет `PipeSpecification.segments: Vec<LRACLR>`; p3/`ClSegment` используется
  только в `preview/` (выравнивание, маркеры плоскостей гиба, тесселяция). p3 подключим
  позже — в таске 3D/preview (там же понадобится достройка «бинарь → осевая линия»).
- **Источник CLR/R — таблицы бинаря** (рецепт самодостаточен: BukumData + Settings +
  Selections; внешних/живых данных нет):
  - `R` = `BukumData` col3 (`döndürme` / поворот вокруг оси трубы) — **напрямую**, без конверсии;
  - `CLR` = таблица kalıp в `Settings` бинаря: `Settings(9, mould_no) / 2` (по номеру
    kalipment `mould_no` = col1; НЕ багованный экспортный вариант `Settings(9,1)` для всех);
    формула — `RECIPE_FORMATS.md` §3.1 (код VB-экспорта `SaveRecipe`);
  - `L` = col2 (`feed`), `A` = col4 (`bend_angle`) — напрямую.
- **LRACLR копируется из ftd** (`src/algo/cnc.rs:34`): тип `{id1, id2, l, r, a, clr,
  pipe_radius}`. ftd — bin-only (нет lib.rs), импортировать его нельзя, поэтому тип
  обретает новый дом в `cnc-model`.

## Правила (omron3h/AGENTS.md + PLAN.md §5)

- `#![forbid(unsafe_code)]`; без `.unwrap()`/`.expect()` вне тестов; `Result` + `?`;
- комментарии и логи — на русском; идентификаторы — строго английские;
- `cnc-model` остаётся **лёгким** (только `thiserror`): НЕ подключать bevy/p3/serde без нужды;
- READ-ONLY: `/home/user1/omron`, `omron_test`, `ftd`, `p3` — не изменять (копирование LRACLR
  из ftd — разрешено);
- гейты (весь workspace): `cargo test`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --all -- --check`;
- git: коммит осмысленный, stage только своих путей; push НЕ делать; index.lock — подождать.

## Задание

### Шаг 1. Тип LRACLR в cnc-model

Новый модуль (напр. `lraclr`): тип `Lraclr` (аналог ftd `LRACLR`), shape-совместимый:

```text
pub struct Lraclr { pub id1: i32, pub id2: i32, pub l: f64, pub r: f64,
                    pub a: f64, pub clr: f64, pub pipe_radius: f64 }
```

- derives: `Debug, Clone, PartialEq, Copy` — **БЕЗ `Reflect`** (это bevy — `cnc-model` его
  не тянет) и без `Serialize/Deserialize` (serde пока не нужен; добавить позже при кэше);
- doc-комментарий: «аналог `LRACLR` из ftd; поле `pipe_radius` — внешний параметр (в
  бинаре не хранится)»;
- вспомогателки ftd (`to_array`, `save_csv`, `rotate_by_id`, `reverse/optimize_lraclr`)
  **НЕ копировать** (мёртвый код для этого шага; добавить позже по мере нужды).

### Шаг 2. Резолв радиуса kalıp

- `pub fn mold_radius(settings: &SettingsView, mould_no: f64) -> f64` —
  `Settings(9, mould_no) / 2` (строка 9 `Settings` = таблица kalıp; `mould_no` = номер
  kolıp = col1 строки; деление на 2 — формула из `RECIPE_FORMATS.md` §3.1);
- краевые случаи (mould_no вне диапазона таблицы / пустое значение) — решить и задокументировать.

### Шаг 3. Проекция «бинарь → LRACLR»

- `pub fn step_to_lraclr(step: &BukumStep, idx: usize, pipe_radius: f64) -> Option<Lraclr>` —
  `Some` только для `StepOp::Bukum`: `l = feed`, `r = rotation`, `a = bend_angle`,
  `clr = mold_radius(settings, mould_no)`; иначе `None` (Rolling/Delme/Special/Son/NoOp);
- `pub fn recipe_to_lraclr(recipe: &BinaryRecipe, pipe_radius: f64) -> Vec<Lraclr>` —
  фильтр Büküm-строк + маппинг (`id1 = idx`, `id2 = idx + 1`);
- `pipe_radius` — **внешний параметр** (в бинаре диаметра трубы нет).

### Шаг 4. Тесты (на реальных рецептах, без GUI)

Данные: fixture — копия реального рецепта (копирование из READ-ONLY разрешено) либо
собранные в тесте `BukumStep`/`BinaryRecipe`.

- `mold_radius`: `daf x-g alt boru 24` → kalıp 2 = `Settings(9,2)/2` = `270/2` = 135,
  kalıp 3 = `470/2` = 235;
- фильтр: число `Lraclr` == числу Büküm-строк (`daf x-g alt boru 24` → 12);
- `l`/`r`/`a`: точное совпадение с `feed`/`rotation`/`bend_angle` для конкретных строк;
- `clr` == `mold_radius(mould_no)`;
- существующие тесты `BinaryRecipe` round-trip остаются зелёными.

### Шаг 5. Протокол и коммит

- Заполнить Log и Итог; коммит «TASK9: cnc-model — LRACLR + проекция бинарь→LRACLR».

## Приёмка

- [x] тип `Lraclr` в cnc-model (без `Reflect`/bevy; крейт лёгкий — thiserror);
- [x] проекция `BukumStep → Lraclr` (фильтр Büküm + `mold_radius` + `to_lraclr`);
- [x] CLR/R — из таблиц бинаря (`R`=col3, `CLR`=`Settings(9,mould_no)/2`);
- [x] p3 НЕ подключён (отложен); кода ПЛК/STEP/3D нет;
- [x] тесты на реальных рецептах зелёные (фильтр, L/R/A, CLR); round-trip не сломан;
- [x] гейты (test/clippy/fmt) — зелёные, весь workspace;
- [x] протокол заполнен, коммит сделан (только свои пути); push не выполнялся.

## Log

### 2026-12-22 — выполнение

**Что сделано:**

1. **Новый модуль `crates/cnc-model/src/lraclr.rs`** (крейт не создавался, `cnc-model`
   модернизирован как доменное ядро; p3 НЕ подключён):
   - тип `Lraclr` — shape-совместимая копия ftd `LRACLR`
     (`src/algo/cnc.rs:34`): `{id1: i32, id2: i32, l: f64, r: f64, a: f64, clr: f64,
     pipe_radius: f64}`; derives `Debug, Clone, PartialEq, Copy` + `Default` (как в ftd).
     БЕЗ `Reflect` (bevy) и БЕЗ serde — крейт лёгкий (только `thiserror`, зависимостей
     не добавлено). Вспомогателки ftd (`to_array`/`save_csv`/`rotate_by_id`/`reverse`/
     `optimize_lraclr`) НЕ копированы (мёртвый код для этого шага).
   - `mold_radius(settings: &SettingsView, mould_no: f64) -> f64` = `Settings(9, mould_no)/2`
     (строка 9 `Settings` — таблица kalıp; kalıp №`n` → колонка `n`, `n` ∈ 1..=4 —
     см. `SettingsView::mould_dias`). **Краевые случаи (решение + документировано):**
     `mould_no` не целое / NaN / вне 1..=4 → fallback на колонку 1 (kalıp №1) — тот же
     выбор, что в исправленном экспорте `ybc_csv` (см. `tests/real_machine_files.rs`);
     ячейка таблицы нулевая (kalıp не настроен) → радиус `0.0` (вызывающий код обязан
     проверить результат — тихой подмены нет).
   - `step_to_lraclr(step, settings, idx, pipe_radius) -> Option<Lraclr>` — `Some` только
     для `StepOp::Bukum` (`l=feed`, `r=rotation`, `a=bend_angle`,
     `clr=mold_radius(settings, mould_no)`), иначе `None`. **Отклонение от сигнатуры
     TASK9:** в заданной сигнатуре `(step, idx, pipe_radius)` отсутствовал параметр
     `settings`, необходимый для формулы `clr` (в самом TASK9 clr задан как
     `mold_radius(settings, mould_no)`); добавлен `settings: &SettingsView` вторым
     параметром — единственный способ вычислить clr из таблиц рецепта.
   - `recipe_to_lraclr(recipe, pipe_radius) -> Vec<Lraclr>` — фильтр Büküm-строк
     `BukumData[0..50]` + маппинг `id1 = idx`, `id2 = idx + 1`, где `idx` — позиция
     в отфильтрованном списке команд (конвенция ftd: `p3_adapter.rs:80-81` —
     последовательный `counter`, не индекс строки рецепта; это даёт цепочку команд
     `id2 = id1 + 1`). Строки 50..200 (`extra_rows`) не обрабатываются — их не загружает
     VB-загрузчик (в реальных 90 файлах пусты); строки после `Son` пусты → отсеиваются
     фильтром автоматически. `pipe_radius` — внешний параметр (в бинаре не хранится).
   - `lib.rs`: `pub mod lraclr;` + реэкспорт `Lraclr`, `mold_radius`, `step_to_lraclr`,
     `recipe_to_lraclr`; список модулей в doc-комментарии дополнен.

2. **Fixture**: скопирован реальный рецепт
   `/home/user1/omron/machine/Rolling/Recipe/Adana yedek/Recipe/daf x-g alt boru 24`
   (26591 B) → `crates/cnc-model/tests/fixtures/daf_x-g_alt_boru_24`; sha256 фикстуры
   совпадает с оригиналом (`b09971c7…b07`). Копирование из READ-ONLY разрешено;
   файл станка не изменён.

3. **Тесты**:
   - юнит-тесты в `lraclr.rs` (4): `mold_radius_from_kalip_table` (2→135, 3→235,
     1→130, fallback 0/5/−2/2.5/NaN→130, kalıp 4 пуст→0.0),
     `step_to_lraclr_only_for_bukum` (Some для Bukum с точными полями, None для
     Rolling/Delme/Special/Son/NoOp), `recipe_to_lraclr_filters_and_maps`
     (фильтр 2/4 строки, id1/id2 цепочкой), `lraclr_default_is_zero`;
   - интеграционный тест `tests/lraclr_real_recipe.rs` (2) на fixture:
     `mold_radius_matches_real_recipe_table` (Settings(9,2)=270→135, Settings(9,3)=470→235)
     и `recipe_projection_daf_x_g_alt_boru_24`: 12 Büküm-строк == 12 Lraclr;
     построчно l/r/a == feed/rotation/bend_angle (точное совпадение), clr ==
     mold_radius(mould_no) (строка 0: kalıp 3 → 235; строка 3: kalıp 2 → 135),
     id1/id2 последовательны, pipe_radius сквозной; Son-строка → None.

**Результаты гейтов (весь workspace):**

- `cargo fmt --all -- --check` — OK (после `cargo fmt --all`);
- `cargo clippy --all-targets -- -D warnings` — OK (0 warnings);
- `cargo test` — OK: 12 × «test result: ok», 0 failed. В том числе cnc-model:
  53 юнит-тестов (включая 4 новых lraclr + round-trip BinaryRecipe — не сломан),
  2 интеграционных lraclr_real_recipe, 4 real_machine_files (90 бинарных рецептов,
  214 HEX, 4 пары ybc CSV, 10 журналов аварий); cnc-plc: 10 интеграционных; cnc-hmi: OK.

**git:** коммит «TASK9: cnc-model — LRACLR + проекция бинарь→LRACLR», stage только
`crates/cnc-model/` и `agents/TASK9/`; push не выполнялся.

## Итог

TASK9 выполнен: в `cnc-model` (доменное ядро, крейт лёгкий — только `thiserror`,
`#![forbid(unsafe_code)]` сохранён) добавлен модуль `lraclr` с типом `Lraclr`
(аналог ftd `LRACLR`, без bevy/serde), резолвом радиуса kalıp `mold_radius`
(`Settings(9, mould_no)/2`, краевые случаи задокументированы) и проекцией
«бинарный рецепт → LRACLR» (`step_to_lraclr`/`recipe_to_lraclr`: фильтр Büküm,
R=col3 напрямую, CLR=таблица kalıp бинаря, id1/id2 — последовательная цепочка
команд). Тесты на реальном рецепте `daf x-g alt boru 24` (fixture в репозитории,
sha256 совпадает с оригиналом) подтверждают: CLR kalıp 2 → 135, kalıp 3 → 235;
12 Büküm → 12 Lraclr; L/R/A точны. Три гейта зелёные, round-trip BinaryRecipe не
сломан, p3 не подключён (отложен по решению), протокол заполнен, коммит сделан
(только свои пути), push не выполнялся.