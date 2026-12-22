//! `cnc-plc-check` — строгая READ-ONLY проверка ПЛК Omron NX102-1200.
//!
//! CLI: `cnc-plc-check [--ip <ip>] [--port <port>] [--log <path>] [--probe-meta]`
//! (дефолты: `--ip 192.168.250.1`, `--port 44818`; `--log` — файл лога сверх
//! stdout; `--probe-meta` — читать `0x4B` перед каждым чанковым чтением).
//!
//! Логика проверки вынесена в [`cnc_plc::check::run_check`] (интеграционные
//! тесты вызывают её против [`cnc_plc::mock_plc::MockPlc`]).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use cnc_plc::check::{run_check, CheckOptions};

const DEFAULT_IP: &str = "192.168.250.1";
const DEFAULT_PORT: u16 = 44818;

fn usage() {
    println!("cnc-plc-check — READ-ONLY проверка NX102-1200");
    println!("использование: cnc-plc-check [options]");
    println!("  --ip <ip>        адрес ПЛК (дефолт {DEFAULT_IP})");
    println!("  --port <port>    порт EtherNet/IP (дефолт {DEFAULT_PORT})");
    println!("  --log <path>     файл лога (дополнительно к stdout)");
    println!("  --probe-meta     читать 0x4B перед каждым чанковым чтением");
    println!("  --connect-timeout <secs>   таймаут подключения (дефолт 3)");
    println!("  --io-timeout <secs>        таймаут ввода-вывода (дефолт 2)");
}

fn parse_u16(value: &str, what: &str) -> anyhow::Result<u16> {
    value
        .parse::<u16>()
        .with_context(|| format!("{what}: '{value}' не является числом 0..=65535"))
}

fn parse_secs(value: &str, what: &str) -> anyhow::Result<Duration> {
    let secs: f64 = value
        .parse()
        .with_context(|| format!("{what}: '{value}' не является числом"))?;
    if !secs.is_finite() || secs < 0.0 {
        anyhow::bail!("{what}: '{value}' должно быть >= 0");
    }
    Ok(Duration::from_secs_f64(secs))
}

fn parse_args() -> anyhow::Result<CheckOptions> {
    let mut opts = CheckOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ip" => opts.ip = args.next().context("--ip требует адрес")?,
            "--port" => {
                let value = args.next().context("--port требует число")?;
                opts.port = parse_u16(&value, "--port")?;
            }
            "--log" => {
                let value = args.next().context("--log требует путь")?;
                opts.log_path = Some(PathBuf::from(value));
            }
            "--probe-meta" => opts.probe_meta = true,
            "--connect-timeout" => {
                let value = args.next().context("--connect-timeout требует число")?;
                opts.connect_timeout = parse_secs(&value, "--connect-timeout")?;
            }
            "--io-timeout" => {
                let value = args.next().context("--io-timeout требует число")?;
                opts.io_timeout = parse_secs(&value, "--io-timeout")?;
            }
            "-h" | "--help" => {
                usage();
                std::process::exit(0);
            }
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }
    if opts.port == 0 {
        anyhow::bail!("--port не может быть 0");
    }
    Ok(opts)
}

fn main() -> anyhow::Result<()> {
    let opts = parse_args()?;
    let report = run_check(&opts).context("проверка ПЛК завершилась с ошибкой")?;

    println!();
    println!("== сводка ==");
    println!(
        "identity: {}",
        report.identity.as_deref().unwrap_or("(нет)")
    );
    println!(
        "нужен ли 0x4B перед чанками: {}",
        if report.needed_metadata.is_empty() {
            "нет".to_owned()
        } else {
            format!("да: {:?}", report.needed_metadata)
        }
    );
    println!("ManualSettings dims: {:?}", report.manual_settings_dims);
    println!("граничные проверки OK: {}", report.boundaries_ok());
    println!("скаляров прочитано: {}", report.scalars.len());
    println!("всего чанков прочитано: {}", report.chunks_read);
    Ok(())
}
