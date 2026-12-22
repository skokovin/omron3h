# TASK8 — Удалить cnc-geom (дубль геометрии; канон — p3)

## Решение и обоснование

Решение пользователя (2026-12-22): крейт `cnc-geom` (TASK3 omron3h) — **ошибочный дубль**
геометрической логики, которая уже есть в крейте **p3** (`/home/user1/rustprojects/p3`,
READ-ONLY): `p3::extract` (STEP → геометрия), `p3::model::ClSegment` (осевая линия),
`p3::model::BendRow` + `p3::lra::bend_table` (таблица гибов L/R/A/CLR). Поддерживать две
реализации «STEP → centerline → гибы» нельзя — канон один, в p3. `cnc-geom` удаляется.

## Gap-анализ (выполнено оркестратором, 2026-12-22)

- **Зависимостей нет**: `cnc-geom` не зависит ни от одного крейта workspace; на него
  ссылается только список `members` в корневом `Cargo.toml`. Код вне `crates/cnc-geom/`
  нигде не импортирует `cnc_geom` (проверено grep по `crates/`). → удаление **не ломает**
  сборку `cnc-plc` / `cnc-model` / `cnc-hmi`.
- **Состав `cnc-geom`** (удаляется целиком): `centerline.rs`, `error.rs`, `lib.rs`,
  `limits.rs`, `program.rs`, `step_import.rs`. Публичный API: `step_import`
  (STEP→centerline через `ruststep`), `centerline` (`CenterlineSegment`),
  `program` (`centerline_to_bukum_steps`, `bukum_steps_to_preview` — 3D-полилиния),
  `limits` (`check_step_limits`).
- **К сведению (не блокер)**: в `cnc-geom` были `bukum_steps_to_preview` (3D-превью для
  HMI) и `check_step_limits` — прямой аналог им в p3 не подтверждён. Пользователь планет
  восстановить 3D через p3/ftd после возврата к диалогу о проекции (TASK9). Удаление —
  осознанное; эта функциональность будет пересмотрена в TASK9, а не теряется молча.

## Правила (omron3h/AGENTS.md + PLAN.md §5)

- READ-ONLY: `/home/user1/omron`, `omron_test`, `ftd`, **`p3`** — не изменять (p3 только
  читаем как канон; удаляем лишь `cnc-geom` внутри omron3h);
- гейты (оставшийся workspace: cnc-plc, cnc-model, cnc-hmi): `cargo test`,
  `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check` — всё зелёное;
- git: коммит осмысленный, stage только своих путей; push НЕ делать; index.lock — подождать.

## Задание

1. Убрать `cnc-geom` из `members` в корневом `Cargo.toml` workspace omron3h.
2. Удалить каталог `crates/cnc-geom/` целиком.
3. Проверить отсутствие «висящих» ссылок: `grep -rn "cnc-geom\|cnc_geom"` по всему
   omron3h (кроме `agents/` протоколов) — должно быть пусто.
4. Прогнать гейты на оставшемся workspace (cnc-plc, cnc-model, cnc-hmi) — всё зелёное;
   убедиться, что удаление ничего не сломало.
5. Заполнить Log и Итог; коммит «TASK8: удалить cnc-geom (дубль геометрии; канон — p3)».

## Приёмка

- [x] `cnc-geom` убран из `members` + каталог `crates/cnc-geom/` удалён;
- [x] ссылок `cnc-geom`/`cnc_geom` в коде/манифестах не осталось (кроме протоколов `agents/`);
- [x] гейты (test/clippy/fmt) — зелёные на оставшемся workspace;
- [x] p3 и READ-ONLY источники не изменены;
- [x] протокол заполнен, коммит сделан (только свои пути); push не выполнялся.

## Log

Выполнено суб-агентом TASK8, 2026-12-22.

1. **`members`**: из корневого `Cargo.toml` workspace убран `crates/cnc-geom`
   (оставшиеся members: `cnc-plc`, `cnc-model`, `cnc-hmi`).
2. **Каталог**: `crates/cnc-geom/` удалён целиком (`rm -rf`): `Cargo.toml`,
   `src/{centerline,error,lib,limits,program,step_import}.rs`,
   `tests/{real_recipes_preview,real_step_files}.rs`. Итого −4818 строк кода/тестов.
3. **Проверка ссылок**: `git grep "cnc-geom\|cnc_geom"` по трекуемым файлам — пусто.
   Найдена и исправлена единственная ссылка в трекуемом коде: документационный
   комментарий в `crates/cnc-plc/src/lib.rs` (строка 8) упоминал `cnc-geom`
   («nalgebra здесь не нужен (появится позже в `cnc-geom`/`cnc-model`)»).
   Текст комментария минимально заменён на «…появится позже при добавлении
   геометрии» — правка только doc-комментария, код/поведение/публичный API не
   менялись. Это единственное отступление от буквального «удалять только
   cnc-geom», REQUIRED приёмочным критерием «ссылок не осталось».
   Вне репозитория (не обрабатывались): `.git/` (reflog — внутренности git,
   не редактируется) и `.idea/` (неотслеживаемые IDE-метаданные, в .gitignore;
   устареют сами при открытии IDE).
4. **`Cargo.lock`**: перерезолвён как прямое следствие удаления — убраны `cnc-geom`
   и его уникальные поддеревья зависимостей (`ruststep`/`ruststep-derive`,
   `Inflector`, `nalgebra`, `regex`, `simba` и т.д.; −271 строка). Закоммичен
   вместе с изменением `members` (без этого в коммите остался бы лок с записью
   `cnc-geom` — висячая ссылка в трекуемом манифест-файле).
5. **Гейты** (оставшийся workspace cnc-plc/cnc-model/cnc-hmi), все зелёные:
   - `cargo test` — exit 0, **123 passed / 0 failed** (юнит + интеграционные + doc-тесты);
   - `cargo clippy --all-targets -- -D warnings` — exit 0, без предупреждений;
   - `cargo fmt --all -- --check` — exit 0.
   - Наблюдение (не блокер, гейты не роняет): cargo печатает манифест-варнинг
     `unused workspace dependency nalgebra` — `nalgebra` остался в
     `[workspace.dependencies]`, единственным потребителем которого был `cnc-geom`.
     Оставлен как есть (вне шагов таска; вероятно понадобится в TASK9) — см. «Итог».
6. **Коммиты** (см. «Итог»), push НЕ выполнялся. `agents/TASK9/` (чужая папка)
   не тронута и не stage-илась.

## Итог

Удаление выполнено по всем пунктам приёмки: `cnc-geom` убран из `members`,
каталог `crates/cnc-geom/` удалён, ссылок `cnc-geom`/`cnc_geom` в трекуемых
коде/манифестах не осталось (единственная правка сверх удаления — doc-комментарий
в `cnc-plc/src/lib.rs`, раскрыт в Log п.3), гейты test/clippy/fmt зелёные,
p3 и READ-ONLY источники не изменялись.

Коммиты (мастер, push не выполнялся):
- `f9e00b9` — TASK8: удалить cnc-geom (дубль геометрии; канон — p3)
  (корневой `Cargo.toml` + `Cargo.lock` + удаление `crates/cnc-geom/` +
  doc-комментарий `crates/cnc-plc/src/lib.rs`);
- следующий коммит — TASK8: протокол — хэш коммита (этот файл, по образцу
  TASK2/TASK3).

Открытые вопросы:
1. **`nalgebra` в `[workspace.dependencies]`** теперь не используется ни одним
   крейтом (cargo-варнинг `unused workspace dependency`). Варианты: удалить
   строку (1 строка, вернётся при необходимости) либо оставить до TASK9.
   Решение — за оркестратором; на гейты не влияет.
2. **`bukum_steps_to_preview` / `check_step_limits`** (3D-превью, лимиты шагов)
   удалены вместе с крейтом осознанно (см. gap-анализ): функциональность не
   потеряна молча — будет пересмотрена в TASK9 (восстановление 3D через p3/ftd).