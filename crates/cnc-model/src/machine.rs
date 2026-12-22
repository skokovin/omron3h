//! Предметная модель станка «217 CNC32R3» (NX102-1200).
//!
//! Размерности — подтверждённые реальным ПЛК (TASK1, PCAP): `BukumData` = 50×20 LREAL
//! (8000 B на проводе), файл рецепта хранит 200×20; `ParSettings` = 10×20 (строки
//! паролей 10 на этом ПЛК НЕТ — legacy-проверку лицензии `psw * 1234` не переносим);
//! `Settings` = 20×20; `AxisStatus` = 10×10; `ManualSettings` = 32×5 (по Adresleme;
//! API не зашивает размер жёстко — на случай 33×6); `Selections`/`ParSelections`/
//! `ManualAxis` = BOOL[32] (на проводе — u32 LE bitmask, см. TASK1).
//!
//! Не переносим (мёртвый/тестовый legacy VB): скаляры `gun`/`ay`/`yil`/`bugun`
//! (константы 111/222/333 каждый тик), строку паролей `ParSettings[10]`, мёртвые
//! константы `PD_RollingHiz=7`/`PD_RotasyonAci=8` (в факту col 7 = угол ротации,
//! col 8 = скорость rolling — см. `StepOp::Rolling`).

use crate::error::ModelError;

/// Число строк `BukumData`, реально загружаемых с ПЛК (50×20 LREAL = 8000 B).
pub const BUKUM_ROWS: usize = 50;
/// Число столбцов `BukumData`.
pub const BUKUM_COLS: usize = 20;
/// Число строк `BukumData` в формате файла рецепта (ПЛК хранит 200×20).
pub const RECIPE_BUKUM_ROWS: usize = 200;
/// Число строк `Settings`.
pub const SETTINGS_ROWS: usize = 20;
/// Число столбцов `Settings`.
pub const SETTINGS_COLS: usize = 20;
/// Число строк `ParSettings` (подтверждено PCAP: 10×20 = 1600 B).
pub const PAR_SETTINGS_ROWS: usize = 10;
/// Число столбцов `ParSettings`.
pub const PAR_SETTINGS_COLS: usize = 20;
/// Число строк `AxisStatus` (строки 0–8 — оси, строка 9 — общая).
pub const AXIS_STATUS_ROWS: usize = 10;
/// Число столбцов `AxisStatus`.
pub const AXIS_STATUS_COLS: usize = 10;
/// Строк `ManualSettings` по умолчанию (32×5 по Adresleme; возможно 33×6).
pub const MANUAL_SETTINGS_DEFAULT_ROWS: usize = 32;
/// Столбцов `ManualSettings` по умолчанию (скорость/момент/pos1/pos2/pos3).
pub const MANUAL_SETTINGS_DEFAULT_COLS: usize = 5;
/// Длина BOOL-массивов `Selections`/`ParSelections`/`ManualAxis`.
pub const BOOL32_LEN: usize = 32;

/// Типизированная операция одной строки `BukumData` (столбец 0 — битовая маска).
///
/// Колонки 0..=19 строки: см. `VB_PROTOCOL_MAP.md` §4 и `RECIPE_FORMATS.md` §1.2.
/// Все числовые поля хранятся как `f64` (LREAL-носитель), как в PLC.
#[derive(Debug, Clone, PartialEq)]
pub enum StepOp {
    /// `Büküm` (гиб), op = 1. Скорости осей — cols 10..=18; cols {7,8,9,19} сохранены
    /// как `reserved` для lossless round-trip.
    Bukum {
        /// Col 1 — № kalıp (`PD_MouldNo`).
        mould_no: f64,
        /// Col 2 — ilerleme (подача).
        feed: f64,
        /// Col 3 — döndürme (поворот).
        rotation: f64,
        /// Col 4 — `Büküm_Açısı` (угол гиба).
        bend_angle: f64,
        /// Col 5 — угол восстановления (`esneme alma`).
        springback_angle: f64,
        /// Col 6 — прочее (в CSV-экспорте — «yay boyu»; семантика в büküm-раскладке
        /// кодом не определена, сохраняется как есть).
        col6_aux: f64,
        /// Cols 10..=18 — скорости осей: araba, rotasyon, büküm, kalıp S/S, kalıp Y/A,
        /// mengene, dayama, kızak, malafa (`MainModule.vb:268-276`).
        speeds: [f64; 9],
        /// Cols {7, 8, 9, 19} — в büküm-строках не используются (сохраняются
        /// для lossless round-trip).
        reserved: [f64; 4],
    },
    /// `Rolling` (валик), op = 2. ВНИМАНИЕ: col 7 = угол ротации, col 8 = скорость
    /// rolling (фактическое использование в коде VB; мёртвые константы
    /// `PD_RollingHiz=7`/`PD_RotasyonAci=8` перепутаны и НЕ переносятся).
    Rolling {
        /// Col 1 — № kalıp.
        mould_no: f64,
        /// Col 2 — ilerleme.
        feed: f64,
        /// Col 3 — döndürme.
        rotation: f64,
        /// Col 4 — `PD_BukumAci1` (угол 1).
        angle1: f64,
        /// Col 5 — `PD_BukumAci2` (угол 2).
        angle2: f64,
        /// Col 6 — `PD_YayBoyu` (длина пружины/дуги).
        arc_length: f64,
        /// Col 7 — угол ротации (в UI показывается в % от `ParSettings(0,0)`).
        rotation_angle: f64,
        /// Col 8 — скорость rolling.
        rolling_speed: f64,
        /// Col 9 — `PD_RollingCap1` (çap1).
        dia1: f64,
        /// Col 10 — `PD_RollingCap2` (çap2).
        dia2: f64,
        /// Col 11 — `PD_Hatfe` (шаг/питч).
        pitch: f64,
        /// Cols 12..=19 — хвост строки (в rolling-раскладке не используется).
        tail: [f64; 8],
    },
    /// `Delme` (сверление), op = 4. Используется только при `DelmeVar`
    /// (`ParSelections[20]`).
    Delme {
        /// Col 1 — № kalıp.
        mould_no: f64,
        /// Col 2 — ilerleme.
        feed: f64,
        /// Col 3 — döndürme.
        rotation: f64,
        /// Cols 4..=19 — хвост (сохраняется как есть для round-trip).
        raw_tail: [f64; 16],
    },
    /// `Özelİşlem` (специальные движения), op = 8. Коды осей cols 7..=11:
    /// 1=araba, 2=rotasyon, 3=mengene, 4=dayama, 5=büküm, 6=pens, 7=malafa, 8=kızak,
    /// 9=delme, 10=kalıp Y/A, 11=kalıp S/S, 12=NOP (валидация 1..=12).
    Special {
        /// Col 1 — № kalıp.
        mould_no: f64,
        /// Cols 2..=6 — позиции pos1..pos5 (в hex-импорте `/10` только для кодов
        /// осей {1, 2, 5, 11}).
        positions: [f64; 5],
        /// Cols 7..=11 — коды осей (1..=12).
        axis_codes: [u8; 5],
        /// Cols 12..=16 — скорости 1..5 (`PD_Hız1..5`).
        speeds: [f64; 5],
        /// Cols 17..=19 — хвост.
        tail: [f64; 3],
    },
    /// `Son` (конец программы), op = 16.
    End {
        /// Col 1 — № kalıp.
        mould_no: f64,
        /// Col 2 — итоговая длина трубы (`ToplamBoruBoyu`-семантика).
        total_length: f64,
        /// Cols 3..=19 — хвост (col 3 в hex-импорте получает döndürme).
        raw_rest: [f64; 17],
    },
    /// `İşlemsiz` (без операции), op = 32.
    NoOp,
    /// Неизвестная/не разобранная операция — строка сохранена целиком (lossless).
    /// Сюда же преобразуется `Special` с невалидным кодом оси (lossless-фолбэк).
    EmptyOrUnknown {
        /// Исходная строка целиком.
        raw: [f64; BUKUM_COLS],
    },
}

/// Одна строка `BukumData`: типизированная операция + бит Durma + остаток col 0.
///
/// Col 0 — LREAL-носитель битовой маски: `op_code = (raw as i64) & 0xFF`,
/// `durma = (raw as i64) & 0x100`. Старшие биты и дробная часть col 0 сохраняются в
/// [`raw_opcode_extra`], что гарантирует lossless round-trip
/// `to_raw_row` → `from_raw_row`.
#[derive(Debug, Clone, PartialEq)]
pub struct BukumStep {
    /// Типизированная операция.
    pub op: StepOp,
    /// Бит Durma (0x100) — «есть остановка» (`FormBükümAyar` Button18-22).
    pub durma: bool,
    /// Остаток col 0 после вычета `op_code` и бита Durma (старшие биты/дробная часть).
    ///
    /// Инвариант lossless round-trip: значение НЕ должно содержать бит `0x100`
    /// (иначе при `to_raw_row` → `from_raw_row` этот бит «перетечёт» в [`durma`]).
    /// [`BukumStep::from_raw_row`] такой инвариант всегда соблюдает.
    pub raw_opcode_extra: f64,
}

impl BukumStep {
    /// Разбор сырой строки `BukumData` в типизированный шаг (всегда успешен:
    /// неизвестные операции и невалидные коды осей Special уходят в
    /// [`StepOp::EmptyOrUnknown`] с сохранением строки — lossless, без паник).
    #[must_use]
    pub fn from_raw_row(raw: &[f64; BUKUM_COLS]) -> Self {
        let raw0 = raw[0];
        let raw0_i = raw0 as i64;
        let op_code = (raw0_i & 0xFF) as u8;
        let durma = (raw0_i & 0x100) != 0;
        let raw_opcode_extra = raw0 - op_code as f64 - f64::from(durma) * 256.0;

        let op = match op_code {
            1 => StepOp::Bukum {
                mould_no: raw[1],
                feed: raw[2],
                rotation: raw[3],
                bend_angle: raw[4],
                springback_angle: raw[5],
                col6_aux: raw[6],
                speeds: [
                    raw[10], raw[11], raw[12], raw[13], raw[14], raw[15], raw[16], raw[17], raw[18],
                ],
                reserved: [raw[7], raw[8], raw[9], raw[19]],
            },
            2 => StepOp::Rolling {
                mould_no: raw[1],
                feed: raw[2],
                rotation: raw[3],
                angle1: raw[4],
                angle2: raw[5],
                arc_length: raw[6],
                rotation_angle: raw[7],
                rolling_speed: raw[8],
                dia1: raw[9],
                dia2: raw[10],
                pitch: raw[11],
                tail: [
                    raw[12], raw[13], raw[14], raw[15], raw[16], raw[17], raw[18], raw[19],
                ],
            },
            4 => StepOp::Delme {
                mould_no: raw[1],
                feed: raw[2],
                rotation: raw[3],
                raw_tail: [
                    raw[4], raw[5], raw[6], raw[7], raw[8], raw[9], raw[10], raw[11], raw[12],
                    raw[13], raw[14], raw[15], raw[16], raw[17], raw[18], raw[19],
                ],
            },
            8 => match special_op(raw) {
                Some(op) => op,
                None => StepOp::EmptyOrUnknown { raw: *raw },
            },
            16 => StepOp::End {
                mould_no: raw[1],
                total_length: raw[2],
                raw_rest: [
                    raw[3], raw[4], raw[5], raw[6], raw[7], raw[8], raw[9], raw[10], raw[11],
                    raw[12], raw[13], raw[14], raw[15], raw[16], raw[17], raw[18], raw[19],
                ],
            },
            32 => StepOp::NoOp,
            _ => StepOp::EmptyOrUnknown { raw: *raw },
        };

        Self {
            op,
            durma,
            raw_opcode_extra,
        }
    }

    /// Сборка сырой строки `BukumData` (обратная [`Self::from_raw_row`], lossless).
    #[must_use]
    pub fn to_raw_row(&self) -> [f64; BUKUM_COLS] {
        let mut raw = [0.0; BUKUM_COLS];
        raw[0] = self.op_code() as f64 + f64::from(self.durma) * 256.0 + self.raw_opcode_extra;

        match &self.op {
            StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                springback_angle,
                col6_aux,
                speeds,
                reserved,
            } => {
                raw[1] = *mould_no;
                raw[2] = *feed;
                raw[3] = *rotation;
                raw[4] = *bend_angle;
                raw[5] = *springback_angle;
                raw[6] = *col6_aux;
                for (k, &speed) in speeds.iter().enumerate() {
                    raw[10 + k] = speed;
                }
                raw[7] = reserved[0];
                raw[8] = reserved[1];
                raw[9] = reserved[2];
                raw[19] = reserved[3];
            }
            StepOp::Rolling {
                mould_no,
                feed,
                rotation,
                angle1,
                angle2,
                arc_length,
                rotation_angle,
                rolling_speed,
                dia1,
                dia2,
                pitch,
                tail,
            } => {
                raw[1] = *mould_no;
                raw[2] = *feed;
                raw[3] = *rotation;
                raw[4] = *angle1;
                raw[5] = *angle2;
                raw[6] = *arc_length;
                raw[7] = *rotation_angle;
                raw[8] = *rolling_speed;
                raw[9] = *dia1;
                raw[10] = *dia2;
                raw[11] = *pitch;
                for (k, &value) in tail.iter().enumerate() {
                    raw[12 + k] = value;
                }
            }
            StepOp::Delme {
                mould_no,
                feed,
                rotation,
                raw_tail,
            } => {
                raw[1] = *mould_no;
                raw[2] = *feed;
                raw[3] = *rotation;
                for (k, &value) in raw_tail.iter().enumerate() {
                    raw[4 + k] = value;
                }
            }
            StepOp::Special {
                mould_no,
                positions,
                axis_codes,
                speeds,
                tail,
            } => {
                raw[1] = *mould_no;
                for (k, &pos) in positions.iter().enumerate() {
                    raw[2 + k] = pos;
                }
                for (k, &code) in axis_codes.iter().enumerate() {
                    raw[7 + k] = code as f64;
                }
                for (k, &speed) in speeds.iter().enumerate() {
                    raw[12 + k] = speed;
                }
                for (k, &value) in tail.iter().enumerate() {
                    raw[17 + k] = value;
                }
            }
            StepOp::End {
                mould_no,
                total_length,
                raw_rest,
            } => {
                raw[1] = *mould_no;
                raw[2] = *total_length;
                for (k, &value) in raw_rest.iter().enumerate() {
                    raw[3 + k] = value;
                }
            }
            StepOp::NoOp => {}
            StepOp::EmptyOrUnknown { raw: source } => raw.copy_from_slice(source),
        }

        raw
    }

    /// Код операции (младший байт col 0): 1/2/4/8/16/32 либо фактический код для
    /// [`StepOp::EmptyOrUnknown`].
    #[must_use]
    pub fn op_code(&self) -> u8 {
        match &self.op {
            StepOp::Bukum { .. } => 1,
            StepOp::Rolling { .. } => 2,
            StepOp::Delme { .. } => 4,
            StepOp::Special { .. } => 8,
            StepOp::End { .. } => 16,
            StepOp::NoOp => 32,
            StepOp::EmptyOrUnknown { raw } => ((raw[0] as i64) & 0xFF) as u8,
        }
    }

    /// Строка — конец программы (`Son`, op = 16).
    #[must_use]
    pub fn is_end(&self) -> bool {
        self.op_code() == 16
    }
}

/// Разбор `Special` (op = 8): коды осей cols 7..=11 должны быть целыми 1..=12;
/// иначе `None` (caller уходит в lossless-фолбэк `EmptyOrUnknown`).
fn special_op(raw: &[f64; BUKUM_COLS]) -> Option<StepOp> {
    let mut axis_codes = [0u8; 5];
    for (k, code) in axis_codes.iter_mut().enumerate() {
        let value = raw[7 + k];
        if value.fract() == 0.0 && (1.0..=12.0).contains(&value) {
            *code = value as u8;
        } else {
            return None;
        }
    }
    Some(StepOp::Special {
        mould_no: raw[1],
        positions: [raw[2], raw[3], raw[4], raw[5], raw[6]],
        axis_codes,
        speeds: [raw[12], raw[13], raw[14], raw[15], raw[16]],
        tail: [raw[17], raw[18], raw[19]],
    })
}

/// Индекс первой строки программы с `Son` (op = 16) — аналог `PrgSonAdr`
/// (`(BukumData(i,0) And 255) = 16`), иначе `None`.
#[must_use]
pub fn program_end_index(rows: &[[f64; BUKUM_COLS]]) -> Option<usize> {
    rows.iter().position(|row| ((row[0] as i64) & 0xFF) == 16)
}

/// Скорость → проценты от базы: `value * 100 / base` (VB: экраны FormManuel/FormHızAyar/
/// FormRollingAyar делят на `ParSettings(axis,0)`).
///
/// # Errors
/// [`ModelError::InvalidBase`], если `base <= 0.0`.
pub fn speed_to_percent(speed: f64, base: f64) -> Result<f64, ModelError> {
    if base > 0.0 {
        Ok(speed * 100.0 / base)
    } else {
        Err(ModelError::InvalidBase { base })
    }
}

/// Проценты → скорость: `percent * base / 100` (обратная [`speed_to_percent`]).
///
/// # Errors
/// [`ModelError::InvalidBase`], если `base <= 0.0`.
pub fn percent_to_speed(percent: f64, base: f64) -> Result<f64, ModelError> {
    if base > 0.0 {
        Ok(percent * base / 100.0)
    } else {
        Err(ModelError::InvalidBase { base })
    }
}

/// Строка одной сервооси (`AxisStatus[axis][0..=2]`, оси 0..=8).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisRow {
    /// Позиция (мм или °).
    pub position: f64,
    /// Скорость (в UI — % от `ParSettings(axis,0)`).
    pub speed: f64,
    /// Момент, %.
    pub torque: f64,
}

/// Лёгкая вью поверх `AxisStatus` (10×10) без копирования данных.
///
/// Строки 0..=8 — сервооси (position/speed/torque), строка 9 — общая
/// (`FormOtomatik`: активный kalıp, статус машины, код аварии, счётчик деталей).
#[derive(Debug, Clone, Copy)]
pub struct AxisStatusView<'a> {
    /// Исходный массив.
    pub rows: &'a [[f64; AXIS_STATUS_COLS]; AXIS_STATUS_ROWS],
}

impl<'a> AxisStatusView<'a> {
    /// Обёртка существующего массива.
    pub const fn new(rows: &'a [[f64; AXIS_STATUS_COLS]; AXIS_STATUS_ROWS]) -> Self {
        Self { rows }
    }

    /// Строка оси `axis` (0..=8); для строки 9 и вне диапазона — `None`.
    #[must_use]
    pub fn axis(&self, axis: usize) -> Option<AxisRow> {
        if axis > 8 {
            return None;
        }
        Some(AxisRow {
            position: self.rows[axis][0],
            speed: self.rows[axis][1],
            torque: self.rows[axis][2],
        })
    }

    /// `(9,0)` — активный kalıp.
    #[must_use]
    pub fn active_mould(&self) -> f64 {
        self.rows[9][0]
    }

    /// `(9,1)` — общий статус машины (0 «Referans Yap» … 8 «Boru Boyu Makineden Uzun»).
    #[must_use]
    pub fn machine_status_code(&self) -> f64 {
        self.rows[9][1]
    }

    /// `(9,2)` — код аварии 1..=35 (0 — квитирование).
    #[must_use]
    pub fn alarm_code(&self) -> f64 {
        self.rows[9][2]
    }

    /// `(9,4)` — счётчик деталей (запись 0 = сброс).
    #[must_use]
    pub fn part_counter(&self) -> f64 {
        self.rows[9][4]
    }

    /// `(9,5)` — отображаемое значение (Label20).
    #[must_use]
    pub fn aux_col5(&self) -> f64 {
        self.rows[9][5]
    }
}

/// Лёгкая вью поверх `ParSettings` (10×20) без копирования данных.
///
/// Строки 0..=8 — параметры осей (cols 0..=7: макс. скорость, разгон, торможение,
/// homing-скорость, offset, компенсация, лимиты +/-), строка 9 — общие.
#[derive(Debug, Clone, Copy)]
pub struct ParSettingsView<'a> {
    /// Исходный массив.
    pub rows: &'a [[f64; PAR_SETTINGS_COLS]; PAR_SETTINGS_ROWS],
}

impl<'a> ParSettingsView<'a> {
    /// Обёртка существующего массива.
    pub const fn new(rows: &'a [[f64; PAR_SETTINGS_COLS]; PAR_SETTINGS_ROWS]) -> Self {
        Self { rows }
    }

    /// Параметр оси `axis` (0..=8), колонка `col` (0..=7); иначе `None`.
    #[must_use]
    pub fn axis_param(&self, axis: usize, col: usize) -> Option<f64> {
        if axis <= 8 && col <= 7 {
            Some(self.rows[axis][col])
        } else {
            None
        }
    }

    /// Общий параметр строки 9, колонка `col` (0..=4); иначе `None`.
    #[must_use]
    pub fn common(&self, col: usize) -> Option<f64> {
        if col <= 4 {
            Some(self.rows[9][col])
        } else {
            None
        }
    }

    /// `(2,6)` — `MaxBükümAçı` (лимитная колонка 6 используется как макс. угол гиба).
    #[must_use]
    pub fn max_bend_angle(&self) -> f64 {
        self.rows[2][6]
    }

    /// `(5,0)` — MinBar (давление тисков).
    #[must_use]
    pub fn min_bar(&self) -> f64 {
        self.rows[5][0]
    }

    /// `(5,1)` — MaxBar.
    #[must_use]
    pub fn max_bar(&self) -> f64 {
        self.rows[5][1]
    }

    /// `(4,7)` — MinKafaYA.
    #[must_use]
    pub fn min_kafa_ya(&self) -> f64 {
        self.rows[4][7]
    }

    /// `(4,6)` — MaxKafaYA.
    #[must_use]
    pub fn max_kafa_ya(&self) -> f64 {
        self.rows[4][6]
    }

    /// `(0,0)` — макс. скорость каретки: база % для всех масштабирований скоростей.
    #[must_use]
    pub fn base_max_speed(&self) -> f64 {
        self.rows[0][0]
    }
}

/// Лёгкая вью поверх `Settings` (20×20) без копирования данных (строка 9 — KAFA).
#[derive(Debug, Clone, Copy)]
pub struct SettingsView<'a> {
    /// Исходный массив.
    pub rows: &'a [[f64; SETTINGS_COLS]; SETTINGS_ROWS],
}

impl<'a> SettingsView<'a> {
    /// Обёртка существующего массива.
    pub const fn new(rows: &'a [[f64; SETTINGS_COLS]; SETTINGS_ROWS]) -> Self {
        Self { rows }
    }

    /// `(9,0)` — диаметр трубы.
    #[must_use]
    pub fn pipe_dia(&self) -> f64 {
        self.rows[9][0]
    }

    /// `(9,1..=4)` — диаметры kalıp 1..4.
    #[must_use]
    pub fn mould_dias(&self) -> [f64; 4] {
        [
            self.rows[9][1],
            self.rows[9][2],
            self.rows[9][3],
            self.rows[9][4],
        ]
    }

    /// `(9,5)` — длина «ложки» (kaşık boyu).
    #[must_use]
    pub fn spoon_len(&self) -> f64 {
        self.rows[9][5]
    }

    /// `(9,6..=9)` — длины санок kızak 1..4.
    #[must_use]
    pub fn slide_lens(&self) -> [f64; 4] {
        [
            self.rows[9][6],
            self.rows[9][7],
            self.rows[9][8],
            self.rows[9][9],
        ]
    }

    /// `(10,14)` — «Boru Uzama Mesafesi» (UI 0..250).
    #[must_use]
    pub fn pipe_elongation(&self) -> f64 {
        self.rows[10][14]
    }
}

/// Лёгкая вью поверх `Selections` (BOOL[32]) — режимы работы (`VB_PROTOCOL_MAP.md` §9.1).
#[derive(Debug, Clone, Copy)]
pub struct SelectionsView<'a> {
    /// Исходный массив.
    pub bits: &'a [bool; BOOL32_LEN],
}

impl<'a> SelectionsView<'a> {
    /// Обёртка существующего массива.
    pub const fn new(bits: &'a [bool; BOOL32_LEN]) -> Self {
        Self { bits }
    }

    /// Бит `i` (0..=31); вне диапазона — `None`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<bool> {
        self.bits.get(index).copied()
    }

    /// 0 — NC-гиб.
    #[must_use]
    pub fn nc_bending(&self) -> bool {
        self.bits[0]
    }

    /// 1 — malafa вкл/выкл.
    #[must_use]
    pub fn malafa(&self) -> bool {
        self.bits[1]
    }

    /// 2 — mengene+dayama последнего гиба — manuel.
    #[must_use]
    pub fn mengene_dayama_last_manual(&self) -> bool {
        self.bits[2]
    }

    /// 3 — mengene+dayama вместе.
    #[must_use]
    pub fn mengene_dayama_together(&self) -> bool {
        self.bits[3]
    }

    /// 4 — malafa в rolling.
    #[must_use]
    pub fn malafa_in_rolling(&self) -> bool {
        self.bits[4]
    }

    /// 5 — araba+rotasyon вместе.
    #[must_use]
    pub fn araba_rotation_together(&self) -> bool {
        self.bits[5]
    }

    /// 6 — смена kalıp вместе с ротацией.
    #[must_use]
    pub fn mould_change_with_rotation(&self) -> bool {
        self.bits[6]
    }

    /// 7 — «отход pens последнего гиба» (принудительно 0, если пред. строка Rolling).
    #[must_use]
    pub fn pens_retract_last_bend(&self) -> bool {
        self.bits[7]
    }

    /// 8 — malafa назад.
    #[must_use]
    pub fn malafa_back(&self) -> bool {
        self.bits[8]
    }

    /// 11 — профильный kalıp.
    #[must_use]
    pub fn profile_mould(&self) -> bool {
        self.bits[11]
    }

    /// 12 — ручная смазка.
    #[must_use]
    pub fn manual_lubrication(&self) -> bool {
        self.bits[12]
    }

    /// 13 — ручная смазка malafa.
    #[must_use]
    pub fn manual_malafa_lubrication(&self) -> bool {
        self.bits[13]
    }

    /// 14 — kalıp rolling 1.
    #[must_use]
    pub fn rolling_mould_1(&self) -> bool {
        self.bits[14]
    }

    /// 15 — kalıp rolling 2.
    #[must_use]
    pub fn rolling_mould_2(&self) -> bool {
        self.bits[15]
    }

    /// 16 — kalıp rolling 3.
    #[must_use]
    pub fn rolling_mould_3(&self) -> bool {
        self.bits[16]
    }

    /// 18 — «сначала ротация, потом araba».
    #[must_use]
    pub fn rotation_before_araba(&self) -> bool {
        self.bits[18]
    }
}

/// Лёгкая вью поверх `ParSelections` (BOOL[32]) — служебные биты
/// (`VB_PROTOCOL_MAP.md` §9.2).
#[derive(Debug, Clone, Copy)]
pub struct ParSelectionsView<'a> {
    /// Исходный массив.
    pub bits: &'a [bool; BOOL32_LEN],
}

impl<'a> ParSelectionsView<'a> {
    /// Обёртка существующего массива.
    pub const fn new(bits: &'a [bool; BOOL32_LEN]) -> Self {
        Self { bits }
    }

    /// Homing/старт оси `i` (0..=8: araba, rotasyon, büküm, kalıp S/S, kalıp Y/A,
    /// mengene, dayama, kızak, malafa); иначе `None`.
    #[must_use]
    pub fn home_axis(&self, index: usize) -> Option<bool> {
        if index <= 8 {
            Some(self.bits[index])
        } else {
            None
        }
    }

    /// 9 — RefReset.
    #[must_use]
    pub fn ref_reset(&self) -> bool {
        self.bits[9]
    }

    /// Сброс ошибки `n` (1..=9 → индексы 10..=18); иначе `None`.
    #[must_use]
    pub fn error_reset(&self, n: usize) -> Option<bool> {
        if (1..=9).contains(&n) {
            Some(self.bits[9 + n])
        } else {
            None
        }
    }

    /// 20 — `DelmeVar`: наличие сверлильного узла (глобал `DelmeVar`).
    #[must_use]
    pub fn delme_enabled(&self) -> bool {
        self.bits[20]
    }

    /// Включение проверки срока парольной группы `n` (1..=5 → индексы 21..=25;
    /// в VB все константы `psw*en` = 21 — см. открытые вопросы TASK1); иначе `None`.
    #[must_use]
    pub fn psw_group_enabled(&self, n: usize) -> Option<bool> {
        if (1..=5).contains(&n) {
            Some(self.bits[20 + n])
        } else {
            None
        }
    }
}

/// Лёгкая вью поверх слов входов/выходов NX (без копирования).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IoStatusView {
    /// `NX_INPUT_W0` (тип 0x00D2 WORD на живом ПЛК).
    pub nx_input_w0: u16,
    /// `NX_OUTPUT_W0`.
    pub nx_output_w0: u16,
}

/// Старшее слово 32-битного тега входов/выходов оси: `val >> 16` (VB-аналог
/// `*_Inputs / 65536`, Formİzleme.vb:312-322).
#[must_use]
pub fn axis_io_high_word(val: u32) -> u16 {
    (val >> 16) as u16
}

/// BOOL[32] → u32 LE bitmask (формат ответа `0xCC` на живом NX102, TASK1).
#[must_use]
pub fn bool32_from_u32(mask: u32) -> [bool; BOOL32_LEN] {
    let mut bits = [false; BOOL32_LEN];
    let mut i = 0;
    while i < BOOL32_LEN {
        bits[i] = (mask >> i) & 1 == 1;
        i += 1;
    }
    bits
}

/// BOOL[32] → u32 LE bitmask (обратная [`bool32_from_u32`]).
#[must_use]
pub fn bool32_to_u32(bits: &[bool; BOOL32_LEN]) -> u32 {
    let mut mask = 0u32;
    for (i, &bit) in bits.iter().enumerate() {
        if bit {
            mask |= 1u32 << i;
        }
    }
    mask
}

/// `ManualSettings` — ручные уставки по осям (по умолчанию 32×5: скорость, момент/
/// давление, pos1, pos2, pos3). Хранится как `Vec<[f64; 5]>` с проверкой границ —
/// API не зашивает число строк жёстко (запас на возможную конфигурацию 33×6).
///
/// Строка 11 — ручные параметры rolling (`FormRollingAyar`, Man-режим):
/// `(11,0)` скорость, `(11,1)` длина пружины, `(11,2)/(11,3)` углы гиба 1/2,
/// `(11,4)` угол ротации.
#[derive(Debug, Clone, PartialEq)]
pub struct ManualSettings {
    /// Строки уставок.
    pub rows: Vec<[f64; MANUAL_SETTINGS_DEFAULT_COLS]>,
}

impl ManualSettings {
    /// Создать пустые уставки (нули) на `rows` строк.
    #[must_use]
    pub fn new(rows: usize) -> Self {
        Self {
            rows: vec![[0.0; MANUAL_SETTINGS_DEFAULT_COLS]; rows],
        }
    }

    /// Значение `(row, col)`; `None` при выходе за границы.
    #[must_use]
    pub fn get(&self, row: usize, col: usize) -> Option<f64> {
        self.rows.get(row)?.get(col).copied()
    }

    /// Записать значение; `false` при выходе за границы.
    pub fn set(&mut self, row: usize, col: usize, value: f64) -> bool {
        match self.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
            Some(cell) => {
                *cell = value;
                true
            }
            None => false,
        }
    }

    /// Строка 11 (ручные параметры rolling).
    #[must_use]
    pub fn rolling_row(&self) -> Option<[f64; MANUAL_SETTINGS_DEFAULT_COLS]> {
        self.rows.get(11).copied()
    }

    /// `(11,0)` — скорость rolling (ручной режим).
    #[must_use]
    pub fn rolling_speed(&self) -> Option<f64> {
        self.get(11, 0)
    }

    /// `(11,1)` — длина пружины rolling.
    #[must_use]
    pub fn rolling_spring_length(&self) -> Option<f64> {
        self.get(11, 1)
    }

    /// `(11,2)` — угол гиба rolling 1.
    #[must_use]
    pub fn rolling_bend_angle_1(&self) -> Option<f64> {
        self.get(11, 2)
    }

    /// `(11,3)` — угол гиба rolling 2.
    #[must_use]
    pub fn rolling_bend_angle_2(&self) -> Option<f64> {
        self.get(11, 3)
    }

    /// `(11,4)` — угол ротации rolling (pos3).
    #[must_use]
    pub fn rolling_rotation_angle(&self) -> Option<f64> {
        self.get(11, 4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;

    fn sample_steps() -> Vec<BukumStep> {
        vec![
            // Büküm с битом Durma, скоростями cols 10..=18 и дробным остатком col 0.
            BukumStep {
                op: StepOp::Bukum {
                    mould_no: 3.0,
                    feed: 100.0,
                    rotation: 0.0,
                    bend_angle: 91.0,
                    springback_angle: 0.0,
                    col6_aux: 350.0,
                    speeds: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0],
                    reserved: [7.0, 8.0, 9.0, 19.0],
                },
                durma: true,
                raw_opcode_extra: 0.5,
            },
            // Rolling: col 7 = rotation_angle, col 8 = rolling_speed (не перепутаны!).
            BukumStep {
                op: StepOp::Rolling {
                    mould_no: 1.0,
                    feed: 105.0,
                    rotation: 90.0,
                    angle1: 12.5,
                    angle2: 12.5,
                    arc_length: 600.0,
                    rotation_angle: 42.0,
                    rolling_speed: 149.8,
                    dia1: 300.0,
                    dia2: 0.0,
                    pitch: 0.0,
                    tail: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::Delme {
                    mould_no: 2.0,
                    feed: 500.0,
                    rotation: -179.0,
                    raw_tail: [4.0; 16],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::Special {
                    mould_no: 0.0,
                    positions: [10.0, 20.0, 30.0, 40.0, 50.0],
                    axis_codes: [1, 2, 5, 11, 12],
                    speeds: [100.0, 200.0, 300.0, 400.0, 500.0],
                    tail: [0.0, 0.0, 0.0],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::End {
                    mould_no: 3.0,
                    total_length: 100.0,
                    raw_rest: [9.0; 17],
                },
                durma: true,
                // ВНИМАНИЕ: extra не должен содержать бит 0x100 (иначе он
                // «перетечёт» в durma при to_raw_row → from_raw_row).
                raw_opcode_extra: 0.25,
            },
            BukumStep {
                op: StepOp::NoOp,
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::EmptyOrUnknown {
                    raw: [0.0; BUKUM_COLS],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
        ]
    }

    #[test]
    fn round_trip_all_step_ops() {
        for step in sample_steps() {
            let raw = step.to_raw_row();
            let back = BukumStep::from_raw_row(&raw);
            assert_eq!(
                back,
                step,
                "round-trip failed for op code {}",
                step.op_code()
            );
            assert_eq!(back.op_code(), step.op_code());
            assert_eq!(back.durma, step.durma);
        }
    }

    #[test]
    fn from_raw_row_parses_real_world_rows() {
        // Реальная строка «25 rollingli»: [1, 3, 100, 0, 91, 0, 350, ...] + скорости.
        let mut raw = [0.0; BUKUM_COLS];
        raw[0] = 1.0;
        raw[1] = 3.0;
        raw[2] = 100.0;
        raw[4] = 91.0;
        raw[6] = 350.0;
        raw[10] = 299.6;
        raw[11] = 90.5;
        let step = BukumStep::from_raw_row(&raw);
        assert_eq!(step.op_code(), 1);
        assert!(!step.durma);
        match &step.op {
            StepOp::Bukum {
                mould_no,
                feed,
                bend_angle,
                col6_aux,
                speeds,
                reserved,
                ..
            } => {
                assert_eq!(
                    (*mould_no, *feed, *bend_angle, *col6_aux),
                    (3.0, 100.0, 91.0, 350.0)
                );
                assert_eq!(speeds[0], 299.6); // araba
                assert_eq!(speeds[1], 90.5); // rotasyon
                assert_eq!(*reserved, [0.0; 4]);
            }
            other => panic!("ожидался Bukum, получен {other:?}"),
        }

        // col 0 = 257 → op 1 + Durma (реальные данные «25 rollingli»).
        let raw257 = [
            257.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        let step = BukumStep::from_raw_row(&raw257);
        assert!(step.durma);
        assert_eq!(step.op_code(), 1);
        assert_eq!(step.raw_opcode_extra, 0.0);
        assert_eq!(step.to_raw_row()[0], 257.0);
    }

    #[test]
    fn rolling_cols_7_8_not_swapped() {
        // Реальная rolling-строка «san2» row 2: [2, 1, 199, 0, 5, 5, 200, 1, 299.6, 6, ...].
        let raw = [
            2.0, 1.0, 199.0, 0.0, 5.0, 5.0, 200.0, 1.0, 299.6, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        let step = BukumStep::from_raw_row(&raw);
        match &step.op {
            StepOp::Rolling {
                rotation_angle,
                rolling_speed,
                dia1,
                arc_length,
                ..
            } => {
                assert_eq!(*rotation_angle, 1.0); // col 7 — угол ротации
                assert_eq!(*rolling_speed, 299.6); // col 8 — скорость rolling
                assert_eq!(*dia1, 6.0); // col 9 — çap1
                assert_eq!(*arc_length, 200.0); // col 6 — yay
            }
            other => panic!("ожидался Rolling, получен {other:?}"),
        }
    }

    #[test]
    fn special_valid_and_invalid_axis_codes() {
        // Реальная Special-строка «25 rollingli» row 2: коды осей {2, 10, 3, 6, 1}.
        let mut raw = [0.0; BUKUM_COLS];
        raw[0] = 8.0;
        raw[7] = 2.0;
        raw[8] = 10.0;
        raw[9] = 3.0;
        raw[10] = 6.0;
        raw[11] = 1.0;
        let step = BukumStep::from_raw_row(&raw);
        match &step.op {
            StepOp::Special { axis_codes, .. } => assert_eq!(*axis_codes, [2, 10, 3, 6, 1]),
            other => panic!("ожидался Special, получен {other:?}"),
        }
        // Невалидный код оси (0) → lossless-фолбэк EmptyOrUnknown, без паник.
        let mut bad = raw;
        bad[7] = 0.0;
        let step = BukumStep::from_raw_row(&bad);
        assert_eq!(step.op, StepOp::EmptyOrUnknown { raw: bad });
        assert_eq!(step.to_raw_row(), bad);
        // Дробный код → тоже EmptyOrUnknown.
        let mut frac = raw;
        frac[8] = 2.5;
        let step = BukumStep::from_raw_row(&frac);
        assert!(matches!(step.op, StepOp::EmptyOrUnknown { .. }));
    }

    #[test]
    fn unknown_and_zero_opcodes_are_lossless() {
        // op = 0 (пустая строка) и коды с неизвестным младшим байтом
        // → EmptyOrUnknown с точной строкой. (16400 = 0x4010 здесь НЕ берём:
        // 0x4010 & 0xFF = 0x10 = 16 → это Son; аномалии 4010 живут в HEX-файлах,
        // где поле — 16-битное, а не LREAL-носитель байта операции.)
        for code in [0.0, 3.0, 5.0, 7.0, 17.0, 33.0, 255.0, 1000.0, -1.0] {
            let mut raw = [7.0; BUKUM_COLS];
            raw[0] = code;
            let step = BukumStep::from_raw_row(&raw);
            assert_eq!(step.op, StepOp::EmptyOrUnknown { raw });
            assert_eq!(step.to_raw_row(), raw);
        }
        // op = 32 → NoOp.
        let raw = [
            32.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0,
            16.0, 17.0, 18.0, 19.0,
        ];
        let step = BukumStep::from_raw_row(&raw);
        assert_eq!(step.op, StepOp::NoOp);
        // NoOp теряет cols 1..=19 при to_raw_row — это ожидаемо (операция пуста);
        // lossless гарантируется для EmptyOrUnknown.
        assert_eq!(step.to_raw_row()[0], 32.0);
    }

    #[test]
    fn program_end_index_finds_son() {
        let mut rows = vec![[0.0; BUKUM_COLS]; 6];
        rows[0] = [
            1.0, 3.0, 100.0, 0.0, 91.0, 0.0, 350.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        rows[1] = [
            2.0, 1.0, 105.0, 90.0, 12.5, 12.5, 600.0, 0.0, 149.8, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        rows[2] = [
            257.0, 3.0, 105.0, -90.0, 91.0, 0.0, 350.0, 1.0, 2.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        rows[3] = [
            16.0, 3.0, 100.0, -90.0, 91.0, 0.0, 280.0, 0.0, 0.0, 78.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        assert_eq!(program_end_index(&rows), Some(3));
        assert_eq!(program_end_index(&rows[..3]), None);
        // 257 & 0xFF = 1 — не Son.
        assert_eq!(program_end_index(&rows[..2]), None);
    }

    #[test]
    fn speed_percent_conversion() -> Result<()> {
        // VB: value*100/ParSettings(0,0) и обратно value*base/100.
        assert_eq!(speed_to_percent(150.0, 300.0)?, 50.0);
        assert_eq!(percent_to_speed(50.0, 300.0)?, 150.0);
        assert_eq!(speed_to_percent(149.8, 299.6)?, 149.8 * 100.0 / 299.6);
        assert!(speed_to_percent(1.0, 0.0).is_err());
        assert!(speed_to_percent(1.0, -10.0).is_err());
        assert!(percent_to_speed(1.0, 0.0).is_err());
        match speed_to_percent(1.0, 0.0).err() {
            Some(ModelError::InvalidBase { base }) => assert_eq!(base, 0.0),
            other => panic!("ожидался InvalidBase, получен {other:?}"),
        }
        Ok(())
    }

    #[test]
    fn axis_io_high_word_is_vb_div_65536() {
        assert_eq!(axis_io_high_word(0x1234_5678), 0x1234);
        assert_eq!(axis_io_high_word(0xFFFF_0000), 0xFFFF);
        assert_eq!(axis_io_high_word(0x0000_1234), 0x0000);
        // Эквивалент VB `/ 65536` для неотрицательных значений.
        for val in [0u32, 1, 65536, 0xDEAD_BEEF, u32::MAX] {
            assert_eq!(axis_io_high_word(val), (val / 65536) as u16);
        }
    }

    #[test]
    fn bool32_bitmask_round_trip() {
        // Реальный узор из probe: Selections = 0x008002AE → биты {1,2,3,5,7,9,23}.
        let bits = bool32_from_u32(0x0080_02AE);
        let expected: Vec<usize> = vec![1, 2, 3, 5, 7, 9, 23];
        for (i, &bit) in bits.iter().enumerate() {
            assert_eq!(bit, expected.contains(&i), "бит {i}");
        }
        assert_eq!(bool32_to_u32(&bits), 0x0080_02AE);
        let all = [true; BOOL32_LEN];
        assert_eq!(bool32_to_u32(&all), u32::MAX);
        assert!(bool32_from_u32(u32::MAX).iter().all(|&b| b));
    }

    #[test]
    fn views_access_known_cells() {
        let mut axis_rows = [[0.0; AXIS_STATUS_COLS]; AXIS_STATUS_ROWS];
        axis_rows[0] = [10.0, 20.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        axis_rows[8] = [80.0, 81.0, 82.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        axis_rows[9] = [2.0, 3.0, 4.0, 0.0, 5.0, 6.0, 0.0, 0.0, 0.0, 0.0];
        let view = AxisStatusView::new(&axis_rows);
        assert_eq!(
            view.axis(0),
            Some(AxisRow {
                position: 10.0,
                speed: 20.0,
                torque: 30.0
            })
        );
        assert_eq!(view.axis(8).map(|r| r.position), Some(80.0));
        assert_eq!(view.axis(9), None);
        assert_eq!(view.axis(10), None);
        assert_eq!(view.active_mould(), 2.0);
        assert_eq!(view.machine_status_code(), 3.0);
        assert_eq!(view.alarm_code(), 4.0);
        assert_eq!(view.part_counter(), 5.0);
        assert_eq!(view.aux_col5(), 6.0);

        let mut par = [[0.0; PAR_SETTINGS_COLS]; PAR_SETTINGS_ROWS];
        par[0][0] = 299.6;
        par[2][6] = 95.0;
        par[4][6] = 11.0;
        par[4][7] = 12.0;
        par[5][0] = 1.0;
        par[5][1] = 10.0;
        par[9][3] = 7.0;
        let par = ParSettingsView::new(&par);
        assert_eq!(par.base_max_speed(), 299.6);
        assert_eq!(par.max_bend_angle(), 95.0);
        assert_eq!(par.min_kafa_ya(), 12.0);
        assert_eq!(par.max_kafa_ya(), 11.0);
        assert_eq!(par.min_bar(), 1.0);
        assert_eq!(par.max_bar(), 10.0);
        assert_eq!(par.axis_param(3, 5), Some(0.0));
        assert_eq!(par.axis_param(9, 0), None); // строка 9 — не ось
        assert_eq!(par.common(3), Some(7.0));
        assert_eq!(par.common(5), None);

        let mut settings = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        settings[9][0] = 25.0;
        settings[9][1] = 98.0;
        settings[9][2] = 120.0;
        settings[9][3] = 120.0;
        settings[9][4] = 0.0;
        settings[9][5] = 30.0;
        settings[9][6] = 300.0;
        settings[9][9] = 330.0;
        settings[10][14] = 15.0;
        let settings = SettingsView::new(&settings);
        assert_eq!(settings.pipe_dia(), 25.0);
        assert_eq!(settings.mould_dias(), [98.0, 120.0, 120.0, 0.0]);
        assert_eq!(settings.spoon_len(), 30.0);
        assert_eq!(settings.slide_lens(), [300.0, 0.0, 0.0, 330.0]);
        assert_eq!(settings.pipe_elongation(), 15.0);

        let sel = [false; BOOL32_LEN];
        let sel = SelectionsView::new(&sel);
        assert!(!sel.nc_bending());
        assert_eq!(sel.get(31), Some(false));
        assert_eq!(sel.get(32), None);
        let mut par_sel = [false; BOOL32_LEN];
        par_sel[20] = true;
        let par_sel = ParSelectionsView::new(&par_sel);
        assert!(par_sel.delme_enabled());
        assert_eq!(par_sel.home_axis(8), Some(false));
        assert_eq!(par_sel.home_axis(9), None);
        assert_eq!(par_sel.error_reset(9), Some(false));
        assert_eq!(par_sel.error_reset(10), None);
        assert_eq!(par_sel.psw_group_enabled(5), Some(false));
        assert_eq!(par_sel.psw_group_enabled(6), None);
    }

    #[test]
    fn manual_settings_bounds_checked() {
        let mut ms = ManualSettings::new(MANUAL_SETTINGS_DEFAULT_ROWS);
        assert_eq!(ms.rows.len(), MANUAL_SETTINGS_DEFAULT_ROWS);
        assert!(ms.set(11, 0, 149.8));
        assert_eq!(ms.rolling_speed(), Some(149.8));
        assert_eq!(ms.rolling_row().map(|r| r[0]), Some(149.8));
        assert!(!ms.set(32, 0, 1.0)); // за границей 32×5
        assert!(!ms.set(0, 5, 1.0)); // за границей 32×5
        assert_eq!(ms.get(32, 0), None);
        assert_eq!(ms.get(0, 5), None);
        // Запас на конфигурацию 33×6: больше строк — без изменения API.
        let mut bigger = ManualSettings::new(33);
        assert!(bigger.set(32, 4, 1.0));
        assert_eq!(bigger.get(32, 4), Some(1.0));
        // Уставки по умолчанию — нули.
        let fresh = ManualSettings::new(2);
        assert_eq!(fresh.get(0, 0), Some(0.0));
        assert_eq!(fresh.rolling_speed(), None); // строка 11 отсутствует
    }
}
