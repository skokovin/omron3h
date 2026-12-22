//! 3D-труба на **реальном рецепте станка** (TASK14).
//!
//! Полный сквозной прогон: fixture-рецепт → `recipe_to_lraclr` → `pipe_path`
//! → `tube_mesh` → watertight/объём/нормали. Fixture — копия реального рецепта
//! `/home/user1/omron/machine/Rolling/Recipe/Adana yedek/Recipe/daf x-g alt
//! boru 24` (12 Büküm-строк; `Settings(9,0)=60` — диаметр трубы → радиус 30).

use std::path::Path;

use cnc_model::binary_recipe::parse_binary_recipe;
use cnc_model::lraclr::recipe_to_lraclr;
use cnc_model::machine::SettingsView;
use cnc_model::pipe3d::{path_length, pipe_path, tube_mesh, PipeSeg};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/daf_x-g_alt_boru_24"
);

fn load_fixture() -> cnc_model::binary_recipe::BinaryRecipe {
    let bytes = std::fs::read(Path::new(FIXTURE)).expect("fixture рецепта должен читаться");
    parse_binary_recipe(&bytes).expect("fixture должен разбираться")
}

/// Радиус трубы из рецепта: `Settings(9,0) / 2` (диаметр трубы 60 → 30 мм).
fn fixture_pipe_radius(recipe: &cnc_model::binary_recipe::BinaryRecipe) -> f64 {
    let settings = SettingsView::new(&recipe.settings);
    (settings.pipe_dia() / 2.0).max(1.0)
}

#[test]
fn fixture_recipe_projects_to_sane_path() {
    let recipe = load_fixture();
    let radius = fixture_pipe_radius(&recipe);
    assert_eq!(radius, 30.0, "Settings(9,0)=60 → радиус 30");

    let commands = recipe_to_lraclr(&recipe, radius);
    assert_eq!(commands.len(), 12, "12 Büküm-строк → 12 команд");

    let path = pipe_path(&commands);
    // Все 12 команд имеют L>0 и A≠0 → по сегменту «прямая + дуга» на команду.
    assert_eq!(path.len(), 24, "12 команд × (прямая + дуга)");
    assert!(path_length(&path) > 0.0);

    // Непрерывность пути: конец сегмента k = начало k+1.
    for (i, pair) in path.windows(2).enumerate() {
        let a = pair[0].end_point();
        let b = pair[1].start_point();
        for k in 0..3 {
            assert!(
                (a[k] - b[k]).abs() < 1e-9,
                "разрыв сегментов {i}: {:?} vs {:?}",
                a,
                b
            );
        }
    }

    // Все координаты конечны и правдоподобны (реальный станок, мм).
    for seg in &path {
        for p in [seg.start_point(), seg.end_point()] {
            for c in p {
                assert!(c.is_finite(), "не конечная координата {:?}", p);
                assert!(c.abs() < 1e6, "координата вне разумного диапазона {:?}", p);
            }
        }
    }

    // Радиус дуги не меньше радиуса трубы (иначе сетка бы складывалась).
    for seg in &path {
        if let PipeSeg::Arc { radius, .. } = seg {
            assert!(
                *radius > 30.0,
                "радиус гиба {radius} не больше радиуса трубы"
            );
        }
    }
}

#[test]
fn fixture_pipe_mesh_is_watertight_with_outward_normals() {
    let recipe = load_fixture();
    let radius = fixture_pipe_radius(&recipe);
    let commands = recipe_to_lraclr(&recipe, radius);
    let path = pipe_path(&commands);
    let mesh = tube_mesh(&path, radius, 32);

    assert!(mesh.triangle_count() > 0);
    assert!(mesh.is_watertight(), "сетка трубы должна быть замкнутой");
    // Объём положителен (внешние нормали) и меньше идеального π·r²·L
    // (дискретизация полигоном + хорды всегда даёт меньше).
    let vol = mesh.volume();
    assert!(vol > 0.0, "объём должен быть положительным: {vol}");
    let ideal = std::f64::consts::PI * radius * radius * path_length(&path);
    assert!(vol < ideal, "объём больше идеального: {vol} vs {ideal}");
    assert!(vol > 0.5 * ideal, "объём слишком мал: {vol} vs {ideal}");

    // Ограничивающий прямоугольник конечен и nonzero.
    let (min, max) = mesh.bounding_box().expect("сетка не пуста");
    for k in 0..3 {
        assert!(min[k].is_finite() && max[k].is_finite());
        assert!(max[k] > min[k], "вырожденный bbox по оси {k}");
    }
}

#[test]
fn fixture_pipe_mesh_finer_radial_segments_converges() {
    // При росте числа сегментов сечения объём монотонно приближается к π·r²·L
    // снизу (полигон вписан в круг) — проверка сходимости дискретизации.
    let recipe = load_fixture();
    let radius = fixture_pipe_radius(&recipe);
    let commands = recipe_to_lraclr(&recipe, radius);
    let path = pipe_path(&commands);
    let ideal = std::f64::consts::PI * radius * radius * path_length(&path);

    let mut prev = tube_mesh(&path, radius, 16).volume();
    for &n in &[24usize, 32, 48] {
        let vol = tube_mesh(&path, radius, n).volume();
        assert!(vol > 0.0);
        assert!(vol >= prev, "объём не монотонен: {prev} → {vol}");
        assert!(vol < ideal);
        prev = vol;
    }
    // n=48 уже ближе 1% к идеалу (оценка запаса: вписанный n-угольник даёт
    // (n/2π)·sin(2π/n) → 1 при n→∞; для n=48 ≈ 0.5% меньше).
    let relative = (ideal - prev) / ideal;
    assert!(relative < 0.01, "нестыковка сходимости: {relative}");
}
