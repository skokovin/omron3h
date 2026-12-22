# VB_PROTOCOL_MAP — полная карта PLC-данных проекта «217 CNC32R3_5x_NX1_VB»

Дата аудита: 2026-12-21. Источники (READ-ONLY):
- VB: `/home/user1/omron/217 CNC32R3_5x_NX1_VB` (компилируемые формы — по списку `<Compile>` в `217 CNC32R3_5x.vbproj`)
- Станок: `/home/user1/omron/machine`
- Документация PLC: `Adresleme.txt` (авторитет по семантике, но есть устаревшие места — см. §15)

Обозначения: R = ReadVariable, W = WriteVariable. Все вызовы — по **имени** тега;
`ReadVariableMultiple/WriteVariableMultiple` в проекте **не используются вообще**.
Формат адреса элемента: `"Dizi[i][j]"` (2D), `"Dizi[i]"` (1D), `"Dizi"` (весь массив).

---

## 1. Настройки связи (NxCompolet)

| Параметр | Значение | Файл:строка |
|---|---|---|
| Компонент | `NxCompolet1` — `OMRON.Compolet.CIP.NXCompolet` (CIPCompolet.dll v1.8.0.0) | FormMain.Designer.vb:27-29, 50-72 |
| `PeerAddress` | `192.168.250.1` (NX102) | FormMain.vb:26 |
| `LocalPort` | `2` | FormMain.vb:27 |
| `UseRoutePath` | `False` | FormMain.vb:25 |
| `Active` | `True` (при Load) | FormMain.vb:28 |
| `ConnectionType` | `UCMM` (Unconnected Send — как в nx102-probe) | FormMain.Designer.vb |
| `ReceiveTimeLimit` | 750 мс | FormMain.Designer.vb |
| `HeartBeatTimer` | 0 (отключён) | FormMain.Designer.vb |
| `DontFragment` | False | FormMain.Designer.vb |
| `NjCompolet1` | объявлен, **нигде не используется** | FormMain.Designer.vb:294-296 |
| `CıpPortCompolet1.Open(2)` | единственный вызов; смысл неясен (открыт CIP-порт, данных не читает/пишет) | FormMain.vb:30 |
| Прочие каналы | TCP/SerialPort/Modbus/БД — **отсутствуют** (проверено grep) | — |

Инициализация в `FormMain_Load` → `Timer1.Enabled = True` (FormMain.vb:39).
При старте сразу: `WriteVariable("StartEN_psw", 1)` (FormMain.vb:36; ветка записи 0 закомментирована).

---

## 2. Глобальные массивы: объявление VB vs реальность PLC

VB-объявления — **плейсхолдеры**: при первом `ReadVariable` ссылка на массив заменяется
(`ParSettings = NxCompolet1.ReadVariable(...)`), размеры .NET не проверяются. Реальный размер — PLC--side.

| Тег | Объявление VB (MainModule.vb) | Реальный размер PLC | Тип | Основание |
|---|---|---|---|---|
| `BukumData` | `(49, 19)` = 50×20 (стр. 27) | **200×20** | LREAL (Double) | FormMain.vb:175 (цикл 0..199); FormReçete.vb:464 («200x20 arraydan 50x20 arraya düşürüldü»); CLAUDE.md `BukumData(200,20)`; Adresleme:257 |
| `ParSettings` | `(9, 19)` = 10×20 (стр. 29) | **20×20** (вероятно) | LREAL | Adresleme:316 «ParSettings(19,19)»; код использует строку 10 (пароли) → строк ≥11; FormParametreler.vb:387 (закомм. `Dim ParSettings(19,19)`) |
| `Settings` | `(19, 19)` = 20×20 (стр. 70) | **20×20** | LREAL | согласуется с Adresleme; ReadRecipe пишет 400 полей 20×20 |
| `ManualSettings` | `(32, 5)` = 33×6 (стр. 67) | **32×5** (по Adresleme) — уточнить | LREAL | Adresleme:147,168 `ManuelSettings[0..31,0..4]`; код использует `ManualSettings(11,c)` и `(axis,0..4)` |
| `AxisStatus` | `(9, 9)` = 10×10 (стр. 66) | **10×10** | LREAL | строки 0-8 — сервооси, строка 9 — общая |
| `Selections` | `(31)` (стр. 68) | **BOOL[32]** | BOOL | код: элементы 0..31 |
| `ParSelections` | `(31)` (стр. 58) | **BOOL[32]** | BOOL | код: элементы 0..25 |
| `ManualAxis` | объявлен локально в формах (глобальный закомментирован, MainModule:16) | **BOOL[32]** | BOOL | Formİzleme.vb:224 `Dim ManualAxis() As Boolean` |
| `PrgData` | `(5, 14)` Integer (стр. 253) | — (только VB-локальная копия экрана «Иşлем sırası») | INT | FormPrgSırası.vb |

⚠ **Имя тега ManualSettings**: в коде (и, следовательно, в PLC) — `ManualSettings`;
в `Adresleme.txt` встречается `ManuelSettings` (стр. 147, 168) — опечатка/старое имя документа.
Ориентир — код: `ReadVariable("ManualSettings")` (FormManuel.vb:384, Formİzleme.vb:226).

---

## 3. Скалярные теги

| Тег (точное имя) | Read/Write | Способ | Файл:строка | Контекст / экран | Частота/таймер |
|---|---|---|---|---|---|
| `StartEN_psw` | W | переменная | FormMain.vb:36, 291 | разрешение старта (защита от просрочки лицензии); ветка «0» закомментирована | при Load; при Activated |
| `gun`, `ay`, `yil` | W | переменная | FormMain.vb:230-234 | **пишутся константы 111/222/333 каждый тик** — явный тестовый остаток | FormMain.Timer1, 100 мс |
| `bugun` | W | переменная | FormMain.vb:235 | текущая дата (Date) | FormMain.Timer1, 100 мс |
| `Adim_Bukum` | R+W | переменная | FormOtomatik.vb:404 (W False), 409 (W True), 566 (R) | режим «шагового гиба» | FormOtomatik.Timer1, 100 мс (чтение) |
| `AktifAdim` | R | переменная | FormOtomatik.vb:476 | индекс активной строки программы (→ строка в BukumData) | FormOtomatik.Timer1, 100 мс |
| `HedefKalip` | W | переменная | FormManuel.vb:354 | целевой номер kalıp (кнопка, Tag=номер) | по нажатию |
| `Err_Reset_Bit` | W | переменная | FormAlarm.vb:77, FormManuel.vb:618 | сброс ошибок (True) | по нажатию |
| `ToplamBoruBoyu` | R | переменная | FormBükümAyar.vb:1519 | суммарная длина трубы (Label33, «Boru Boyu») | FormBükümAyar.Timer3, 200 мс |
| `CarpmaDurum` | R | переменная | FormBükümAyar.vb:~1522 | состояние столкновения 0-6 → `CrashStatus()` (Label38) | FormBükümAyar.Timer3, 200 мс |
| `NX_INPUT_W0` | R | переменная | Formİzleme.vb:311 | слово входов NX (Int32, без масштабирования) | Formİzleme.Timer1, 100 мс |
| `NX_OUTPUT_W0` | R | переменная | Formİzleme.vb:318 | слово выходов NX (Int32) | Formİzleme.Timer1, 100 мс |
| `Araba_Inputs`, `Rotasyon_Inputs`, `Kafa_S_S_Inputs`, `Kafa_Y_A_Inputs` | R | переменная | Formİzleme.vb:312-315 | битполе входов осей, `/65536` | Formİzleme.Timer1, 100 мс |
| `Araba_Outputs`, `Rotasyon_Outputs`, `Kafa_S_S_Outputs`, `Kafa_Y_A_Outputs` | R | переменная | Formİzleme.vb:319-322 | битполе выходов осей, `/65536` (Label166/163/2 — выходы 1-3) | Formİzleme.Timer1, 100 мс |

---

## 4. `BukumData` — программа гибки (200×20 LREAL)

Строка = шаг программы (0..199). Экран показывает окно из 5 строк со смещением `PrgPointer`
(шаг прокрутки 5; `PrgSonAdr` — индекс последней строки с битом Son, иначе 199).

### 4.1 Столбец 0 — opcode (bit-маска, LREAL как носитель целого)

| Бит | Значение | Тип операции | Где Used |
|---|---|---|---|
| 0 | 1 | **Büküm** (гиб) | FormBükümAyar combo, FormReçete |
| 1 | 2 | **Rolling** (валик) | то же |
| 2 | 4 | **Delme** (сверление; только при `DelmeVar`) | то же |
| 3 | 8 | **Özelİşlem** (специальные движения) | то же |
| 4 | 16 | **Son** (конец программы) | FormMain.vb:176, FormBükümAyar.vb:385 |
| 5 | 32 | **İşlemsiz** (без операции) | combo |
| 8 | 256 | **Durma** («есть остановка») — переключается `256 Xor opcode` | FormBükümAyar.vb:1118-1139 (кнопки Button18-22), 1380-1392 (запись), FormOtomatik.vb:212 (чтение) |

⚠ Adresleme:260 для бита 8 даёт «Sol rolling» — **устаревшие данные**, код однозначен (Durma).
Запись opcode из combo: `(старый And &HFFFFFF00) Or TemReg` — старшие байты (включая бит Durma) сохраняются
(FormBükümAyar.vb:1319-1360). Смена типа операции обнуляет скорости cols 10-13 (`HIZSIFIRLA`, FormBükümAyar.vb:1364-1377).

### 4.2 Столбцы по типу строки (подтверждено кодом)

| Кол. | Büküm | Rolling | Delme | Özelİşlem | Son |
|---|---|---|---|---|---|
| 1 | № kalıp (`PD_MouldNo`) | № kalıp | № kalıp | — | — |
| 2 | ilerleme (подача) | ilerleme | ilerleme | pos1 (`PD_PosVal1`) | итоговая длина (правка Label33: `BukumData[PrgSonAdr][2] += дельта`, FormBükümAyar.vb:1491-1513) |
| 3 | döndürme (поворот) | döndürme | döndürme | pos2 | — |
| 4 | угол гиба (`Büküm_Açısı`) | угол 1 (`PD_BukumAci1`) | угол? | pos3 | — |
| 5 | угол восстановления (`esneme alma`) | угол 2 (`PD_BukumAci2`) | — | pos4 | — |
| 6 | — | длина пружины (`PD_YayBoyu`) | — | pos5 | — |
| 7 | — | **угол ротации** (см. ⚠ ниже) | — | код оси 1 (`PD_PicVal1`) | — |
| 8 | — | **скорость rolling** (см. ⚠) | — | код оси 2 | — |
| 9 | — | диаметр 1 (`PD_RollingCap1`) | — | код оси 3 | — |
| 10 | — | диаметр 2 (`PD_RollingCap2`) | — | код оси 4 | — |
| 11 | — | шаг/питч (`PD_Hatfe`) | — | код оси 5 | — |
| 12-16 | — | — | — | скорости 1-5 (`PD_Hız1-5`) | — |
| 10-18 | **скорости осей** (см. 4.3) | — | — | (пересекается с 12-16) | — |
| 19 | не используется | — | — | — | — |

⚠ **Колонки 7/8 для Rolling**: константы `PD_RollingHiz=7`, `PD_RotasyonAci=8` (MainModule.vb:305-306)
объявлены, но **нигде не используются**; фактический код (FormRollingAyar.vb:149-192, FormReçete.vb:1063-1077)
использует **7 = угол ротации, 8 = скорость rolling**. При переносе ориентироваться на код, не на эти константы.
Скорость rolling в рецепте пишется как `file/10` (FormReçete.vb:1063); в UI (FormRollingAyar) показывается
в %: `value*100/ParSettings(0,0)`, запись обратно `value*ParSettings(0,0)/100`.

### 4.3 Скорости осей в строке Büküm (cols 10-18, MainModule.vb:268-276)

| Кол. | Константа | Ось |
|---|---|---|
| 10 | `Araba_Hız` | каретка (araba) |
| 11 | `Rotasyon_Hız` | ротация |
| 12 | `Büküm_Hız` | гиб |
| 13 | `KalıpSS_Hız` | kalıp S/S |
| 14 | `KalıpYA_Hız` | kalıp Y/A |
| 15 | `Mengene_Hız` | тиски (mengene) |
| 16 | `Dayama_Hız` | упор (dayama) |
| 17 | `Kızak_Hız` | санки (kızak) |
| 18 | `Malafa_Hız` | прижимной ролик (malafa) |

Пишет/читает `FormHızAyar` (тег TextBox = 0..8 → `BukumData[row][10+tag]`, FormHızAyar.vb:126-129;
экран показывает только tag 0-3, FormHızAyar.vb:141-144). ⚠ Adresleme говорит «cols 12-19 = hız1-8» —
устаревшие данные, код однозначен (10-18). `Roll_Büküm_Hız1/2=15/16` (MainModule:278-279) — мёртвые алиасы.
Колонка 19: `PD_BukumHiz1=PD_BukumHiz2=PD_BükümBar=19` (MainModule:311-313) — объявлена, не используется.

### 4.4 Özelİşlem — коды осей (cols 7-11) и масштабирование

Коды осей (FormBükümAyar.vb:1213-1226, FormReçete.vb:1131-1140):
1=araba, 2=rotasyon, 3=mengene, 4=dayama, 5=büküm, 6=pens, 7=malafa, 8=kızak, 9=delme, 10=kalıp Y/A, 11=kalıp S/S, 12=NOP.
В рецепте (hex-импорт) `/10` масштабируются только коды 1, 2, 5, 11 (pos-поля); 3,4,6,7 — дискретные 0/1/2
( FormReçete.vb:1131-1155, FormBükümAyar.vb:1245-1268).
Редактор: `FormPrgSırası` — коды осей `BukumData[row][SelectedPic+7]` (FormPrgSırası.vb:177),
скорости `BukumData[row][tag+12]` (FormPrgSırası.vb:249, 308-375). Только запись; читает из глобалов.

### 4.5 Операции по типам (Büküm / Rolling / Delme)

| Тип | Opcode | Экраны редактирования | Особенности |
|---|---|---|---|
| Büküm | 1 | FormBükümAyar (ShowBüküm), FormHızAyar | cols 1-5 + скорости 10-18 |
| Rolling | 2 | FormBükümAyar + **FormRollingAyar** (диалог) | cols 4-11; FormRollingAyar пишет либо `BukumData[PrgRowNo][col]` (Oto), либо `ManualSettings[11][col]` (Man, `RollingAdr=ManRollingSettings`) |
| Delme | 4 | только при `DelmeVar=ParSelections[20]` | cols 1-3 (kalıp/ilerleme/döndürme); в hex-рецепте файл-opcode 2 → PLC 4 |
| Özelİşlem | 8 | FormPrgSırası | cols 2-16 |
| Son | 16 | FormBükümAyar (Label33) | col 2 = итоговая длина |

---

## 5. `ParSettings` — параметры осей (20×20 LREAL, по Adresleme)

Строки: 0 araba, 1 rotasyon, 2 büküm, 3 kafa S/S, 4 kafa Y/A, 5 mengene, 6 dayama, 7 kızak, 8 malafa,
9 — общие (`ParKafa=9`, MainModule.vb:202), 10 — пароли (`pswset=10`, MainModule.vb:35).

Столбцы 0-7 (Adresleme): 0 — макс. скорость, 1 — разгон, 2 — торможение, 3 — скорость homing,
4 — offset homing, 5 — компенсация homing, 6 — положительный лимит, 7 — отрицательный лимит.

| Элемент | Семантика | Файл:строка |
|---|---|---|
| `(9,0)` | число kalıp (`KalıpAdediAdr`) | FormMain.vb:190, MainModule:203 |
| `(9,1)` | макс. диаметр kalıp | FormMain.vb:191 |
| `(9,2)` | макс. диаметр трубы | FormMain.vb:192 |
| `(9,3)` | диаметр под kalıp | (Adresleme) |
| `(9,4)` | макс. длина гиба | FormMain.vb:193 |
| `(2,6)` | **MaxBükümAçı** — лимитная колонка 6 Used как макс. угол гиба | FormMain.vb:194 |
| `(5,0)/(5,1)` | MinBar/MaxBar (давление тисков) | FormMain.vb:195-196 |
| `(4,6)/(4,7)` | MaxKafaYA/MinKafaYA | FormMain.vb:197-198 |
| `(5,10)` | отображается в Label1 экрана Otomatik — семантика неизвестна | FormOtomatik.vb:483 |
| `(0,0)` | макс. скорость каретки — база % для всех масштабирований скоростей | FormManuel.vb:165-213, FormHızAyar.vb:125, FormRollingAyar.vb:111/165, BükümAyarSimulasyon |
| `(0,6)/(0,7)` | лимиты каретки — диапазоны ilerleme | FormBükümAyar.vb:1181-1183, FormRollingAyar.vb:156 |
| `(1,8)→(1,9)` | **двойная запись**: при вводе 0 → в (1,9) пишется 1/10 | FormParametreler.vb:292-295 |
| `(3,6)/(3,7)` | лимиты kalıp S/S — диапазоны | FormBükümAyar.vb:1257-1258 |
| `(9,0)` | (again) макс. для kalıp Y/A pos | FormBükümAyar.vb:1252 |
| `(7,6)/(7,7)` | лимиты kızak (закомм. в коде) | FormBükümAyar.vb:1268-1269 |

Строка 10 — пароли/сроки (5 групп):
- cols 0-14: даты `gun1+i*3 / ay1+i*3 / yil1+i*3` (gun1=0, ay1=1, yil1=2 — MainModule:37-39), i=0..4;
- cols 15-19: `psw1..psw5` (psw1=15, psw2=16 — MainModule:52-53);
- проверка срока: `FormMain.vb:261-279` — если `ParSelections[21..25]`=True, сравнивается дата с сегодня;
  просрочено → Special-пароль `psw = n*1234+1234` (19744/20978/22212/23446/24680);
- ввод пароля с экрана Ayarlar (псевдо-тег строки 19): запись в `ParSettings[10][15+i]` первой неактивной группы (FormAyarlar.vb:534-543).

Читается: FormMain.Timer1 (100 мс, только если Form=Parametreler/Main), FormOtomatik, FormManuel,
FormAyarlar, FormParametreler, Formİzleme (Timer1 100-200 мс) + точечно (`BukumData[0][0]` и пр.).

---

## 6. `Settings` — станочные настройки (20×20 LREAL)

Строки 0-8 — сервооси (две противоречивые легенды колонок в Adresleme:206-213 vs 346-355 — уточнить по probe).
Строка 9 — KAFA, строка 10 — Mesafe/Hız, строка 19 — псевдо-тег пароля.

| Элемент | Семантика | Файл:строка / источник |
|---|---|---|
| `(9,0)` | диаметр трубы | Adresleme; FormReçete.vb:451 (SimRecord «Boru Çap» ×10) |
| `(9,1)`-`(9,4)` | диаметры kalıp 1-4 | Adresleme; FormReçete.vb:445-449 (×10) |
| `(9,5)` | длина «ложки» (kaşık boyu) | Adresleme (SimRecord case 1 закомментирован) |
| `(9,6)`-`(9,9)` | длины санок kızak 1-4 | Adresleme; FormReçete.vb:441/453/455 (×10) |
| `(9,10)` | «профильное восстановление» (profil kurtarma) | Adresleme |
| `(9,11)`-`(9,14)` | центры kalıp Y/A | Adresleme |
| `(9,15)` | расстояние пробойника (zımba mesafesi) | Adresleme |
| `(10,0)`-`(10,12)` | poziciи загрузки/выгрузки, смазка и пр. | Adresleme:346-355 |
| `(10,14)` | **«Boru Uzama Mesafesi»** — редактируется в UI (0-250), читается каждый Timer3 | FormBükümAyar.vb:1520 (чтение), 1468+TextBox31_Click (запись), Label6Designer |
| `(19,*)` | псевдо-тег: ввод пароля → `ParSettings[10][15+i]` | FormAyarlar.vb:534-543; Adresleme |

Отображение (FormAyarlar.Timer1, 200 мс): строки 0-4, cols 0-2 показываются как `value*100/ParSettings(row,0)`;
остальные — как есть. Читает также FormReçete.SaveRecipe (целиком с PLC) и ReadRecipe (массивом с диска).

---

## 7. `ManualSettings` (32×5 LREAL) и `ManualAxis` (BOOL[32])

### 7.1 ManualSettings — ручные уставки по осям (FormManuel)

Столбцы: 0 — скорость, 1 — момент/давление («tork, debi»), 2 — pos1, 3 — pos2, 4 — pos3 (угол ротации).

| Элемент | Семантика | Файл:строка |
|---|---|---|
| `(axis,0)` | скорость оси; для осей {8,9,4,10,11} в %: экран `value*100/ParSettings(axis,0)`, запись `ввод%*ParSettings(axis,0)/100` | FormManuel.vb:165-175, 215 |
| `(axis,1)` | момент/давление; если параметр="bar" → диапазон MinBar..MaxBar | FormManuel.vb:176-179, 196-199 |
| `(axis,2)` | pos1; диапазон `ParSettings(axis,7)..ParSettings(axis,6)` (при axis≤19; axis=20: -10..+10) | FormManuel.vb:180-190 |
| `(axis,4)` | pos3 — угол ротации | FormManuel.vb:192 |
| `(11,0)` | скорость rolling (ручной режим) | FormRollingAyar.vb:126, 186 |
| `(11,1)` | длина пружины rolling | FormRollingAyar.vb:186 (tag "6 1") |
| `(11,2)/(11,3)` | углы гиба rolling 1/2 | FormRollingAyar.vb:186 (tag "4 2"/"5 3") |
| `(11,4)` | угол ротации rolling | FormRollingAyar.vb:186 (tag "7 4") |

Формат тега TextBox FormRollingAyar (Man-режим): `"colOto colMan"` — Oto-режим берёт 1-й токен как колонку
BukumData, Man-режим — 2-й токен как колонку `ManualSettings[11]`.
Читает: FormManuel.Timer1 (200 мс), Formİzleme.Timer1 (100 мс). Пишет: FormManuel (через ResultAdres, стр. 215),
FormRollingAyar (стр. 192).

### 7.2 ManualAxis — BOOL[32], оси ручной работы

Имена осей (FormManuel.vb:148-163): 0 pens, 1 malafa, 2 mengene, 3 dayama, 4 büküm, 5 kızak, 6 delme,
7 kalıp Y/A, 8 araba, 9 döndürme, 10 kalıp S/S, 11 rolling, 12 malafa destek, 13 mengene S/S,
14 pens merkez pistonu, 15 dayama sağ/sol. (16-31 — не именуются.)

| Действие | Способ | Файл:строка |
|---|---|---|
| Выбор оси (кнопки Button3-16) | **весь массив** one-hot: `TempWriteData(31) As Boolean`, единственный True по `Tag` | FormManuel.vb:223-232 |
| Чекбокс оси | элемент `ManualAxis[i]` (`Checked Xor tag-бит`) | FormManuel.vb:627-631 |
| Отображение | чтение всего массива | FormManuel.vb:382, Formİzleme.vb:224 |

---

## 8. `AxisStatus` (10×10 LREAL)

| Элемент | Семантика | Файл:строка |
|---|---|---|
| `[axis,0]` | позиция (мм или °) | отображение FormManuel/Formİzleme |
| `[axis,1]` | скорость; экран в %: `value*100/ParSettings(axis,0)` | FormManuel, Formİzleme |
| `[axis,2]` | момент, % | то же |
| `[9,0]` | активный kalıp | FormOtomatik |
| `[9,1]` | общий статус (0 «Referans Yap» … 8 «Boru Boyu Makineden Uzun») → `GetStatus()` (MainModule.vb:503-544) | FormOtomatik.vb:478 (Label38), FormAyarlar, FormManuel |
| `[9,2]` | код аварии 1-35 (Adresleme:467-501); `ChekErr()` (MainModule.vb:672-682) → после 3 тиков открывает FormAlarm; **запись 0** при квитировании | FormAlarm.vb:86 (W) |
| `[9,4]` | счётчик деталей; **запись 0** = сброс | FormOtomatik.vb:452 (W), 482 (Label16) |
| `[9,5]` | отображаемое значение | FormOtomatik.vb:484 (Label20) |

Читается фактически каждым активным экраном (FormMain.Timer1 100 мс всегда + свои таймеры форм).

---

## 9. `Selections` и `ParSelections` (BOOL[32])

### 9.1 Selections — режимы работы

| Инд. | Семантика | Где пишется |
|---|---|---|
| 0 | NC-гиб (кнопка «NC») | FormOtomatik.vb:417 (toggle), FormAyarlar |
| 1 | malafa вкл/выкл | FormOtomatik.vb:431 |
| 2 | «mengene+dayama последнего гиба — manuel» | FormOtomatik.vb:443 |
| 3 | mengene+dayama вместе | Adresleme; FormAyarlar |
| 4 | malafa в rolling | Adresleme |
| 5 | araba+rotasyon вместе | Adresleme |
| 6 | смена kalıp вместе с ротацией | Adresleme |
| 7 | «отход pens последнего гиба» — **принудительно 0, если пред. строка Rolling** | FormAyarlar.vb:593, FormBükümAyar.vb:1530 (Timer3) |
| 8 | malafa назад | Adresleme |
| 11 | профильный kalıp | Adresleme |
| 12 | ручная смазка | Adresleme |
| 13 | ручная смазка malafa | Adresleme |
| 14-16 | kalıp rolling 1-3 | Adresleme |
| 18 | «сначала ротация, потом araba» | Adresleme |

Запись: кнопки с Tag (toggle 0/1), чекбоксы (`Checked Xor tag-бит`), радиокнопки (`1 Xor tag-бит`) —
FormAyarlar.vb:564-586, 756, 773; FormOtomatik.vb:417-446.
Чтение: FormOtomatik.Timer1 (100 мс), FormAyarlar.Timer1 (200 мс), FormReçete (ReadRecipe — весь массив с диска).

### 9.2 ParSelections — служебные биты

| Инд. | Семантика | Где Used |
|---|---|---|
| 0-8 | homing/старт: araba, rotasyon, büküm, kalıp S/S, kalıp Y/A, mengene, dayama, kızak, malafa | Adresleme; FormParametreler |
| 9 | RefReset | Adresleme |
| 10-18 | сброс ошибок 1-9 | Adresleme |
| 20 | **DelmeVar** — наличие сверлильного узла → глобал `DelmeVar` | FormMain.vb:188 |
| 21-25 | `psw1en..psw5en` — включение проверки срока по группам паролей; **все константы = 21** (MainModule.vb:60-64) | FormMain.vb:263 |

Моментальные кнопки: MouseDown→1, MouseUp→0 (FormParametreler.vb:499-518); toggle-кнопки (FormParametreler.vb:534-550,
FormAyarlar.vb:787-799); чекбоксы (FormParametreler.vb:503-509).
Чтение: FormMain.Timer1 (100 мс, если Form=Parametreler/Main), FormOtomatik, FormManuel, Formİzleme, FormParametreler (200 мс).

---

## 10. Шаблон построения адресов из UI (.Tag)

- `.Tag` контрола — строка через пробел: `"row col"` / `"index"`; парсится `AdresDef() = Split(AdrTop)`.
- FormBükümAyar (data-текстбоксы): запись в `BukumData[row+PrgPointer][digit+1]` — **колонка = цифра тега + 1**
  (FormBükümAyar.vb:1294; тег "0 0" → кол. 1 kalıp, "0 1" → кол. 2 ilerleme, …). Отображение: `DefTextBox[digit]`
  ← `BukumData[row][digit+1]` (FormBükümAyar.vb:531, 595).
- FormRollingAyar: Oto → `BukumData[PrgRowNo][token0]`; Man → `ManualSettings[11][token1]` (FormRollingAyar.vb:184-192).
- FormHızAyar: `BukumData[PrgRowNo+PrgPointer][tag+10]` (FormHızAyar.vb:126).
- FormPrgSırası: `BukumData[row][SelectedPic+7]` (коды осей), `BukumData[row][tag+12]` (скорости).
- FormAyarlar/FormParametreler: `"Settings[r][c]"`, `"ParSettings[r][c]"`, `"Selections[i]"`, `"ParSelections[i]"` из тегов.
- Строки BukumData на экране: окно 5 строк, `PrgPointer` ∈ 0..195 (шаг 5); `PrgSonAdr` пересканируется
  в FormMain.Timer1 (175-181) и FormBükümAyar.ReadPLC (384-390).
- Числовые уставки вводятся через `FormKeypad` (диапазон MinVal/MaxVal/çarpan/bölen по типу поля).

---

## 11. Таймеры и частота опроса

WinForms `Timer.Interval` по умолчанию = **100 мс** (подтверждено исходником System.Windows.Forms).

| Форма | Таймер | Интервал | Что делает с PLC |
|---|---|---|---|
| FormMain | Timer1 | 100 мс (default, FormMain.vb:39) | **главный опрос**: ParSettings+ParSelections (если Form=Parametreler/Main), AxisStatus+ChekErr (всегда), BukumData (если Form=Otomatik/BükümAyar/Main), BukumData[0][0]; W: gun/ay/yil/bugun каждый тик |
| FormMain | (Activated) | событие | R: ParSettings/ParSelections; W: StartEN_psw=1 |
| FormOtomatik | Timer1 | 100 мс (default) | R: ParSettings, ParSelections, Selections, BukumData, AxisStatus+ChekErr, AktifAdim, Adim_Bukum |
| FormManuel | Timer1 | 200 мс (Designer:555-556) | R: ManualAxis, ManualSettings, ParSettings, ParSelections, AxisStatus+ChekErr |
| FormAyarlar | Timer1 | 200 мс (Designer:4253-4254) | R: Settings, ParSettings, Selections, AxisStatus+ChekErr; W: Selections[7]=0 (условно) |
| FormParametreler | Timer1 | 200 мс (Designer:493-494) | R: ParSettings, ParSelections, AxisStatus+ChekErr |
| Formİzleme | Timer1 | 100 мс (default) | R: ManualAxis, ManualSettings, ParSettings, ParSelections, AxisStatus+ChekErr; Inputs/Outputs (11 тегов) |
| FormBükümAyar | Timer1 | 1200 мс → самооткл 800 мс (FormBükümAyar.vb:16, 1303-1306) | **не опрос** — debounce-guard навигации |
| FormBükümAyar | Timer2 | 2000 мс (Designer:743-744) | только `TextBox32.Text = ModelName` |
| FormBükümAyar | Timer3 | 200 мс (Designer:1678-1679) | **реальный опрос формы**: R: ToplamBoruBoyu, Settings[10][14], CarpmaDurum, BukumData, AxisStatus+ChekErr; W: Selections[7]=0; `SimPencere.CanliGuncelle()` |
| FormReçete | Timer1/2/3/4/7 | 200/150/1000/200/1000 мс | мигание кнопок прогресса сохранения/загрузки; Timer4 — проверка процесса Bending |
| FormRollingAyar | Timer1 | 200 мс (Designer:55-56) | только отображение из **глобалов** (без PLC-чтения) |
| FormHızAyar | Timer1 | 100 мс (default) | только отображение из глобалов |
| FormPrgSırası | Timer1 | 100 мс (default) | только запись скоростей из клавиатуры |
| FormAlarm | Timer1 | 100 мс (default) | отображение аварий (файл + глобалы) |

Вывод для nx102-probe: минимально достаточный набор периодического чтения —
`AxisStatus` (всегда, 100 мс), `ParSettings`/`ParSelections` (экраны настроек),
`BukumData`+`AktifAdim` (экраны программы/авто), `ManualSettings`/`ManualAxis` (ручной экран),
`Settings`/`Selections` (настройки/авто). Записи — по событиям, не по таймеру (кроме gun/ay/yil/bugun-мусора).

---

## 12. Файлы рецептов (шаг 4 — только инвентарь; разбор в TASK5)

Каталог `/home/user1/omron/machine`:

| Путь | Имена/кол-во | Размер | Формат (кратко) |
|---|---|---|---|
| `Rolling/Recipe/` | `25 rollingli`, `kargo üst boru`, `san2`, `sandalye` | 26591 B каждый | бинарь, записи по 6 байт ASCII (десятичные, NUL-дополнение): рек. 1-4000 = BukumData 200×20 построчно (VB грузит **только строки 0-49**), 4001-4400 = Settings 20×20, 4401+ = Selections ("1"/"0"). ⚠ 4432×6=26592 ≠ 26591 — файл на 1 байт короче (открытый вопрос) |
| `Rolling/Recipe/Recipe hakkı/` | ~60+ файлов (`100cm YATAY LAMALI TABURE`, `105 bank sırt`, `115 bank sırt`, `12 küçük lama`, `140 ayak`, `143 benç`…) | 540-1020 B | записи по 60 байт = 15×4-символьный HEX: заголовок (значения 0,2,4,5,6,7,18,20 → Settings[9][0..3]), далее строки по 15 полей; opcode файла: 2→PLC 4 (delme), 1→1 (büküm) или 2 (rolling при RollingPLC); özel: коды осей → cols 7-11 (масштаб /10 для осей 1,2,5,11), pos → cols 2-6 |
| `Rolling/Recipe/Adana yedek/` | подкаталог `Recipe` | — | копия рецептов (резерв «Адана») |
| `ybc/` | `25 rollingli.csv`, `kargo üst boru.csv`, `san2.csv`, `sandalye.csv`, `xyz.csv` | — | CSV с `;`-разделителем (символ настраивается, `CSVsymbol` из реестра), десятичные; генерируется `SaveRecipe` (`c:\ybc\<Model>.csv`); импорт Button12: `ybc.csv` → ListBox → запись BukumData cols 0-5 |
| `Cansa_Bending/Settings/Files/` | 17 файлов `0.XML`, `1.XML`, `2.XML`, `10.XML`, `11.XML`… | — | 3D-скица (Eyeshot/Bending.exe); запуск через `C:\Cansa_Bending\Bending.lnk` (FormReçete.vb:787) |
| `Rolling/ALARMS/2026/` | файлы `GunDD` | записи по 22 байта | журнал аварий: ANumber(2) + Ahour(10) + Rhour(10); пишется FormAlarm.vb |
| `C:\Rolling\modelname.nfo` | на станке | 1 строка | имя последней загруженной модели |
| `C:\Rolling\SimRecipe\<Model>` | на станке | 100 рек. × 4 байта HEX | параллельный файл симуляции из Settings[9,*] (×10) |

Формат `Rolling/Recipe` подтверждён кодом: SaveRecipe (FormReçete.vb:416-471, 6-байтные FilePut),
ReadRecipe (FormReçete.vb:338-405), BükümAyarSimulasyon (`DosyadanHesapla`, 6-символьные поля,
CLAUDE.md:155).

---

## 13. Мёртвый/ legacy код (не переносить)

- `FormReçete1.vb`, `FormXYZ.vb`, `FormSimulasyon3/4.vb` — **не входят** в `<Compile>` vbproj (старые дубликаты).
  `FormReçete1.vb` содержит 44 R/W-вызова — не актуальны.
- `Adresleme.txt:85-99` — карта `R1000-R1014` (İşlemKodu, KalıpNo, Pos1-5, Eks1-5, скорости) — старая
  регистровая адресация (CJ-стиль), заменена `BukumData`. `FormXYZ.vb` строит `"R1000+i*15"` но
  NxCompolet не вызывает вообще.
- `AdresDef.vb` — пустой модуль (`AdresDef` — глобальный массив строк в MainModule).
- Константы-призраки: `PD_RollingHiz=7`, `PD_RotasyonAci=8`, `Roll_Büküm_Hız1/2=15/16`,
  `PD_BukumHiz1/2`, `PD_BükümBar=19` — не используются (см. §4.2, §4.3).
- `NjCompolet1` — объявлен, не используется. `GatewayDDE.ico` — без применения.

---

## 14. Сводная таблица тегов (кратко)

| Тег | Тип/размер PLC | R/W | Массовые операции |
|---|---|---|---|
| `BukumData` | 200×20 LREAL | R+W | чтение целиком (FormMain/Otomatik/BükümAyar/Reçete/Sim), запись поэлементно + целиком (ReadRecipe: `WriteVariable("BukumData", BukumData)`) |
| `Settings` | 20×20 LREAL | R+W | чтение целиком (FormAyarlar, Reçete), запись поэлементно + целиком (ReadRecipe) |
| `ParSettings` | 20×20 LREAL (?) | R+W | чтение целиком, запись поэлементно |
| `ManualSettings` | 32×5 LREAL (?) | R+W | чтение целиком (FormManuel/İzleme), запись поэлементно |
| `AxisStatus` | 10×10 LREAL | R (+ W [9][2], [9][4]) | чтение целиком, запись элементов |
| `Selections` | BOOL[32] | R+W | чтение целиком, запись элементов (+ целиком в ReadRecipe) |
| `ParSelections` | BOOL[32] | R+W | чтение целиком, запись элементов |
| `ManualAxis` | BOOL[32] | R+W | чтение целиком, запись целиком (one-hot) и поэлементно |
| скаляры (§3) | — | R+W | поэлементно |

---

## 15. Противоречия и открытые вопросы

1. **Размеры PLC-массивов** — подтвердить probe'ом: `BukumData` (ожидается 200×20), `ParSettings`
   (ожидается 20×20), `ManualSettings` (ожидается 32×5), `Settings` (20×20), `AxisStatus` (10×10).
   VB-объявления — плейсхолдеры, PLC-размер определяется при первом чтении.
2. **Имя `ManualSettings` vs `ManuelSettings`** — код использует `ManualSettings`; Adresleme:147,168 —
   `ManuelSettings`. Считать PLC-тег `ManualSettings`, проверить чтением.
3. **BukumData col0 бит 8** — код: Durma (256, `Xor`-переключение); Adresleme:260: «Sol rolling». Верить коду.
4. **Скорости гиба cols 10-18** (код) vs Adresleme «cols 12-19 = hız1-8» (устарело). Верить коду.
5. **Rolling cols 7/8** — фактическое uso: 7=угол ротации, 8=скорость rolling; константы
   `PD_RollingHiz=7`/`PD_RotasyonAci=8` — мёртвые и перепутанные. Не переносить.
6. **`Settings[10][14]`** — «Boru Uzama Mesafesi» (UI 0-250), в Adresleme не задокументирован.
7. **`ParSettings(2,6)` = MaxBükümAçı** — лимитная колонка 6 Used как макс. угол; странность, уточнить.
8. **`ParSettings(5,10)`** — отображается в Label1 Otomatik; семантика неизвестна.
9. **`ParSettings(1,8)→(1,9)`** двойная запись (при 0 → 1/10) — FormParametreler.vb:292-295; зачем?
10. **`gun/ay/yil` = 111/222/333** каждую 100 мс + `bugun` = дата — тестовый остаток; при переносе не повторять.
11. **Рецепт 26591 vs 26592 байт** — файл короче ожидаемого на 1 байт; проверить, не обрезан ли
    последний Selections-rec; влияет на ReadRecipe (цикл по `LOF/6`).
12. **ReadRecipe грузит только строки 0-49 BukumData**, но пишет в PLC весь массив (4000 значений) —
    строки 50+ получают устаревшие глобалы. SaveRecipe обнуляет строки 50+ при записи. Согласовать
    поведение в TASK5.
13. **`psw1en..psw5en` все = 21** (MainModule:60-64) — 5 групп паролей делят один бит включения?
    Проверить на ПЛК (возможно, реально 21..25).
14. **`CıpPortCompolet1.Open(2)`** — назначение неизвестно (единственный вызов, данных не использует).
15. **Формула пароля `psw = n*1234+1234`** (MainModule.vb:271) — Obfuscation-ключ licence-проверки;
    для HMI не нужен, но зафиксировать.
16. **Легенды колонок Settings rows 0-8** — две версии в Adresleme (206-213 vs 346-355); уточнить по probe/плакатc.
17. **`PrgData` (FormPrgSırası)** — только VB-копия; PLC-эквивалент — cols 2-16 BukumData текущей строки.
18. **Хранение opcode в LREAL** — битовая маска как double; при переносе в Rust читать как LREAL и
    маскаровать `& 0xFF` (младший байт) / `& 0x100` (бит Durma), как делает VB.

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
