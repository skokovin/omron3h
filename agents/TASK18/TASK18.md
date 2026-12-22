# TASK18 — Полевой прогон: сетевой каптур (pktmon) + StartEN_psw + готовность бандла

## Сценарий (решение пользователя 2026-12-23)

Станок за границей; человек на месте: запускает программу → выбирает рецепт →
«Makineye Yükle» → жмёт физический Start → станок гнёт. Программа обязана
записать ВСЕ логи (field_log.txt) и ЗАХВАТИТЬ СЕТЬ, чтобы дома дебажить.

## Решение по каптуре (2026-12-23, пользователь)

«мы уже делали каптуре здесь (omron_test). сделай так же» → каптур НЕ внутри
приложения, а системным скриптом `CAPTURE.bat` по образцу
`omron_test/CAPTURE_VB.bat` (TASK6B): pktmon с фильтром на IP ПЛК:44818 →
`nx102_capture.etl` → `pktmon etl2pcap` → `nx102_capture.pcapng`; снимок
окружения `env_info.txt`; fallback `netsh trace`; проверка прав администратора;
двуязычные инструкции. Этот подход уже проверен в TASK6B (реальный трафик NX102
разобран в agents/PCAP/PCAP_SUMMARY.md) — в omron3h повторяется 1-в-1,
адаптация: IP ПЛК параметром (`%1`, дефолт 192.168.250.1), текст инструкций
под новый сценарий (рецепт → старт → гибка).

## StartEN_psw=1 при старте (нужно для «станок начнёт гнуть»)

VB FormMain.vb:36 — при загрузке формы `NxCompolet1.WriteVariable("StartEN_psw", 1)`
(и повтор :291). Без этого флага лестница ПЛК не разрешает пуск. В omron3h
write-path есть, но автоматической записи этого флага нет. Добавляем:
`write_path::write_start_en_psw(config, log)` — отдельное CIP-соединение
(поллер остаётся READ-ONLY), запись BOOL=1 + read-back, строка в field_log.
Вызывается из main.rs ТОЛЬКО при `--field-write` (read-only не трогает).
Это системный флаг, а не действие оператора → пишется автоматически, без
модального подтверждения (решение зафиксировано здесь).

## Что уже есть

- `--field-log` (FieldLog, TASK15/16), read-only по умолчанию + `--field-write`;
- загрузка рецепта «Makineye Yükle» (TASK17, под `--field-write`);
- `write_path::execute_button_write` — образец IO-исполнителя записи;
- бандл `scripts/field_bundle.sh` + чек-лист + README (TASK16).

## Задание

### Шаг 1. `scripts/CAPTURE.bat` (по образцу omron_test/CAPTURE_VB.bat)
- `%1` — IP ПЛК (дефолт 192.168.250.1), порт жёстко 44818;
- env_info.txt (ver, ipconfig /all, arp -a, route print);
- проверка админ-прав (net session) сдвуязычный-ошибкой;
- pktmon filter add nx102 -i <IP> -p 44818 → start --capture --pkt-size 0
  --file-name nx102_capture.etl → pause → stop → etl2pcap → nx102_capture.pcapng;
- fallback netsh trace (если pktmon нет);
- инструкции под сценарий: каптур запустить ДО приложения; во время прогона
  (рецепт → Makineye Yükle → физический Start → гибка) каптурить ~60 с;
  по завершении — прислать env_info.txt + nx102_capture.pcapng.

### Шаг 2. `write_start_en_psw` (cnc-hmi/write_path.rs) + вызов в main.rs
- запись StartEN_psw=1 + read-back, лог WRITE|StartEN_psw|1|OK|rtt;
- вызов в main.rs при cli.field_write до запуска Bevy (блокирующий, таймауты
  из PlcConfig); ошибка — WARNING в stdout, приложение НЕ падает;
- read-only: не писать (гейт в main.rs).

### Шаг 3. Бандл + доки
- field_bundle.sh: копировать CAPTURE.bat в бандл;
- FIELD_README.md: состав поставки (+CAPTURE.bat), раздел «Полевой прогон
  с сетевым каптуром», StartEN_psw в описании --field-write, «Что присылать»
  (+env_info.txt, nx102_capture.pcapng);
- FIELD_TEST_CHECKLIST.md: шаг прогона с каптуром; исправить устаревшее
  «окно 1024×729 без рамки» (теперь 3072×2187, ресайз).

### Шаг 4. Тесты
- интеграционный: MockPlc (accept_writes) + write_start_en_psw → Ok,
  read-back из мока = true;
- юнит: строка журнала WRITE|StartEN_psw|1|OK;
- все существующие тесты зелёные.

## Гейты и коммит
cargo test / clippy --all-targets -- -D warnings / fmt — зелёные;
пересобрать exe (build_win.sh) и пересобрать бандл field_bundle.sh;
коммит «TASK18: полевой прогон — каптур pktmon (CAPTURE.bat) + StartEN_psw + бандл»,
push НЕ делать; Log + Итог в этом файле.

## Log
- 2026-12-23: протокол составлен; агент TASK18 (первая редакция — in-app
  capture sink) отменён пользователем в пользу подхода omron_test (pktmon bat);
  протокол переписан.
- 2026-12-23: реализация. `scripts/CAPTURE.bat` (ASCII + CRLF, IP-параметр
  `%1`, дефолт 192.168.250.1); `write_path::write_start_en_psw` + вызов в
  main.rs под `--field-write`; тег `TAG_START_EN_PSW` добавлен в `tags.rs`
  и в БД MockPlc (скаляр BOOL, иначе mock отклонял запись 0x05 — тег был
  только в карте метаданных); тесты: интеграционный (MockPlc + запись +
  read-back + журнал) и полевого бандла (CAPTURE.bat в архиве).
- 2026-12-23: гейты — 270 тестов ok (17 сьют), clippy -D warnings чисто,
  fmt OK. Smoke `--mock --field-write`: `[App] StartEN_psw=1 записан
  (10.2ms)`. Кросс-сборка xwin успешна (exe 100 MB), бандл пересобран
  (dist/cnc-hmi-field.zip, 31.9 MB, 96 файлов: exe + CAPTURE.bat + assets +
  recipes + доки).

## Итог
- Каптур сети — системный `CAPTURE.bat` по образцу omron_test TASK6B
  (pktmon → nx102_capture.pcapng + env_info.txt, fallback netsh, admin-check,
 двуязычные инструкции под сценарий «рецепт → Makineye Yükle → физический Start →
  гибка»); внутри приложения капtura НЕ добавлена (решение пользователя).
- `StartEN_psw=1` пишется автоматически при старте только под `--field-write`
  (аналог VB FormMain.vb:36); read-only не трогает; ошибка — WARNING, не падение.
- MockPlc научён хранить/принимать запись `StartEN_psw` (BOOL-скаляр).
- Бандл `dist/cnc-hmi-field.zip` готов к отправке; чек-лист получил шаг 4c
  (полный прогон с каптуром) и исправлен устаревший размер окна (3072×2187).
- Коммит: TASK18 (push не делался — нет креденшелов).