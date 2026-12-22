//! `mock-plc` — локальный имитатор Omron NX102-1200 (rev 2.9), READ-ONLY
//! (запись `0x4D` принимается только с `--accept-writes`, TASK15).
//!
//! CLI: `mock-plc [--bind <addr>] [--dynamic] [--accept-writes]`
//! (дефолт `127.0.0.1:14481`).
//! `--dynamic` — динамический сценарий (TASK11): значения меняются от номера
//! обработанного запроса (детерминированное расписание, без wall-clock) —
//! для отладки анимации UI.
//! `--accept-writes` — принимать поэлементные записи `0x4D` (TASK15): mock
//! хранит записанные теги и эхоит их при чтении; для локальной отладки
//! write-path (реальный станок записи не принимает без обслуживания).
//! Остановка — Ctrl-C.

use std::time::Duration;

use anyhow::Context;
use cnc_plc::mock_plc::{MockOptions, MockPlc};

const DEFAULT_BIND: &str = "127.0.0.1:14481";

fn usage() {
    println!("mock-plc — локальный имитатор NX102-1200 (READ-ONLY)");
    println!("использование: mock-plc [--bind <addr>] [--dynamic] [--accept-writes]");
    println!("  --bind <addr>     адрес для прослушивания (дефолт {DEFAULT_BIND})");
    println!("  --dynamic         динамический сценарий: значения меняются от номера запроса");
    println!("  --accept-writes   принимать записи 0x4D (TASK15: отладка write-path)");
}

fn parse_args() -> anyhow::Result<(String, bool, bool)> {
    let mut bind: Option<String> = None;
    let mut dynamic = false;
    let mut accept_writes = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                bind = Some(args.next().context("--bind требует адрес")?);
            }
            other if other.starts_with("--bind=") => {
                bind = Some(other["--bind=".len()..].to_owned());
            }
            "--dynamic" => {
                dynamic = true;
            }
            "--accept-writes" => {
                accept_writes = true;
            }
            "-h" | "--help" => {
                usage();
                std::process::exit(0);
            }
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }
    Ok((
        bind.unwrap_or_else(|| DEFAULT_BIND.to_owned()),
        dynamic,
        accept_writes,
    ))
}

fn main() -> anyhow::Result<()> {
    let (bind, dynamic, accept_writes) = parse_args()?;
    let options = MockOptions {
        dynamic,
        accept_writes,
        ..MockOptions::default()
    };
    let plc = MockPlc::start_with_options(bind.as_str(), options)
        .with_context(|| format!("не удалось запустить mock-plc на {bind}"))?;
    println!("mock-plc: слушает {}", plc.addr());
    println!(
        "mock-plc: NX102-1200 rev 2.9, строго READ-ONLY{}{}; остановка — Ctrl-C",
        if dynamic {
            ", динамический сценарий (данные меняются от запроса)"
        } else {
            ""
        },
        if accept_writes {
            ", ЗАПИСЬ 0x4D ПРИНИМАЕТСЯ (--accept-writes)"
        } else {
            ""
        }
    );
    // Блокируемся до сигнала; поток имитатора сам себя не останавливает.
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
