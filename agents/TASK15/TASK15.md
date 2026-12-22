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
- [ ] гейты зелёные; протокол; коммит без push.

## Log

(заполняет исполнитель)

## Итог

(заполняет исполнитель)
