//! Harness отладки анимации экрана Otomatik (TASK13): MockPlc(dynamic) →
//! PlcPoller → `ScreenSource::Live` → [`model_from_snapshot`] → [`OtomatikModel`].
//!
//! Цепочка проверяется через НАСТОЯЩИЙ loopback-сокет (EIP/CIP `cnc-plc`),
//! без реального станка. Покрывает:
//! - живой прогон: за N кадров `active_row` прошёл ≥ 2 разных значения,
//!   `axis0_pos` изменился, `adim` переключался (два независимых прогона —
//!   поведение воспроизводимо);
//! - детерминизм: одна и та же фиксированная последовательность запросов к
//!   двум свежим динамическим мокам даёт идентичную последовательность
//!   кадров (расписание TASK11 — без wall-clock);
//! - read-only: за живой сессией счётчик записей MockPlc = 0.
//!
//! Последовательность кадров печатается в stdout (видно с `--nocapture`):
//! `cargo test -p cnc-hmi --test otomatik_animation_harness -- --nocapture`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use cnc_hmi::otomatik_screen::{ScreenSource, model_from_snapshot};
use cnc_model::otomatik::OtomatikModel;
use cnc_plc::cip::{
    DEFAULT_CHUNK_SIZE, decode_bool32_mask, decode_int_slice, decode_lreal_slice,
    decode_scalar_bool, read_bytes_chunked, read_tag_scalar,
};
use cnc_plc::eip::EipClient;
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::{PlcConfig, PlcPoller};
use cnc_plc::tags::{
    AXIS_STATUS_BYTES, BUKUM_DATA_BYTES, PAR_SETTINGS_BYTES, PlcSnapshot, PlcStatus, PollScreen,
};

/// Один кадр анимации: что показывает экран Otomatik на этом такте.
#[derive(Debug, Clone, PartialEq)]
struct HarnessFrame {
    /// Номер кадра (порядковый номер замера).
    tick: u64,
    /// Активная строка программы (`AktifAdim`, клампит 0..=49).
    active_row: usize,
    /// Позиция оси Araba (`AxisStatus(0,0)`).
    axis0_pos: f64,
    /// Кнопка режима «Adım» (`Adim_Bukum`).
    adim: bool,
}

impl HarnessFrame {
    fn from_model(tick: u64, model: &OtomatikModel) -> Self {
        Self {
            tick,
            active_row: model.active_row,
            axis0_pos: model.axes[0].position,
            adim: model.buttons.adim,
        }
    }

    fn print(&self, run: u32) {
        println!(
            "[anim-harness run {run}] tick={} active_row={} axis0_pos={:.3} adim={}",
            self.tick, self.active_row, self.axis0_pos, self.adim
        );
    }
}

/// Инварианты анимации по последовательности кадров (TASK13, шаг 2):
/// `active_row` прошёл ≥ 2 разных значения; `axis0_pos` менялся;
/// `adim` переключался.
fn animation_invariants(frames: &[HarnessFrame]) -> bool {
    let rows: std::collections::HashSet<usize> = frames.iter().map(|f| f.active_row).collect();
    let rows_moved = rows.len() >= 2;
    let axis_moved = frames.windows(2).any(|w| w[0].axis0_pos != w[1].axis0_pos);
    let adim_toggled = frames.iter().any(|f| f.adim) && frames.iter().any(|f| !f.adim);
    rows_moved && axis_moved && adim_toggled
}

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if cond() {
            return true;
        }
        if start.elapsed() >= timeout {
            return cond();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Конфигурация поллера на loopback (короткие таймауты — тест).
fn loopback_config(port: u16) -> PlcConfig {
    PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port,
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..PlcConfig::default()
    }
}

/// Свежий динамический MockPlc (дефолтное расписание TASK11).
fn start_dynamic_mock() -> anyhow::Result<MockPlc> {
    MockPlc::start_with_options(
        "127.0.0.1:0",
        MockOptions {
            dynamic: true,
            ..MockOptions::default()
        },
    )
    .context("mock start (dynamic)")
}

/// Замер последнего кадра из live-источника (как делает UI каждый кадр).
fn frame_of(source: &ScreenSource, tick: u64) -> HarnessFrame {
    HarnessFrame::from_model(tick, &source.model())
}

// ---------------------------------------------------------------------------
// Живой прогон: MockPlc(dynamic) + PlcPoller + ScreenSource::Live
// ---------------------------------------------------------------------------

/// Один живой прогон harness'а: подключение, ожидание первого полного
/// снимка, замер кадров (каждые 100 мс) до выполнения инвариантов анимации.
fn live_run(run: u32) -> anyhow::Result<Vec<HarnessFrame>> {
    let mock = start_dynamic_mock()?;
    let poller =
        Arc::new(PlcPoller::start(loopback_config(mock.addr().port())).context("poller start")?);
    // Экран Otomatik: быстрый цикл + блоки Auto.
    poller.set_screen(PollScreen::Auto);

    let connected = wait_until(Duration::from_secs(10), || {
        matches!(poller.status(), PlcStatus::Connected { .. })
    });
    anyhow::ensure!(connected, "run {run}: poller did not connect");

    let source = ScreenSource::Live {
        poller: Arc::clone(&poller),
    };

    // Первый полный кадр: быстрый цикл прочитал AxisStatus + AktifAdim +
    // Adim_Bukum (до тяжёлых блоков экрана).
    let first_filled = wait_until(Duration::from_secs(10), || {
        let snap = poller.snapshot();
        snap.axis_status.is_some() && snap.aktif_adim.is_some() && snap.adim_bukum.is_some()
    });
    anyhow::ensure!(first_filled, "run {run}: first snapshot not filled");

    // Замер кадров: до инвариантов анимации или 30 с.
    let mut frames: Vec<HarnessFrame> = Vec::new();
    let start = Instant::now();
    let timeout = Duration::from_secs(30);
    while start.elapsed() < timeout {
        let frame = frame_of(&source, frames.len() as u64);
        frames.push(frame);
        if animation_invariants(&frames) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    for frame in &frames {
        frame.print(run);
    }

    // Чистое завершение: poller (Drop/shutdown) до mock.
    drop(source);
    if let Some(poller) = Arc::into_inner(poller) {
        poller.shutdown();
    }
    drop(mock);
    Ok(frames)
}

#[test]
fn anim_harness_live_animation_moves_over_loopback_socket() {
    // Прогон 1: за N кадров анимация движется (активная строка/оси/кнопки).
    let first_run = live_run(1).expect("live run 1");
    assert!(first_run.len() >= 2, "нужно минимум 2 кадра");
    assert!(
        animation_invariants(&first_run),
        "run 1: анимация не движется ({} кадров)",
        first_run.len()
    );

    // Прогон 2 (независимые MockPlc + poller): те же инварианты —
    // поведение воспроизводимо (расписание детерминировано, см. тест ниже).
    let second_run = live_run(2).expect("live run 2");
    assert!(second_run.len() >= 2, "нужно минимум 2 кадра");
    assert!(
        animation_invariants(&second_run),
        "run 2: анимация не движется ({} кадров)",
        second_run.len()
    );
}

// ---------------------------------------------------------------------------
// Read-only: за живой сессией записей в ПЛК нет
// ---------------------------------------------------------------------------

#[test]
fn read_only_live_session_sends_no_write_requests() {
    // Правило 8 AGENTS.md: поллер строго READ-ONLY. Живая сессия
    // (подключение + экран Auto + несколько секунд опроса) не должна
    // порождать ни одной записи — счётчик MockPlc = 0.
    let mock = start_dynamic_mock().expect("mock start");
    let poller =
        Arc::new(PlcPoller::start(loopback_config(mock.addr().port())).expect("poller start"));
    poller.set_screen(PollScreen::Auto);

    assert!(
        wait_until(Duration::from_secs(10), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not connect"
    );
    let source = ScreenSource::Live {
        poller: Arc::clone(&poller),
    };
    // Живой сессией считаем: полный снимок + несколько тиков опроса.
    assert!(
        wait_until(Duration::from_secs(10), || {
            let snap = poller.snapshot();
            snap.axis_status.is_some() && snap.aktif_adim.is_some() && snap.bukum_data.is_some()
        }),
        "full snapshot not read"
    );
    std::thread::sleep(Duration::from_millis(1500));
    let model = source.model();
    assert!(
        poller.rtt().count > 0,
        "поллер должен хотя бы раз опросить ПЛК"
    );

    // Ни одной записи: счётчик MockPlc = 0 (чтения его не касаются).
    assert_eq!(mock.write_requests(), 0, "read-only session must not write");

    drop(source);
    if let Some(poller) = Arc::into_inner(poller) {
        poller.shutdown();
    }
    drop(mock);
    // Санити: данные текли (модель не пуста при прочитанных блоках).
    assert!(!model.program_rows.is_empty());
}

// ---------------------------------------------------------------------------
// Детерминизм: одна последовательность запросов -> одна последовательность кадров
// ---------------------------------------------------------------------------

/// Кадр из фиксированной последовательности запросов (детерминированный
/// replan расписания TASK11 — без wall-clock): скаляры быстрого цикла +
/// чанки AxisStatus/ParSettings на каждый кадр.
fn replay_run() -> anyhow::Result<Vec<HarnessFrame>> {
    let mock = start_dynamic_mock()?;
    let mut client =
        EipClient::with_timeouts(mock.addr(), Duration::from_secs(1), Duration::from_secs(1))?;
    client.register_session()?;

    // BukumData — программа статична (как на станке): читаем один раз.
    let bukum_bytes = read_bytes_chunked(
        &mut client,
        "BukumData",
        BUKUM_DATA_BYTES,
        DEFAULT_CHUNK_SIZE,
    )?;
    let bukum = decode_lreal_slice(&bukum_bytes)?;

    let frames_count = 10usize;
    let mut frames: Vec<HarnessFrame> = Vec::with_capacity(frames_count);
    for tick in 0..frames_count as u64 {
        // Кадр = теги экрана Otomatik: AktifAdim, Adim_Bukum, Selections,
        // AxisStatus (2 чанка), ParSettings (4 чанка).
        let aktif = read_tag_scalar(&mut client, "AktifAdim")?;
        let aktif_adim = decode_int_slice(&aktif.data)?.first().copied();
        let adim_reply = read_tag_scalar(&mut client, "Adim_Bukum")?;
        let adim_bukum = decode_scalar_bool(&adim_reply.data)?;
        let sel_reply = read_tag_scalar(&mut client, "Selections")?;
        let selections = decode_bool32_mask(&sel_reply.data)?;
        let axis_bytes = read_bytes_chunked(
            &mut client,
            "AxisStatus",
            AXIS_STATUS_BYTES,
            DEFAULT_CHUNK_SIZE,
        )?;
        let axis_status = decode_lreal_slice(&axis_bytes)?;
        let par_bytes = read_bytes_chunked(
            &mut client,
            "ParSettings",
            PAR_SETTINGS_BYTES,
            DEFAULT_CHUNK_SIZE,
        )?;
        let par_settings = decode_lreal_slice(&par_bytes)?;

        // Снимок как у поллера -> модель тем же маппингом, что и UI.
        let mut snap = PlcSnapshot::new();
        snap.aktif_adim = aktif_adim;
        snap.adim_bukum = Some(adim_bukum);
        snap.selections = Some(selections);
        snap.axis_status = Some(axis_status);
        snap.par_settings = Some(par_settings);
        snap.bukum_data = Some(bukum.clone());
        let model = model_from_snapshot(&snap);
        frames.push(HarnessFrame::from_model(tick, &model));
    }

    for frame in &frames {
        frame.print(0); // run 0 = replay
    }
    Ok(frames)
}

#[test]
fn anim_harness_sequence_reproducible() {
    // Одна и та же последовательность запросов к двум свежим динамическим
    // мокам (счётчик запросов у каждого с 0) — идентичная последовательность
    // кадров: «при детерминированном сценарии последовательность повторяема».
    let first = replay_run().expect("replay run 1");
    let second = replay_run().expect("replay run 2");
    assert_eq!(
        first, second,
        "последовательность кадров должна повторяться"
    );

    // Инварианты анимации на replan-последовательности (10 кадров).
    assert!(animation_invariants(&first), "replay: анимация не движется");
    // Активная строка реально шагает: ≥ 2 разных значения за 10 кадров.
    let rows: std::collections::HashSet<usize> = first.iter().map(|f| f.active_row).collect();
    assert!(rows.len() >= 2, "active_row must change, got {rows:?}");
}
