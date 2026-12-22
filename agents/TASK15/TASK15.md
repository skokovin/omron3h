# TASK15 — Записи кнопок с предохранителями (write-path, против MockPlc)

## Контекст и решения

Кнопки экрана Otomatik пишут в ПЛК (оригинал FormOtomatik):
`Adim_Bukum` (Otomatik/Adım), `Selections[0..2]` (NC/Malafa/Mengene),
`AxisStatus[9][4] = 0` (Reset счётчика). Сейчас `cnc-plc` **строго READ-ONLY**
(нет кодов записи; `MockPlc` отвергает `0x4D`/`0x53` — тест
`unsupported_and_write_services_rejected`). **Реального станка нет** — весь
write-path проверяется против MockPlc (loopback), с опцией приёма записей.

Предохранители (решение пользователя: запись в ПЛК разрешена, но с
предохранителями внутри продукта): модальное подтверждение (по образцу
FormOnay), проверка режима/связи, verification read-back после записи,
журналирование в Log экрана.

## Правила

(как в TASK10; плюс: старые тесты отвержения записи остаются зелёными —
приём записей в MockPlc опционален (`MockOptions.accept_writes`, деф. `false`);
push не делать.)

## Задание

### Шаг 1. Write-код в cnc-plc

- `SERVICE_WRITE_TAG: u8 = 0x4D` (+ чанковый вариант `0x53`, если понадобится);
- `encode_write_tag_request(path, data)` — шапка `[0x4D, path_size, path, data]`
  (LREAL u8-блок по 8 B LE; BOOL — u8 0/1;INT — i16 LE);
- `parse_write_reply` — разбор ответа записи (general_status/additional);
- ошибки: маппинг статусов в `CipError` (в т.ч. `0x08` service not supported
  при `accept_writes=false` — старое поведение).

### Шаг 2. MockPlc: приём записей

- `MockOptions.accept_writes: bool` (деф. `false`); при `true` mock хранит
  записанные значения тегов (`AktifAdim`, `Adim_Bukum`, `Selections`,
  `AxisStatus[9][4]`) и **эхоит их при subsequent reads** — полный
  write→read-back цикл по настоящему сокету;
- тест отвержения записи при `accept_writes=false` остаётся без изменений.

### Шаг 3a. Полевой журнал (обязательно — станок в другой стране)

Станок недоступен по сети из этой машины: тестировать будет человек на месте
и присылать результаты обратно. Поэтому каждая запись/чтение-результат и
состояние связи пишутся в **файловый журнал** рядом с исполняемым файлом
(`field_log.txt`: timestamp, операция, тег, значение, результат, RTT; ротация
по размеру; включается флагом `--field-log [path]`). Журнал — единственный
канал обратной связи с полевым тестировщиком (см. TASK16).

### Шаг 3. UI: кнопки + предохранители (cnc-hmi)

- Кнопки нижней панели (TASK12/13) получают обработчики: состояние кнопки
  переключается **после read-back** (пишем → читаем → обновляем модель),
  локального «доверяй UI» нет (анти-pattern оригинала не переносим);
- Модальное подтверждение перед каждой записью (egui `Modal`-окно: «Записать
  Adim_Bukum = True?» — образ FormOnay); для Reset — отдельное подтверждение;
- предохранители: запись только при `PlcStatus::Connected`; при ошибке записи —
  откат отображаемого состояния к read-back + индикатор ошибки;
- журнал: каждая запись/чтение-результат в Debug-лог (не в UI).

### Шаг 4. Тесты (обязательно)

- Юнит: `encode_write_tag_request` для BOOL/LREAL/INT — байт-в-байт против
  эталонного паттерна (PCAP-формат); `parse_write_reply` OK/ошибка;
- Интеграционный: MockPlc(`accept_writes=true`) + poller/client: запись
  `Adim_Bukum=True` → subsequent read возвращает True; запись
  `Selections[0]` toggle → read-back; запись `AxisStatus[9][4]=0` → 0;
- Интеграционный: при `accept_writes=false` запись → `CipError` (статус 0x08);
- Юнит (cnc-hmi): логика предохранителя (запись только при Connected;
  подтверждение отменяет запись) — чистая функция, тестируется без UI.

### Шаг 5. Протокол и коммит

Log + Итог; коммит «TASK15: write-path кнопок с предохранителями (MockPlc)».

## Приёмка

- [ ] write-код в cnc-plc + MockPlc `accept_writes` + write→read-back тесты;
- [ ] старые тесты (включая отвержение записи) зелёные;
- [ ] UI: подтверждения, read-back-состояние, предохранители Connected;
- [ ] полевой журнал (`--field-log`) пишет все операции и состояние связи;
- [ ] гейты зелёные; протокол; коммит без push.

## Log

Ход выполнения (исполнитель):

1. **Формат `0x4D` подтверждён байт-в-байт по PCAP** (`omron_test/agents/PCAP/
   enip_raw.txt`, read-only): запрос = `4D <path_words u8> <path> <data_type
   u16 LE> <0001 u16 LE> <value>`; примеры — `StartEN_psw` (BOOL):
   `4D07 910B "StartEN_psw" 00 C100 0100 0100` (BOOL на проводе — 2 байта),
   `gun` (LREAL): `4D03 9103 "gun" 00 CB00 0100 <8 B f64 LE>`, элемент
   `BukumData[0][0]`: `4D08 9109 "BukumData" 00 2800 2800 CB00 0100 <8 B>`.
   Успешный ответ = `CD 00 00 00` (4 B; 1178 вхождений в дампе). Слово
   `01 00` после типа — число элементов (поэлементная запись всегда 1).
2. **VB-семантика кнопок** (`VB_PROTOCOL_MAP.md` / FormOtomatik.vb):
   Otomatik → `Adim_Bukum=False` (:404), Adım → `True` (:409),
   NC/Malafa/Mengene → toggle `Selections[0..2]` (:417/:431/:443),
   Reset → `AxisStatus[9][4]=0` (:450-453).
3. **Решения по реализации**:
   - `0x53` (чанковая запись) не принимается никогда даже при `accept_writes`
     — формат не подтверждён PCAP; ответ `0x08` (тест зафиксирован);
   - `MockDb` изменчивость: `written: Mutex<WrittenState>` (скаляры + ячейки
     2D-массивов) — записанные значения переопределяют базовые и динамическое
     расписание; однопоточный accept-loop не тронут, детерминизм сценариев
     TASK11 сохранён (тест `written_values_override_dynamic_schedule`);
   - запись `Selections[i]` — read-modify-write бита маски `BOOL[32]`
     (остальные биты сохраняются);
   - HMI write-path — ОТДЕЛЬНОЕ CIP-соединение (`EipClient` из
     `PlcPoller::config()`); поллер остаётся строго READ-ONLY (правило 8);
   - `WriteError` — ручной `Display`/`std::error::Error` без `thiserror`
     (зависимости крейта не менялись);
   - in-process `--mock` в cnc-hmi получил `accept_writes: true` (локальная
     отладка write-path); внешний `mock-plc` — флаг `--accept-writes`;
     дефолт `MockOptions::accept_writes = false` сохранён;
   - откат UI: снимок кнопок (`capture_snapshot`) до записи; при ошибке
     read-back/отказе ПЛК состояние восстанавливается на кадр (`restore_
     snapshot`) + запись ROLLBACK в журнал;
   - полевой журнал: открытие файла на каждую запись (ошибки IO не роняют
     UI), ротация `field_log.txt` → `.1`…`.3` при 1 MiB; timestamp UTC
     `YYYY-MM-DDTHH:MM:SS.mmm` без chrono (алгоритм civil-from-days,
     проверен на 1970-01-01/2000-01-01/2026-12-22);
   - формат строки: `timestamp | OP | tag | value | result [| rtt=Xms]`;
     операции: WRITE/READ/CONNECT/DISCONNECT/STATUS/REJECT/CANCEL/ROLLBACK/
     INFO; логируется ВСЁ, включая смены состояния связи (на любом экране);
   - подтверждение — egui `Modal` («Записать»/«Отмена»), аналог FormOnay;
     для Static-источника (демо/тесты/harness) клики только логируются
     (поведение TASK13 сохранено).
4. **Расхождение коммита**: в файле таска (шаг 5) указан коммит «TASK15:
   write-path кнопок с предохранителями (MockPlc)»; пользователь задал
   точный текст «TASK15: write-path 0x4D + предохранители + полевой журнал» —
   использован текст пользователя (позже и конкретнее).
5. **Гейты** (итог): `cargo test --workspace` — 215 passed / 0 failed
   (196 существующих + 19 новых: cnc-plc юнит +7, интеграционные +3,
   cnc-hmi write_path юнит +8, smoke модала +1); `cargo clippy --all-targets
   -- -D warnings` — чисто; `cargo fmt --all -- --check` — чисто.
   Старые тесты отвержения записи (`unsupported_and_write_services_rejected`,
   `mockplc_write_counter_zero_for_reads_and_counts_writes`,
   `poller_read_only_false_is_writes_disabled`) — без изменений, зелёные.

## Итог

Write-path реализован и проверен против MockPlc (реального станка нет):

- **cnc-plc**: сервис `0x4D` (`SERVICE_WRITE_TAG`, `WriteValue`,
  `encode_write_tag_request` — байт-в-байт PCAP, `parse_write_reply`,
  `write_tag`); `MockOptions.accept_writes` (деф. `false` — старый ответ
  `0x08` сохранён) с хранением и эхоированием записанных тегов; флаг
  `--accept-writes` в `mock-plc`; поллер по-прежнему READ-ONLY +
  `PlcPoller::config()` для write-path.
- **cnc-hmi**: модуль `write_path` — предохранители (запись только при
  `Connected`, модальное подтверждение, read-back со сверкой, откат
  UI-состояния) + IO-исполнитель + полевой журнал `--field-log [path]`
  (дефолт `field_log.txt` рядом с exe, ротация, все операции + состояние
  связи); кнопки Otomatik/Adım/NC/Malafa/Mengene/Reset экрана Otomatik
  ведут через подтверждение → запись → read-back → журнал.
- **Тесты**: 19 новых (формат 0x4D против PCAP; write→read-back по
  loopback для всех целей кнопок; отвержение `0x08` без `accept_writes`;
  read-only сессия — 0 записей за N кадров; логика предохранителей/
  подтверждения/отката; формат и ротация журнала). Workspace: 215/215.
- Гейты зелёные; коммит локальный, без push.
