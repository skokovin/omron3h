//! Интеграционные тесты `cnc-model` против **реальных файлов станка**
//! `/home/user1/omron/machine` (строго READ-ONLY — тесты только читают).
//!
//! Если каталог недоступен — тесты мягко пропускаются (println + return);
//! если доступен — строгие утверждения:
//! - 90 бинарных рецептов `Rolling/Recipe/*` (26591 B, хвост `False`);
//! - 214 HEX-рецептов `Rolling/Recipe/Recipe hakkı/*`;
//! - 4 валидных YBC CSV + отказ `xyz.csv`;
//! - 10 журналов аварий `Rolling/ALARMS/2026/*` (59 записей, max ANumber 61).
//!
//! Тест `hex_recipes_of_the_machine` печатает строку opcode `0004`
//! (для `## Log` в `agents/TASK2/TASK2.md`) — запускать с `-- --nocapture`.

use std::fs;
use std::path::{Path, PathBuf};

use cnc_model::binary_recipe::{encode_binary_recipe, parse_binary_recipe};
use cnc_model::error::ModelError;
use cnc_model::hex_recipe::{parse_hex_recipe, HexImportOptions};
use cnc_model::machine::StepOp;
use cnc_model::ybc_csv::{export_ybc_csv, import_ybc_csv};

const MACHINE_DIR: &str = "/home/user1/omron/machine";

/// Каталог станка; `None` — мягкий пропуск (файлы отсутствуют).
fn machine_dir() -> Option<PathBuf> {
    let dir = Path::new(MACHINE_DIR);
    dir.is_dir().then(|| dir.to_path_buf())
}

/// Рекурсивный сбор файлов; `exclude` отсекает поддерево (например HEX-папку
/// `Recipe hakkı` при сборе бинарных рецептов).
fn collect_files(dir: &Path, exclude: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if exclude(&path) {
            continue;
        }
        if path.is_dir() {
            collect_files(&path, exclude, out);
        } else {
            out.push(path);
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------------------
// 1. Бинарные рецепты (90 файлов)
// ---------------------------------------------------------------------------

#[test]
fn binary_recipes_of_the_machine() {
    let Some(machine) = machine_dir() else {
        println!("soft-skip: {MACHINE_DIR} not found");
        return;
    };

    let hex_dir = machine.join("Rolling/Recipe/Recipe hakkı");
    let exclude = |p: &Path| p.starts_with(&hex_dir);
    let mut files = Vec::new();
    collect_files(&machine.join("Rolling/Recipe"), &exclude, &mut files);
    assert_eq!(files.len(), 90, "ожидалось 90 бинарных рецептов");

    for path in &files {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("чтение {}: {e}", path.display()));
        assert_eq!(
            bytes.len(),
            26591,
            "{}: размер {} (ожидалось 26591)",
            path.display(),
            bytes.len()
        );
        // Хвост усечённого файла — `False` (Selections[31] = false).
        assert_eq!(&bytes[26591 - 5..], b"False", "{}: хвост", path.display());

        let recipe = parse_binary_recipe(&bytes)
            .unwrap_or_else(|e| panic!("разбор {}: {e}", path.display()));
        assert!(recipe.truncated_tail, "{}: truncated_tail", path.display());
        // Строки 50..200 реальных файлов пусты (обнулены SaveRecipe).
        assert!(
            recipe.extra_rows.is_empty(),
            "{}: extra_rows = {:?}",
            path.display(),
            recipe.extra_rows.len()
        );
        assert!(
            !recipe.selections[31],
            "{}: Selections[31] должен быть false (строгий разбор «False»)",
            path.display()
        );

        // encode → parse round-trip (макс. ширина полей реальных файлов = 6,
        // FieldTooWide невозможен; числа десятичные, Display round-trip точен).
        let encoded = encode_binary_recipe(&recipe)
            .unwrap_or_else(|e| panic!("кодирование {}: {e}", path.display()));
        assert_eq!(encoded.len(), 26592);
        let back = parse_binary_recipe(&encoded)
            .unwrap_or_else(|e| panic!("обратный разбор {}: {e}", path.display()));
        assert_eq!(
            back.bukum_rows,
            recipe.bukum_rows,
            "{}: bukom_rows",
            path.display()
        );
        assert_eq!(
            back.settings,
            recipe.settings,
            "{}: settings",
            path.display()
        );
        assert_eq!(
            back.selections,
            recipe.selections,
            "{}: selections",
            path.display()
        );
        assert!(back.extra_rows.is_empty());
        assert!(!back.truncated_tail, "encode всегда даёт полный файл");
    }
    println!("binary: OK ({} файлов, по 26591 B)", files.len());
}

// ---------------------------------------------------------------------------
// 2. HEX-рецепты (214 файлов)
// ---------------------------------------------------------------------------

#[test]
fn hex_recipes_of_the_machine() {
    let Some(machine) = machine_dir() else {
        println!("soft-skip: {MACHINE_DIR} not found");
        return;
    };

    let hex_dir = machine.join("Rolling/Recipe/Recipe hakkı");
    let mut files = Vec::new();
    collect_files(&hex_dir, &|_: &Path| false, &mut files);
    assert_eq!(files.len(), 214, "ожидалось 214 HEX-рецептов");

    let options = HexImportOptions::default();
    let mut rows_0004 = 0usize;
    let mut files_with_0004 = 0usize;
    let mut no_son: Vec<String> = Vec::new();
    let mut with_4010: Vec<String> = Vec::new();
    let mut printed = false;

    for path in &files {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("чтение {}: {e}", path.display()));
        assert_eq!(bytes.len() % 4, 0, "{}: размер не кратен 4", path.display());

        let recipe = parse_hex_recipe(&bytes, &options)
            .unwrap_or_else(|e| panic!("разбор {}: {e}", path.display()));

        let name = file_name(path);
        let mut file_has_0004 = false;
        for row in &recipe.raw_rows {
            if row[0] as u16 == 0x0004 {
                rows_0004 += 1;
                file_has_0004 = true;
                // Строка 0004 из «195 BENÇ AYAK» — для ## Log (TASK2).
                if !printed && name == "195 BENÇ AYAK" {
                    let hex_row: Vec<String> =
                        row.iter().map(|v| format!("{:04X}", *v as u16)).collect();
                    println!("HEX 0004 row из «{name}» ({} B):", bytes.len());
                    println!("  raw: {}", hex_row.join(" "));
                    printed = true;
                }
            }
            if row[0] as u16 == 0x4010 {
                with_4010.push(name.clone());
            }
        }
        if file_has_0004 {
            files_with_0004 += 1;
        }
        if !recipe
            .raw_rows
            .last()
            .is_some_and(|row| row[0] as u16 == 0x0010)
        {
            no_son.push(name.clone());
            assert!(
                recipe.warnings.iter().any(|w| w.contains("no SON")),
                "{}: ожидалось предупреждение «no SON»",
                path.display()
            );
        }
        // Дефолтная политика: каждая строка 0004 → Delme + warning.
        assert!(
            recipe
                .warnings
                .iter()
                .filter(|w| w.contains("0004"))
                .count()
                >= if file_has_0004 { 1 } else { 0 },
            "{}: warning для 0004",
            path.display()
        );
    }

    assert_eq!(rows_0004, 17, "всего строк 0004");
    assert_eq!(files_with_0004, 17, "файлов со строкой 0004");
    assert_eq!(no_son.len(), 2, "файлов без SON");
    assert_eq!(
        no_son,
        vec!["A133DERECE".to_string(), "BURGER KİNG ARK AYAK".to_string()],
        "имена файлов без SON (аномалии 4010)"
    );
    assert_eq!(
        with_4010, no_son,
        "файлы со строками 4010 совпадают с файлами без SON"
    );

    // Разбор «195 BENÇ AYAK»: строка 0004 → Delme(kalıp=1, ilerleme=500, döndürme=-179).
    let benç = hex_dir.join("195 BENÇ AYAK");
    let bytes = fs::read(&benç).unwrap();
    let recipe = parse_hex_recipe(&bytes, &options).unwrap();
    let delme = recipe
        .program
        .iter()
        .find(|step| matches!(step.op, StepOp::Delme { .. }))
        .expect("в «195 BENÇ AYAK» должна быть Delme-строка 0004");
    match &delme.op {
        StepOp::Delme {
            mould_no,
            feed,
            rotation,
            ..
        } => {
            println!("parsed 0004 → Delme: kalıp={mould_no}, ilerleme={feed}, döndürme={rotation}");
            assert_eq!(*mould_no, 1.0); // f1(0) + 1
            assert_eq!(*feed, 500.0); // 0x1388 = 5000, /10
            assert_eq!(*rotation, -179.0); // 0xF902 = -1790, /10
        }
        other => panic!("ожидался Delme, получен {other:?}"),
    }
    // SON в файле есть, хвост (5 полей) пропущен с предупреждением.
    assert!(recipe.program.last().is_some_and(|s| s.is_end()));
    assert!(
        recipe
            .warnings
            .iter()
            .any(|w| w.contains("incomplete trailing row")),
        "хвост «195 BENÇ AYAK» должен быть пропущен с предупреждением"
    );

    println!(
        "hex: OK ({} файлов; 0004: {} строк/{} файлов; без SON: {})",
        files.len(),
        rows_0004,
        files_with_0004,
        no_son.len()
    );
}

// ---------------------------------------------------------------------------
// 3. YBC CSV: экспорт из бинарного рецепта vs реальные файлы
// ---------------------------------------------------------------------------

#[test]
fn ybc_csv_matches_binary_export() {
    let Some(machine) = machine_dir() else {
        println!("soft-skip: {MACHINE_DIR} not found");
        return;
    };

    let ybc_dir = machine.join("ybc");
    let mut csvs: Vec<PathBuf> = fs::read_dir(&ybc_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "csv"))
        .collect();
    csvs.sort();
    assert_eq!(csvs.len(), 5, "ожидалось 5 CSV (4 валидных + xyz.csv)");

    // xyz.csv — сторонний формат: отказ (SON нет).
    let xyz = fs::read_to_string(ybc_dir.join("xyz.csv")).unwrap();
    assert!(
        matches!(
            import_ybc_csv(&xyz, ';', 3),
            Err(ModelError::NotYbcFormat { .. })
        ),
        "xyz.csv должен отклоняться как NotYbcFormat"
    );

    // 4 пары «бинарный рецепт ↔ CSV» (одинаковые имена).
    for name in ["25 rollingli", "kargo üst boru", "san2", "sandalye"] {
        let bin_path = machine.join("Rolling/Recipe").join(name);
        let bytes = fs::read(&bin_path).unwrap();
        let recipe = parse_binary_recipe(&bytes).unwrap();
        let export = export_ybc_csv(&recipe.bukum_rows, &recipe.settings, ';');

        let real = fs::read_to_string(ybc_dir.join(format!("{name}.csv"))).unwrap();
        // Реальный файл: CRLF, последняя строка — 2-колоночная SON.
        assert!(
            real.ends_with("\r\n"),
            "{name}: реальный CSV должен кончаться CRLF"
        );
        let program = import_ybc_csv(&real, ';', 3)
            .unwrap_or_else(|e| panic!("{name}: импорт реального CSV: {e}"));
        assert!(program.steps.last().is_some_and(|s| s.is_son));

        let export_lines: Vec<&str> = export.split("\r\n").filter(|l| !l.is_empty()).collect();
        let real_lines: Vec<&str> = real.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(
            export_lines.len(),
            real_lines.len(),
            "{name}: число строк (экспорт {} vs реал {})",
            export_lines.len(),
            real_lines.len()
        );

        // Индекс SON в рецепте + 1 = число строк экспорта.
        let son_index = recipe
            .bukum_rows
            .iter()
            .position(|row| ((row[0] as i64) & 0xFF) == 16);
        let son_index = son_index.unwrap_or_else(|| panic!("{name}: в рецепте нет SON"));
        assert_eq!(export_lines.len(), son_index + 1);

        for (i, (mine, theirs)) in export_lines.iter().zip(real_lines.iter()).enumerate() {
            let mc: Vec<&str> = mine.split(';').collect();
            let tc: Vec<&str> = theirs.split(';').collect();
            assert_eq!(mc.len(), tc.len(), "{name} строка {}: число колонок", i + 1);
            assert!(mc.len() == 2 || mc.len() == 5 || mc.len() == 7);

            // Колонки кроме 5-й (radius — отдельная проверка ниже) — численно равны.
            for c in 0..mc.len() {
                if c == 5 {
                    continue;
                }
                let a: f64 = mc[c]
                    .parse()
                    .unwrap_or_else(|_| panic!("{name}: {}", mc[c]));
                let b: f64 = tc[c]
                    .parse()
                    .unwrap_or_else(|_| panic!("{name}: {}", tc[c]));
                assert!(
                    (a - b).abs() < 1e-6,
                    "{name} строка {} колонка {}: {} vs {}",
                    i + 1,
                    c + 1,
                    mc[c],
                    tc[c]
                );
            }

            // Колонка 5 (radius): büküm — legacy-правило vs исправленное;
            // rolling — обе стороны dia1/2.
            let op = ((recipe.bukum_rows[i][0] as i64) & 0xFF) as u8;
            if mc.len() >= 6 {
                let export_radius: f64 = mc[5].parse().unwrap();
                let real_radius: f64 = tc[5].parse().unwrap();
                match op {
                    1 => {
                        // Реальный CSV: legacy-баг VB — всегда Settings(9,1)/2.
                        let legacy = recipe.settings[9][1] / 2.0;
                        assert!(
                            (real_radius - legacy).abs() < 1e-6,
                            "{name} строка {}: radius реала {} != legacy {}",
                            i + 1,
                            tc[5],
                            legacy
                        );
                        // Наш экспорт: исправленный выбор по kalıp.
                        let row = recipe.bukum_rows[i];
                        let mould = row[1];
                        let column = if mould.fract() == 0.0 && (1.0..=4.0).contains(&mould) {
                            mould as usize
                        } else {
                            1
                        };
                        let fixed = recipe.settings[9][column] / 2.0;
                        assert!(
                            (export_radius - fixed).abs() < 1e-6,
                            "{name} строка {}: radius экспорта {} != fixed {}",
                            i + 1,
                            mc[5],
                            fixed
                        );
                        if (fixed - legacy).abs() > 1e-9 {
                            println!(
                                "{name} строка {}: radius legacy={} (реал), fixed={} (экспорт) — исправленный баг",
                                i + 1,
                                legacy,
                                fixed
                            );
                        }
                    }
                    2 => {
                        assert!(
                            (export_radius - real_radius).abs() < 1e-6,
                            "{name} строка {}: rolling radius {} vs {}",
                            i + 1,
                            mc[5],
                            tc[5]
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    println!("ybc: OK (4 пары рецепт↔CSV совпали; xyz.csv отклонён)");
}

// ---------------------------------------------------------------------------
// 4. Журналы аварий (10 файлов)
// ---------------------------------------------------------------------------

#[test]
fn alarm_logs_of_the_machine() {
    let Some(machine) = machine_dir() else {
        println!("soft-skip: {MACHINE_DIR} not found");
        return;
    };

    let alarms_root = machine.join("Rolling/ALARMS");
    let mut files = Vec::new();
    collect_files(&alarms_root, &|_: &Path| false, &mut files);
    assert_eq!(files.len(), 10, "ожидалось 10 файлов журналов аварий");

    let mut total_records = 0usize;
    let mut max_alarm_no = 0u16;
    for path in &files {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("чтение {}: {e}", path.display()));
        assert_eq!(
            bytes.len() % 22,
            0,
            "{}: размер {} не кратен 22",
            path.display(),
            bytes.len()
        );
        let (entries, trailing) = cnc_model::alarm_log::parse_alarm_log(&bytes);
        assert_eq!(trailing, 0, "{}: хвостовые байты", path.display());
        total_records += entries.len();

        // Каждая запись воссоздаётся байт-в-байт (каноничные поля реальных файлов).
        for (i, entry) in entries.iter().enumerate() {
            let encoded = cnc_model::alarm_log::encode_alarm_record(entry)
                .unwrap_or_else(|e| panic!("кодирование {}: {e}", path.display()));
            assert_eq!(
                &bytes[i * 22..(i + 1) * 22],
                &encoded[..],
                "{}: запись {i} не воспроизводится байт-в-байт",
                path.display()
            );
            max_alarm_no = max_alarm_no.max(entry.alarm_no);
        }
    }

    assert_eq!(total_records, 59, "всего записей аварий");
    assert_eq!(max_alarm_no, 61, "максимальный номер аварии");

    // Точные байты первой записи Gun01 (RECIPE_FORMATS §4.3).
    let gun01 = fs::read(alarms_root.join("2026/12Ay/Gun01")).unwrap();
    assert_eq!(&gun01[..22], b"60-11:23:43 - 11:23:46");

    // Gun02: ANumber = "1 " (с пробелом) → 1.
    let gun02 = fs::read(alarms_root.join("2026/12Ay/Gun02")).unwrap();
    let (entries, _) = cnc_model::alarm_log::parse_alarm_log(&gun02);
    assert_eq!(entries[0].alarm_no, 1);

    // Путь журнала: месяц без ведущего нуля, день с ведущим нулём.
    assert_eq!(
        cnc_model::alarm_log::alarm_log_path(Path::new("/base"), 2026, 1, 5),
        Path::new("/base/2026/1Ay/Gun05")
    );

    println!(
        "alarms: OK ({} файлов, {} записей, max ANumber {})",
        files.len(),
        total_records,
        max_alarm_no
    );
}
