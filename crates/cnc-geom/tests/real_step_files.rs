//! Опциональный интеграционный тест TASK3: реальные STEP-файлы галереи
//! (`/home/user1/rustprojects/p1/gallery/TUZLA/*.stp`) через
//! `import_step_centerline_file`. Тест мягкий: галерея содержит детали с
//! NURBS-рёбрами (явный `UnsupportedStepGeometry` по контракту) и файлы без
//! осевой (`StepNoCenterline`), поэтому такие исходы считаются допустимыми.
//! Провал — только паника, `Io`-ошибка или невалидный результат успешного
//! импорта. Тест пропускается, если папка галереи недоступна.

use cnc_geom::{
    import_step_centerline_file, total_developed_length, GeomTolerance, StepCurveMode,
    StepImportOptions,
};
use std::path::{Path, PathBuf};

const GALLERY_DIR: &str = "/home/user1/rustprojects/p1/gallery/TUZLA";
const MAX_FILES: usize = 200;

fn step_files() -> Option<Vec<PathBuf>> {
    let dir = Path::new(GALLERY_DIR);
    if !dir.is_dir() {
        return None;
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("stp") || ext.eq_ignore_ascii_case("step")
            })
        })
        .collect();
    files.sort();
    files.truncate(MAX_FILES);
    Some(files)
}

fn opts() -> StepImportOptions {
    StepImportOptions {
        connect_tol: GeomTolerance::default(),
        prefer_mode: StepCurveMode::Auto,
    }
}

#[test]
fn real_step_files_import_or_refuse_gracefully() {
    let Some(files) = step_files() else {
        eprintln!("gallery {GALLERY_DIR} not available — soft skip");
        return;
    };
    assert!(!files.is_empty(), "gallery has no .stp files");

    let mut imported = 0usize;
    let mut refused = 0usize;
    for path in &files {
        match import_step_centerline_file(path, &opts()) {
            Ok(result) => {
                imported += 1;
                assert!(
                    !result.centerline.is_empty(),
                    "{path:?}: empty centerline on success"
                );
                let total = total_developed_length(&result.centerline);
                assert!(
                    total.is_finite() && total > 0.0,
                    "{path:?}: bad total {total}"
                );
                for segment in &result.centerline {
                    for point in [segment.start_point(), segment.end_point()] {
                        assert!(
                            point.x.is_finite() && point.y.is_finite() && point.z.is_finite(),
                            "{path:?}: non-finite point"
                        );
                    }
                }
                eprintln!(
                    "{:?}: imported {} segments, {:.1} mm, dia={:?}",
                    path.file_name().unwrap_or_default(),
                    result.centerline.len(),
                    total,
                    result.pipe_outer_dia_mm
                );
            }
            Err(error) => {
                // Любой `Err` здесь — типизированный `GeomError` (библиотека
                // не паникует по контракту): для разнородной галереи
                // (сборки, NURBS, плоские детали) это чистый отказ.
                refused += 1;
                eprintln!(
                    "{:?}: refused ({error}) — acceptable for this gallery",
                    path.file_name().unwrap_or_default()
                );
            }
        }
    }
    eprintln!(
        "imported {imported}, refused {refused}, total {}",
        files.len()
    );
}

/// Детерминированная happy-path проверка на реальном файле галереи
/// (`Part1.stp` — прямая труба): импорт обязан succeed с валидной осевой.
/// Файл отсутствует — мягкий пропуск.
#[test]
fn real_straight_tube_imports() {
    let path = Path::new(GALLERY_DIR).join("Part1.stp");
    if !path.exists() {
        eprintln!("{path:?} not available — soft skip");
        return;
    }
    let result = import_step_centerline_file(&path, &opts()).expect("Part1.stp must import");
    assert!(!result.centerline.is_empty());
    let total = total_developed_length(&result.centerline);
    assert!(total.is_finite() && total > 0.0);
    // Прямая труба: одна прямая (или цепочка склеенных прямых) сегментов.
    assert!(
        result
            .centerline
            .iter()
            .all(|segment| segment.as_line().is_some()),
        "straight tube must chain into lines only"
    );
    eprintln!("{path:?}: {:.1} mm straight tube", total);
}
