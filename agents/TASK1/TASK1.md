# TASK1 — workspace `omron3h`, допроверка PCAP/рецептов и READ-ONLY крейт `cnc-plc` с `mock-plc`

## Контекст
Новый проект `/home/user1/rustprojects/omron3h` создан для переноса старого VB.NET HMI
(`217 CNC32R3_5x_NX1_VB`) на Rust под Linux Mint (`egui` + `wgpu`) с прямой работой
с Omron NX102-1200 (rev 2.9, `192.168.250.1:44818`) без DLL Omron и без сторонних
Rockwell-ориентированных CIP-крейтов.

Строго соблюдать `AGENTS.md`:
- `#![forbid(unsafe_code)]`, без паник (`unwrap`/`expect` только в тестах);
- `thiserror = "2"` в библиотеке, `anyhow = "1"` в бинарниках/тестах, `Result` + `?`;
- **правило 8: строго READ-ONLY** — НИКАКИХ сервисов записи CIP (`0x4D`/`0x53`) в этом таске;
- `/home/user1/rustprojects/omron_test`, `/home/user1/omron/machine` и
  `/home/user1/omron/217 CNC32R3_5x_NX1_VB` — строго READ-ONLY;
- протокол и вспомогательные файлы хранить в `./agents/TASK1/`;
- `nalgebra` в `cnc-plc` не нужен (появится позже в `cnc-geom`/`cnc-model`).

## Шаг 0 — локальная допроверка фактов (READ-ONLY) и копия доков в `./docs/`
1. По `/home/user1/rustprojects/omron_test/agents/PCAP/pairs.json` (или `enip_raw.txt`,
   без вывода всего файла) проверить и записать в `## Log`:
   - несут ли continuation-чанки (`offset > 0`) ответа на `0x4C + 80 03` 2-байтный
     `data_type` (`CB 00`) сразу после `CC 00 00 00` (и есть ли там поля `pathsize + path` —
     по длинам 498/314/130/134/254 их быть не должно);
   - точные байты запроса/ответа `0x4B` (проверить выравнивание имени нечётной длины,
     например `"StartEN_psw"` = 11 B);
   - подтвердить по `pairs.json` кодирование `0x4D` (для будущей документации, **код записи
     не писать!**): `StartEN_psw`, `gun` (= 111.0?), `ay` (= 222.0?), `bugun` (тип `0x000A`,
     8 байт — сверить с Unix-эпохой/локальным временем).
2. По `/home/user1/omron/machine/Rolling/Recipe/Recipe hakkı/` проверить 17 строк `delme`:
   какой hex-opcode реально лежит в файлах — `0002` или `0004` (устранить противоречие
   §2.3 vs §2.4–§2.5 в `RECIPE_FORMATS.md`).
3. Скопировать три отчёта из `omron_test/agents/` в `./docs/`:
   - `TASK4/VB_PROTOCOL_MAP.md` -> `./docs/VB_PROTOCOL_MAP.md`
   - `TASK5/RECIPE_FORMATS.md` -> `./docs/RECIPE_FORMATS.md`
   - `PCAP/PCAP_SUMMARY.md` -> `./docs/PCAP_SUMMARY.md`
   В конце скопированных файлов (отдельным блоком `## Уточнения по TASK1 (omron3h)`)
   зафиксировать подтверждённые правки: `BukumData = 50×20` (8000 B), `ParSettings = 10×20`
   (1600 B), `BOOL[32]` = `u32 LE` bitmask, отсутствие `path` в ответе `0xCC`,
   отсутствие `marker u16` в `0x4D` (это `data_type`), формула `Settings` `4000 + k*20 + j + 1`,
   реальный opcode `delme` в `Recipe hakkı`.

## Шаг 1 — превратить корень `omron3h` в Cargo workspace
- Перевести корневой `Cargo.toml` в `[workspace]` (`resolver = "2"`,
  `members = ["crates/cnc-plc"]`, `[workspace.package]` edition `"2021"`, version `"0.1.0"`,
  `[workspace.dependencies]` `thiserror = "2"`, `anyhow = "1"`).
- Удалить стартовую заглушку `src/main.rs` (и пустой `src/`).
- Другие крейты (`cnc-model`, `cnc-geom`, `cnc-hmi`) пока не создавать — добавим их в
  следующих тасках.

## Шаг 2 — реализовать `crates/cnc-plc` (порт из `omron_test` + `80 03` + поллер)
Опираться на `/home/user1/rustprojects/omron_test/src/{eip,cip}.rs` (не менять оригинал!).
В коде крейта: `#![forbid(unsafe_code)]`, без `0x4D`/`0x53`, без мёртвого кода `0x52`
(NX102-1200 rev 2.9 возвращает на `0x52` статус `0x08` Service not supported).

### 2.1 `src/eip.rs`
- `EncapsulationHeader` (24 B LE), `ListIdentity (0x0063)` (CIP Vol. 2 CPF `0x000C` —
  уже проверено на живом NX102-1200), `RegisterSession (0x0065)`, `UnregisterSession (0x0066)`
  (без чтения ответа, `ConnectionReset`/`BrokenPipe` -> `Ok(())`), `SendRRData (0x006F)`
  (8 B тело: `interface_handle` + `timeout` + `item_count`; поддержка опционального `timeout`).
- Автоинкрементный **`sender_context: u64`** (LE, пишется в заголовок `12..20`, сверяется эхо
  в ответе — несовпадение -> ошибка `EipError::ContextMismatch`).
- Таймауты подключения/чтения/записи настраиваемые (по умолчанию `connect = 3s`, `io = 2s`).
- Сохранение `last_tx_frame` / `last_rx_frame` для диагностики.

### 2.2 `src/cip.rs`
- Сегменты пути:
  - `0x91` ANSI Extended Symbolic (выравнивание нулём при нечётной длине);
  - `0x28` / `0x29` Element ID (8/16-битный индекс `[i][j]`);
  - **`0x80 0x03`** (проверено по `PCAP_SUMMARY.md`):
    `[0x80, 0x03, offset_u32_le (4 B), chunk_len_u16_le (2 B)]`.
- Запрос чтения чанком:
  `4C <path_words> 91 <len> <name> [00] 80 03 <off u32 LE> <chunk u16 LE> 01 00`
  (проверка из дампа: `AxisStatus` -> `path_words=0x0A`, `ParSettings` -> `0x0B`,
  `BukumData` -> `0x0A`, `Settings` -> `0x09`).
- `read_bytes_chunked(client, name, total_bytes, chunk_size)` (`DEFAULT_CHUNK_SIZE = 492`):
  - читает `offset = 0, 492, 984, ...`, последний чанк = `min(chunk_size, total_bytes - offset)`;
  - **обязательно сначала склеивает все сырые байты** (`492` не кратно `8` — режет `LREAL`
    посреди `f64`!), проверяет итоговую длину == `total_bytes`, и только потом декодирует;
  - снятие 2-байтового `data_type` на continuation-чанках реализовать строго по факту Шага 0;
  - защита от пустого ответа и превышения лимита чанков.
- `read_tag_element(client, name, indices)` (для точечных `[i][j]`, `0x91 + 0x28/0x29`, `count=1`).
- `read_tag_scalar(client, name)` (`0x4C`, `count=1`, без индексов).
- `read_tag_metadata(client, name)` (сервис `0x4B`:
  `4B 02 20 6A 24 00 <len u16 LE> <name>` — по формату из Шага 0).
- Типы `CipDataType`: `Bool (0x00C1)`, `Sint (0x00C2)`, `Int (0x00C3)`, `Dint (0x00C4)`,
  `Udint (0x00C8)`, `Real (0x00CA)`, `Lreal (0x00CB)`, `Word (0x00D2)`, `Unknown(u16)`.
- Декодеры:
  - `decode_scalar_bool` (2 B `BOOL` вроде `Adim_Bukum`: `bytes[0] != 0`);
  - **`decode_bool32_mask`** (`BOOL[32]` вроде `Selections`/`ParSelections`/`ManualAxis`:
    4 B LE `u32` -> `[bool; 32]`, бит `i` = `(mask >> i) & 1 != 0`);
  - `decode_lreal_slice`, `decode_int_slice`, `decode_dint_slice`, `decode_sint_slice`,
    `decode_real_slice`, `decode_word_slice`, `decode_udint_slice` (с проверкой кратности).

### 2.3 `src/tags.rs`
Константы размеров и тегов (без бизнес-логики `cnc-model`):
- `AxisStatus`: `10 × 10` `LREAL` = `800 B` (2 чанка: `492 + 308`);
- `ParSettings`: `10 × 20` `LREAL` = `1600 B` (4 чанка);
- `Settings`: `20 × 20` `LREAL` = `3200 B` (7 чанков);
- `BukumData`: `50 × 20` `LREAL` = `8000 B` (17 чанков);
- `ManualSettings`: размер задаётся через конфиг (`rows`, `cols`; дефолт `32 × 5 = 1280 B`,
  запасной кандидат `33 × 6 = 1584 B` — пока не подтверждён в PCAP);
- `Selections`, `ParSelections`, `ManualAxis`: `BOOL[32]` (`[bool; 32]`, 4 B);
- 14 скаляров: `AktifAdim` (`INT`), `Adim_Bukum` (`BOOL`), `ToplamBoruBoyu` (`LREAL`),
  `CarpmaDurum` (`LREAL`), `NX_INPUT_W0`/`NX_OUTPUT_W0` (`WORD`),
  `Araba_Inputs`/`Rotasyon_Inputs`/`Kafa_S_S_Inputs`/`Kafa_Y_A_Inputs` (`UDINT`),
  `Araba_Outputs`/`Rotasyon_Outputs`/`Kafa_S_S_Outputs`/`Kafa_Y_A_Outputs` (`UDINT`).
  (Не включать `gun`/`ay`/`yil`/`bugun`.)
- Структура `PlcSnapshot` (с сырыми массивами, `Option<...>` для непрочитанных блоков,
  timestamp обновления) + `PollScreen` (`Idle`, `Auto`, `Program`, `Manual`, `Settings`,
  `Params`, `IoMonitor`) + `PlcStatus` (`Disconnected`, `Connecting`, `Connected { identity, session }`,
  `Error(String)`) + `RttStats`.

### 2.4 `src/poller.rs`
- `PlcConfig`: `ip`, `port`, `connect_timeout`, `io_timeout`, `use_metadata_probe: bool`
  (дефолт `false`), `manual_settings_dims: (usize, usize)` (дефолт `(32, 5)`),
  `read_only: bool` (дефолт `true`; в `TASK1` при `read_only == false` возвращать
  `PlcError::WritesDisabled`).
- Фоновый поток на `std::thread` (без `tokio`):
  - автопереподключение с backoff (например, `250 ms` -> `500 ms` -> `1s` -> `2s`);
  - команда смены активного экрана `PollScreen` и разового запроса обновления массива
    (например, `RefreshAll` / `RefreshBukumData`) через `std::sync::mpsc`;
  - приоритизированный опрос (НЕ молотить `BukumData` каждые 100 мс как VB!):
    - быстрый цикл (~100 мс): `AxisStatus` + (на `Auto`/`Idle`) `AktifAdim`, `Adim_Bukum`;
    - при переходе на экран или по редкому/событийному триггеру: `BukumData` (`Program`/`Auto`),
      `Settings` + `Selections` (`Settings`/`Auto`), `ParSettings` + `ParSelections` (`Params`),
      `ManualSettings` + `ManualAxis` (`Manual`), `ToplamBoruBoyu` + `CarpmaDurum` (`Program`),
      I/O `WORD`/`UDINT` (`IoMonitor`).
  - потокобезопасное чтение последнего снимка (Arc<RwLock<SharedState>>) и корректная
    остановка по `Shutdown` / `Drop` (с отправкой `UnregisterSession`).

### 2.5 `src/mock_plc.rs` + бинарник `src/bin/mock-plc.rs`
Лёгкий локальный имитатор Omron `NX102-1200` (rev 2.9) на `std::net::TcpListener`:
- Для тестов: запуск на `127.0.0.1:0` с возвратом `SocketAddr` и остановкой.
- Бинарник `mock-plc`: CLI `--bind` (дефолт `127.0.0.1:14481`).
- Поддерживает: `ListIdentity (0x0063)` (50 B ответ, `"NX102-1200"` rev 2.9),
  `RegisterSession (0x0065)`, `UnregisterSession (0x0066)` (без ответа), эхо `sender_context`,
  `SendRRData (0x006F)`:
  - `0x4B`: возвращает метаданные (`NN` из `PCAP_SUMMARY.md`), для `yil` возвращает `0x05`;
  - `0x4C + 80 03`: режет сырые байты массивов (`AxisStatus` 800 B, `ParSettings` 1600 B,
    `Settings` 3200 B, `BukumData` 8000 B, `ManualSettings` 1280 B) точно по `offset`/`chunk`
    (включая разрез `LREAL` на границе 492 B!); опционально флаг `require_metadata` для теста `0x4B`;
  - `0x4C + 0x91 + 0x28`: одиночные `[i][j]`, ошибка `0x05` при выходе за границы
    (например, `ParSettings[10][15]`, `BukumData[50][0]`, `AxisStatus[10][0]`, `Settings[20][0]`),
    ошибка `0x05` на скобочное имя;
  - `0x4C` без индекса: `0x11` на 2D-массивах, 4 B `u32` на `BOOL[32]`
    (`Selections = 0x008002AE`), все 14 скаляров (значения из живого `probe_log`:
    `AxisStatus[0][0] = 2800.001008893298`, `Settings[0][0] = 411.95`, `ParSettings[0][0] = 749.0`,
    `ManualSettings[0][0] = 130.0`, `BukumData[0][0] = 1.0`, `ToplamBoruBoyu = 3889.9541993333332`,
    `NX_INPUT_W0 = 0x6B62`, `Rotasyon_Inputs = 0x01200000`, `Kafa_S_S_Inputs = 0x015C0000`,
    `Kafa_Y_A_Inputs = 0x017B0000`, `Rotasyon_Outputs = 0x00010000`,
    `Kafa_S_S_Outputs = 0x00040000`, `Kafa_Y_A_Outputs = 0x00020000`);
  - `0x52` -> `0x08` (Service not supported);
  - любые `0x4D`/`0x53` -> `0x08` (запись не поддерживается).

### 2.6 Бинарник `src/bin/cnc-plc-check.rs`
Строго READ-ONLY CLI-проверка поверх `cnc-plc` (`--ip`, `--port`, `--log`, `--probe-meta`):
1. `ListIdentity` + `RegisterSession`.
2. Читает `AxisStatus` (800 B), `ParSettings` (1600 B), `Settings` (3200 B), `BukumData` (8000 B)
   через `0x4C + 80 03` (если без `0x4B` вернулся статус ошибки — 1 повтор после `0x4B`,
   явно печатает в лог, понадобился ли `0x4B`).
3. Читает `Selections`, `ParSelections`, `ManualAxis` (по 4 B -> выводит список включённых битов).
4. Проверяет `ManualSettings`: `80 03` на `1280 B` (`32×5`), при ошибке `1584 B` (`33×6`),
   плюс точечные границы `[31][4]`, `[31][5]`, `[32][0]`, `[32][5]`.
5. Граничные проверки `AxisStatus[10][0]`, `ParSettings[10][0]`, `Settings[20][0]`,
   `BukumData[50][0]` (ожидаем `0x05`).
6. Все 14 скаляров (с выводом `WORD` в hex и `UDINT` в hex + `upper16`).
7. Бенчмарк RTT: `AxisStatus` ×20, `ParSettings` ×10, `Settings` ×10, `BukumData` ×10 (`min/avg/max` мс).
8. `UnregisterSession`. Лог дублируется в `stdout` и файл с `flush()`.

## Шаг 3 — тесты и приёмка
1. Юнит-тесты `eip.rs` (заголовок, `sender_context`, `ListIdentity` 50 B, `SendRRData` 8 B),
   `cip.rs` (байт-в-байт запросы `0x4C + 80 03` для `AxisStatus`/`ParSettings`/`Settings`/`BukumData`,
   `0x4B`, `decode_bool32_mask` на `AE 02 80 00` -> биты `[1, 2, 3, 5, 7, 9, 23]`,
   `decode_scalar_bool`, `decode_word_slice`, `decode_udint_slice`).
2. Интеграционные тесты против `mock_plc` на `127.0.0.1:0`:
   - чтение всех 4 массивов чанками 492 B с разрезом `LREAL` посередине — побитовая сверка `f64`;
   - сценарий `require_metadata = true` (проверка `0x4B` перед `80 03`);
   - граничный отказ `0x05`, отказ `0x52 -> 0x08`, `read_only = false -> WritesDisabled`;
   - работа фонового `PlcPoller`: смена `PollScreen`, обновление снимка, переподключение
     после разрыва, чистое завершение;
   - проверка запуска `cnc-plc-check` логики (вынесена в функцию крейта или вызвана против `mock_plc`).
3. Обязательные гейты (`AGENTS.md`):
   - `cargo fmt --all -- --check`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo test`
4. Записать результаты Шага 0, список файлов и вывод гейтов в `## Log`.
5. Коммит всего проекта (правило 9 `AGENTS.md`).

## Log

### 2026-12-22 — старт
Протокол TASK1 создан для нового проекта `omron3h`. Цель: допроверить детали `pairs.json`
и `Recipe hakkı`, скопировать документацию в `./docs/`, собрать Cargo workspace и
реализовать строго READ-ONLY крейт `cnc-plc` с `80 03`, `mock-plc` и `cnc-plc-check`.

### 2026-12-22 — Шаг 0: допроверка фактов (READ-ONLY) и копия доков
Подтверждено по `omron_test/agents/PCAP/{pairs.json,analysis.json,PCAP_SUMMARY.md}`:
- Ответ `0x4C + 80 03` (все чанки, включая continuation): `CC 00 00 00` + `data_type u16 LE`
  (`CB 00` для LREAL) + данные; поля `pathsize + path` отсутствуют (длина 498/314/130/134/254
  = 4 + 2 + chunk); `data_type` присутствует в КАЖДОМ чанке.
- Запрос `0x4B`: `4B 02 20 6A 24 00 <len u16 LE> <name>` — нечётные имена НЕ дополняются
  (проверено на `StartEN_psw`, 11 B). Ответ успешного тега: `CB 00 00 00 6B 00 NN 00 NN 00 00 00`
  (12 B, `NN` u16 LE дважды). Ответ для тега вне таблицы (`yil`, 383 запроса): `CB 00 05 00`
  (4 B, без данных) — подтверждено байт-в-байт из `analysis.json`.
- Кодирование `0x4D` (только документация, код записи НЕ написан): первое слово после пути —
  `data_type` (не marker); `gun` = 111.0 (`CB 00 01 00` + LE double `0x405BC00000000000`),
  `ay` = 222.0 (`0x406BC00000000000`), `StartEN_psw` = BOOL (`C1 00 01 00 01 00`),
  `bugun` — тип `0x000A`, 8 байт LE u64 = наносекунды от Unix epoch.
- `delme` в `Recipe hakkı`: opcode `0004` (17 строк), `0002` отсутствует; ветка VB `Case 2` —
  мёртвая (строки `0004` попадают в пустой `Case 4`). Счётчики opcode: `0001`×656, `0010`×212,
  `4010`×2 (аномалия).
- Типы с живого ПЛК (`probe_log`): `AktifAdim` = INT(0xC3), `Adim_Bukum` = BOOL(0xC1, ответ
  2 байта), `ToplamBoruBoyu`/`CarpmaDurum` = LREAL, `NX_INPUT_W0`/`NX_OUTPUT_W0` = 0x00D2,
  `*_Inputs`/`*_Outputs` = 0x00C8. Значения mock: `AxisStatus[0][0]` = 2800.001008893298,
  `Settings[0][0]` = 411.95, `ParSettings[0][0]` = 749.0, `ManualSettings[0][0]` = 130.0,
  `BukumData[0][0]` = 1.0, `ToplamBoruBoyu` = 3889.9541993333332, `NX_INPUT_W0` = 0x6B62,
  `Rotasyon_Inputs` = 0x01200000, `Kafa_S_S_Inputs` = 0x015C0000, `Kafa_Y_A_Inputs` = 0x017B0000,
  `Rotasyon_Outputs` = 0x00010000, `Kafa_S_S_Outputs` = 0x00040000, `Kafa_Y_A_Outputs` = 0x00020000,
  `Selections` = 0x008002AE; `AktifAdim` = 0, `Adim_Bukum` = false, `CarpmaDurum` = 0.0,
  `NX_OUTPUT_W0`/`Araba_Inputs`/`Araba_Outputs` = 0 (живые probe_log).
- NN-таблица метаданных: `StartEN_psw` 0x8E, `ParSettings` 0x63, `ParSelections` 0x18,
  `AxisStatus` 0x09, `BukumData` 0x15, `gun` 0x1F, `ay` 0x115, `bugun` 0x3E, `Settings` 0xDF,
  `Selections` 0xD1, `ToplamBoruBoyu` 0xE8, `CarpmaDurum` 0xBB.
Документация скопирована в `./docs/` (`VB_PROTOCOL_MAP.md`, `RECIPE_FORMATS.md`,
`PCAP_SUMMARY.md`) с блоком `## Уточнения по TASK1 (omron3h)`.

### 2026-12-22 — Шаг 1: Cargo workspace
Корневой `Cargo.toml` — `[workspace]` (resolver 2, members `["crates/cnc-plc"]`,
workspace.package edition 2021 / version 0.1.0, workspace.dependencies thiserror 2 / anyhow 1);
стартовый `src/`-заглушка удалена.

### 2026-12-22 — Шаг 2: крейт `cnc-plc` (строго READ-ONLY)
Файлы:
- `crates/cnc-plc/Cargo.toml` — бинарники `mock-plc`, `cnc-plc-check`;
- `src/lib.rs` — `#![forbid(unsafe_code)]`, модули + re-exports;
- `src/eip.rs` — `EncapsulationHeader` (24 B LE), ListIdentity/RegisterSession/
  UnregisterSession/SendRRData, автоинкрементный `sender_context: u64` с проверкой эха
  (`EipError::ContextMismatch`), настраиваемые таймауты (connect 3s / io 2s),
  `last_tx_frame`/`last_rx_frame`; разбор ListIdentity (CPF 0x000C, 50 B NX102-1200 rev 2.9);
- `src/cip.rs` — сегменты `0x91`/`0x28`/`0x29`/`0x80 0x03`, `build_read_chunked_request`
  (байт-в-байт из PCAP: `4C <pw> 91 <len> <name> [00] 80 03 <off u32 LE> <chunk u16 LE> 01 00`),
  `read_bytes_chunked` (492 B, склейка сырых байтов до декодирования — разрез LREAL на 492),
  `read_tag_element`/`read_tag_scalar`/`read_tag_metadata` (`0x4B`; ответ `CB 00 05 00` ->
  `InvalidFormat`), `parse_cip_reply` (стандартная раскладка, `pathsize = 0` у NX102),
  `CipDataType` (Bool/Sint/Int/Dint/Udint/Real/Lreal/Word/Unknown), декодеры
  (`decode_scalar_bool`, `decode_bool32_mask`, `decode_*_slice` с проверкой кратности);
- `src/tags.rs` — константы размеров (`AxisStatus` 10×10=800 B, `ParSettings` 10×20=1600 B,
  `Settings` 20×20=3200 B, `BukumData` 50×20=8000 B, `ManualSettings` конфиг 32×5=1280 B /
  кандидат 33×6=1584 B), имена тегов, `PlcSnapshot`, `PollScreen`, `PlcStatus`, `RttStats`;
- `src/poller.rs` — `PlcConfig` (validate; при `read_only == false` `start()` ->
  `PlcError::WritesDisabled`), фоновый поток: быстрый цикл 100 мс (`AxisStatus` + на
  `Auto`/`Idle` `AktifAdim`/`Adim_Bukum`), тяжёлые блоки по таблице экранов/триггерам
  (`SetScreen`/`RefreshAll`/`RefreshBukumData` через mpsc), backoff 250/500/1000/2000 мс,
  снимок под `Arc<RwLock<SharedState>>`, остановка по `Shutdown`/`Drop` с
  `UnregisterSession`;
- `src/mock_plc.rs` — имитатор NX102-1200: ListIdentity (50 B), RegisterSession,
  UnregisterSession (закрытие без ответа), эхо `sender_context`; `0x4B` (NN-таблица;
  неизвестный тег -> `CB 00 05 00`); `0x4C + 80 03` (точная нарезка, разрез LREAL на 492;
  опция `require_metadata` — чанк без `0x4B` в соединении -> 0x05); точечные `[i][j]`
  (границы -> 0x05); имя со скобками -> 0x05; 2D без индексов -> 0x11; скаляры/`BOOL[32]`
  из probe_log; `0x52` -> 0x08; `0x4D`/`0x53` -> 0x08 (запись не реализована);
- `src/check.rs` — логика `cnc-plc-check` как `run_check(&CheckOptions) -> CheckReport`
  (шаги 1–8 из ТЗ, включая повтор после `0x4B` при статус-ошибке чанка);
- `src/bin/mock-plc.rs` — CLI `--bind` (дефолт `127.0.0.1:14481`);
- `src/bin/cnc-plc-check.rs` — CLI `--ip/--port/--log/--probe-meta` (+ таймауты);
- `tests/integration.rs` — 10 интеграционных тестов против `MockPlc` на `127.0.0.1:0`.

Правило 8 соблюдено: кодов записи CIP (`0x4D`/`0x53`) в крейте нет; mock-plc их только
отвергает статусом `0x08`.

### 2026-12-22 — Шаг 3: тесты и гейты
Исправлены по ходу найденные баги: длина тела SendRRData (не учитывались 4 байта заголовка
элемента `0x00B2`); ручной разбор ответа `0x4B` (маркер `6B 00` — не `data_type`).

Результаты гейтов (rustc 1.100.1):
- `cargo fmt --all -- --check` — OK;
- `cargo clippy --all-targets -- -D warnings` — OK (0 warnings);
- `cargo test` — OK: 46 юнит-тестов (lib) + 10 интеграционных, 0 failed.
Smoke end-to-end: `mock-plc --bind 127.0.0.1:14482` + `cnc-plc-check --ip 127.0.0.1
--port 14482` — identity `NX102-1200 (rev 2.9)`, 14 скаляров, `ManualSettings` 32×5,
граничные проверки OK, 33 чанка, RTT BukumData avg ~0.37 мс.
