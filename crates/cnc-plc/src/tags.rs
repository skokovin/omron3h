//! Константы тегов NX102-1200 и структуры состояния HMI (TASK1).
//!
//! Размеры подтверждены PCAP (`omron_test/agents/PCAP/PCAP_SUMMARY.md`) и
//! уточнениями TASK1 (`docs/PCAP_SUMMARY.md`, блок «Уточнения по TASK1»):
//! - `AxisStatus`  = 10×10 LREAL = 800 B   (2 чанка: 492 + 308);
//! - `ParSettings` = 10×20 LREAL = 1600 B  (4 чанка: 492×3 + 124);
//! - `Settings`    = 20×20 LREAL = 3200 B  (7 чанков: 492×6 + 248);
//! - `BukumData`   = 50×20 LREAL = 8000 B  (17 чанков: 492×16 + 128);
//! - `ManualSettings` — размер задаётся конфигом (дефолт 32×5 = 1280 B;
//!   запасной кандидат 33×6 = 1584 B — в PCAP не подтверждён);
//! - `Selections`/`ParSelections`/`ManualAxis` — `BOOL[32]` = u32 LE bitmask (4 B);
//! - 14 скаляров (без `gun`/`ay`/`yil`/`bugun` — это служебные теги VB HMI).
//!
//! Бизнес-логики здесь нет (она появится в `cnc-model`).

use std::time::{Duration, SystemTime};

use crate::eip::IdentityInfo;

// --- AxisStatus: 10×10 LREAL ---

/// Строк `AxisStatus`.
pub const AXIS_STATUS_ROWS: usize = 10;
/// Столбцов `AxisStatus`.
pub const AXIS_STATUS_COLS: usize = 10;
/// Размер `AxisStatus` в байтах (10×10×8 = 800).
pub const AXIS_STATUS_BYTES: usize = AXIS_STATUS_ROWS * AXIS_STATUS_COLS * 8;
/// Имя тега `AxisStatus`.
pub const TAG_AXIS_STATUS: &str = "AxisStatus";

// --- ParSettings: 10×20 LREAL ---

/// Строк `ParSettings`.
pub const PAR_SETTINGS_ROWS: usize = 10;
/// Столбцов `ParSettings`.
pub const PAR_SETTINGS_COLS: usize = 20;
/// Размер `ParSettings` в байтах (10×20×8 = 1600).
pub const PAR_SETTINGS_BYTES: usize = PAR_SETTINGS_ROWS * PAR_SETTINGS_COLS * 8;
/// Имя тега `ParSettings`.
pub const TAG_PAR_SETTINGS: &str = "ParSettings";

// --- Settings: 20×20 LREAL ---

/// Строк `Settings`.
pub const SETTINGS_ROWS: usize = 20;
/// Столбцов `Settings`.
pub const SETTINGS_COLS: usize = 20;
/// Размер `Settings` в байтах (20×20×8 = 3200).
pub const SETTINGS_BYTES: usize = SETTINGS_ROWS * SETTINGS_COLS * 8;
/// Имя тега `Settings`.
pub const TAG_SETTINGS: &str = "Settings";

// --- BukumData: 50×20 LREAL ---

/// Строк `BukumData` (на проводе — 50×20, не 200×20).
pub const BUKUM_DATA_ROWS: usize = 50;
/// Столбцов `BukumData`.
pub const BUKUM_DATA_COLS: usize = 20;
/// Размер `BukumData` в байтах (50×20×8 = 8000).
pub const BUKUM_DATA_BYTES: usize = BUKUM_DATA_ROWS * BUKUM_DATA_COLS * 8;
/// Имя тега `BukumData`.
pub const TAG_BUKUM_DATA: &str = "BukumData";

// --- ManualSettings: размер из конфига ---

/// Строк `ManualSettings` по умолчанию (32×5 = 1280 B).
pub const MANUAL_SETTINGS_DEFAULT_ROWS: usize = 32;
/// Столбцов `ManualSettings` по умолчанию.
pub const MANUAL_SETTINGS_DEFAULT_COLS: usize = 5;
/// Размер `ManualSettings` по умолчанию в байтах (32×5×8 = 1280).
pub const MANUAL_SETTINGS_DEFAULT_BYTES: usize =
    MANUAL_SETTINGS_DEFAULT_ROWS * MANUAL_SETTINGS_DEFAULT_COLS * 8;
/// Запасной кандидат строк `ManualSettings` (33×6 = 1584 B) — для проверки
/// [`crate::check`] на живом ПЛК; в PCAP не подтверждён.
pub const MANUAL_SETTINGS_ALT_ROWS: usize = 33;
/// Запасной кандидат столбцов `ManualSettings`.
pub const MANUAL_SETTINGS_ALT_COLS: usize = 6;
/// Имя тега `ManualSettings`.
pub const TAG_MANUAL_SETTINGS: &str = "ManualSettings";

// --- BOOL[32] (u32 LE bitmask) ---

/// Имя тега `Selections` (`BOOL[32]`, 4 B).
pub const TAG_SELECTIONS: &str = "Selections";
/// Имя тега `ParSelections` (`BOOL[32]`, 4 B).
pub const TAG_PAR_SELECTIONS: &str = "ParSelections";
/// Имя тега `ManualAxis` (`BOOL[32]`, 4 B).
pub const TAG_MANUAL_AXIS: &str = "ManualAxis";

// --- Скаляры (15, без gun/ay/yil/bugun) ---

/// Имя тега `AktifAdim` (INT).
pub const TAG_AKTIF_ADIM: &str = "AktifAdim";
/// Имя тега `Adim_Bukum` (BOOL).
pub const TAG_ADIM_BUKUM: &str = "Adim_Bukum";
/// Имя тега `StartEN_psw` (BOOL) — разрешение пуска станка. VB пишет `1`
/// при загрузке формы (`FormMain.vb:36`); NN-метаданные 0x8E (PCAP TASK7).
pub const TAG_START_EN_PSW: &str = "StartEN_psw";
/// Имя тега `ToplamBoruBoyu` (LREAL).
pub const TAG_TOPLAM_BORU_BOYU: &str = "ToplamBoruBoyu";
/// Имя тега `CarpmaDurum` (LREAL).
pub const TAG_CARPA_DURUM: &str = "CarpmaDurum";
/// Имя тега `NX_INPUT_W0` (WORD).
pub const TAG_NX_INPUT_W0: &str = "NX_INPUT_W0";
/// Имя тега `NX_OUTPUT_W0` (WORD).
pub const TAG_NX_OUTPUT_W0: &str = "NX_OUTPUT_W0";
/// Имя тега `Araba_Inputs` (UDINT).
pub const TAG_ARABA_INPUTS: &str = "Araba_Inputs";
/// Имя тега `Rotasyon_Inputs` (UDINT).
pub const TAG_ROTASYON_INPUTS: &str = "Rotasyon_Inputs";
/// Имя тега `Kafa_S_S_Inputs` (UDINT).
pub const TAG_KAGA_S_S_INPUTS: &str = "Kafa_S_S_Inputs";
/// Имя тега `Kafa_Y_A_Inputs` (UDINT).
pub const TAG_KAGA_Y_A_INPUTS: &str = "Kafa_Y_A_Inputs";
/// Имя тега `Araba_Outputs` (UDINT).
pub const TAG_ARABA_OUTPUTS: &str = "Araba_Outputs";
/// Имя тега `Rotasyon_Outputs` (UDINT).
pub const TAG_ROTASYON_OUTPUTS: &str = "Rotasyon_Outputs";
/// Имя тега `Kafa_S_S_Outputs` (UDINT).
pub const TAG_KAGA_S_S_OUTPUTS: &str = "Kafa_S_S_Outputs";
/// Имя тега `Kafa_Y_A_Outputs` (UDINT).
pub const TAG_KAGA_Y_A_OUTPUTS: &str = "Kafa_Y_A_Outputs";

/// Активный экран HMI — определяет, какие блоки опрашивать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PollScreen {
    /// Экран не выбран (только быстрый цикл).
    #[default]
    Idle,
    /// Авто-работ
    Auto,
    /// Программа (строки BükümData + сводные значения).
    Program,
    /// Ручной режим.
    Manual,
    /// Настройки станка.
    Settings,
    /// Параметры (ParSettings).
    Params,
    /// Монитор входов/выходов.
    IoMonitor,
}

/// Статус соединения ПЛК.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum PlcStatus {
    /// Соединения нет (до старта или после разрыва).
    #[default]
    Disconnected,
    /// Идёт подключение/регистрация сессии.
    Connecting,
    /// Сессия зарегистрирована.
    Connected {
        /// Идентификация устройства (ListIdentity).
        identity: IdentityInfo,
        /// Дескриптор сессии EtherNet/IP.
        session: u32,
    },
    /// Ошибка с текстом для HMI.
    Error(String),
}

/// Статистика RTT одного блока (мин/средн/макс).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RttStats {
    /// Число замеров.
    pub count: u64,
    /// Минимальный замер.
    pub min: Duration,
    /// Максимальный замер.
    pub max: Duration,
    /// Суммарный замер (для среднего).
    pub total: Duration,
}

impl RttStats {
    /// Добавить замер.
    pub fn observe(&mut self, d: Duration) {
        if self.count == 0 || d < self.min {
            self.min = d;
        }
        if d > self.max {
            self.max = d;
        }
        self.total += d;
        self.count += 1;
    }

    /// Средний замер (ноль при отсутствии замеров).
    #[must_use]
    pub fn avg(&self) -> Duration {
        if self.count == 0 {
            Duration::ZERO
        } else {
            self.total / u32::try_from(self.count).unwrap_or(1)
        }
    }

    /// Средний замер в миллисекундах.
    #[must_use]
    pub fn avg_ms(&self) -> f64 {
        as_ms(self.avg())
    }

    /// Минимальный замер в миллисекундах.
    #[must_use]
    pub fn min_ms(&self) -> f64 {
        as_ms(self.min)
    }

    /// Максимальный замер в миллисекундах.
    #[must_use]
    pub fn max_ms(&self) -> f64 {
        as_ms(self.max)
    }
}

fn as_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Последний прочитанный снимок состояния ПЛК.
///
/// `Option<...>` — блок ещё не прочитан (или чтение ещё не выполнялось для
/// текущего экрана); массивы хранятся строчно (row-major, `[i*cols + j]`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlcSnapshot {
    /// Момент обновления (wall clock).
    pub updated: SystemTime,
    /// `AxisStatus` — 10×10 LREAL, row-major.
    pub axis_status: Option<Vec<f64>>,
    /// `ParSettings` — 10×20 LREAL, row-major.
    pub par_settings: Option<Vec<f64>>,
    /// `Settings` — 20×20 LREAL, row-major.
    pub settings: Option<Vec<f64>>,
    /// `BukumData` — 50×20 LREAL, row-major.
    pub bukum_data: Option<Vec<f64>>,
    /// `ManualSettings` — rows×cols LREAL, row-major (размер из конфига).
    pub manual_settings: Option<Vec<f64>>,
    /// `Selections` — `BOOL[32]` (u32 LE bitmask).
    pub selections: Option<[bool; 32]>,
    /// `ParSelections` — `BOOL[32]`.
    pub par_selections: Option<[bool; 32]>,
    /// `ManualAxis` — `BOOL[32]`.
    pub manual_axis: Option<[bool; 32]>,
    /// `AktifAdim` (INT).
    pub aktif_adim: Option<i16>,
    /// `Adim_Bukum` (BOOL).
    pub adim_bukum: Option<bool>,
    /// `ToplamBoruBoyu` (LREAL).
    pub toplam_boru_boyu: Option<f64>,
    /// `CarpmaDurum` (LREAL).
    pub carpma_durum: Option<f64>,
    /// `NX_INPUT_W0` (WORD).
    pub nx_input_w0: Option<u16>,
    /// `NX_OUTPUT_W0` (WORD).
    pub nx_output_w0: Option<u16>,
    /// `Araba_Inputs` (UDINT).
    pub araba_inputs: Option<u32>,
    /// `Rotasyon_Inputs` (UDINT).
    pub rotasyon_inputs: Option<u32>,
    /// `Kafa_S_S_Inputs` (UDINT).
    pub kafa_s_s_inputs: Option<u32>,
    /// `Kafa_Y_A_Inputs` (UDINT).
    pub kafa_y_a_inputs: Option<u32>,
    /// `Araba_Outputs` (UDINT).
    pub araba_outputs: Option<u32>,
    /// `Rotasyon_Outputs` (UDINT).
    pub rotasyon_outputs: Option<u32>,
    /// `Kafa_S_S_Outputs` (UDINT).
    pub kafa_s_s_outputs: Option<u32>,
    /// `Kafa_Y_A_Outputs` (UDINT).
    pub kafa_y_a_outputs: Option<u32>,
}

impl Default for PlcSnapshot {
    fn default() -> Self {
        Self {
            updated: SystemTime::now(),
            axis_status: None,
            par_settings: None,
            settings: None,
            bukum_data: None,
            manual_settings: None,
            selections: None,
            par_selections: None,
            manual_axis: None,
            aktif_adim: None,
            adim_bukum: None,
            toplam_boru_boyu: None,
            carpma_durum: None,
            nx_input_w0: None,
            nx_output_w0: None,
            araba_inputs: None,
            rotasyon_inputs: None,
            kafa_s_s_inputs: None,
            kafa_y_a_inputs: None,
            araba_outputs: None,
            rotasyon_outputs: None,
            kafa_s_s_outputs: None,
            kafa_y_a_outputs: None,
        }
    }
}

impl PlcSnapshot {
    /// Пустой снимок (все блоки не прочитаны).
    #[must_use]
    pub fn new() -> Self {
        Self {
            updated: SystemTime::now(),
            ..Self::default()
        }
    }

    /// Есть ли хоть один прочитанный блок (review P2: раньше проверялись
    /// только 6 полей — scalar-теги и IO-слова игнорировались).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.axis_status.is_none()
            && self.par_settings.is_none()
            && self.settings.is_none()
            && self.bukum_data.is_none()
            && self.manual_settings.is_none()
            && self.selections.is_none()
            && self.par_selections.is_none()
            && self.manual_axis.is_none()
            && self.aktif_adim.is_none()
            && self.adim_bukum.is_none()
            && self.toplam_boru_boyu.is_none()
            && self.carpma_durum.is_none()
            && self.nx_input_w0.is_none()
            && self.nx_output_w0.is_none()
            && self.araba_inputs.is_none()
            && self.rotasyon_inputs.is_none()
            && self.kafa_s_s_inputs.is_none()
            && self.kafa_y_a_inputs.is_none()
            && self.araba_outputs.is_none()
            && self.rotasyon_outputs.is_none()
            && self.kafa_s_s_outputs.is_none()
            && self.kafa_y_a_outputs.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_sizes_match_pcap() {
        assert_eq!(AXIS_STATUS_BYTES, 800);
        assert_eq!(PAR_SETTINGS_BYTES, 1600);
        assert_eq!(SETTINGS_BYTES, 3200);
        assert_eq!(BUKUM_DATA_BYTES, 8000);
        assert_eq!(MANUAL_SETTINGS_DEFAULT_BYTES, 1280);
        assert_eq!(
            MANUAL_SETTINGS_ALT_ROWS * MANUAL_SETTINGS_ALT_COLS * 8,
            1584
        );
    }

    #[test]
    fn chunk_plan_sizes() {
        // План чанков по 492 B: сколько чанков на каждый массив.
        let plan = |total: usize| {
            let mut n = 0;
            let mut off = 0;
            while off < total {
                n += 1;
                off += 492;
            }
            n
        };
        assert_eq!(plan(AXIS_STATUS_BYTES), 2); // 492 + 308
        assert_eq!(plan(PAR_SETTINGS_BYTES), 4); // 492*3 + 124
        assert_eq!(plan(SETTINGS_BYTES), 7); // 492*6 + 248
        assert_eq!(plan(BUKUM_DATA_BYTES), 17); // 492*16 + 128
        assert_eq!(plan(MANUAL_SETTINGS_DEFAULT_BYTES), 3); // 492*2 + 296
    }

    #[test]
    fn rtt_stats_min_avg_max() {
        let mut stats = RttStats::default();
        assert_eq!(stats.count, 0);
        assert_eq!(stats.avg(), Duration::ZERO);
        stats.observe(Duration::from_millis(10));
        stats.observe(Duration::from_millis(30));
        stats.observe(Duration::from_millis(20));
        assert_eq!(stats.count, 3);
        assert_eq!(stats.min, Duration::from_millis(10));
        assert_eq!(stats.max, Duration::from_millis(30));
        assert_eq!(stats.avg(), Duration::from_millis(20));
        assert!((stats.avg_ms() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn snapshot_new_is_empty_and_poll_screen_default() {
        let snap = PlcSnapshot::new();
        assert!(snap.is_empty());
        assert_eq!(PollScreen::default(), PollScreen::Idle);
        assert_eq!(PlcStatus::default(), PlcStatus::Disconnected);
    }
}
