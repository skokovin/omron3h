//! `mock-plc` — локальный имитатор Omron NX102-1200 (rev 2.9), READ-ONLY.
//!
//! CLI: `mock-plc [--bind <addr>]` (дефолт `127.0.0.1:14481`).
//! Остановка — Ctrl-C.

use std::time::Duration;

use anyhow::Context;
use cnc_plc::mock_plc::MockPlc;

const DEFAULT_BIND: &str = "127.0.0.1:14481";

fn usage() {
    println!("mock-plc — локальный имитатор NX102-1200 (READ-ONLY)");
    println!("использование: mock-plc [--bind <addr>]");
    println!("  --bind <addr>  адрес для прослушивания (дефолт {DEFAULT_BIND})");
}

fn parse_args() -> anyhow::Result<String> {
    let mut bind: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                bind = Some(args.next().context("--bind требует адрес")?);
            }
            other if other.starts_with("--bind=") => {
                bind = Some(other["--bind=".len()..].to_owned());
            }
            "-h" | "--help" => {
                usage();
                std::process::exit(0);
            }
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }
    Ok(bind.unwrap_or_else(|| DEFAULT_BIND.to_owned()))
}

fn main() -> anyhow::Result<()> {
    let bind = parse_args()?;
    let plc = MockPlc::start_at(bind.as_str())
        .with_context(|| format!("не удалось запустить mock-plc на {bind}"))?;
    println!("mock-plc: слушает {}", plc.addr());
    println!("mock-plc: NX102-1200 rev 2.9, строго READ-ONLY; остановка — Ctrl-C");
    // Блокируемся до сигнала; поток имитатора сам себя не останавливает.
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
