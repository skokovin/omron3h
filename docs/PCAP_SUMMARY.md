# PCAP_SUMMARY — CIPCompolet.dll → NX102 (192.168.250.1:44818)

Источник: `logs/nx102_capture.pcapng` (READ-ONLY); парсеры `agents/PCAP/parse3–5.py`, `dump_raw.py`.

## 1. Дедуп и восстановление потока
- ENIP: 15008 кадров → дедуп (src,dst,sport,dport,seq,len) → −1127 дублей pktmon → 13881.
- Одно TCP-соединение 192.168.250.90:49722 ↔ 192.168.250.1:44818; после дедупа непрерывно (432314 B / 2434295 B), разрывов нет — склейка не нужна.
- ENIP-команды: 0x0004 ListServices ×2, 0x0065 RegisterSession ×2 (session 0x0003016F), 0x0066 UnregisterSession ×1, 0x006F SendRRData ×13876.
- Пары запрос↔ответ по Sender Context (u64 @ ENIP+12): 6938/6938, контексты уникальны.

## 2. Фрейминг
SendRRData: iface(4)+timeout(2)+itemcount(2)+items (0x0000 Null + 0x00B2 Unconnected Data/CIP).
CIP-запрос: svc+pathsize(слова)+path+data; ответ: svc|0x80+status+addl_size+addl+pathsize+path+data.
Путь: `91 [len][name]` — символ; `80 03` — simple (3 слова = 6 B: offset u32 LE + chunk u16 LE); `28 xx` — селектор элемента.

## 3. CIP-сервисы
| svc | назначение | кол-во |
|---|---|---|
| 0x4B/0xCB | метаданные тега | 395 |
| 0x4C/0xCC | чтение | 5363 |
| 0x4D/0xCD | запись | 1164 |
| 0x01/0x0E | атрибуты (setup, устройство "NX102-1200") | 16 |

Метаданные: запрос `4B 02 206A2400 [len u16][name]`, ответ `CB 000000 6B00 NN00 NN00 0000`.
Чтение: ответ `CC 000000` + `CB00`+8 B REAL (LE double) или `C100`+4 B целое. Запись: ответ `CD 000000`.
После пути во всех чтениях данные `0100` (элементов = 1).

## 4. NN метаданных (u16 LE)
StartEN_psw 0x8E · ParSettings 0x63 · ParSelections 0x18 · AxisStatus 0x09 · BukumData 0x15 · gun 0x1F · ay 0x115 · bugun 0x3E · Settings 0xDF · Selections 0xD1 · ToplamBoruBoyu 0xE8 · CarpmaDurum 0xBB.
Первый запрос: `4B02206A2400 0B00 5374617274454E5F707377` ("StartEN_psw").
**yil**: 383 запроса → ответ `CB 00 05 00` (4 B, без данных); чтений/записей нет — тега нет в таблице тегов ПЛК; опрашивается каждый цикл.

## 5. Чтения (0x4C); offset = i×492, последний чанк — остаток
- **AxisStatus** ×896 = 448×2: off 0 (chunk 0x1EC=492) → ответ 498 B; off 492 (0x134=308) → 314 B. Итого 800 B.
  `4C0A 910A "AxisStatus" 8003 00000000 EC01 0100`
- **ParSettings** ×776 = 194×4: off 0/492/984/1476, посл. чанк 0x7C=124 → 1600 B.
  1-й: `4C0B 910B "ParSettings" 8003 00000000 EC01 0100`
  2-й: `... 8003 EC010000 EC01 0100`; посл.: `... 8003 C4050000 7C00 0100` (ответ 130)
- **BukumData** ×3086 = 159×17 чанков + 383 элемента: off 0…7872 (шаг 492), посл. 0x80=128 → 16×492+128 = 8000 B.
  1-й: `4C0A 9109 "BukumData" 8003 00000000 EC01 0100`
  2-й: `... 8003 EC010000 EC01 0100`; посл.: `... 8003 C01E0000 8000 0100` (ответ 134)
  элемент ×383: `4C08 9109 "BukumData" 2800 2800 0100` → `CB00`+8 B
- **Settings** ×389 = 54×7 + 11 элементов: off 0…2952, посл. 0xF8=248 → 3200 B.
  1-й: `4C09 9108 "Settings" 8003 00000000 EC01 0100`
  2-й: `... 8003 EC010000 EC01 0100`; посл.: `... 8003 880B0000 F800 0100` (ответ 254)
  элемент ×11: `4C07 9108 "Settings" 280A 280E 0100` → `CB00`+8 B
- **Selections** ×54: `4C06 910A "Selections" 0100` → `C100 AE028000`
- **ParSelections** ×140: `4C08 910D "ParSelections" 0100` → `C100 00000000`
- **ToplamBoruBoyu** ×11: `4C08 910E "ToplamBoruBoyu" 0100` → `CB00`+8 B
- **CarpmaDurum** ×11: `4C07 910B "CarpmaDurum" 0100` → `CB00`+8 B

## 6. Записи (0x4D): `[marker u16][0100][значение]`, ответ `CD000000`
- **StartEN_psw** ×5: `4D07 910B "StartEN_psw" 00` + `C100 0100 0100`
- **gun** ×383: `4D03 9103 "gun" 00` + `CB00 0100 0000000000C05B40`
- **ay** ×383: `4D02 9102 "ay"` + `CB00 0100 0000000000C06B40`
- **bugun** ×383: `4D04 9105 "bugun" 00` + `0A00 0100 <8 байт>` (напр. `5029EFBE1A89F318`)
- **BukumData** ×10: `4D08 9109 "BukumData" 00 28<idx> 2800` + `CB00 0100 000000000000F03F`, idx=0..4 ×2

## 7. Циклы
Совпадение счётчиков 383: метаданные yil + записи gun/ay/bugun + чтение BukumData[0] — главный цикл HMI. Периоды опроса массивов: AxisStatus ×448, ParSettings ×194, BukumData ×159, ParSelections ×140, Settings ×54, Selections ×54; ToplamBoruBoyu/CarpmaDurum/элементы Settings ×11 (событийно).

---

## Уточнения по TASK1 (omron3h)

Подтверждено 2026-12-22 по `omron_test/agents/PCAP/{pairs.json,analysis.json,enip_raw.txt}`
и файлам станка (READ-ONLY). Исправления к тексту выше и к `RECIPE_FORMATS.md`:

1. **BukumData = 50×20 LREAL = 8000 B** (не 200×20 на проводе): чанковые чтения
   `0x4C + 80 03` с offset 0…7872 (шаг 492), последний чанк 128 B;
   16×492 + 128 = 8000. Граница: `BukumData[50][0]` → статус `0x05`.
2. **ParSettings = 10×20 LREAL = 1600 B**: 4 чанка (492 + 492 + 492 + 124).
3. **BOOL[32] (`Selections`/`ParSelections`/`ManualAxis`) = u32 LE bitmask** (4 B),
   а не 32 отдельных байт: ответ `CC 00 00 00 C1 00 <4 B>`;
   `Selections = 0x008002AE` → биты {1,2,3,5,7,9,23}.
4. **В ответе `0xCC` (чтение) нет поля path**: ответ = `CC 00 00 00` + `data_type u16 LE`
   + данные; pathsize = 0. Длины 498/314/130/134/254 = 4 + 2 + chunk
   (492/308/124/128/248) — подтверждают отсутствие path.
5. **В `0x4D` (запись) нет «marker u16»** (§6 PCAP_SUMMARY выше): первое слово после пути —
   `data_type` (`C1`/`CB`/`0A`), затем `count u16 = 01 00`, затем значение с добивкой
   до чётной длины. Примеры: `gun = 111.0` (`CB 00 01 00 00 00 00 00 C0 5B 40`),
   `ay = 222.0` (`... C0 6B 40`), `StartEN_psw` (`C1 00 01 00 01 00`),
   `bugun` — тип `0x000A`, 8 B LE u64 = **наносекунды от Unix-epoch (1970)**
   (декодировано совпадением с временем захвата PCAP).
6. **Формула рекорда `Settings` в бинарном рецепте**: `рекорд = 4000 + k*20 + j + 1`
   (рекорд 4001 = `Settings(0,0)`); в §1.1 выше пропущено слагаемое — «4001 + k×20 + j + 1»
   неверно на 1.
7. **Реальный hex-opcode `delme` в `Recipe hakkı` = `0004`** (17 строк; `0002` в файлах
   нет ни разу — сплошное сканирование 214 файлов). В коде VB `Case 2` (delme → запись
   `BukumData[i][0] ← 4`) для этих файлов — мёртвая ветка; строки `0004` попадают в пустой
   `Case 4` («delme büküm !!!! kullanılmıyor»), выполняются только общие записи
   `BukumData[i][1..3]` (kalıp/ilerleme/döndürме). §2.4–§2.5 RECIPE_FORMATS.md (opcode=4)
   соответствуют файлам; строка «| 2 | delme |» в §2.3 описывает ветку диспетчера кода,
   а не содержимое файлов.

Дополнительно подтверждено TASK1:
- Continuation-чанки (`offset > 0`) чтения `0x4C + 80 03` — ответ несёт тот же 2-байтовый
  `data_type` (`CB 00`) сразу после `CC 00 00 00`, полей pathsize+path нет.
- Запрос `0x4B`: `4B 02 20 6A 24 00 <len u16 LE> <name>`; имя нечётной длины
  (например `StartEN_psw` = 11 B) **не дополняется** нулём.
- `0x4B` для `yil`: ответ `CB 00 05 00` (4 B, без данных) — тега нет в таблице ПЛК.
- Коды типов с живого NX102: `NX_INPUT_W0`/`NX_OUTPUT_W0` → `0x00D2` (WORD),
  `*_Inputs`/`*_Outputs` → `0x00C8` (UDINT), `AktifAdim` → `0x00C3` (INT).
