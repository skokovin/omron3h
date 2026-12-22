//! Фоновый приоритизированный поллер ПЛК (`PlcPoller`) для TASK1.
//!
//! Порт идей из VB HMI, но **без** «молота» `BukumData` каждые 100 мс:
//! - быстрый цикл (~100 мс): `AxisStatus` + (на `Auto`/`Idle`) `AktifAdim`,
//!   `Adim_Bukum`;
//! - при смене экрана / по разовому триггеру (`RefreshAll`/`RefreshBukumData`):
//!   тяжёлые блоки согласно таблице экрана;
//! - автопереподключение с backoff 250 мс -> 500 мс -> 1 с -> 2 с;
//! - команды через `std::sync::mpsc`, снимок под `Arc<RwLock<SharedState>>`;
//! - корректная остановка по `Shutdown`/`Drop` с `UnregisterSession`.
//!
//! Безопасность ПЛК: поллер выполняет только чтение; при `read_only == false`
//! [`PlcPoller::start`] немедленно возвращает [`PlcError::WritesDisabled`].

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use thiserror::Error;

use crate::cip::{self, CipError, DEFAULT_CHUNK_SIZE};
use crate::eip::{EipClient, EipError, IdentityInfo};
use crate::tags::{
    PlcSnapshot, PlcStatus, PollScreen, RttStats, AXIS_STATUS_BYTES, BUKUM_DATA_BYTES,
    PAR_SETTINGS_BYTES, SETTINGS_BYTES, TAG_ADIM_BUKUM, TAG_AKTIF_ADIM, TAG_ARABA_INPUTS,
    TAG_ARABA_OUTPUTS, TAG_AXIS_STATUS, TAG_BUKUM_DATA, TAG_CARPA_DURUM, TAG_KAGA_S_S_INPUTS,
    TAG_KAGA_S_S_OUTPUTS, TAG_KAGA_Y_A_INPUTS, TAG_KAGA_Y_A_OUTPUTS, TAG_MANUAL_AXIS,
    TAG_MANUAL_SETTINGS, TAG_NX_INPUT_W0, TAG_NX_OUTPUT_W0, TAG_PAR_SELECTIONS, TAG_PAR_SETTINGS,
    TAG_ROTASYON_INPUTS, TAG_ROTASYON_OUTPUTS, TAG_SELECTIONS, TAG_SETTINGS, TAG_TOPLAM_BORU_BOYU,
};

/// Интервал быстрого цикла опроса.
const FAST_TICK: Duration = Duration::from_millis(100);

/// Ступени backoff автопереподключения.
const BACKOFF_STEPS: [Duration; 4] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

/// Ошибки поллера/конфигурации.
#[derive(Debug, Error)]
pub enum PlcError {
    /// Запись в ПЛК запрещена: в TASK1 режим read-write не поддерживается
    /// (правило 8 `AGENTS.md`).
    #[error("write services are disabled: TASK1 is strictly read-only")]
    WritesDisabled,

    /// Ошибка CIP/EIP.
    #[error("plc error: {0}")]
    Cip(#[from] CipError),

    /// Ошибка ввода-вывода (например, не удалось запустить поток).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Некорректная конфигурация.
    #[error("invalid config: {0}")]
    Config(String),
}

/// Конфигурация подключения и опроса.
#[derive(Debug, Clone)]
pub struct PlcConfig {
    /// IP-адрес ПЛК.
    pub ip: String,
    /// TCP-порт EtherNet/IP (у NX102 — 44818).
    pub port: u16,
    /// Таймаут TCP-подключения.
    pub connect_timeout: Duration,
    /// Таймаут чтения/записи сокета.
    pub io_timeout: Duration,
    /// Проверять ли метаданные (`0x4B`) перед чанковыми чтениями (`80 03`).
    /// По умолчанию `false` — на живом NX102 rev 2.9 не требуется.
    pub use_metadata_probe: bool,
    /// Размеры `ManualSettings` (строки, столбцы); по умолчанию 32×5 = 1280 B.
    pub manual_settings_dims: (usize, usize),
    /// Только чтение. По умолчанию `true`; при `false` [`PlcPoller::start`]
    /// возвращает [`PlcError::WritesDisabled`].
    pub read_only: bool,
}

impl Default for PlcConfig {
    fn default() -> Self {
        Self {
            ip: "192.168.250.1".to_owned(),
            port: 44818,
            connect_timeout: Duration::from_secs(3),
            io_timeout: Duration::from_secs(2),
            use_metadata_probe: false,
            manual_settings_dims: (32, 5),
            read_only: true,
        }
    }
}

impl PlcConfig {
    /// Проверка конфигурации (пустой ip/порт/нулевые размеры).
    pub fn validate(&self) -> Result<(), PlcError> {
        if self.ip.trim().is_empty() {
            return Err(PlcError::Config("ip is empty".to_owned()));
        }
        if self.port == 0 {
            return Err(PlcError::Config("port is 0".to_owned()));
        }
        if self.manual_settings_dims.0 == 0 || self.manual_settings_dims.1 == 0 {
            return Err(PlcError::Config(
                "manual_settings_dims contain zero".to_owned(),
            ));
        }
        if self.connect_timeout.is_zero() || self.io_timeout.is_zero() {
            return Err(PlcError::Config("timeouts are zero".to_owned()));
        }
        Ok(())
    }
}

/// Команда поллеру (через mpsc).
#[derive(Debug, Clone, Copy)]
pub enum PlcCommand {
    /// Сменить активный экран (запускает разовое обновление его блоков).
    SetScreen(PollScreen),
    /// Разово обновить все блоки.
    RefreshAll,
    /// Разово обновить `BukumData`.
    RefreshBukumData,
    /// Остановить поток (с `UnregisterSession`).
    Shutdown,
}

/// Набор тяжёлых блоков, которые нужно прочитать.
#[derive(Debug, Clone, Copy, Default)]
struct WorkSet {
    bukum: bool,
    settings: bool,
    selections: bool,
    par_settings: bool,
    par_selections: bool,
    manual_settings: bool,
    manual_axis: bool,
    toplam_carpma: bool,
    io_scalars: bool,
}

impl WorkSet {
    const ALL: Self = Self {
        bukum: true,
        settings: true,
        selections: true,
        par_settings: true,
        par_selections: true,
        manual_settings: true,
        manual_axis: true,
        toplam_carpma: true,
        io_scalars: true,
    };

    /// Побитовое слияние наборов (review P1: команды одного тика не
    /// затирают друг друга, а объединяются).
    fn merge(&mut self, rhs: Self) {
        self.bukum |= rhs.bukum;
        self.settings |= rhs.settings;
        self.selections |= rhs.selections;
        self.par_settings |= rhs.par_settings;
        self.par_selections |= rhs.par_selections;
        self.manual_settings |= rhs.manual_settings;
        self.manual_axis |= rhs.manual_axis;
        self.toplam_carpma |= rhs.toplam_carpma;
        self.io_scalars |= rhs.io_scalars;
    }

    /// Набор пуст (нечего читать).
    const fn is_empty(self) -> bool {
        !(self.bukum
            || self.settings
            || self.selections
            || self.par_settings
            || self.par_selections
            || self.manual_settings
            || self.manual_axis
            || self.toplam_carpma
            || self.io_scalars)
    }
}

/// Таблица экранов: какие блоки читать при переходе на экран.
fn screen_work(screen: PollScreen) -> WorkSet {
    match screen {
        PollScreen::Idle => WorkSet::default(),
        PollScreen::Auto => WorkSet {
            bukum: true,
            settings: true,
            selections: true,
            ..WorkSet::default()
        },
        PollScreen::Program => WorkSet {
            bukum: true,
            toplam_carpma: true,
            ..WorkSet::default()
        },
        PollScreen::Manual => WorkSet {
            manual_settings: true,
            manual_axis: true,
            ..WorkSet::default()
        },
        PollScreen::Settings => WorkSet {
            settings: true,
            selections: true,
            ..WorkSet::default()
        },
        PollScreen::Params => WorkSet {
            par_settings: true,
            par_selections: true,
            ..WorkSet::default()
        },
        PollScreen::IoMonitor => WorkSet {
            io_scalars: true,
            ..WorkSet::default()
        },
    }
}

/// Разделяемое состояние HMI-поллера (под `Arc<RwLock<_>>`).
#[derive(Debug)]
pub struct SharedState {
    /// Текущий статус соединения.
    pub status: PlcStatus,
    /// Последний снимок тегов.
    pub snapshot: PlcSnapshot,
    /// Активный экран.
    pub screen: PollScreen,
    /// RTT быстрого цикла опроса (один замер на успешный тик; TASK13 —
    /// индикатор связи в UI).
    pub rtt: RttStats,
}

impl SharedState {
    fn new() -> Self {
        Self {
            status: PlcStatus::Disconnected,
            snapshot: PlcSnapshot::new(),
            screen: PollScreen::Idle,
            rtt: RttStats::default(),
        }
    }
}

/// Чтение из `RwLock` с восстановлением после отравления (poisoning).
fn read_state(state: &RwLock<SharedState>) -> RwLockReadGuard<'_, SharedState> {
    state.read().unwrap_or_else(|e| e.into_inner())
}

/// Запись в `RwLock` с восстановлением после отравления (poisoning).
fn write_state(state: &RwLock<SharedState>) -> RwLockWriteGuard<'_, SharedState> {
    state.write().unwrap_or_else(|e| e.into_inner())
}

fn set_status(state: &RwLock<SharedState>, status: PlcStatus) {
    write_state(state).status = status;
}

fn set_screen(state: &RwLock<SharedState>, screen: PollScreen) {
    write_state(state).screen = screen;
}

fn update_snapshot(state: &RwLock<SharedState>, f: impl FnOnce(&mut PlcSnapshot)) {
    let mut guard = write_state(state);
    f(&mut guard.snapshot);
    guard.snapshot.updated = SystemTime::now();
}

/// Замер RTT успешного быстрого цикла (TASK13 — индикатор связи в UI).
fn observe_rtt(state: &RwLock<SharedState>, elapsed: Duration) {
    write_state(state).rtt.observe(elapsed);
}

/// Фоновый поллер ПЛК.
///
/// Клонировать нельзя (владеет каналом команд и потоком); снимок читается
/// через [`SharedState`] под `Arc<RwLock<_>>`.
pub struct PlcPoller {
    cmd_tx: Sender<PlcCommand>,
    state: Arc<RwLock<SharedState>>,
    handle: Option<JoinHandle<()>>,
    /// Конфигурация подключения (TASK15: write-path HMI подключается
    /// отдельным соединением к тому же адресу).
    config: PlcConfig,
}

impl PlcPoller {
    /// Запускает фоновый поток опроса.
    ///
    /// При `config.read_only == false` немедленно возвращает
    /// [`PlcError::WritesDisabled`] (TASK1 — строго read-only).
    pub fn start(config: PlcConfig) -> Result<Self, PlcError> {
        if !config.read_only {
            return Err(PlcError::WritesDisabled);
        }
        config.validate()?;

        let (cmd_tx, cmd_rx) = mpsc::channel();
        let state = Arc::new(RwLock::new(SharedState::new()));
        let state_bg = Arc::clone(&state);
        // Копия конфига остаётся в `Self` (getter `config()`); поток
        // получает свою копию.
        let bg_config = config.clone();
        let handle = thread::Builder::new()
            .name("cnc-plc-poller".to_owned())
            .spawn(move || poll_loop(bg_config, state_bg, cmd_rx))?;
        Ok(Self {
            cmd_tx,
            state,
            handle: Some(handle),
            config,
        })
    }

    /// Конфигурация подключения (TASK15: HMI write-path строит отдельное
    /// соединение к тому же адресу; поллер остаётся READ-ONLY).
    #[must_use]
    pub fn config(&self) -> PlcConfig {
        self.config.clone()
    }

    /// Сменить активный экран (разовое обновление блоков экрана).
    pub fn set_screen(&self, screen: PollScreen) {
        let _ = self.cmd_tx.send(PlcCommand::SetScreen(screen));
    }

    /// Разово обновить все блоки.
    pub fn refresh_all(&self) {
        let _ = self.cmd_tx.send(PlcCommand::RefreshAll);
    }

    /// Разово обновить `BukumData`.
    pub fn refresh_bukum_data(&self) {
        let _ = self.cmd_tx.send(PlcCommand::RefreshBukumData);
    }

    /// Общий доступ к состоянию (статус/снимок/экран).
    #[must_use]
    pub fn state(&self) -> Arc<RwLock<SharedState>> {
        Arc::clone(&self.state)
    }

    /// Текущий статус соединения.
    #[must_use]
    pub fn status(&self) -> PlcStatus {
        read_state(&self.state).status.clone()
    }

    /// Последний снимок тегов.
    #[must_use]
    pub fn snapshot(&self) -> PlcSnapshot {
        read_state(&self.state).snapshot.clone()
    }

    /// RTT быстрого цикла опроса (мин/средн/макс; TASK13 — индикатор связи).
    #[must_use]
    pub fn rtt(&self) -> RttStats {
        read_state(&self.state).rtt
    }

    /// Активный экран.
    #[must_use]
    pub fn screen(&self) -> PollScreen {
        read_state(&self.state).screen
    }

    /// Остановить поток и дождаться завершения (с `UnregisterSession`).
    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(PlcCommand::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for PlcPoller {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PlcCommand::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// TCP-подключение + ListIdentity + RegisterSession.
fn establish(config: &PlcConfig) -> Result<(EipClient, IdentityInfo, u32), PlcError> {
    let mut client = EipClient::with_timeouts(
        (config.ip.as_str(), config.port),
        config.connect_timeout,
        config.io_timeout,
    )?;
    let identity = client.list_identity()?;
    let session = client.register_session()?;
    Ok((client, identity, session))
}

/// Главная цикл фонового потока.
fn poll_loop(config: PlcConfig, state: Arc<RwLock<SharedState>>, cmd_rx: Receiver<PlcCommand>) {
    let mut client: Option<EipClient> = None;
    let mut backoff_idx = 0usize;
    let mut screen = PollScreen::Idle;
    let mut pending = WorkSet::default();
    // Теги, для которых метаданные уже прочитаны в текущем соединении
    // (имеет смысл только при `use_metadata_probe`).
    let mut probed_metadata: HashSet<String> = HashSet::new();

    loop {
        // 1. Команды (без блокировки).
        loop {
            match cmd_rx.try_recv() {
                Ok(PlcCommand::SetScreen(s)) => {
                    screen = s;
                    set_screen(&state, s);
                    // review P1: побитовое слияние — если в тот же тик
                    // пришёл RefreshAll, его блоки не теряются.
                    pending.merge(screen_work(s));
                }
                Ok(PlcCommand::RefreshAll) => pending.merge(WorkSet::ALL),
                Ok(PlcCommand::RefreshBukumData) => pending.merge(WorkSet {
                    bukum: true,
                    ..WorkSet::default()
                }),
                Ok(PlcCommand::Shutdown) => {
                    if let Some(mut c) = client.take() {
                        let _ = c.unregister_session();
                    }
                    set_status(&state, PlcStatus::Disconnected);
                    return;
                }
                Err(_) => break,
            }
        }

        // 2. Фаза соединения.
        if client.is_none() {
            set_status(&state, PlcStatus::Connecting);
            match establish(&config) {
                Ok((c, identity, session)) => {
                    client = Some(c);
                    probed_metadata.clear();
                    backoff_idx = 0;
                    set_status(&state, PlcStatus::Connected { identity, session });
                    // После (пере)подключения — полное обновление снимка.
                    pending.merge(WorkSet::ALL);
                }
                Err(e) => {
                    set_status(&state, PlcStatus::Error(e.to_string()));
                    thread::sleep(BACKOFF_STEPS[backoff_idx.min(BACKOFF_STEPS.len() - 1)]);
                    backoff_idx = (backoff_idx + 1).min(BACKOFF_STEPS.len() - 1);
                    continue;
                }
            }
        }

        // 3. Чтение тика.
        let mut tick_error: Option<CipError> = None;
        if let Some(c) = client.as_mut() {
            let started = Instant::now();
            if let Err(e) = fast_poll(c, &state, &config, screen, &mut probed_metadata) {
                tick_error = Some(e);
            } else {
                // RTT быстрого цикла (без тяжёлых блоков экрана).
                observe_rtt(&state, started.elapsed());
                if !pending.is_empty() {
                    let work_set = std::mem::take(&mut pending);
                    if let Err(e) = run_work(c, &state, &config, work_set, &mut probed_metadata) {
                        tick_error = Some(e);
                    }
                }
            }
        }

        if let Some(e) = tick_error {
            // Соединение разорвано/сломано — переподключение с backoff.
            client = None;
            set_status(&state, PlcStatus::Error(e.to_string()));
            thread::sleep(BACKOFF_STEPS[backoff_idx.min(BACKOFF_STEPS.len() - 1)]);
            backoff_idx = (backoff_idx + 1).min(BACKOFF_STEPS.len() - 1);
            continue;
        }

        // 4. Пауза до следующего быстрого цикла.
        thread::sleep(FAST_TICK);
    }
}

/// Быстрый цикл: `AxisStatus` каждый тик; на `Auto`/`Idle` — `AktifAdim`,
/// `Adim_Bukum`. `probed` — общий кэш прочитанных метаданных (review P1:
/// без него при `use_metadata_probe` запрос 0x4B уходил каждый тик).
fn fast_poll(
    client: &mut EipClient,
    state: &RwLock<SharedState>,
    config: &PlcConfig,
    screen: PollScreen,
    probed: &mut HashSet<String>,
) -> Result<(), CipError> {
    let values = read_chunked(client, config, probed, TAG_AXIS_STATUS, AXIS_STATUS_BYTES)?;
    update_snapshot(state, |s| s.axis_status = Some(values));

    if matches!(screen, PollScreen::Auto | PollScreen::Idle) {
        let reply = cip::read_tag_scalar(client, TAG_AKTIF_ADIM)?;
        let vals = cip::decode_int_slice(&reply.data)?;
        if let Some(v) = vals.first().copied() {
            update_snapshot(state, |s| s.aktif_adim = Some(v));
        }
        let reply = cip::read_tag_scalar(client, TAG_ADIM_BUKUM)?;
        let v = cip::decode_scalar_bool(&reply.data)?;
        update_snapshot(state, |s| s.adim_bukum = Some(v));
    }
    Ok(())
}

/// Чтение блока чанками + снятие `data_type` + декодирование LREAL.
fn read_chunked(
    client: &mut EipClient,
    config: &PlcConfig,
    probed: &mut HashSet<String>,
    name: &str,
    total_bytes: usize,
) -> Result<Vec<f64>, CipError> {
    ensure_metadata(client, config, probed, name)?;
    let bytes = cip::read_bytes_chunked(client, name, total_bytes, DEFAULT_CHUNK_SIZE)?;
    cip::decode_lreal_slice(&bytes)
}

/// Метаданные перед чанком (только если `use_metadata_probe`).
fn ensure_metadata(
    client: &mut EipClient,
    config: &PlcConfig,
    probed: &mut HashSet<String>,
    name: &str,
) -> Result<(), CipError> {
    if !config.use_metadata_probe || probed.contains(name) {
        return Ok(());
    }
    cip::read_tag_metadata(client, name)?;
    probed.insert(name.to_owned());
    Ok(())
}

/// Чтение `BOOL[32]` (u32 LE bitmask).
fn read_bool32(client: &mut EipClient, name: &str) -> Result<[bool; 32], CipError> {
    let reply = cip::read_tag_scalar(client, name)?;
    cip::decode_bool32_mask(&reply.data)
}

/// Выполнить набор тяжёлых чтений (разовый триггер/смена экрана).
fn run_work(
    client: &mut EipClient,
    state: &RwLock<SharedState>,
    config: &PlcConfig,
    work: WorkSet,
    probed: &mut HashSet<String>,
) -> Result<(), CipError> {
    if work.bukum {
        let values = read_chunked(client, config, probed, TAG_BUKUM_DATA, BUKUM_DATA_BYTES)?;
        update_snapshot(state, |s| s.bukum_data = Some(values));
    }
    if work.settings {
        let values = read_chunked(client, config, probed, TAG_SETTINGS, SETTINGS_BYTES)?;
        update_snapshot(state, |s| s.settings = Some(values));
    }
    if work.selections {
        let mask = read_bool32(client, TAG_SELECTIONS)?;
        update_snapshot(state, |s| s.selections = Some(mask));
    }
    if work.par_settings {
        let values = read_chunked(client, config, probed, TAG_PAR_SETTINGS, PAR_SETTINGS_BYTES)?;
        update_snapshot(state, |s| s.par_settings = Some(values));
    }
    if work.par_selections {
        let mask = read_bool32(client, TAG_PAR_SELECTIONS)?;
        update_snapshot(state, |s| s.par_selections = Some(mask));
    }
    if work.manual_settings {
        let (rows, cols) = config.manual_settings_dims;
        let values = read_chunked(client, config, probed, TAG_MANUAL_SETTINGS, rows * cols * 8)?;
        update_snapshot(state, |s| s.manual_settings = Some(values));
    }
    if work.manual_axis {
        let mask = read_bool32(client, TAG_MANUAL_AXIS)?;
        update_snapshot(state, |s| s.manual_axis = Some(mask));
    }
    if work.toplam_carpma {
        let reply = cip::read_tag_scalar(client, TAG_TOPLAM_BORU_BOYU)?;
        let vals = cip::decode_lreal_slice(&reply.data)?;
        if let Some(v) = vals.first().copied() {
            update_snapshot(state, |s| s.toplam_boru_boyu = Some(v));
        }
        let reply = cip::read_tag_scalar(client, TAG_CARPA_DURUM)?;
        let vals = cip::decode_lreal_slice(&reply.data)?;
        if let Some(v) = vals.first().copied() {
            update_snapshot(state, |s| s.carpma_durum = Some(v));
        }
    }
    if work.io_scalars {
        read_io_scalars(client, state)?;
    }
    Ok(())
}

/// 10 скаляров входов/выходов (2 WORD + 8 UDINT).
fn read_io_scalars(client: &mut EipClient, state: &RwLock<SharedState>) -> Result<(), CipError> {
    let read_word = |client: &mut EipClient, name: &str| -> Result<u16, CipError> {
        let reply = cip::read_tag_scalar(client, name)?;
        let vals = cip::decode_word_slice(&reply.data)?;
        vals.first().copied().ok_or(CipError::ShortBuffer {
            expected: 2,
            actual: 0,
        })
    };
    let read_udint = |client: &mut EipClient, name: &str| -> Result<u32, CipError> {
        let reply = cip::read_tag_scalar(client, name)?;
        let vals = cip::decode_udint_slice(&reply.data)?;
        vals.first().copied().ok_or(CipError::ShortBuffer {
            expected: 4,
            actual: 0,
        })
    };

    let v = read_word(client, TAG_NX_INPUT_W0)?;
    update_snapshot(state, |s| s.nx_input_w0 = Some(v));
    let v = read_word(client, TAG_NX_OUTPUT_W0)?;
    update_snapshot(state, |s| s.nx_output_w0 = Some(v));
    let v = read_udint(client, TAG_ARABA_INPUTS)?;
    update_snapshot(state, |s| s.araba_inputs = Some(v));
    let v = read_udint(client, TAG_ROTASYON_INPUTS)?;
    update_snapshot(state, |s| s.rotasyon_inputs = Some(v));
    let v = read_udint(client, TAG_KAGA_S_S_INPUTS)?;
    update_snapshot(state, |s| s.kafa_s_s_inputs = Some(v));
    let v = read_udint(client, TAG_KAGA_Y_A_INPUTS)?;
    update_snapshot(state, |s| s.kafa_y_a_inputs = Some(v));
    let v = read_udint(client, TAG_ARABA_OUTPUTS)?;
    update_snapshot(state, |s| s.araba_outputs = Some(v));
    let v = read_udint(client, TAG_ROTASYON_OUTPUTS)?;
    update_snapshot(state, |s| s.rotasyon_outputs = Some(v));
    let v = read_udint(client, TAG_KAGA_S_S_OUTPUTS)?;
    update_snapshot(state, |s| s.kafa_s_s_outputs = Some(v));
    let v = read_udint(client, TAG_KAGA_Y_A_OUTPUTS)?;
    update_snapshot(state, |s| s.kafa_y_a_outputs = Some(v));
    Ok(())
}

/// Мост `EipError -> CipError` для `?` в функциях с [`CipError`].
impl From<EipError> for PlcError {
    fn from(e: EipError) -> Self {
        PlcError::Cip(CipError::Transport(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_validate() {
        let config = PlcConfig::default();
        assert_eq!(config.ip, "192.168.250.1");
        assert_eq!(config.port, 44818);
        assert!(!config.use_metadata_probe);
        assert_eq!(config.manual_settings_dims, (32, 5));
        assert!(config.read_only);
        assert!(config.validate().is_ok());

        let bad = PlcConfig {
            ip: String::new(),
            ..PlcConfig::default()
        };
        assert!(matches!(bad.validate(), Err(PlcError::Config(_))));
        let bad = PlcConfig {
            port: 0,
            ..PlcConfig::default()
        };
        assert!(matches!(bad.validate(), Err(PlcError::Config(_))));
        let bad = PlcConfig {
            manual_settings_dims: (0, 5),
            ..PlcConfig::default()
        };
        assert!(matches!(bad.validate(), Err(PlcError::Config(_))));
    }

    #[test]
    fn start_with_writes_enabled_returns_writes_disabled() {
        // Правило 8: read_only == false -> WritesDisabled (без потока).
        let config = PlcConfig {
            read_only: false,
            ..PlcConfig::default()
        };
        let err = match PlcPoller::start(config) {
            Ok(_) => panic!("ожидался WritesDisabled"),
            Err(e) => e,
        };
        assert!(matches!(err, PlcError::WritesDisabled), "{err:?}");
    }

    #[test]
    fn screen_work_table() {
        assert!(!screen_work(PollScreen::Idle).bukum);
        assert!(screen_work(PollScreen::Auto).bukum);
        assert!(screen_work(PollScreen::Auto).settings);
        assert!(screen_work(PollScreen::Auto).selections);
        assert!(!screen_work(PollScreen::Auto).par_settings);
        assert!(screen_work(PollScreen::Program).bukum);
        assert!(screen_work(PollScreen::Program).toplam_carpma);
        assert!(!screen_work(PollScreen::Program).settings);
        assert!(screen_work(PollScreen::Manual).manual_settings);
        assert!(screen_work(PollScreen::Manual).manual_axis);
        assert!(screen_work(PollScreen::Params).par_settings);
        assert!(screen_work(PollScreen::Params).par_selections);
        assert!(screen_work(PollScreen::Settings).settings);
        assert!(screen_work(PollScreen::IoMonitor).io_scalars);
        const {
            assert!(WorkSet::ALL.bukum && WorkSet::ALL.io_scalars);
        }
    }

    #[test]
    fn backoff_steps_are_increasing() {
        assert!(BACKOFF_STEPS[0] < BACKOFF_STEPS[1]);
        assert!(BACKOFF_STEPS[1] < BACKOFF_STEPS[2]);
        assert!(BACKOFF_STEPS[2] < BACKOFF_STEPS[3]);
        assert_eq!(BACKOFF_STEPS[3], Duration::from_secs(2));
    }
}
