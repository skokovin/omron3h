//! 3D-окно «Önizleme 3D» (TASK14): программа гибки → меш трубы → bevy-сцена.
//!
//! Цепочка данных (тот же контракт, что и деформация ftd):
//! [`OtomatikModel::program_rows`] (строки `BukumData`) →
//! [`lraclr_from_program_rows`] (эквивалент `cnc_model::lraclr::step_to_lraclr`
//! для строк Büküm — см. юнит-тест эквивалентности) →
//! `cnc_model::pipe3d::pipe_path` → `cnc_model::pipe3d::tube_mesh` →
//! [`to_bevy_mesh`] → компонент `Mesh3d`.
//!
//! Перестроение ограничено кэшем [`PipeCache`]: меш пересобирается только при
//! изменении программы/активной строки/таблицы калипов (ключ [`PreviewKey`]),
//! поэтому UI не пересобирает геометрию каждый кадр. Камера фиксированная:
//! авто-кадрирование по описывающей сфере меша ([`frame_camera`]).
//!
//! Решения (Log протокола TASK14):
//! - труба = строки программы до `active_row` включительно (`AktifAdim`):
//!   при смене шага труба «движется» (растёт по мере гибки);
//! - радиус трубы = `Settings(9,0)/2`; при недопустимом значении —
//!   [`FALLBACK_PIPE_RADIUS`];
//! - координаты сцены = координаты `pipe3d` как есть (+X — ось трубы,
//!   +Y — плоскость первого гиба, +Z — «верх» оси): в bevy это экранная
//!   плоскость XY, изгиб виден спереди, как на эталоне v2;
//! - одна полноэкранная `Camera3d` (egui рисуется поверх неё: пасс bevy_egui
//!   идёт после `Core3dSystems::PostProcess`); панель «Önizleme 3D» в egui
//!   делается прозрачной, чтобы 3D-сцена просвечивала.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::otomatik_screen::{ScreenSource, model_from_snapshot};
use cnc_model::lraclr::{Lraclr, mold_radius};
use cnc_model::machine::{SETTINGS_COLS, SETTINGS_ROWS, SettingsView};
use cnc_model::otomatik::{OtomatikModel, ProgOp, ProgRow};
use cnc_model::pipe3d::{TubeMesh, pipe_path, tube_mesh};

/// Радиальная разбивка окружности трубы (качество свипа vs число треугольников).
pub const RADIAL_SEGMENTS: usize = 24;

/// Резервный радиус трубы, мм — когда `Settings(9,0)` нет/недопустим
/// (демо-модель без таблицы; диаметр 60, как в fixture «daf x-g alt boru 24»).
pub const FALLBACK_PIPE_RADIUS: f64 = 30.0;

/// FOV камеры, рад (совпадает с дефолтом `PerspectiveProjection` bevy).
const CAMERA_FOV: f32 = std::f32::consts::FRAC_PI_4;

/// Направление камеры (ненормированное): чуть сверху и спереди, как эталон.
const CAMERA_DIR: [f32; 3] = [0.25, 0.45, 1.0];

/// Запас кадрирования описывающей сферы (доли от точного вписывания).
const FRAME_MARGIN: f32 = 1.25;

/// Дистанция камеры по умолчанию (вырожденный bbox: пустая/точечная труба).
const FRAME_DEFAULT_DIST: f32 = 100.0;

/// Оффсет/простой FNV-1a для хэша ключа кэша.
const HASH_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// Простой FNV-1a (64-bit).
const HASH_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Op-code [`ProgOp`] (обратный [`ProgOp::from_op_code`]) — для хэша.
const fn op_code(op: ProgOp) -> u8 {
    match op {
        ProgOp::Bukum => 1,
        ProgOp::Rolling => 2,
        ProgOp::Delme => 4,
        ProgOp::Ozel => 8,
        ProgOp::Son => 16,
        ProgOp::NoOp => 32,
        ProgOp::Error => 0,
    }
}

fn mix_hash(h: u64, x: u64) -> u64 {
    (h ^ x).wrapping_mul(HASH_PRIME)
}

// ---------------------------------------------------------------------------
// Контракт данных: строки программы → Lraclr
// ---------------------------------------------------------------------------

/// Строки программы → команды [`Lraclr`] (только [`ProgOp::Bukum`]).
///
/// Поля копируются один-к-одому из [`ProgRow`] (`l`/`r`/`a`/kalıp), как в
/// [`cnc_model::lraclr::step_to_lraclr`]; `clr` — [`mold_radius`] по таблице
/// калипов, при `None` — 0.0 (в [`pipe_path`][cnc_model::pipe3d::pipe_path]
/// это означает [`DEFAULT_BEND_RADIUS`][cnc_model::pipe3d::DEFAULT_BEND_RADIUS]).
#[must_use]
pub fn lraclr_from_program_rows(
    rows: &[ProgRow],
    settings: Option<&[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>,
    pipe_radius: f64,
) -> Vec<Lraclr> {
    let mut commands = Vec::new();
    for row in rows {
        if row.op != ProgOp::Bukum {
            continue;
        }
        let clr = match settings {
            Some(table) => mold_radius(&SettingsView::new(table), row.mould_no),
            None => 0.0,
        };
        commands.push(Lraclr {
            id1: commands.len() as i32,
            id2: (commands.len() + 1) as i32,
            l: row.l,
            r: row.r,
            a: row.a,
            clr,
            pipe_radius,
        });
    }
    commands
}

/// Радиус трубы из таблицы калипов: `Settings(9,0)/2`; при `≤ 0`/не конечно
/// или отсутствующей таблице — [`FALLBACK_PIPE_RADIUS`].
#[must_use]
pub fn pipe_radius_from_settings(settings: Option<&[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>) -> f64 {
    match settings {
        Some(table) => {
            let dia = SettingsView::new(table).pipe_dia();
            if dia.is_finite() && dia > 0.0 {
                dia / 2.0
            } else {
                FALLBACK_PIPE_RADIUS
            }
        }
        None => FALLBACK_PIPE_RADIUS,
    }
}

/// Раскладка табличных 20×20 LREAL (row-major, как в `PlcSnapshot.settings`)
/// в [`SettingsView`]; короткий массив → `None` (блок ещё не прочитан).
#[must_use]
pub fn settings_table(raw: &[f64]) -> Option<[[f64; SETTINGS_COLS]; SETTINGS_ROWS]> {
    if raw.len() < SETTINGS_ROWS * SETTINGS_COLS {
        return None;
    }
    let mut table = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
    for (r, row) in table.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = raw[r * SETTINGS_COLS + c];
        }
    }
    Some(table)
}

// ---------------------------------------------------------------------------
// Ключ кэша и сам кэш
// ---------------------------------------------------------------------------

/// Источник превью (TASK17, шаг 2): в ключе кэша, чтобы live-модель и
/// превью рецепта с одинаковым содержимым программы не давали коллизию кэша
/// (перестроение при переключении экранов).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PreviewSource {
    /// Live-экран Otomatik: модель из снимка поллера (дефолт).
    #[default]
    Live,
    /// Экран Reçete: модель выбранного рецепта с диска.
    Recipe,
}

/// Ключ перестроения (TASK14, шаг 1): `(len, active_row, hash строк)` +
/// хэш таблицы калипов (радиусы гиба зависят от kalıp-таблицы) + источник.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PreviewKey {
    /// Число строк программы.
    pub rows_len: usize,
    /// Активная строка (`AktifAdim`).
    pub active_row: usize,
    /// Хэш содержимого строк (idx/op/kalıp/L/R/A).
    pub program_hash: u64,
    /// Хэш таблицы калипов; 0 — таблицы нет.
    pub settings_hash: u64,
    /// Источник превью (Live/Recipe — TASK17).
    pub source: PreviewSource,
}

/// Ключ по модели + таблице калипов (источник — [`PreviewSource::Live`]).
#[must_use]
pub fn preview_key(
    model: &OtomatikModel,
    settings: Option<&[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>,
) -> PreviewKey {
    preview_key_with_source(model, settings, PreviewSource::Live)
}

/// Ключ по модели + таблице калипов + источнику (детерминированный FNV-1a).
#[must_use]
pub fn preview_key_with_source(
    model: &OtomatikModel,
    settings: Option<&[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>,
    source: PreviewSource,
) -> PreviewKey {
    let mut program_hash = HASH_OFFSET;
    for row in &model.program_rows {
        program_hash = mix_hash(program_hash, row.idx as u64);
        program_hash = mix_hash(program_hash, op_code(row.op) as u64);
        program_hash = mix_hash(program_hash, row.mould_no.to_bits());
        program_hash = mix_hash(program_hash, row.l.to_bits());
        program_hash = mix_hash(program_hash, row.r.to_bits());
        program_hash = mix_hash(program_hash, row.a.to_bits());
    }
    let settings_hash = settings.map_or(0, |table| {
        let mut hash = HASH_OFFSET;
        for row in table {
            for cell in row {
                hash = mix_hash(hash, cell.to_bits());
            }
        }
        hash
    });
    PreviewKey {
        rows_len: model.program_rows.len(),
        active_row: model.active_row,
        program_hash,
        settings_hash,
        source,
    }
}

/// Кэш меша (TASK14, шаг 1): перестроение только при смене [`PreviewKey`].
#[derive(Debug, Default)]
pub struct PipeCache {
    key: Option<PreviewKey>,
    mesh: Option<TubeMesh>,
    rebuilds: u64,
}

impl PipeCache {
    /// Пустой кэш.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key: None,
            mesh: None,
            rebuilds: 0,
        }
    }

    /// Меш для `key`: пересборка (`build`) только если ключ изменился.
    /// Возвращает `None` лишь пока кэш пуст и `build` ничего не дал
    /// (недостижимо: `build` всегда возвращает [`TubeMesh`]).
    pub fn get_or_build(
        &mut self,
        key: PreviewKey,
        build: impl FnOnce() -> TubeMesh,
    ) -> Option<&TubeMesh> {
        if self.key == Some(key) {
            return self.mesh.as_ref();
        }
        self.mesh = Some(build());
        self.key = Some(key);
        self.rebuilds += 1;
        self.mesh.as_ref()
    }

    /// Последний меш кэша (после [`PipeCache::get_or_build`]).
    #[must_use]
    pub const fn mesh(&self) -> Option<&TubeMesh> {
        self.mesh.as_ref()
    }

    /// Число перестроек (тесты: тот же вход — без пересборки).
    #[must_use]
    pub const fn rebuilds(&self) -> u64 {
        self.rebuilds
    }
}

// ---------------------------------------------------------------------------
// Кадрирование камеры и bevy-меш (чистая математика — юнит-тесты)
// ---------------------------------------------------------------------------

/// Фиксированная камера: описывающая сфера bbox меша вписывается в FOV
/// (с запасом [`FRAME_MARGIN`]); направление [`CAMERA_DIR`] (чуть сверху-
/// спереди). `aspect` — отношение ширины к высоте viewport камеры (bevy
/// берёт его из `Camera::viewport`): при узкой панели горизонтальный FOV
/// меньше вертикального, и сфера вписывается по меньшему из них.
/// Возвращает `(eye, target)` в координатах сцены.
#[must_use]
pub fn frame_camera(min: [f64; 3], max: [f64; 3], aspect: f32) -> (Vec3, Vec3) {
    let center = Vec3::new(
        ((min[0] + max[0]) / 2.0) as f32,
        ((min[1] + max[1]) / 2.0) as f32,
        ((min[2] + max[2]) / 2.0) as f32,
    );
    let half = Vec3::new(
        ((max[0] - min[0]) / 2.0) as f32,
        ((max[1] - min[1]) / 2.0) as f32,
        ((max[2] - min[2]) / 2.0) as f32,
    );
    let radius = half.length();
    let dir = Vec3::from_array(CAMERA_DIR).normalize();
    // Половинный FOV по меньшей из сторон (вертикаль фиксирована, горизонт —
    // от aspect): сфера вписывается в худший случай.
    let half_v = CAMERA_FOV / 2.0;
    let half_h = (half_v.tan() * aspect.max(f32::EPSILON)).atan();
    let half_min = half_v.min(half_h);
    let dist = if radius > f32::EPSILON {
        radius / half_min.sin() * FRAME_MARGIN
    } else {
        FRAME_DEFAULT_DIST
    };
    (center + dir * dist, center)
}

/// [`TubeMesh`] (f64, мм) → bevy `Mesh` (f32, TriangleList): позиции +
/// вершинные нормали + индексы u32. usage — только рендер (CPU-копия нужна
/// до отправки на GPU, дальше ассет живёт в `Assets<Mesh>`).
#[must_use]
pub fn to_bevy_mesh(tube: &TubeMesh) -> Mesh {
    let positions: Vec<[f32; 3]> = tube
        .positions
        .iter()
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
        .collect();
    let normals: Vec<[f32; 3]> = tube
        .normals
        .iter()
        .map(|n| [n[0] as f32, n[1] as f32, n[2] as f32])
        .collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(tube.indices.clone()));
    mesh
}

// ---------------------------------------------------------------------------
// Bevy: ресурс сцены и система обновления
// ---------------------------------------------------------------------------

/// Область экрана, в которую рендерится 3D-превью (review P1): камера
/// ограничивается прямо́ником активной панели (`Camera::viewport`), чтобы
/// края трубы не выходили за пределы панели. Устанавливается из main.rs
/// по активному экрану каждый кадр.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewRegion {
    /// FormMain: превью не показывается (система безработична; фон FormMain
    /// непрозрачный и перекрывает сцену).
    #[default]
    Hidden,
    /// Экран Otomatik: [`crate::otomatik_screen::PREVIEW_PANEL`].
    Otomatik,
    /// Экран Reçete: [`crate::recete_screen::RECIPE_PREVIEW_PANEL`].
    Recete,
}

impl PreviewRegion {
    /// Прямоугольник панели превью в логических точках (1024×729).
    #[must_use]
    pub const fn panel(self) -> Option<crate::layout::LayoutRect> {
        match self {
            Self::Hidden => None,
            Self::Otomatik => Some(crate::otomatik_screen::PREVIEW_PANEL),
            Self::Recete => Some(crate::recete_screen::RECIPE_PREVIEW_PANEL),
        }
    }
}

/// Состояние 3D-сцены превью: сущность меша, материал и кэш перестроек.
#[derive(Resource, Default)]
pub struct PipeScene {
    /// Сущность трубы (`Mesh3d` + `MeshMaterial3d` + `Transform`).
    pub entity: Option<Entity>,
    /// Материал трубы (создаётся один раз; серый металл — как эталон).
    pub material: Option<Handle<StandardMaterial>>,
    /// Кэш меша (ключ + счётчик перестроек).
    pub cache: PipeCache,
    /// Кэш-ключ, под который камера последний раз кадрировалась.
    pub framed_key: Option<PreviewKey>,
    /// Регион, под который камера последний раз кадрировалась (смена региона
    /// меняет aspect viewport → перекадрирование).
    pub framed_region: Option<PreviewRegion>,
}

/// Данные превью рецепта (TASK17, шаг 2): пока ресурс присутствует,
/// [`pipe_preview_system`] показывает трубу ВЫБРАННОГО рецепта (экран Reçete)
/// вместо live-модели. Устанавливается экраном Reçete при выборе рецепта,
/// снимается при выходе с экрана (live-превью экрана Otomatik).
#[derive(Resource, Clone)]
pub struct RecipePreviewData {
    /// Имя рецепта (для отладки/журнала).
    pub name: String,
    /// Модель программы рецепта (`OtomatikModel::from_plc`, активная строка —
    /// SON: превью показывает всю программу до конца).
    pub model: OtomatikModel,
    /// Таблица калипов рецепта (`Settings`): радиус трубы + kalıp-радиусы.
    pub settings: Option<[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>,
}

/// Данные кадра превью: модель + таблица калипов (Live — из снимка поллера).
fn preview_frame_data(
    source: &ScreenSource,
) -> (OtomatikModel, Option<[[f64; SETTINGS_COLS]; SETTINGS_ROWS]>) {
    match source {
        ScreenSource::Static(model) => ((**model).clone(), None),
        ScreenSource::Live { poller } => {
            let snap = poller.snapshot();
            let model = model_from_snapshot(&snap);
            let settings = snap.settings.as_deref().and_then(settings_table);
            (model, settings)
        }
    }
}

/// Система обновления превью (Update): пересборка меша по кэшу + фиксированная
/// камера. Headless-совместима: без рендерера нужны только ресурсы `Assets`.
///
/// Источник модели (TASK17): при присутствии ресурса [`RecipePreviewData`]
/// — превью ВЫБРАННОГО рецепта (экран Reçete, вместо live-станка); иначе —
/// live-модель из [`ScreenSource`] (экран Otomatik).
// Параметров много по природе системы Bevy: каждый ресурс/компонент
// объявляется отдельно и не объединяется (review P1-5 добавил viewport).
#[allow(clippy::too_many_arguments)]
pub fn pipe_preview_system(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    source: Res<ScreenSource>,
    recipe_preview: Option<Res<RecipePreviewData>>,
    preview_region: Option<Res<PreviewRegion>>,
    windows: Option<Single<&Window>>,
    mut scene: ResMut<PipeScene>,
    // Bevy 0.20: `viewport` — на компоненте `Camera` (его требует `Camera3d`).
    mut cameras: Query<(&mut Camera, &mut Transform), With<Camera3d>>,
) {
    // Регион экрана с превью (review P1/P2): на FormMain система
    // безработична — фон формы непрозрачный и перекрывает сцену.
    let region = preview_region.map_or(PreviewRegion::Otomatik, |r| *r);
    if region == PreviewRegion::Hidden {
        return;
    }

    let (model, settings, source_kind) = match recipe_preview.as_deref() {
        Some(data) => (data.model.clone(), data.settings, PreviewSource::Recipe),
        None => {
            let (model, settings) = preview_frame_data(&source);
            (model, settings, PreviewSource::Live)
        }
    };
    let key = preview_key_with_source(&model, settings.as_ref(), source_kind);
    let pipe_radius = pipe_radius_from_settings(settings.as_ref());
    // Труба = строки программы до активной строки включительно (AktifAdim).
    let prefix_end = (model.active_row + 1).min(model.program_rows.len());

    let rebuilds_before = scene.cache.rebuilds();
    scene.cache.get_or_build(key, || {
        let commands = lraclr_from_program_rows(
            &model.program_rows[..prefix_end],
            settings.as_ref(),
            pipe_radius,
        );
        let path = pipe_path(&commands);
        tube_mesh(&path, pipe_radius, RADIAL_SEGMENTS)
    });
    let rebuilt = scene.cache.rebuilds() != rebuilds_before;

    if rebuilt {
        // Материал один; пересобираем только геометрию.
        let material = scene
            .material
            .get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb(0.82, 0.82, 0.84),
                    metallic: 0.35,
                    perceptual_roughness: 0.45,
                    ..default()
                })
            })
            .clone();
        // Пустая геометрия (вырожденная программа) в рендер не отправляем.
        match scene
            .cache
            .mesh()
            .filter(|t| !t.is_empty())
            .map(to_bevy_mesh)
        {
            Some(bevy_mesh) => {
                let handle = meshes.add(bevy_mesh);
                match scene.entity {
                    Some(entity) => {
                        commands.entity(entity).insert(Mesh3d(handle));
                    }
                    None => {
                        let entity = commands
                            .spawn((
                                Mesh3d(handle),
                                MeshMaterial3d(material),
                                Transform::default(),
                            ))
                            .id();
                        scene.entity = Some(entity);
                    }
                }
            }
            // Пустая программа/некорректный радиус: убираем меш, сущность
            // и материал переживут (следующая пересборка вернёт меш).
            None => {
                if let Some(entity) = scene.entity {
                    commands.entity(entity).remove::<Mesh3d>();
                }
            }
        }
    }

    // Viewport камеры: строго прямоугольник активной панели (review P1) —
    // края трубы не выходят за панель. Масштаб = pixels_per_point egui
    // (физическая ширина / 1024); bevy пересчитывает aspect проекции из
    // physical_size сам.
    let aspect = if let (Some(window), Some(panel)) = (windows.as_ref(), region.panel()) {
        let scale = (window.physical_width() as f32 / 1024.0).max(0.01);
        let viewport = bevy::camera::Viewport {
            physical_position: UVec2::new(
                (panel.x * scale).round().max(0.0) as u32,
                (panel.y * scale).round().max(0.0) as u32,
            ),
            physical_size: UVec2::new(
                (panel.width * scale).round().max(1.0) as u32,
                (panel.height * scale).round().max(1.0) as u32,
            ),
            depth: 0.0..1.0,
        };
        if let Ok((mut camera, _)) = cameras.single_mut() {
            camera.viewport = Some(viewport);
        }
        panel.width / panel.height
    } else {
        1.0
    };

    // Камера: кадрирование при пересборке, смене региона или первом кадре
    // с камерой.
    if (rebuilt || scene.framed_key.is_none() || scene.framed_region != Some(region))
        && let (Ok((_camera, mut transform)), Some(tube)) =
            (cameras.single_mut(), scene.cache.mesh())
    {
        let (eye, target) = match tube.bounding_box() {
            Some((min, max)) => frame_camera(min, max, aspect),
            None => (Vec3::new(0.0, 0.0, FRAME_DEFAULT_DIST), Vec3::ZERO),
        };
        transform.translation = eye;
        transform.look_at(target, Vec3::Y);
        scene.framed_key = Some(key);
        scene.framed_region = Some(region);
    }
}

// ---------------------------------------------------------------------------
// Тесты (чистые функции + headless-сцена)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use cnc_model::lraclr::step_to_lraclr;
    use cnc_model::machine::BukumStep;

    /// Таблица калипов как в fixture «daf x-g alt boru 24»:
    /// диаметр трубы 60, kalıp 1..3 = 260/270/470.
    fn kalip_table() -> [[f64; SETTINGS_COLS]; SETTINGS_ROWS] {
        let mut table = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        table[9][0] = 60.0;
        table[9][1] = 260.0;
        table[9][2] = 270.0;
        table[9][3] = 470.0;
        table
    }

    fn row(idx: usize, op: ProgOp, mould_no: f64, l: f64, r: f64, a: f64) -> ProgRow {
        ProgRow {
            idx,
            op,
            durma: false,
            mould_no,
            l,
            r,
            a,
        }
    }

    #[test]
    fn lraclr_builder_matches_step_to_lraclr() {
        // Контракт: билдер из ProgRow даёт те же Lraclr, что step_to_lraclr
        // из BukumStep (тот же парсер строк BukumData).
        let table = kalip_table();
        let settings = SettingsView::new(&table);
        let rows = [
            row(0, ProgOp::Bukum, 2.0, 420.0, 0.0, 35.0),
            row(1, ProgOp::Rolling, 1.0, 260.0, 0.0, 0.0), // пропускается
            row(2, ProgOp::Bukum, 3.0, 180.0, 90.0, 45.0),
            row(3, ProgOp::Bukum, 1.0, 350.0, 45.0, 30.0),
        ];
        let built = lraclr_from_program_rows(&rows, Some(&table), 30.0);
        assert_eq!(built.len(), 3, "Rolling-строка не команда гибки");

        let mut expected_idx = 0usize;
        for r in &rows {
            let raw = [
                op_code(r.op) as f64,
                r.mould_no,
                r.l,
                r.r,
                r.a,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ];
            let step = BukumStep::from_raw_row(&raw);
            let expected = match step_to_lraclr(&step, &settings, expected_idx, 30.0) {
                Some(cmd) => cmd,
                None => continue,
            };
            expected_idx += 1;
            let got = built[expected_idx - 1];
            assert_eq!(got.l, expected.l);
            assert_eq!(got.r, expected.r);
            assert_eq!(got.a, expected.a);
            assert_eq!(got.clr, expected.clr);
            assert_eq!(got.pipe_radius, expected.pipe_radius);
        }
    }

    #[test]
    fn lraclr_builder_without_settings_uses_zero_clr() {
        let rows = [row(0, ProgOp::Bukum, 1.0, 100.0, 0.0, 90.0)];
        let built = lraclr_from_program_rows(&rows, None, 30.0);
        assert_eq!(built.len(), 1);
        assert_eq!(
            built[0].clr, 0.0,
            "без таблицы clr = 0 → DEFAULT_BEND_RADIUS"
        );
    }

    #[test]
    fn pipe_radius_from_settings_cases() {
        let table = kalip_table();
        assert_eq!(pipe_radius_from_settings(Some(&table)), 30.0);
        let mut zero = kalip_table();
        zero[9][0] = 0.0;
        assert_eq!(pipe_radius_from_settings(Some(&zero)), FALLBACK_PIPE_RADIUS);
        let mut nan = kalip_table();
        nan[9][0] = f64::NAN;
        assert_eq!(pipe_radius_from_settings(Some(&nan)), FALLBACK_PIPE_RADIUS);
        assert_eq!(pipe_radius_from_settings(None), FALLBACK_PIPE_RADIUS);
    }

    #[test]
    fn settings_table_reshapes_and_rejects_short() {
        let table = kalip_table();
        let raw: Vec<f64> = table.iter().flatten().copied().collect();
        assert_eq!(settings_table(&raw), Some(table));
        assert_eq!(settings_table(&raw[..raw.len() - 1]), None);
        assert_eq!(settings_table(&[]), None);
    }

    #[test]
    fn preview_key_reacts_to_program_and_active_row() {
        let table = kalip_table();
        let model = OtomatikModel {
            program_rows: vec![row(0, ProgOp::Bukum, 1.0, 100.0, 0.0, 0.0)],
            active_row: 0,
            ..Default::default()
        };
        let key = preview_key(&model, Some(&table));
        assert_eq!(key, preview_key(&model, Some(&table)), "детерминизм");

        let mut moved = model.clone();
        moved.active_row = 1;
        assert_ne!(key, preview_key(&moved, Some(&table)), "AktifAdim в ключе");

        let mut changed = model.clone();
        changed.program_rows[0].l = 101.0;
        assert_ne!(key, preview_key(&changed, Some(&table)), "L в ключе");

        let mut other_table = kalip_table();
        other_table[9][1] = 261.0;
        assert_ne!(
            key,
            preview_key(&model, Some(&other_table)),
            "таблица калипов в ключе"
        );
    }

    #[test]
    fn cache_rebuilds_only_on_key_change() {
        let mut cache = PipeCache::new();
        let key = PreviewKey::default();
        let other = PreviewKey {
            rows_len: 1,
            ..Default::default()
        };
        assert_eq!(cache.rebuilds(), 0);
        assert!(cache.get_or_build(key, TubeMesh::default).is_some());
        assert_eq!(cache.rebuilds(), 1);
        // Тот же ключ — без пересборки (меш тот же).
        assert!(cache.get_or_build(key, TubeMesh::default).is_some());
        assert_eq!(cache.rebuilds(), 1);
        // Другой ключ — пересборка.
        assert!(cache.get_or_build(other, TubeMesh::default).is_some());
        assert_eq!(cache.rebuilds(), 2);
    }

    #[test]
    fn frame_camera_fits_bounding_sphere() {
        let min = [-100.0, -50.0, -30.0];
        let max = [300.0, 150.0, 30.0];
        // aspect = 1: горизонтальный FOV = вертикальному — старая формула.
        let (eye, target) = frame_camera(min, max, 1.0);
        let center = Vec3::new(100.0, 50.0, 0.0);
        assert!((target - center).length() < 1e-4);
        let radius = Vec3::new(200.0, 100.0, 30.0).length();
        let expected = radius / (CAMERA_FOV / 2.0).sin() * FRAME_MARGIN;
        let dist = (eye - target).length();
        assert!(
            (dist - expected).abs() < expected * 1e-3,
            "dist = {dist}, expected = {expected}"
        );
        // Все углы bbox внутри описывающей сферы.
        for x in [min[0], max[0]] {
            for y in [min[1], max[1]] {
                for z in [min[2], max[2]] {
                    let corner = Vec3::new(x as f32, y as f32, z as f32);
                    assert!(
                        (corner - target).length() <= radius + 1e-3,
                        "угол {corner} вне сферы"
                    );
                }
            }
        }
        // Направление камеры — чуть сверху и спереди (+Y, +Z).
        assert!(eye.y > target.y && eye.z > target.z);
    }

    #[test]
    fn frame_camera_narrow_aspect_pulls_back() {
        // Review P1: панель превью уже окна (aspect < 1) — горизонтальный FOV
        // меньше, и камера должна отодвинуться, чтобы сфера влезла по худшей
        // стороне.
        let min = [-100.0, -50.0, -30.0];
        let max = [300.0, 150.0, 30.0];
        let radius = Vec3::new(200.0, 100.0, 30.0).length();
        let wide = (frame_camera(min, max, 1.4).0 - frame_camera(min, max, 1.4).1).length();
        let narrow = (frame_camera(min, max, 0.86).0 - frame_camera(min, max, 0.86).1).length();
        assert!(
            narrow > wide,
            "узкий aspect должен отодвигать камеру: narrow = {narrow}, wide = {wide}"
        );
        // Сфера вписывается именно в горизонтальный FOV узкой панели:
        // dist >= radius / sin(half_h) (без запаса на margin).
        let half_v = CAMERA_FOV / 2.0;
        let half_h = (half_v.tan() * 0.86).atan();
        let expected = radius / half_h.sin();
        assert!(
            narrow >= expected,
            "dist = {narrow} должен быть >= {expected} (вписывание по худшей стороне)"
        );
    }

    #[test]
    fn to_bevy_mesh_matches_tube_counts() {
        let tube = TubeMesh {
            positions: vec![[0.0; 3]; 7],
            normals: vec![[0.0, 0.0, 1.0]; 7],
            indices: vec![0, 1, 2, 2, 3, 0],
        };
        let mesh = to_bevy_mesh(&tube);
        let pos = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
        match pos {
            Some(bevy::mesh::VertexAttributeValues::Float32x3(v)) => {
                assert_eq!(v.len(), 7);
            }
            _ => panic!("POSITION: ожидался Float32x3"),
        }
        let idx = mesh.indices().expect("индексы");
        assert_eq!(idx.iter().count(), 6);
    }

    #[test]
    fn preview_key_source_prevents_cache_collision() {
        // TASK17: одинаковая программа у live-модели и превью рецепта —
        // разные ключи (иначе кэш не перестроился бы при смене экрана).
        let table = kalip_table();
        let model = OtomatikModel {
            program_rows: vec![row(0, ProgOp::Bukum, 1.0, 100.0, 0.0, 0.0)],
            active_row: 0,
            ..Default::default()
        };
        let live = preview_key(&model, Some(&table));
        let recipe = preview_key_with_source(&model, Some(&table), PreviewSource::Recipe);
        assert_eq!(live.source, PreviewSource::Live);
        assert_eq!(recipe.source, PreviewSource::Recipe);
        assert_ne!(live, recipe);
        // Тот же источник — детерминизм.
        assert_eq!(
            preview_key_with_source(&model, Some(&table), PreviewSource::Recipe),
            recipe
        );
    }

    #[test]
    fn recipe_preview_overrides_live_source() {
        // TASK17, шаг 2: при RecipePreviewData превью строится из рецепта
        // (экран Reçete), а не из live-источника.
        let mut app = App::new();
        app.insert_resource(Assets::<Mesh>::default())
            .insert_resource(Assets::<StandardMaterial>::default())
            .insert_resource(ScreenSource::Static(Box::new(
                crate::otomatik_screen::demo_model(),
            )))
            .init_resource::<PipeScene>()
            .add_systems(Update, pipe_preview_system);
        app.world_mut()
            .spawn((Camera3d::default(), Transform::default()));

        // Превью рецепта: одна строка Büküm (короткая программа).
        let recipe_model = OtomatikModel {
            program_rows: vec![row(0, ProgOp::Bukum, 1.0, 100.0, 0.0, 0.0)],
            active_row: 0,
            ..Default::default()
        };
        app.insert_resource(RecipePreviewData {
            name: "test_recipe".to_owned(),
            model: recipe_model,
            settings: None,
        });

        app.update();

        let scene = app.world().resource::<PipeScene>();
        assert!(scene.entity.is_some(), "меш превью рецепта создан");
        assert_eq!(
            scene.framed_key.map(|k| k.source),
            Some(PreviewSource::Recipe),
            "кадрирование по превью рецепта"
        );
        // Строк в кадрированном ключе — одна (программа рецепта, не demo).
        assert_eq!(scene.framed_key.map(|k| k.rows_len), Some(1));
    }

    #[test]
    fn headless_scene_builds_without_panic() {
        let mut app = App::new();
        app.insert_resource(Assets::<Mesh>::default())
            .insert_resource(Assets::<StandardMaterial>::default())
            .insert_resource(ScreenSource::Static(Box::new(
                crate::otomatik_screen::demo_model(),
            )))
            .init_resource::<PipeScene>()
            .add_systems(Update, pipe_preview_system);
        // Камера — только ECS-компоненты, рендерер не нужен.
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), Transform::default()))
            .id();

        app.update();
        app.update();

        let scene = app.world().resource::<PipeScene>();
        let entity = scene.entity.expect("сущность меша должна создаться");
        assert!(scene.cache.rebuilds() >= 1);
        let mesh3d = app
            .world()
            .entity(entity)
            .get::<Mesh3d>()
            .expect("Mesh3d на сущности");
        assert!(app.world().resource::<Assets<Mesh>>().contains(&mesh3d.0));
        // Камера кадррирована: translation смещён от дефолта.
        let transform = app
            .world()
            .entity(camera)
            .get::<Transform>()
            .copied()
            .expect("Transform камеры");
        assert!(transform.translation.length() > 1.0);
    }
}
