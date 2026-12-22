# Параметры экрана «Otomatik Çalışma» (FormOtomatik) — полный инвентарь

Источник: разбор `/home/user1/omron/217 CNC32R3_5x_NX1_VB/` (FormOtomatik.vb,
FormOtomatik.Designer.vb, MainModule.vb, Adresleme.txt) + аудит
`omron_test/agents/TASK4/VB_PROTOCOL_MAP.md`. READ-ONLY — источник не изменён.

Связь с ПЛК: `NxCompolet1` (SysmacCipService.dll), Omron NX102-1200,
EtherNet/IP CIP; чтение тегов по имени (0x4C), запись (0x4D).
Цикл опроса экрана: Timer1 = **100 мс** (дефолт WinForms, в дизайнере не задан).

---

## A. Что показывает ОРИГИНАЛЬНЫЙ экран (факт)

### A.1 Верхняя панель статуса

| Параметр | Источник | Примечание |
|---|---|---|
| Model | `ModelName` (global) | локально: реестр `HKCU\Software\NTS`, не ПЛК |
| Status | `AxisStatus(9,1)` → `GetStatus()` | код 0..11 (см. B.4) + цвет |
| Sayaç (счётчик циклов) | `AxisStatus(9,4)` | сбрасывается кнопкой Reset (запись 0) |
| Toplam Sayaç (общий счётчик) | `ParSettings(5,10)` | энергонезависимый, хранится в параметрах ПЛК |
| Çevrim Zamanı (время цикла) | `AxisStatus(9,5)` | |
| Текущий kalıp (картинка) | `AxisStatus(9,0)` + `KalıpAdedi` | образ «Kalıp{Adedi}{i}» |

### A.2 Карточка активного шага (Panel2)

| Параметр | Источник | Примечание |
|---|---|---|
| Номер шага | `AktifAdim + 1` | индекс строки программы |
| Дверма (пауза) | бит 8 opcodes: `BukumData(AktifAdim,0) AND 256` | текст + цвет `DurmaColor` |
| Тип операции | младший байт opcode | 1=Büküm, 2=Rolling, 4=Delme, 8=Özel, 16=Son, 32=İşlemsiz, иначе Hata |
| Номер kalıp | `BukumData(AktifAdim, 1)` (`PD_MouldNo`) | + картинка kalıp (PictureBox2) |
| Иlerleme (подача) | col 2 (`PD_PosVal1`) | |
| Döndürme (поворот) | col 3 (`PD_PosVal2`) | |
| Бüküm Açısı (угол гиба) | col 4 (`PD_PosVal3`/`PD_BukumAci1`) | для Rolling — текст «Rolling» |
| Büküm Esneme Alma Açısı (угол пружинения) | col 5 (`PD_PosVal4`/`PD_BukumAci2`) | |
| Иконка длины трубы | первый шаг / обычный / Son (`Son_Boy`) | |
| Иконки поворота/гиба | `Boru Rotasyon`, `Boru Bukum`/`Rolling` | |
| Özel: коды 5 осей | cols 7..11 (`PD_PicVal1..5`) | иконки 0..13 или «err»; состояния State1/2/3/Delme/Nop |

### A.3 Панель осей (Panel4) — 4 оси × (позиция, скорость, [тормоз])

| Ось | Позиция | Скорость | Тормоз |
|---|---|---|---|
| 0 Araba (каретка) | `AxisStatus(0,0)`, мм/° | `(0,1)` в % = `value*100/ParSettings(0,0)` | `(0,2)` % |
| 1 Rotasyon (поворот) | `(1,0)`, ° | `(1,1)` % | — |
| 2 Büküm (гиб) | `(2,0)`, ° | `(2,1)` % | — |
| 3 Kalıp S/S (зажим kalıp) | `(3,0)` | `(3,1)` % | — |

Единицы: оси 1,2 — градусы; остальные — мм.

### A.4 Кнопки с индикаторами состояния (read-back из ПЛК)

| Кнопка | Читает | Пишет |
|---|---|---|
| Otomatik | `Adim_Bukum` | `Adim_Bukum = False` (полный автомат) |
| Adım büküm | `Adim_Bukum` | `Adim_Bukum = True` (пошаговый режим) |
| NC | `Selections[0]` | toggle `Selections[0]` |
| Malafa | `Selections[1]` | toggle `Selections[1]` |
| Mengene | `Selections[2]` | toggle `Selections[2]` |
| Reset (счётчик) | — | `AxisStatus[9][4] = 0` |

### A.5 Аварии

`ChekErr()`: если `AxisStatus(9,2) ≠ 0` три тика подряд → открыть FormAlarm
(код аварии 1–35, Adresleme:467-501). Квитирование (FormAlarm) — запись 0 в `AxisStatus[9][2]`.

---

## B. Полная поверхность данных, доступная в этом режиме

Всё, что читает режим (можно выводить на новый экран сверх оригинала):

### B.1 `AktifAdim` (R, int) — индекс активного шага (0..49).

### B.2 `Adim_Bukum` (BOOL) — режим «шаговый гиб».

### B.3 `BukumData` — 50×20 LREAL (вся загруженная программа, не только активная строка)

| Кол. | Конstands | Смысл |
|---|---|---|
| 0 | `PD_OpCode` | код операции (+бит 256 = дверма/пауза) |
| 1 | `PD_MouldNo` | номер kalıp |
| 2 | `PD_PosVal1` | ilerleme (подача) |
| 3 | `PD_PosVal2` | döndürme (поворот) |
| 4 | `PD_PosVal3`/`PD_BukumAci1` | угол гиба 1 |
| 5 | `PD_PosVal4`/`PD_BukumAci2` | угол пружинения (или угол 2) |
| 6 | `PD_PosVal5` | доп. (растяжение) |
| 7..11 | `PD_PicVal1..5` | коды осейÖzel-операции (5 слотов) |
| 10..18 | `Araba_Hız`=10 + tag 0..8 | скорости hız1..8; ввод в % от `ParSettings(axis,0)` (FormHızAyar.vb:126-129). ⚠ Разночтение: `PD_Hız1..5`=12..16 и Adresleme «12-19» — устарели; код однозначен (10..18); уточнить в таске FormHızAyar |
| 19 | `PD_BukumHiz1`/`PD_BükümBar` | алиасы (проверить живость) |

### B.4 `AxisStatus` — 10×10 LREAL

Оси 0..8 (серво; имена по Adresleme/ParSettings):
0 Araba, 1 Rotasyon, 2 Büküm, 3 Kafa S/S, 4 Kafa Y/A, 5 Mengene, 6 Dayama, 7 Kızak, 8 Malafa.

| Элемент | Смысл |
|---|---|
| `[a,0]` | позиция (мм или °) |
| `[a,1]` | скорость; на экране в % = `value*100/ParSettings(a,0)` |
| `[a,2]` | момент (тормоз), % |
| `[9,0]` | активный kalıp (какой установлен) |
| `[9,1]` | статус станка: 0 Manuel, 1 Otomatik Stop, 2 Otomatik Start, 3 Arıza, 4 Referans Yapıyor, 5 Yarım İşlem, 6 Son Boy Kısa, 7 Boru Boyu Makineden Uzun, 8 Acil Stop Basılı, 9 Hava Yok, 10 Zamanlı Otomatik Start, 11 Referans Yap |
| `[9,2]` | код аварии 1–35 (0 = нет) |
| `[9,4]` | счётчик деталей (запись 0 = сброс) |
| `[9,5]` | время цикла |

### B.5 `Selections` — BOOL[32], режимы работы (таблица §9.1 аудита TASK4)

Биты: 0 NC-гиб, 1 malafa in/out, 2 «mengene+dayama последнего гиба — manuel»,
3 mengene+dayama вместе, 4 malafa в rolling, 5 araba+rotasyon вместе,
6 смена kalıp вместе с ротацией, 7 «отход pens последнего гиба» (принудительно 0,
если пред. строка Rolling), 8 malafa назад, 11 профильный kalıp, 12 ручная смазка,
13 ручная смазка malafa, 14-16 kalıp rolling 1-3, 18 «сначала ротация, потом araba».
(Остальные биты 9,10,17,19..31 — в аудите не описаны; уточнять по Adresleme/ПЛК.)

### B.6 `ParSelections` — BOOL[32], служебные биты (§9.2 аудита).

### B.7 `ParSettings` — 20×20 LREAL (параметры станка)

- Строки осей 0..8: `(a,0)` макс. скорость, `(a,1)` ACC, `(a,2)` DEC,
  `(a,3)` home speed, `(a,4)` Home Ofset, `(a,5)` Home Compensation,
  `(a,6)`/`(a,7)` поз./нег. лимиты.
- Строка 9 «Kafa ayarları»: `(9,0)` kalıp adedi (= `KalıpAdedi`),
  `(9,1)` max kalıp çapı, `(9,2)` max boru çapı, `(9,3)` kalıp altlığı çapı,
  `(9,4)` pens–kalıp-merkez mesafesi, `(9,5)` толеранс смены kalıp.
- `(5,10)` — общий счётчик (Toplam Sayaç).
- Строка 10 «Mesafe Hız Ayarları»: `(10,0..10,12)` — pozycji/скорости/выжидание смазки.

### B.8 Локальные (не ПЛК)

`ModelName` (реестр), `KalıpAdedi` = `ParSettings(9,0)`, `LangSel` (реестр).

---

## C. Чего в этом режиме НЕТ (не читается FormOtomatik)

- Бинарный рецепт (`Settings` kalıp-таблица, `Selections` рецепта) — экран Reçete;
- `PrgData`, `ManualAxis`, `HedefKalip`, `Err_Reset_Bit` — другие экраны;
- тег пуска цикла — в приложении отсутствует (пуск физический + `StartEN_psw`).

## D. Анти-patterns оригинала (НЕ переносить в Rust)

1. Toggle-кнопки определяют направление записи по `BackColor` (состоянию UI),
   а не по тегу ПЛК — при рассинхроне сеть/UI разъезжаются. В Rust: решение
   всегда из прочитанного тега.
2. Везде `On Error Resume Next` — ошибки связи глотаются. В Rust: `Result` +
   индикатор состояния связи.
3. `AxisStatus[9][4] = 0` (сброс счётчика) — запись в массив статуса без
   подтверждений. В новом UI — через предохранитель.
