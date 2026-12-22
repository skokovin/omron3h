//! Интеграционный тест TASK3: реальные бинарные рецепты станка
//! (`/home/user1/omron/machine/Rolling/Recipe/*`) → `BukumStep[]` →
//! `PipePreview` (Sol/Sağ). Тест мягко пропускается, если папка станка
//! недоступна (например, CI без смонтированного диска станка).

use cnc_geom::{bukum_steps_to_preview, BendDirection};
use cnc_model::binary_recipe::read_binary_recipe;
use cnc_model::{BukumStep, SettingsView, BUKUM_COLS};
use std::path::Path;

const RECIPE_DIR: &str = "/home/user1/omron/machine/Rolling/Recipe";
const RECIPES: [&str; 2] = ["25 rollingli", "sandalye"];

/// Загрузка рецепта: строки до `Son` (op 16) включительно, ведущие пустые
/// строки пропускаются. `None` — файл недоступен (мягкий пропуск).
fn load_recipe_steps(name: &str) -> Option<(Vec<BukumStep>, [[f64; BUKUM_COLS]; 20])> {
    let path = Path::new(RECIPE_DIR).join(name);
    if !path.exists() {
        return None;
    }
    let recipe = read_binary_recipe(&path).ok()?;
    let mut steps = Vec::new();
    for row in recipe.bukum_rows {
        let step = BukumStep::from_raw_row(&row);
        let code = step.op_code();
        if code == 0 && steps.is_empty() {
            // Ведущие пустые строки — не часть программы.
            continue;
        }
        let is_end = step.is_end();
        steps.push(step);
        if is_end {
            break;
        }
    }
    Some((steps, recipe.settings))
}

fn assert_preview_sane(preview: &cnc_geom::PipePreview) {
    assert!(!preview.segments.is_empty(), "preview has no segments");
    for segment in &preview.segments {
        assert!(
            !segment.geometry.is_empty(),
            "segment {} has empty geometry",
            segment.step_index
        );
        for point in &segment.geometry {
            assert!(
                point.x.is_finite() && point.y.is_finite() && point.z.is_finite(),
                "non-finite coordinate in segment {}",
                segment.step_index
            );
        }
    }
    assert!(preview.bounds_min.x <= preview.bounds_max.x);
    assert!(preview.bounds_min.y <= preview.bounds_max.y);
    assert!(preview.bounds_min.z <= preview.bounds_max.z);
    assert!(preview.total_length_mm.is_finite());
}

#[test]
fn real_recipes_build_sol_and_sag_previews() {
    let mut loaded = 0usize;
    for name in RECIPES {
        let Some((steps, settings_data)) = load_recipe_steps(name) else {
            eprintln!("recipe {name:?} not available, skipping");
            continue;
        };
        loaded += 1;
        assert!(!steps.is_empty(), "recipe {name:?} produced no steps");
        let settings = SettingsView::new(&settings_data);

        let right = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        let left = bukum_steps_to_preview(&steps, &settings, BendDirection::Left);

        assert_preview_sane(&right);
        assert_preview_sane(&left);

        // Sol и Sağ: одинаковая длина, зеркальная геометрия (меняется только Z).
        assert_eq!(right.segments.len(), left.segments.len());
        assert!(
            (right.total_length_mm - left.total_length_mm).abs() < 1e-9,
            "recipe {name:?}: Sol/Sağ length mismatch: {} vs {}",
            right.total_length_mm,
            left.total_length_mm
        );
        for (right_segment, left_segment) in right.segments.iter().zip(&left.segments) {
            assert_eq!(right_segment.step_index, left_segment.step_index);
            assert_eq!(right_segment.kind, left_segment.kind);
            assert_eq!(right_segment.geometry.len(), left_segment.geometry.len());
            for (pr, pl) in right_segment.geometry.iter().zip(&left_segment.geometry) {
                assert!((pl.x - pr.x).abs() < 1e-9, "recipe {name:?}: X changed");
                assert!((pl.y - pr.y).abs() < 1e-9, "recipe {name:?}: Y changed");
                assert!(
                    (pl.z + pr.z).abs() < 1e-9,
                    "recipe {name:?}: only Z must change"
                );
            }
        }

        // Габариты зеркальны по Z.
        assert!((left.bounds_min.z + right.bounds_max.z).abs() < 1e-9);
        assert!((left.bounds_max.z + right.bounds_min.z).abs() < 1e-9);

        eprintln!(
            "recipe {name:?}: {} steps, total {:.1} mm, {} warnings",
            steps.len(),
            right.total_length_mm,
            right.warnings.len()
        );
    }
    if loaded == 0 {
        eprintln!("no machine recipes available — test is a soft skip");
    }
}

#[test]
fn real_recipes_preview_length_positive() {
    for name in RECIPES {
        let Some((steps, settings_data)) = load_recipe_steps(name) else {
            continue;
        };
        let settings = SettingsView::new(&settings_data);
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert!(
            preview.total_length_mm > 0.0,
            "recipe {name:?}: non-positive preview length"
        );
    }
}
