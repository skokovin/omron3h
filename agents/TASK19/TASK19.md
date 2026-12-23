# TASK19 — Инструкция техника (EN/TR) + лаунчер RUN_FIELD.bat + бандл

## Контекст (решения пользователя 2026-12-23)

Сценарий полевого прогона (пользователь):
1. техник запускает программу;
2. выбирает рецепт;
3. нажимает верхнюю кнопку Otomatik;
4. нажимает физическую кнопку «СТАРТ БЕНДИНГ» на станке — машина начинает гнуть.

При этих событиях программа должна собрать все логи и каптурить сеть от станка.

Решения по плану `o_c_omron/PLAN_TECHNICIAN_INSTRUCTION.md` (приняты пользователем):
- **D1** — шаг 2 включает «Makineye Yükle» (запись рецепта в ПЛК, `--field-write`);
- **D2** — про поведение станка неизвестно → в инструкции ОБА действия: открыть
  экран Otomatik («Otomatik Çalışma») → нажать кнопку «Otomatik» → подтвердить
  запись `Adim_Bukum=1` → проверить по панели станка режим «авто»;
- **D3** — лаунчер `RUN_FIELD.bat` в бандле (exe с готовыми флагами);
- **D4** — инструкции EN + TR полностью (RU-версия — для команды, в бандл не входит).

Каптур — системный `CAPTURE.bat` (TASK18, решение пользователя): запускается
ДО приложения, покрывает весь прогон, остановка после гибки (~60 с).

## Что сделано

### Шаг 1. `scripts/RUN_FIELD.bat`
ASCII + CRLF (как CAPTURE.bat): `cd /d "%~dp0"` → проверка наличия
`cnc-hmi.exe` → запуск `cnc-hmi.exe --field-write --field-log field_log.txt`
→ по завершении сообщение + `pause`. Ошибки и пояснения — на английском
(файл для техника, кодировка ASCII).

### Шаг 2. Инструкции техника
- `docs/INSTRUCTION_TECHNICIAN.md` (EN, основной, в бандле);
- `docs/INSTRUCTION_TECHNICIAN_TR.md` (TR, полный, в бандле);
- `docs/INSTRUCTION_TECHNICIAN_RU.md` (RU, для команды, в бандл не входит).

Структура (одинаковая во всех языках): 0. Безопасность (аварийный стоп, зона
гибки, правило «журнал → фото → сообщение»); 1. Состав папки; 2. Проверка
сети (ping) и прав; 3. Шаг 0 — CAPTURE.bat от админа; 4. Шаг 1 — запуск
(RUN_FIELD.bat, индикатор Connected, StartEN_psw автоматически); 5. Шаг 2 —
Reçete Sayfası → рецепт → «Makineye Yükle» → «Yükle» (загрузка в ПЛК, без
повторов при ошибке); 6. Шаг 3 — Menü → «Otomatik Çalışma» → кнопка
«Otomatik» → подтверждение Adim_Bukum=1 → проверка авто-режима по панели;
7. Шаг 4 — физический START BENDING, наблюдение ~60 с, остановка каптура,
«Çıkış»; 8. Что присылать (field_log + ротации, pcapng, env_info, фото);
9. Таблица «если что-то не так» + СТОП-правила.

Рецепты: в инструкции — из `assets/recipe` поставки (default_recipe_dir
находит assets/recipe рядом с exe, layout.rs:82).

### Шаг 3. Бандл
- `scripts/field_bundle.sh`: копирование RUN_FIELD.bat + INSTRUCTION_TECHNICIAN.md
  + INSTRUCTION_TECHNICIAN_TR.md в архив; шапка скрипта обновлена;
- `crates/cnc-hmi/tests/field_bundle.rs`: в ожидаемый список архива добавлены
  RUN_FIELD.bat, INSTRUCTION_TECHNICIAN.md, INSTRUCTION_TECHNICIAN_TR.md.

### Шаг 4. Документация поставки
- `docs/FIELD_README.md`: состав поставки (RUN_FIELD.bat, инструкции), способ
  запуска техника (RUN_FIELD.bat);
- `docs/FIELD_TEST_CHECKLIST.md`: шаг 4c переименован
  «рецепт → Makineye Yükle → Otomatik → Start → гибка»; запуск через
  RUN_FIELD.bat; добавлен пункт 4 (Menü → Otomatik Çalışma → «Otomatik» →
  подтверждение Adim_Bukum=1); критерии 4c.1-4c.5 (новый 4c.3 — Adim_Bukum);
  исправлена ссылка шага 5 на пункт 7; исправлена опечатка «полев журналом».

## Гейты
- cargo test (cnc-hmi, в т.ч. field_bundle) / clippy --all-targets -D warnings /
  fmt --all -- --check — см. Log.
- Пересборка бандла `scripts/field_bundle.sh` (exe в target/ есть — без
  кросс-сборки).

## Log
- 2026-12-23: протокол создан; решения D1-D4 приняты пользователем
  (вопросы в PLAN_TECHNICIAN_INSTRUCTION.md §3).
- 2026-12-23: реализовано: RUN_FIELD.bat (ASCII+CRLF), INSTRUCTION_TECHNICIAN
  .md/_TR.md/_RU.md, field_bundle.sh + тест обновлены, FIELD_README.md и
  FIELD_TEST_CHECKLIST.md (шаг 4c + Adim_Bukum) обновлены.
- 2026-12-23: гейты — cargo test ok (field_bundle 2/2, новые файлы в списке
  архива), clippy -D warnings чисто, fmt OK. Бандл пересобран (32.0 MB).

## Итог
- Инструкция техника готова на EN + TR (полные версии, в бандле) + RU (для
  команды); сценарий 4 шага: запуск → рецепт + «Makineye Yükle» → Otomatik
  (+ подтверждение Adim_Bukum=1) → физический START BENDING; каптур
  CAPTURE.bat покрывает весь прогон; разделы «Безопасность» и «Если что-то не
  так» + список того, что присылать обратно.
- `RUN_FIELD.bat` (ASCII+CRLF) — лаунчер `cnc-hmi.exe --field-write --field-log
  field_log.txt` с проверкой наличия exe.
- Бандл пересобран: `dist/cnc-hmi-field.zip` (32.0 MB) — exe + RUN_FIELD.bat +
  CAPTURE.bat + INSTRUCTION_TECHNICIAN.md/_TR.md + README + чек-лист + assets +
  96 файлов (рецепты из assets/recipe).
- FIELD_README.md: состав поставки + запуск через RUN_FIELD.bat.
- FIELD_TEST_CHECKLIST.md: шаг 4c = «рецепт → Makineye Yükle → Otomatik →
  Start → гибка»; добавлен критерий 4c.3 (Adim_Bukum=1 + авто-режим); ссылка
  шага 5 исправлена; опечатка «полев журналом» исправлена.
- Гейты: cargo test — все сьюты ok (включая field_bundle 2/2 с новыми файлами),
  clippy --all-targets -D warnings чисто, fmt --all --check OK.
- Коммит: TASK19 (push не делался — нет креденшелов, как в TASK18).
