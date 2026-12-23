//! TASK16 (шаг 4): скрипт `scripts/field_bundle.sh` собирает полевой архив
//! `cnc-hmi-field.zip` (exe или fallback-инструкция + README + чек-лист +
//! пустой `field_log.txt`).
//!
//! Проверка — без записи в системные пути: всё идёт во временный каталог
//! через `--out`; exe подменяется фиктивным через `--exe`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Корень репозитория omron3h (относительно каталога крейта cnc-hmi).
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("каталог репозитория существует")
}

/// Все ли системные утилиты скрипта на месте (иначе — тест пропускается).
fn tools_available() -> bool {
    ["bash", "zip", "unzip"].iter().all(|tool| {
        Command::new(tool)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Запуск field_bundle.sh с аргументами; возвращает stdout+stderr.
fn run_bundle(args: &[&str]) -> std::process::Output {
    let script = repo_root().join("scripts/field_bundle.sh");
    Command::new("bash")
        .arg(script)
        .args(args)
        .output()
        .expect("bash + scripts/field_bundle.sh запускаются")
}

/// Список содержимого архива (`unzip -l`).
fn zip_listing(zip: &Path) -> String {
    let output = Command::new("unzip")
        .args(["-l", &zip.to_string_lossy()])
        .output()
        .expect("unzip запускается");
    assert!(output.status.success(), "unzip -l: {}", zip.display());
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn field_bundle_builds_archive_with_exe_readme_checklist_and_log() {
    if !tools_available() {
        eprintln!("bash/zip/unzip недоступны — тест бандла пропущен");
        return;
    }
    let out = std::env::temp_dir().join(format!(
        "cnc_hmi_field_bundle_test_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&out).expect("временный каталог создаётся");

    // Фиктивный exe (содержимое не важно — скрипт его копирует).
    let fake_exe = out.join("fake-cnc-hmi.exe");
    std::fs::write(&fake_exe, b"MZ\x00 fake exe for bundle test").expect("fake exe");

    let output = run_bundle(&[
        "--out",
        out.to_str().expect("путь UTF-8"),
        "--skip-build",
        "--exe",
        fake_exe.to_str().expect("путь UTF-8"),
    ]);
    assert!(
        output.status.success(),
        "field_bundle.sh упал: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let zip = out.join("cnc-hmi-field.zip");
    assert!(zip.is_file(), "архив не создан: {}", zip.display());

    // Содержимое: exe + assets + README + чек-лист + CAPTURE.bat +
    // RUN_FIELD.bat + инструкции техника (EN/TR) + пустой журнал.
    let listing = zip_listing(&zip);
    for expected in [
        "cnc-hmi-field/cnc-hmi.exe",
        "cnc-hmi-field/assets/cansa_main_1366x768.jpg",
        "cnc-hmi-field/assets/flag_tr_button19.bmp",
        "cnc-hmi-field/README.md",
        "cnc-hmi-field/FIELD_TEST_CHECKLIST.md",
        "cnc-hmi-field/CAPTURE.bat",
        "cnc-hmi-field/RUN_FIELD.bat",
        "cnc-hmi-field/INSTRUCTION_TECHNICIAN.md",
        "cnc-hmi-field/INSTRUCTION_TECHNICIAN_TR.md",
        "cnc-hmi-field/field_log.txt",
    ] {
        assert!(
            listing.contains(expected),
            "в архиве нет {expected}:\n{listing}"
        );
    }

    // README — наш FIELD_README (флаги); журнал — пустой.
    let readme = Command::new("unzip")
        .args(["-p", &zip.to_string_lossy(), "cnc-hmi-field/README.md"])
        .output()
        .expect("unzip -p");
    let readme = String::from_utf8_lossy(&readme.stdout);
    assert!(
        readme.contains("--field-write"),
        "README без флагов:\n{readme}"
    );
    let log = Command::new("unzip")
        .args(["-p", &zip.to_string_lossy(), "cnc-hmi-field/field_log.txt"])
        .output()
        .expect("unzip -p");
    assert!(log.stdout.is_empty(), "field_log.txt должен быть пустым");

    // Рабочие файлы скрипта (field_stage/) удалены — в --out только архив.
    assert!(!out.join("field_stage").exists(), "field_stage не убран");
    std::fs::remove_dir_all(&out).expect("очистка временного каталога");
}

#[test]
fn field_bundle_falls_back_to_build_instructions_without_exe() {
    if !tools_available() {
        eprintln!("bash/zip/unzip недоступны — тест бандла пропущен");
        return;
    }
    let out = std::env::temp_dir().join(format!(
        "cnc_hmi_field_bundle_fallback_test_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&out).expect("временный каталог создаётся");

    // --exe на несуществующий путь + --skip-build → fallback-режим:
    // вместо exe в архиве инструкция сборки на месте.
    let missing = out.join("no-such-cnc-hmi.exe");
    let output = run_bundle(&[
        "--out",
        out.to_str().expect("путь UTF-8"),
        "--skip-build",
        "--exe",
        missing.to_str().expect("путь UTF-8"),
    ]);
    assert!(
        output.status.success(),
        "field_bundle.sh (fallback) упал: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let zip = out.join("cnc-hmi-field.zip");
    assert!(zip.is_file(), "архив не создан: {}", zip.display());
    let listing = zip_listing(&zip);
    assert!(
        listing.contains("cnc-hmi-field/BUILD_ON_SITE.md"),
        "fallback-архив без инструкции:\n{listing}"
    );
    assert!(
        !listing.contains("cnc-hmi-field/cnc-hmi.exe"),
        "fallback-архив не должен содержать exe:\n{listing}"
    );
    assert!(listing.contains("cnc-hmi-field/README.md"));
    assert!(listing.contains("cnc-hmi-field/FIELD_TEST_CHECKLIST.md"));

    std::fs::remove_dir_all(&out).expect("очистка временного каталога");
}
