//! Интеграционные тесты `cnc-plc` против локального [`MockPlc`] (TASK1, шаг 3.2).
//!
//! Покрывают:
//! - чтение всех 4 массивов чанками по 492 B с разрезом `LREAL` посередине —
//!   побитовая сверка `f64`;
//! - сценарий `require_metadata = true` (проверка `0x4B` перед `80 03`);
//! - граничные отказы `0x05`, `0x52 -> 0x08`, запись `0x4D`/`0x53 -> 0x08`,
//!   имя со скобками -> `0x05`, 2D-массив без индексов -> `0x11`;
//! - `read_only = false -> WritesDisabled`;
//! - фоновый `PlcPoller`: смена экрана, снимок, переподключение, чистое
//!   завершение;
//! - логику `cnc-plc-check` (`check::run_check`) против `MockPlc`.

use std::time::{Duration, Instant};

use cnc_plc::check::{run_check, CheckOptions};
use cnc_plc::cip::{
    build_read_chunked_request, build_read_tag_request, decode_bool32_mask, decode_int_slice,
    decode_lreal_slice, decode_scalar_bool, decode_udint_slice, decode_word_slice,
    encode_symbolic_segment, encode_tag_path, parse_cip_reply, read_bytes_chunked,
    read_tag_element, read_tag_metadata, read_tag_scalar, write_tag, CipDataType, CipError,
    CipReply, WriteValue, DEFAULT_CHUNK_SIZE,
};
use cnc_plc::eip::EipClient;
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::{PlcConfig, PlcError, PlcPoller};
use cnc_plc::tags::{PlcStatus, PollScreen};

/// Ожидаемые значения LREAL-массива мока: `i * 0.125 + 1.0`, `[0]` — override.
fn expected_lreal(count: usize, first: f64) -> Vec<f64> {
    (0..count)
        .map(|i| {
            if i == 0 {
                first
            } else {
                i as f64 * 0.125 + 1.0
            }
        })
        .collect()
}

fn client_for(mock: &MockPlc) -> EipClient {
    let mut client =
        EipClient::with_timeouts(mock.addr(), Duration::from_secs(2), Duration::from_secs(2))
            .expect("connect to mock");
    client.register_session().expect("register session");
    client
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
        std::thread::sleep(Duration::from_millis(50));
    }
}

// --- Шаг 3.2.1: чтение всех 4 массивов чанками 492 B, разрез LREAL ---

#[test]
fn chunked_reads_all_four_arrays_bitwise() {
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    // AxisStatus: 800 B = 2 чанка (492 + 308); байты 488..496 режутся на 492.
    let bytes =
        read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).expect("axis");
    assert_eq!(bytes.len(), 800);
    let values = decode_lreal_slice(&bytes).expect("decode axis");
    assert_eq!(values, expected_lreal(100, 2800.001008893298));
    // Побитовая сверка элементов, разрезанных границей чанка (492 / 8 = 61.5):
    // элемент 61 (байты 488..496) захватывает обе половины.
    assert_eq!(values[61], 61.0 * 0.125 + 1.0);
    assert_eq!(values[61].to_bits(), (61.0f64 * 0.125 + 1.0).to_bits());
    assert_eq!(values[62].to_bits(), (62.0f64 * 0.125 + 1.0).to_bits());

    // ParSettings: 1600 B = 4 чанка (492*3 + 124).
    let bytes =
        read_bytes_chunked(&mut client, "ParSettings", 1600, DEFAULT_CHUNK_SIZE).expect("par");
    assert_eq!(bytes.len(), 1600);
    let values = decode_lreal_slice(&bytes).expect("decode par");
    assert_eq!(values, expected_lreal(200, 749.0));

    // Settings: 3200 B = 7 чанков (492*6 + 248).
    let bytes =
        read_bytes_chunked(&mut client, "Settings", 3200, DEFAULT_CHUNK_SIZE).expect("settings");
    assert_eq!(bytes.len(), 3200);
    let values = decode_lreal_slice(&bytes).expect("decode settings");
    assert_eq!(values, expected_lreal(400, 411.95));

    // BukumData: 8000 B = 17 чанков (492*16 + 128).
    let bytes =
        read_bytes_chunked(&mut client, "BukumData", 8000, DEFAULT_CHUNK_SIZE).expect("bukum");
    assert_eq!(bytes.len(), 8000);
    let values = decode_lreal_slice(&bytes).expect("decode bukom");
    assert_eq!(values, expected_lreal(1000, 1.0));
}

// --- Шаг 3.2.2: require_metadata ---

#[test]
fn require_metadata_scenario() {
    let addr: std::net::SocketAddr = "127.0.0.1:0".parse().expect("addr");
    let mock = MockPlc::start_with_options(
        addr,
        MockOptions {
            require_metadata: true,
            ..MockOptions::default()
        },
    )
    .expect("mock start");
    let mut client = client_for(&mock);

    // Чанк без предшествующего 0x4B -> статус 0x05.
    let err = read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x05,
                ..
            }
        ),
        "unexpected: {err:?}"
    );

    // После 0x4B (NN = 0x09 из PCAP) — чтение проходит.
    let meta = read_tag_metadata(&mut client, "AxisStatus").expect("metadata");
    assert_eq!(meta.nn, 0x09);
    let bytes =
        read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).expect("chunked");
    let values = decode_lreal_slice(&bytes).expect("decode");
    assert_eq!(values, expected_lreal(100, 2800.001008893298));

    // Требование — на соединение: новое соединение снова требует 0x4B.
    let mut client2 = client_for(&mock);
    let err = read_bytes_chunked(&mut client2, "AxisStatus", 800, DEFAULT_CHUNK_SIZE).unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x05,
                ..
            }
        ),
        "unexpected: {err:?}"
    );
}

// --- Шаг 3.2.3: отказы и статусы ошибок ---

#[test]
fn boundary_reads_rejected_with_0x05() {
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    // Выход за границы 2D-массивов -> 0x05.
    for (name, indices) in [
        ("ParSettings", vec![10u16, 15u16]),
        ("BukumData", vec![50, 0]),
        ("AxisStatus", vec![10, 0]),
        ("Settings", vec![20, 0]),
        ("ManualSettings", vec![31, 5]),
        ("ManualSettings", vec![32, 0]),
        ("ManualSettings", vec![32, 5]),
    ] {
        let err = read_tag_element(&mut client, name, &indices).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x05,
                    ..
                }
            ),
            "{name}{indices:?}: unexpected {err:?}"
        );
    }

    // В пределах границ — чтение работает (ParSettings[9][19] = 199-й элемент).
    let reply = read_tag_element(&mut client, "ParSettings", &[9, 19]).expect("in-bounds");
    assert_eq!(reply.data_type, Some(CipDataType::Lreal));
    let values = decode_lreal_slice(&reply.data).expect("decode");
    assert_eq!(values, vec![199.0 * 0.125 + 1.0]);

    // Имя со скобками -> 0x05.
    let path = encode_tag_path("AxisStatus[0]", &[0]);
    let request = build_read_tag_request(&path, 1);
    let raw = client.send_rr_data(&request).expect("send");
    let err = parse_cip_reply(&raw).unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x05,
                ..
            }
        ),
        "unexpected: {err:?}"
    );

    // 2D-массив без индексов -> 0x11.
    let err = read_tag_scalar(&mut client, "AxisStatus").unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x11,
                ..
            }
        ),
        "unexpected: {err:?}"
    );
}

#[test]
fn unsupported_and_write_services_rejected() {
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    // 0x52 (Read Tag Fragmented, мёртвый на NX102 rev 2.9) -> 0x08.
    let raw = client.send_rr_data(&[0x52, 0x00]).expect("send 0x52");
    let err = parse_cip_reply(&raw).unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x08,
                ..
            }
        ),
        "0x52: unexpected {err:?}"
    );

    // Любые 0x4D/0x53 (запись) -> 0x08: mock их не реализует.
    for service in [0x4Du8, 0x53] {
        let raw = client
            .send_rr_data(&[service, 0x00, 0x00, 0x00])
            .expect("send write");
        let err = parse_cip_reply(&raw).unwrap_err();
        assert!(
            matches!(
                &err,
                CipError::Status {
                    general_status: 0x08,
                    ..
                }
            ),
            "{service:#04X}: unexpected {err:?}"
        );
    }
}

#[test]
fn scalars_and_bool32_from_probe_log() {
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    // AktifAdim: INT = 0 (живой probe_log).
    let reply = read_tag_scalar(&mut client, "AktifAdim").expect("aktifadim");
    assert_eq!(reply.data_type, Some(CipDataType::Int));
    assert_eq!(decode_int_slice(&reply.data).unwrap(), vec![0i16]);

    // Adim_Bukum: BOOL, ответ 2 байта, значение false (probe_log).
    let reply = read_tag_scalar(&mut client, "Adim_Bukum").expect("adim_bukum");
    assert_eq!(reply.data_type, Some(CipDataType::Bool));
    assert_eq!(reply.data.len(), 2);
    assert!(!decode_scalar_bool(&reply.data).unwrap());

    // ToplamBoruBoyu: LREAL из probe_log.
    let reply = read_tag_scalar(&mut client, "ToplamBoruBoyu").expect("toplam");
    let values = decode_lreal_slice(&reply.data).unwrap();
    assert_eq!(values, vec![3889.9541993333332f64]);

    // NX_INPUT_W0: WORD = 0x6B62.
    let reply = read_tag_scalar(&mut client, "NX_INPUT_W0").expect("nx_input");
    assert_eq!(reply.data_type, Some(CipDataType::Word));
    assert_eq!(decode_word_slice(&reply.data).unwrap(), vec![0x6B62u16]);

    // Rotasyon_Inputs: UDINT = 0x01200000.
    let reply = read_tag_scalar(&mut client, "Rotasyon_Inputs").expect("rot_in");
    assert_eq!(reply.data_type, Some(CipDataType::Udint));
    assert_eq!(
        decode_udint_slice(&reply.data).unwrap(),
        vec![0x0120_0000u32]
    );

    // Selections: BOOL[32] = 0x008002AE -> биты [1, 2, 3, 5, 7, 9, 23].
    let reply = read_tag_scalar(&mut client, "Selections").expect("selections");
    let bits = decode_bool32_mask(&reply.data).expect("bits");
    let enabled: Vec<usize> = (0..32).filter(|&i| bits[i]).collect();
    assert_eq!(enabled, vec![1, 2, 3, 5, 7, 9, 23]);

    // Неизвестный тег -> 0x05.
    let err = read_tag_scalar(&mut client, "NonexistentTag").unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x05,
                ..
            }
        ),
        "unexpected: {err:?}"
    );

    // Метаданные неизвестного тега (yil) -> InvalidFormat (ответ `CB 00 05 00`).
    let err = read_tag_metadata(&mut client, "yil").unwrap_err();
    assert!(
        matches!(err, CipError::InvalidFormat(_)),
        "unexpected: {err:?}"
    );
}

// --- read_only = false -> WritesDisabled ---

#[test]
fn poller_read_only_false_is_writes_disabled() {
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

// --- Фоновый поллер: экраны, снимок, переподключение, остановка ---

#[test]
fn poller_screen_snapshot_reconnect_shutdown() {
    let mut mock = MockPlc::start().expect("mock start");
    let port = mock.addr().port();

    let config = PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port,
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..PlcConfig::default()
    };
    let poller = PlcPoller::start(config).expect("poller start");
    let state = poller.state();

    // Подключение и полный снимок после (пере)подключения.
    assert!(
        wait_until(Duration::from_secs(10), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not connect"
    );
    assert!(
        wait_until(Duration::from_secs(10), || {
            poller.snapshot().axis_status.is_some()
        }),
        "axis_status not read"
    );
    let snap = poller.snapshot();
    assert_eq!(
        snap.axis_status.as_deref(),
        Some(expected_lreal(100, 2800.001008893298).as_slice())
    );

    // Смена экрана Params -> ParSettings + ParSelections.
    poller.set_screen(PollScreen::Params);
    assert!(
        wait_until(Duration::from_secs(10), || {
            poller.snapshot().par_settings.is_some()
        }),
        "par_settings not read after screen switch"
    );
    assert!(poller.snapshot().par_selections.is_some());

    // Разовый триггер BukumData.
    poller.refresh_bukum_data();
    assert!(
        wait_until(Duration::from_secs(10), || {
            poller.snapshot().bukum_data.is_some()
        }),
        "bukum_data not read after refresh trigger"
    );

    // Переподключение: гасим mock, поднимаем новый на том же порту.
    mock.shutdown();
    let mock2 = MockPlc::start_at(("127.0.0.1", port)).expect("mock restart on same port");
    assert!(
        wait_until(Duration::from_secs(20), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not reconnect"
    );
    // После переподключения — снова полный набор блоков.
    assert!(
        wait_until(Duration::from_secs(10), || {
            poller.snapshot().settings.is_some()
        }),
        "snapshot not refreshed after reconnect"
    );

    // Чистое завершение: shutdown дожидается потока, статус — Disconnected.
    poller.shutdown();
    let final_status = state.read().expect("state lock").status.clone();
    assert!(
        matches!(final_status, PlcStatus::Disconnected),
        "unexpected final status: {final_status:?}"
    );
    drop(mock2);
}

#[test]
fn poller_drop_stops_thread() {
    let mock = MockPlc::start().expect("mock start");
    let config = PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..PlcConfig::default()
    };
    let poller = PlcPoller::start(config).expect("poller start");
    let state = poller.state();
    assert!(
        wait_until(Duration::from_secs(10), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not connect"
    );
    drop(poller); // Drop -> Shutdown + join
    assert!(matches!(
        state.read().expect("state lock").status,
        PlcStatus::Disconnected
    ));
}

// --- Логи cnc-plc-check против mock ---

#[test]
fn run_check_against_mock() {
    let mock = MockPlc::start().expect("mock start");
    let opts = CheckOptions {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..CheckOptions::default()
    };
    let report = run_check(&opts).expect("run_check");

    assert!(report
        .identity
        .as_deref()
        .is_some_and(|s| s.contains("NX102-1200")));
    assert!(
        report.boundaries_ok(),
        "boundaries: {:?}",
        report.boundaries
    );
    assert_eq!(report.manual_settings_dims, Some((32, 5)));
    assert!(report.needed_metadata.is_empty());
    assert_eq!(report.scalars.len(), 14);
    assert_eq!(report.rtt.len(), 4);
    assert_eq!(report.chunks_read, 2 + 4 + 7 + 17 + 3); // 4 массива + ManualSettings

    // Selections: биты из probe_log.
    let selections = report
        .selection_bits
        .iter()
        .find(|(name, _)| name == "Selections")
        .expect("selections in report");
    assert_eq!(selections.1, vec![1, 2, 3, 5, 7, 9, 23]);
}

#[test]
fn run_check_retry_after_metadata_when_required() {
    let mock = MockPlc::start_with_options(
        "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
        MockOptions {
            require_metadata: true,
            ..MockOptions::default()
        },
    )
    .expect("mock start");
    let opts = CheckOptions {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..CheckOptions::default()
    };
    let report = run_check(&opts).expect("run_check");

    // Четыре массива прочитались только после повторного 0x4B.
    let mut needed = report.needed_metadata.clone();
    needed.sort();
    assert_eq!(
        needed,
        vec![
            "AxisStatus".to_owned(),
            "BukumData".to_owned(),
            "ParSettings".to_owned(),
            "Settings".to_owned()
        ]
    );
    // ManualSettings нет в таблице метаданных — размеры подтвердить не удалось.
    assert_eq!(report.manual_settings_dims, None);
    // Все ожидаемые границы (0x05) совпали.
    assert!(
        report.boundaries_ok(),
        "boundaries: {:?}",
        report.boundaries
    );
}

// --- TASK11: динамический сценарий MockPlc ---

#[test]
fn mockplc_write_counter_zero_for_reads_and_counts_writes() {
    // TASK13 (read-only проверка): чтения не увеличивают счётчик записей;
    // попытки записи `0x4D`/`0x53` учитываются (ответ по-прежнему 0x08).
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    for tag in ["AktifAdim", "Selections"] {
        let request = build_read_tag_request(&encode_symbolic_segment(tag), 1);
        client.send_rr_data(&request).expect("read request");
    }
    let bytes = read_bytes_chunked(&mut client, "AxisStatus", 800, DEFAULT_CHUNK_SIZE)
        .expect("chunked read");
    assert_eq!(bytes.len(), 800);
    assert_eq!(
        mock.write_requests(),
        0,
        "чтения не должны учитываться как записи"
    );

    for service in [0x4Du8, 0x53] {
        let raw = client
            .send_rr_data(&[service, 0x00, 0x00, 0x00])
            .expect("send write");
        let reply = parse_cip_reply(&raw);
        assert!(
            matches!(reply, Err(CipError::Status { .. })),
            "write must fail"
        );
    }
    assert_eq!(mock.write_requests(), 2, "обе попытки записи учтены");
}

#[test]
fn dynamic_mockplc_poller_snapshots_diverge() {
    let mock = MockPlc::start_with_options(
        "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
        MockOptions {
            dynamic: true,
            ..MockOptions::default()
        },
    )
    .expect("mock start (dynamic)");

    let config = PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..PlcConfig::default()
    };
    let poller = PlcPoller::start(config).expect("poller start");
    assert!(
        wait_until(Duration::from_secs(10), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not connect"
    );
    poller.set_screen(PollScreen::Auto);

    // Первый снимок: заполнен быстрый цикл (AxisStatus + AktifAdim).
    assert!(
        wait_until(Duration::from_secs(10), || {
            let snap = poller.snapshot();
            snap.axis_status.is_some() && snap.aktif_adim.is_some()
        }),
        "first snapshot not filled"
    );
    let first = poller.snapshot();
    let first_step = first.aktif_adim.expect("aktif_adim present");
    // RTT-статистика быстрого цикла собирается (TASK13 — индикатор связи).
    assert!(poller.rtt().count > 0, "rtt stats not collected");

    // Через несколько опросов расписание должно сдвинуться (шаг AktifAdim
    // меняется каждые 5 запросов, быстрый цикл — ~4 запроса за тик).
    assert!(
        wait_until(Duration::from_secs(15), || {
            poller
                .snapshot()
                .aktif_adim
                .is_some_and(|v| v != first_step)
        }),
        "dynamic schedule did not advance"
    );
    let second = poller.snapshot();

    // «Анимационные» данные текут по настоящему loopback-сокету: шаг
    // сдвинулся, ось изменилась.
    assert_ne!(second.aktif_adim, first.aktif_adim);
    assert_ne!(second.axis_status, first.axis_status);
    poller.shutdown();
}

#[test]
fn dynamic_mockplc_two_runs_same_request_sequence() {
    // Одна последовательность запросов (скаляры быстрого цикла + ячейки
    // массивов) отправляется двум свежим эмуляторам: ответы должны
    // совпадать (детерминизм расписания, без wall-clock).
    let requests: Vec<Vec<u8>> = vec![
        build_read_tag_request(&encode_symbolic_segment("AktifAdim"), 1),
        build_read_tag_request(&encode_symbolic_segment("Adim_Bukum"), 1),
        build_read_tag_request(&encode_symbolic_segment("Selections"), 1),
        build_read_chunked_request("AxisStatus", 0, 492),
        build_read_chunked_request("AxisStatus", 492, 308),
        build_read_tag_request(&encode_tag_path("AxisStatus", &[9, 4]), 1),
        build_read_chunked_request("BukumData", 0, 492),
        build_read_tag_request(&encode_symbolic_segment("AktifAdim"), 1),
    ];

    let run = |dynamic: bool| -> anyhow::Result<Vec<CipReply>> {
        let mock = MockPlc::start_with_options(
            "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
            MockOptions {
                dynamic,
                ..MockOptions::default()
            },
        )?;
        let mut client = client_for(&mock);
        let mut replies = Vec::new();
        for request in &requests {
            let raw = client.send_rr_data(request)?;
            replies.push(parse_cip_reply(&raw)?);
        }
        Ok(replies) // mock останавливается по Drop
    };

    let dynamic_a = run(true).expect("run A");
    let dynamic_b = run(true).expect("run B");
    assert_eq!(dynamic_a, dynamic_b);

    // Санити: в динамическом режиме AktifAdim действительно меняется внутри
    // последовательности (запрос 0 -> шаг 0, запрос 7 -> шаг 1) и отличается
    // от статического режима.
    let first_step = decode_int_slice(&dynamic_a[0].data).unwrap()[0];
    let last_step = decode_int_slice(&dynamic_a[7].data).unwrap()[0];
    assert_eq!(first_step, 0);
    assert_eq!(last_step, 1);

    let static_run = run(false).expect("static run");
    assert_ne!(dynamic_a, static_run);
}

// --- TASK15: write-path 0x4D против MockPlc (accept_writes) ---

#[test]
fn write_read_back_over_loopback_accept_writes() {
    // Полный write→read-back цикл по настоящему loopback-сокету для всех
    // целей кнопок экрана Otomatik (TASK15):
    // - `Adim_Bukum` (скаляр, BOOL);
    // - `AktifAdim` (скаляр, INT);
    // - `Selections[0]` (бит BOOL[32], остальные биты сохраняются);
    // - `AxisStatus[9][4] = 0` (ячейка LREAL, сброс счётчика Reset).
    let mock = MockPlc::start_with_options(
        "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
        MockOptions {
            accept_writes: true,
            ..MockOptions::default()
        },
    )
    .expect("mock start (accept_writes)");
    let mut client = client_for(&mock);

    // 1. Adim_Bukum = true (кнопка «Adım»).
    write_tag(&mut client, "Adim_Bukum", &[], WriteValue::Bool(true)).expect("write adim_bukum");
    let reply = read_tag_scalar(&mut client, "Adim_Bukum").expect("read back");
    assert!(decode_scalar_bool(&reply.data).expect("decode bool"));

    // 2. AktifAdim = 7 (INT).
    write_tag(&mut client, "AktifAdim", &[], WriteValue::Int(7)).expect("write aktif_adim");
    let reply = read_tag_scalar(&mut client, "AktifAdim").expect("read back");
    assert_eq!(
        decode_int_slice(&reply.data).expect("decode int"),
        vec![7i16]
    );

    // 3. Selections[0]: бит 0 базовой маски 0x008002AE = 0 -> ставим.
    let reply = read_tag_scalar(&mut client, "Selections").expect("selections before");
    let mask_before = decode_bool32_mask(&reply.data).expect("mask before");
    assert!(!mask_before[0]);
    write_tag(&mut client, "Selections", &[0], WriteValue::Bool(true)).expect("write sel[0]");
    let reply = read_tag_scalar(&mut client, "Selections").expect("selections after");
    let mask_after = decode_bool32_mask(&reply.data).expect("mask after");
    assert!(mask_after[0], "бит Selections[0] должен быть установлен");
    // Остальные биты маски сохранены (биты 1, 2, 3, 5, 7, 9, 23).
    let enabled: Vec<usize> = (0..32).filter(|&i| mask_after[i]).collect();
    assert_eq!(enabled, vec![0, 1, 2, 3, 5, 7, 9, 23]);

    // 4. AxisStatus[9][4] = 0 (кнопка Reset; базово там 12.75).
    let reply = read_tag_element(&mut client, "AxisStatus", &[9, 4]).expect("counter before");
    assert_eq!(
        decode_lreal_slice(&reply.data).expect("decode before"),
        vec![12.75f64]
    );
    write_tag(&mut client, "AxisStatus", &[9, 4], WriteValue::Lreal(0.0)).expect("write reset");
    let reply = read_tag_element(&mut client, "AxisStatus", &[9, 4]).expect("read back");
    assert_eq!(
        decode_lreal_slice(&reply.data).expect("decode after"),
        vec![0.0f64]
    );

    // Счётчик записей (TASK13): учтены все 4 принятые записи.
    assert_eq!(mock.write_requests(), 4);
}

#[test]
fn write_rejected_without_accept_writes() {
    // Дефолт (accept_writes = false): запись отвергается статусом 0x08
    // (старое поведение), значение тега не меняется.
    let mock = MockPlc::start().expect("mock start");
    let mut client = client_for(&mock);

    let err = write_tag(&mut client, "Adim_Bukum", &[], WriteValue::Bool(true)).unwrap_err();
    assert!(
        matches!(
            &err,
            CipError::Status {
                general_status: 0x08,
                ..
            }
        ),
        "unexpected: {err:?}"
    );
    let reply = read_tag_scalar(&mut client, "Adim_Bukum").expect("read");
    assert!(!decode_scalar_bool(&reply.data).expect("decode"));

    // Попытка засчитана счётчиком записей (но не выполнена).
    assert_eq!(mock.write_requests(), 1);
}

#[test]
fn poller_read_only_session_sends_no_write_requests() {
    // Read-only режим (дефолт): поллер за N кадров опроса не отправляет
    // ни одной записи — счётчик MockPlc обязан остаться 0.
    let mock = MockPlc::start().expect("mock start");
    let config = PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(1),
        io_timeout: Duration::from_secs(1),
        ..PlcConfig::default()
    };
    let poller = PlcPoller::start(config).expect("poller start");
    assert!(
        wait_until(Duration::from_secs(10), || {
            matches!(poller.status(), PlcStatus::Connected { .. })
        }),
        "poller did not connect"
    );
    // N кадров быстрого цикла (~100 мс) + тяжёлые блоки экрана Auto.
    assert!(
        wait_until(Duration::from_secs(10), || {
            poller.snapshot().bukum_data.is_some()
        }),
        "snapshot not read"
    );
    std::thread::sleep(Duration::from_millis(1200));
    assert!(poller.rtt().count >= 5, "poller must tick several times");
    assert_eq!(mock.write_requests(), 0, "read-only poller must not write");
    poller.shutdown();
}
