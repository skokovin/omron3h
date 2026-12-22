# TASK13 — Анимация: MockPlc → poller → UI + harness отладки

## Контекст и решения

Цель пользователя: «тест-функция получения данных от станка по сети, чтобы
отладить анимацию». **Реального станка нет** — источник данных: `MockPlc` из
TASK11 (динамический сценарий) по loopback-сокету; «сеть» проверяется настоящим
TCP-стеком `cnc-plc` (EIP/CIP), а не заглушкой в памяти.

Уже есть: `PlcPoller` (фон-поток, `SharedState`/`PlcSnapshot`, RTT-статистика,
экраны `PollScreen`), интеграционные тесты poller↔MockPlc (TASK1). Не хватает:
связки poller → `OtomatikModel` (TASK10) → egui (TASK12) и harness'а, в котором
анимацию видно и можно отлаживать.

## Правила

(как в TASK10; плюс: запись в ПЛК в этом таске НЕТ — только чтение;
`cnc-hmi` добавляет зависимость `cnc-plc` (path).)

## Задание

### Шаг 1. Live-источник модели

- `ScreenSource::Live { poller: Arc<PlcPoller> }` (или отдельный тип
  `LiveScreenSource`): на каждый кадр UI берёт `poller.snapshot()`, строит
  `OtomatikModel::from_plc(...)`;
- в `main.rs`: флаг запуска `--mock [addr:port]` — поднимает `MockPlc`
  (dynamic) на loopback, стартует `PlcPoller` (экран `Auto`), UI экран
  Otomatik получает live-модель; без флага — статический источник (TASK12);
- индикатор состояния связи в UI (из `poller.status()`): Connected/Error +
  RTT-среднее (уже есть в `PlcStatus`/`RttStats`) — маленький текст в верхней
  панели (отладочный, можно скрыть флагом).

### Шаг 2. Harness отладки анимации

- Тест-харнесс `otomatik_animation_harness` (интеграционный тест или бинарь
  `src/bin/anim_harness.rs`): MockPlc(dynamic) + poller + модель; прогоняет
  N «кадров» (опросов) и пишет последовательность `(tick, active_row, axis0_pos,
  button_adim)` в stdout/файл — по ней видно, что анимация движется;
- assertions: за N кадров `active_row` прошёл ≥ 2 разных значения;
  `axis0_pos` изменился; `adim` переключался; при детерминированном сценарии
  последовательность повторяема.

### Шаг 3. Тесты (обязательно)

- Интеграционный: MockPlc(dynamic) + poller + `OtomatikModel` — сдвиг активной
  строки и изменение осей по-настоящему (через сокет);
- Юнит: маппинг snapshot → модель при `None`-блоках (пока поллер не прочитал —
  модель дефолтная, UI не падает);
- Существующие тесты (TASK10/11/12) зелёные.

### Шаг 4. Протокол и коммит

Log + Итог; коммит «TASK13: live-источник анимации (MockPlc→poller→UI)».

## Приёмка

- [ ] экран Otomatik в live-режиме (`--mock`) получает данные по сокету от
      MockPlc и анимируется (таблица/оси/кнопки меняются);
- [ ] harness печатает/пишет наблюдаемую последовательность;
- [ ] индикатор связи виден; чтение-only (записей в ПЛК нет);
- [ ] тесты Шага 3 зелёные; гейты зелёные; протокол; коммит без push.

## Log

Исполнитель: субагент (OpenCode), 2026-12-22. Workspace `omron3h`, master, старт HEAD `79b20ff`.
Реального станка нет: все проверки — только против `MockPlc(dynamic)` по loopback-сокету.

### Решения (открытые вопросы закрыты исполнителем)

1. **`ScreenSource::Live { poller: Arc<PlcPoller> }`** (шаг 1 протокола): `Arc<PlcPoller>`
   — `PlcPoller` Send+Sync (внутри `mpsc::Sender` + `Arc<RwLock<SharedState>>` + `JoinHandle`),
   поэтому годится в ресурс Bevy; UI-поток на каждый кадр берёт `poller.snapshot()`
   (чтение `RwLock` без блокировок в кадре) и строит модель. `Static` забоксен
   (`Box<OtomatikModel>`) — иначе `clippy::large_enum_variant` (модель ≥ 232 B против
   8 B у `Live`). `ScreenSource::model()` теперь возвращает владеющий `OtomatikModel`
   (для `Live` — сборка из снимка, для `Static` — копия); добавлены `plc_status()` /
   `plc_rtt()` (`Option`, только у `Live`).
2. **Склейка `model_from_snapshot(&PlcSnapshot) -> OtomatikModel`** — в `cnc-hmi`
   (`otomatik_screen.rs`): `cnc-model` не знает про сеть, `cnc-plc` — про модель;
   Option-блоки передаются в `OtomatikModel::from_plc` как есть, `None` → дефолты
   (UI не падает до первого полного снимка). Юнит-тесты: all-None / partial / full.
3. **CLI `cnc-hmi`** (шаг 1): `--mock [<addr:port>]` (без адреса — in-process
   `MockPlc` dynamic на `127.0.0.1:0`; с адресом — внешний `mock-plc`), `--addr <ip:port>`
   (реальный ПЛК; в тестах не используется), без флагов — попытка подключения к
   configured-адресу (`PlcConfig::default`, NX102 `192.168.250.1:44818`).
   In-process `MockPlc` держится в `main()` до выхода из приложения; poller стартует
   с `set_screen(PollScreen::Auto)`; `read_only = true` (правило 8 `AGENTS.md`).
   Парсинг — ручной (`std::env::args`, стиль бинарника `mock-plc`), без clap.
4. **Индикатор связи** (шаг 1): точка + короткий текст в строке статуса
   (`LINK_DOT_X/Y`, `LINK_TEXT_X`): цвет по `PlcStatus` (Connected — зелёный,
   Connecting — золотой, Disconnected — серый, Error — красный) + RTT-средний
   (RttStats.avg_ms) когда есть замеры; текст обрезается до 20 символов с «…».
   Для `Static` индикатор не рисуется. Чтобы освободить место под индикатор
   (не наезжать на кнопку «Menü» при x=946), «Sayaç»/«Toplam»/«Çevrim» сдвинуты
   влево (520/640/770 → 470/585/700). Флаг скрытия не добавлен: в статическом
   режиме индикатор и так отсутствует (решение зафиксировано здесь).
5. **Расширения `cnc-plc` (обратно-совместимые)**:
   - `SharedState.rtt: RttStats` + `PlcPoller::rtt()` — замер на каждый успешный
     быстрый цикл (`observe_rtt`); нужен индикатору (RTT в снимке не хранится);
   - `MockPlc`: счётчик сервисов записи `write_requests()` (`0x4D`/`0x53` —
     инкремент; чтения не затрагивают) — для read-only-проверки (шаг 3).
6. **Harness (шаг 2)** — выбран интеграционный тест
   `crates/cnc-hmi/tests/otomatik_animation_harness.rs` (а не бинарь: прогоняется
   гейтом `cargo test`; последовательность кадров печатается в stdout, видно с
   `--nocapture`):
   - `anim_harness_live_animation_moves_over_loopback_socket`: MockPlc(dynamic) +
     `PlcPoller` + `ScreenSource::Live`; кадры (100 мс) до инвариантов:
     `active_row` ≥ 2 разных значения, `axis0_pos` менялся, `adim` переключался;
     два независимых прогона (повторяемость поведения);
   - `anim_harness_sequence_reproducible`: фиксированная последовательность
     запросов (BukumData один раз + 9 запросов/кадр × 10 кадров: AktifAdim,
     Adim_Bukum, Selections, AxisStatus×2, ParSettings×4) к двум свежим
     динамическим мокам → идентичные последовательности кадров
     (детерминизм расписания TASK11 — без wall-clock);
   - `read_only_live_session_sends_no_write_requests`: живая сессия
     (подключение + экран Auto + 1.5 с опроса) → `mock.write_requests() == 0`.
7. **Детерминизм живого прогона**: живые тесты assertions'ами-инвариантами
   (устойчивы к таймингам потоков), строгая повторяемость последовательности
   доказана replay-тестом (одинаковая последовательность запросов → одинаковые
   кадры); расписание мока зависит только от номера запроса (TASK11).
8. **Конфликт импортов** в `main.rs`: `bevy::prelude::*` даёт свой `ContextExt`
   (E0034 с `anyhow::Context`) — вызовы `anyhow::Context::context/with_context`
   fully-qualified, без trait-импорта.
9. **Визуальная проверка** (приёмка п.1): на X11-дисплее (`DISPLAY=:0`) запущен
   `cnc-hmi --mock`, клик XTEST по «Otomatik Çalışma» → экран Otomatik в live-
   режиме: активная строка подсвечена лаймом и шагает, позиции/скорости осей
   меняются, кнопки по read-back (`Adim_Bukum`/`Selections`), индикатор
   «Connected, RTT 0.1ms». Артефакт: `agents/TASK13/otomatik_live_screenshot.png`.
   Заметка: скорости осей в моке клампятся до 100% (базы `ParSettings(a,0)` по
   формуле `i*0.125+1` очень малы) — это данные мока, не ошибка модели.

### Результаты гейтов

- `cargo test`: **168 passed, 0 failed** (было 158; +10: юнит cnc-plc +1,
  интеграционный cnc-plc +1, юнит cnc-hmi +5, интеграционный harness +3);
- `cargo clippy --all-targets -- -D warnings`: чисто;
- `cargo fmt --all -- --check`: чисто.

### Коммит

- код+протокол: см. хэш в разделе «Итог» (внесён follow-up-коммитом «TASK13:
  протокол — хэш коммита», как в TASK12);
- stage: `crates/` (изменённые), `agents/TASK13/` и `Cargo.lock` (следствие
  новой зависимости `cnc-hmi → cnc-plc`; в TASK12 `Cargo.lock` коммитился
  вместе с кодом — иначе репозиторий остался бы с dirty `Cargo.lock`);
- push НЕ выполнялся (по правилу таска).

### Открытые вопросы

Блокирующих нет. Зафиксировано: запись в ПЛК (включая Reset) в TASK13 НЕТ —
только чтение (правило 8); write-сервисы мока остаются неподдержанными (0x08).

## Итог

- [x] экран Otomatik в live-режиме (`--mock`) получает данные по сокету от
      MockPlc и анимируется (таблица/оси/кнопки меняются) — интеграционный
      тест по loopback-сокету + визуальный скриншот (live-режим, индикатор
      «Connected, RTT …ms», активная строка/оси/кнопки из снимка);
- [x] harness печатает наблюдаемую последовательность кадров
      `(tick, active_row, axis0_pos, adim)` в stdout (`--nocapture`) и фиксирует
      сдвиг активной строки/осей/кнопок assertions'ами;
- [x] индикатор связи виден (Connected/Connecting/Disconnected/Error + RTT);
      чтение-only: счётчик записей MockPlc = 0 за живую сессию;
- [x] тесты Шага 3 зелёные; гейты зелёные (168/168, clippy, fmt);
- [x] протокол заполнен; коммит без push.

Хэш коммита кода: `17f8263` («TASK13: анимация MockPlc→poller→UI + harness»);
протокол с хэшем — follow-up-коммит «TASK13: протокол — хэш коммита».
