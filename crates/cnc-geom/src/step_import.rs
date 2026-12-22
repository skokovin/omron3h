//! Импорт STEP (ISO 10303-21, AP203/AP214): осевая линия трубы
//! ([`CenterlineSegment`]) из рёбер (`CenterlineCurves`) либо из трубочных
//! поверхностей (`TubularSurfaces`: `CYLINDRICAL_SURFACE` + `TOROIDAL_SURFACE`).
//!
//! Синтаксис ISO 10303-21 разбирает крейт `ruststep` (pure-Rust, без FFI);
//! отображение сущностей в геометрию — собственный компактный слой этого
//! модуля на `nalgebra`. Произвольные NURBS/сборки без осевой линии дают
//! явную [`GeomError::UnsupportedStepGeometry`].
//!
//! ## Режимы
//! - [`StepCurveMode::CenterlineCurves`] — цепочка `EDGE_CURVE`/
//!   `TRIMMED_CURVE`/`BOUNDED_CURVE` поверх `LINE`/`CIRCLE` (проволочные и
//!   криволинейные модели);
//! - [`StepCurveMode::TubularSurfaces`] — тело трубы: цилиндры (прямые
//!   участки) + тороиды (отводы), с топологией граней (`ADVANCED_FACE` →
//!   `FACE_BOUND` → `EDGE_LOOP` → `ORIENTED_EDGE` → `EDGE_CURVE` →
//!   `VERTEX_POINT`) для длин открытых концов;
//! - [`StepCurveMode::Auto`] — сначала `CenterlineCurves`, при неудаче
//!   (разрыв/ветвление/NURBS) — откат на `TubularSurfaces` с warning.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use nalgebra::{Point3, Unit, Vector3};
use ruststep::ast::{EntityInstance, Name, Parameter, Record};

use crate::centerline::{order_and_chain_segments, Arc, CenterlineSegment, GeomTolerance, Line};
use crate::error::GeomError;

/// Минимальная норма вектора при конструировании `Unit` (`nalgebra`).
const UNIT_MIN_NORM: f64 = 1e-12;

/// Режим извлечения осевой линии из STEP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepCurveMode {
    /// Сначала рёбра, при неудаче — трубочные поверхности.
    #[default]
    Auto,
    /// Только рёбра (`EDGE_CURVE`/`TRIMMED_CURVE`/`BOUNDED_CURVE`).
    CenterlineCurves,
    /// Только `CYLINDRICAL_SURFACE`/`TOROIDAL_SURFACE` (B-rep трубы).
    TubularSurfaces,
}

/// Опции STEP-импорта.
#[derive(Debug, Clone, PartialEq)]
pub struct StepImportOptions {
    /// Допуски сшивки/коллинеарности осевой линии и поиска стыков
    /// «цилиндр–тороид».
    pub connect_tol: GeomTolerance,
    /// Предпочитаемый режим (по умолчанию [`StepCurveMode::Auto`]).
    pub prefer_mode: StepCurveMode,
}

impl Default for StepImportOptions {
    fn default() -> Self {
        Self {
            connect_tol: GeomTolerance::default(),
            prefer_mode: StepCurveMode::Auto,
        }
    }
}

/// Результат STEP-импорта осевой линии.
#[derive(Debug, Clone, PartialEq)]
pub struct StepImportResult {
    /// Сшитая осевая линия (непрерывная цепочка).
    pub centerline: Vec<CenterlineSegment>,
    /// Наружный диаметр трубы (мм), если определён (тороидная/цилиндрическая
    /// модель); для чисто рёберной модели — `None`.
    pub pipe_outer_dia_mm: Option<f64>,
    /// Предупреждения (пропущенная геометрия, откаты режимов).
    pub warnings: Vec<String>,
    /// Число сущностей в секции DATA.
    pub entity_count: usize,
}

/// Импорт осевой линии из текста STEP (ISO 10303-21).
///
/// # Errors
/// [`GeomError::StepParse`] (синтаксис), [`GeomError::UnsupportedStepGeometry`]
/// (NURBS/сборка без осевой), [`GeomError::StepNoCenterline`],
/// [`GeomError::Disconnected`]/[`GeomError::Branched`]/[`GeomError::ClosedLoop`]
/// (осевая не сшивается), [`GeomError::Io`] (для файлов).
pub fn import_step_centerline(
    step_text: &str,
    opts: &StepImportOptions,
) -> Result<StepImportResult, GeomError> {
    let exchange = ruststep::parser::parse(step_text).map_err(|err| GeomError::StepParse {
        message: err.to_string(),
    })?;
    let model = StepModel::from_exchange(&exchange);
    extract_centerline(&model, opts)
}

/// Импорт осевой линии из файла STEP. Нечетный UTF-8 байт заменяется
/// replacement-символом (геометрия STEP — ASCII).
///
/// # Errors
/// См. [`import_step_centerline`] + ошибки чтения файла.
pub fn import_step_centerline_file(
    path: &Path,
    opts: &StepImportOptions,
) -> Result<StepImportResult, GeomError> {
    let bytes = fs::read(path).map_err(|err| GeomError::io(Some(path), err))?;
    let text = String::from_utf8_lossy(&bytes);
    import_step_centerline(&text, opts)
}

// ---------------------------------------------------------------------------
// Модель сущностей
// ---------------------------------------------------------------------------

/// Индекс сущностей DATA-секции: `id -> records` + platsky-список для
/// перебора по имени.
struct StepModel<'a> {
    by_id: HashMap<u64, Vec<&'a Record>>,
    all: Vec<(u64, &'a Record)>,
    entity_count: usize,
}

impl<'a> StepModel<'a> {
    fn from_exchange(exchange: &'a ruststep::ast::Exchange) -> Self {
        let mut by_id: HashMap<u64, Vec<&'a Record>> = HashMap::new();
        let mut all = Vec::new();
        let mut entity_count = 0usize;
        for section in &exchange.data {
            for instance in &section.entities {
                entity_count += 1;
                match instance {
                    EntityInstance::Simple { id, record } => {
                        by_id.entry(*id).or_default().push(record);
                        all.push((*id, record));
                    }
                    EntityInstance::Complex { id, subsuper } => {
                        // Complex (supertype/subtype): первая запись — сама
                        // сущность, остальные — компоненты.
                        for record in &subsuper.0 {
                            by_id.entry(*id).or_default().push(record);
                            all.push((*id, record));
                        }
                    }
                }
            }
        }
        Self {
            by_id,
            all,
            entity_count,
        }
    }

    fn record(&self, id: u64) -> Option<&'a Record> {
        self.by_id.get(&id)?.first().copied()
    }

    /// Все записи с данным именем сущности (имя — регистронезависимо).
    fn records_named(&self, name: &str) -> Vec<(u64, &'a Record)> {
        let wanted = name.to_ascii_uppercase();
        self.all
            .iter()
            .copied()
            .filter(|(_, record)| record.name.to_ascii_uppercase() == wanted)
            .collect()
    }

    /// Имена всех сущностей, начинающихся с `B_SPLINE` (NURBS) — для явных
    /// ошибок/предупреждений.
    fn nurbs_entity_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for (_, record) in &self.all {
            let upper = record.name.to_ascii_uppercase();
            if upper.starts_with("B_SPLINE") && !names.contains(&upper) {
                names.push(upper);
            }
        }
        names
    }
}

// ---------------------------------------------------------------------------
// Извлечение параметров (AST ruststep → значения)
// ---------------------------------------------------------------------------

/// Параметры записи: multi-arg хранится как `Parameter::List`, single —
/// как есть; `Typed` оборачивает значение.
fn params_of(record: &Record) -> &[Parameter] {
    match &record.parameter {
        Parameter::List(items) => items,
        other => std::slice::from_ref(other),
    }
}

/// Смещение атрибутов сущности: ведущая строка-имя сдвигает все параметры.
/// В файлах встречается и `ENT('',#a,#b)`, и классический `ENT(#a,#b)`.
fn param_offset(record: &Record) -> usize {
    usize::from(matches!(
        params_of(record).first(),
        Some(Parameter::String(_))
    ))
}

fn as_f64(parameter: &Parameter) -> Option<f64> {
    match parameter {
        Parameter::Real(value) => Some(*value),
        Parameter::Integer(value) => Some(*value as f64),
        Parameter::Typed { parameter, .. } => as_f64(parameter),
        // Некоторые экспортёры оборачивают параметр в одноэлементный список:
        // `(PARAMETER_VALUE(1.5))` (AP242 TRIMMED_CURVE).
        Parameter::List(items) if items.len() == 1 => as_f64(&items[0]),
        _ => None,
    }
}

fn as_ref_id(parameter: &Parameter) -> Option<u64> {
    match parameter {
        Parameter::Ref(Name::Entity(id)) => Some(*id),
        Parameter::Typed { parameter, .. } => as_ref_id(parameter),
        Parameter::List(items) if items.len() == 1 => as_ref_id(&items[0]),
        _ => None,
    }
}

fn as_f64_list(parameter: &Parameter) -> Option<Vec<f64>> {
    match parameter {
        Parameter::List(items) => items.iter().map(as_f64).collect(),
        Parameter::Typed { parameter, .. } => as_f64_list(parameter),
        _ => None,
    }
}

fn as_ref_list(parameter: &Parameter) -> Option<Vec<u64>> {
    match parameter {
        Parameter::List(items) => items.iter().map(as_ref_id).collect(),
        Parameter::Typed { parameter, .. } => as_ref_list(parameter),
        _ => None,
    }
}

/// ENUMERATION `.T.`/`.F.` (ruststep хранит без точек: `"T"`/`"F"`).
fn as_flag(parameter: &Parameter) -> Option<bool> {
    match parameter {
        Parameter::Enumeration(name) => match name.as_str() {
            "T" => Some(true),
            "F" => Some(false),
            _ => None,
        },
        Parameter::Typed { parameter, .. } => as_flag(parameter),
        _ => None,
    }
}

/// Флаг ориентации STEP: `.T.` — обход совпадает с направлением кривой
/// («развёрнутость» = false), `.F.` — обратный обход. По умолчанию — прямой.
fn orientation_reversed(parameter: Option<&Parameter>) -> bool {
    match parameter.and_then(as_flag) {
        Some(true) => false,
        Some(false) => true,
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Геометрические резолверы сущностей
// ---------------------------------------------------------------------------

fn entity_name(record: &Record) -> String {
    record.name.to_ascii_uppercase()
}

fn cartesian_point(model: &StepModel, id: u64) -> Option<Point3<f64>> {
    let record = model.record(id)?;
    if entity_name(record) != "CARTESIAN_POINT" {
        return None;
    }
    let xyz = as_f64_list(params_of(record).get(param_offset(record))?)?;
    point3_from_slice(&xyz)
}

fn point3_from_slice(values: &[f64]) -> Option<Point3<f64>> {
    if values.len() == 3 && values.iter().all(|v| v.is_finite()) {
        Some(Point3::new(values[0], values[1], values[2]))
    } else {
        None
    }
}

/// Направление `DIRECTION`/`VECTOR` (нормализованное; величина `VECTOR`
/// для направления не важна).
fn direction_vector(model: &StepModel, id: u64) -> Option<Vector3<f64>> {
    let record = model.record(id)?;
    let name = entity_name(record);
    if name != "DIRECTION" && name != "VECTOR" {
        return None;
    }
    let xyz = as_f64_list(params_of(record).get(param_offset(record))?)?;
    let point = point3_from_slice(&xyz)?;
    let vector = point.coords;
    let norm = vector.norm();
    if norm <= 1e-12 || !norm.is_finite() {
        return None;
    }
    Some(vector / norm)
}

struct Placement {
    location: Point3<f64>,
    axis: Vector3<f64>,
    ref_dir: Vector3<f64>,
}

fn axis2_placement(model: &StepModel, id: u64) -> Option<Placement> {
    let record = model.record(id)?;
    if entity_name(record) != "AXIS2_PLACEMENT_3D" {
        return None;
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let location = cartesian_point(model, as_ref_id(params.get(offset)?)?)?;
    let axis = direction_vector(model, as_ref_id(params.get(offset + 1)?)?)?;
    let ref_dir = direction_vector(model, as_ref_id(params.get(offset + 2)?)?)?;
    Some(Placement {
        location,
        axis,
        ref_dir,
    })
}

struct LineGeom {
    point: Point3<f64>,
    direction: Vector3<f64>,
}

fn line_geom(model: &StepModel, id: u64) -> Option<LineGeom> {
    let record = model.record(id)?;
    if entity_name(record) != "LINE" {
        return None;
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let point = cartesian_point(model, as_ref_id(params.get(offset)?)?)?;
    let direction = direction_vector(model, as_ref_id(params.get(offset + 1)?)?)?;
    Some(LineGeom { point, direction })
}

struct CircleGeom {
    center: Point3<f64>,
    axis: Unit<Vector3<f64>>,
    ref_dir: Vector3<f64>,
    radius: f64,
}

fn circle_geom(model: &StepModel, id: u64) -> Option<CircleGeom> {
    let record = model.record(id)?;
    if entity_name(record) != "CIRCLE" {
        return None;
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let placement = axis2_placement(model, as_ref_id(params.get(offset)?)?)?;
    let radius = as_f64(params.get(offset + 1)?)?;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    // Ось placement уже нормализана `direction_vector` (конечный ненулевой
    // вектор единичной нормы) — `try_new` может отклонить только вырожденный
    // ввод, который сюда не попадает.
    let axis = Unit::try_new(placement.axis, UNIT_MIN_NORM)?;
    Some(CircleGeom {
        center: placement.location,
        axis,
        ref_dir: placement.ref_dir,
        radius,
    })
}

// ---------------------------------------------------------------------------
// Рёбра и обрезанные кривые
// ---------------------------------------------------------------------------

fn vertex_point(model: &StepModel, id: u64) -> Option<Point3<f64>> {
    let record = model.record(id)?;
    if entity_name(record) != "VERTEX_POINT" {
        return None;
    }
    let point_ref = as_ref_id(params_of(record).get(param_offset(record))?)?;
    cartesian_point(model, point_ref)
}

/// `(v1, v2, curve, reversed)` из `EDGE_CURVE`. Реальный формат AP203/AP214
/// содержит ведущий параметр-имя: `EDGE_CURVE('',#v1,#v2,#curve,.T.)`;
/// «классический» 4-параметрический вид (`EDGE_CURVE(#v1,#v2,#curve,.T.)`)
/// тоже поддерживается смещением по типу первого параметра.
fn edge_curve_parts(record: &Record) -> Option<(u64, u64, u64, bool)> {
    if entity_name(record) != "EDGE_CURVE" {
        return None;
    }
    let params = params_of(record);
    // EDGE_CURVE('',#v1,#v2,#curve,.T.): имя — строка в начале (если есть),
    // далее вершина1, вершина2, кривая, флаг направления.
    let offset = param_offset(record);
    let v1 = as_ref_id(params.get(offset)?)?;
    let v2 = as_ref_id(params.get(offset + 1)?)?;
    let curve = as_ref_id(params.get(offset + 2)?)?;
    let reversed = orientation_reversed(params.get(offset + 3));
    Some((v1, v2, curve, reversed))
}

/// Сегмент из `EDGE_CURVE`: прямая по вершинам либо дуга по `CIRCLE`.
/// Для NURBS-кривой — явная [`GeomError::UnsupportedStepGeometry`].
fn edge_to_segment(
    model: &StepModel,
    edge_id: u64,
    warnings: &mut Vec<String>,
) -> Result<Option<CenterlineSegment>, GeomError> {
    let Some(record) = model.record(edge_id) else {
        return Ok(None);
    };
    let Some((v1, v2, curve_id, reversed)) = edge_curve_parts(record) else {
        warnings.push(format!("EDGE_CURVE #{edge_id}: malformed, skipped"));
        return Ok(None);
    };
    let curve_record = model.record(curve_id);
    let curve_name = curve_record.map(entity_name).unwrap_or_default();

    match curve_name.as_str() {
        "LINE" => {
            let start = vertex_point(model, v1);
            let end = vertex_point(model, v2);
            match (start, end) {
                (Some(start), Some(end)) => Ok(Some(CenterlineSegment::Line(Line { start, end }))),
                _ => {
                    warnings.push(format!(
                        "EDGE_CURVE #{edge_id}: unresolved vertices, skipped"
                    ));
                    Ok(None)
                }
            }
        }
        "CIRCLE" => {
            let Some(circle) = circle_geom(model, curve_id) else {
                warnings.push(format!("EDGE_CURVE #{edge_id}: malformed CIRCLE, skipped"));
                return Ok(None);
            };
            let (Some(v1), Some(v2)) = (vertex_point(model, v1), vertex_point(model, v2)) else {
                warnings.push(format!(
                    "EDGE_CURVE #{edge_id}: unresolved vertices, skipped"
                ));
                return Ok(None);
            };
            let (x_hat, y_hat) = plane_basis(&circle.axis, &circle.ref_dir);
            let angle = |point: &Point3<f64>| {
                let radial = point - circle.center;
                radial.dot(&y_hat).atan2(radial.dot(&x_hat))
            };
            let angle_start = angle(&v1);
            let angle_end = angle(&v2);
            // .T. — дуга от v1 к v2 в положительном направлении; .F. — в
            // отрицательном. Полный круг (v1 == v2) даёт нулевую дугу,
            // которая отбрасывается сшивкой.
            let sweep_rad = if reversed {
                sweep_negative(angle_start, angle_end)
            } else {
                sweep_positive(angle_start, angle_end)
            };
            Arc::new(circle.center, circle.axis, v1, circle.radius, sweep_rad)
                .map(|arc| Some(CenterlineSegment::Arc(arc)))
        }
        "TRIMMED_CURVE" | "BOUNDED_CURVE" => trimmed_to_segment(model, curve_id, warnings),
        "" => Err(GeomError::UnsupportedStepGeometry {
            entity: format!("unresolved curve reference #{curve_id}"),
        }),
        other => Err(GeomError::UnsupportedStepGeometry {
            entity: other.to_string(),
        }),
    }
}

/// Сегмент из `TRIMMED_CURVE`/`BOUNDED_CURVE` поверх `LINE`/`CIRCLE`.
fn trimmed_to_segment(
    model: &StepModel,
    id: u64,
    warnings: &mut Vec<String>,
) -> Result<Option<CenterlineSegment>, GeomError> {
    let Some(record) = model.record(id) else {
        return Ok(None);
    };
    let name = entity_name(record);
    if name != "TRIMMED_CURVE" && name != "BOUNDED_CURVE" {
        return Ok(None);
    }
    let params = params_of(record);
    // TRIMMED_CURVE('',#curve,low,high[,orientation,...]): имя — строка
    // в начале (если есть).
    let offset = param_offset(record);
    let Some(curve_ref) = params.get(offset).and_then(as_ref_id) else {
        warnings.push(format!("{name} #{id}: malformed, skipped"));
        return Ok(None);
    };
    let Some(t1) = params.get(offset + 1).and_then(as_f64) else {
        warnings.push(format!("{name} #{id}: malformed parameters, skipped"));
        return Ok(None);
    };
    let Some(t2) = params.get(offset + 2).and_then(as_f64) else {
        warnings.push(format!("{name} #{id}: malformed parameters, skipped"));
        return Ok(None);
    };
    let reversed = orientation_reversed(params.get(offset + 3));
    let (t_start, t_end) = if reversed { (t2, t1) } else { (t1, t2) };

    let Some(curve_record) = model.record(curve_ref) else {
        return Err(GeomError::UnsupportedStepGeometry {
            entity: format!("unresolved curve reference #{curve_ref}"),
        });
    };
    match entity_name(curve_record).as_str() {
        "LINE" => {
            let Some(line) = line_geom(model, curve_ref) else {
                warnings.push(format!("{name} #{id}: malformed LINE, skipped"));
                return Ok(None);
            };
            Ok(Some(CenterlineSegment::Line(Line {
                start: line.point + line.direction * t_start,
                end: line.point + line.direction * t_end,
            })))
        }
        "CIRCLE" => {
            let Some(circle) = circle_geom(model, curve_ref) else {
                warnings.push(format!("{name} #{id}: malformed CIRCLE, skipped"));
                return Ok(None);
            };
            let (x_hat, y_hat) = plane_basis(&circle.axis, &circle.ref_dir);
            let point_at =
                |t: f64| circle.center + circle.radius * (t.cos() * x_hat + t.sin() * y_hat);
            let sweep_rad = t_end - t_start;
            Arc::new(
                circle.center,
                circle.axis,
                point_at(t_start),
                circle.radius,
                sweep_rad,
            )
            .map(|arc| Some(CenterlineSegment::Arc(arc)))
        }
        other => Err(GeomError::UnsupportedStepGeometry {
            entity: other.to_string(),
        }),
    }
}

fn sweep_positive(from: f64, to: f64) -> f64 {
    (to - from).rem_euclid(2.0 * std::f64::consts::PI)
}

fn sweep_negative(from: f64, to: f64) -> f64 {
    -((from - to).rem_euclid(2.0 * std::f64::consts::PI))
}

/// Ортонормированный базис плоскости: `x_hat` (из `ref_dir`, спроецирован
/// перпендикулярно нормали) и `y_hat = n × x_hat`.
fn plane_basis(axis: &Unit<Vector3<f64>>, ref_dir: &Vector3<f64>) -> (Vector3<f64>, Vector3<f64>) {
    let normal = axis.into_inner();
    let mut x_hat = project_perpendicular(ref_dir, &normal);
    if x_hat.norm() < 0.5 {
        // Вырожденный ref_dir: координатная ось, наименее коллинеарная нормали.
        let (ax, ay, az) = (normal.x.abs(), normal.y.abs(), normal.z.abs());
        let candidate = if ax <= ay.min(az) {
            Vector3::x()
        } else if ay <= az {
            Vector3::y()
        } else {
            Vector3::z()
        };
        x_hat = project_perpendicular(&candidate, &normal);
    }
    let norm = x_hat.norm();
    if norm <= 1e-12 {
        return (Vector3::x(), Vector3::y());
    }
    let x_hat = x_hat / norm;
    let y_hat = normal.cross(&x_hat);
    (x_hat, y_hat / y_hat.norm())
}

fn project_perpendicular(vector: &Vector3<f64>, normal: &Vector3<f64>) -> Vector3<f64> {
    vector - vector.dot(normal) * normal
}

// ---------------------------------------------------------------------------
// Извлечение осевой: рёбра
// ---------------------------------------------------------------------------

fn extract_centerline(
    model: &StepModel,
    opts: &StepImportOptions,
) -> Result<StepImportResult, GeomError> {
    match opts.prefer_mode {
        StepCurveMode::Auto => match extract_centerline_curves(model, opts) {
            Ok(result) => Ok(result),
            Err(curves_err) => match extract_tubular_surfaces(model, opts) {
                Ok(mut result) => {
                    result.warnings.insert(
                            0,
                            format!(
                                "centerline-curves mode failed ({curves_err}); fell back to tubular surfaces"
                            ),
                        );
                    Ok(result)
                }
                Err(_) => Err(curves_err),
            },
        },
        StepCurveMode::CenterlineCurves => extract_centerline_curves(model, opts),
        StepCurveMode::TubularSurfaces => extract_tubular_surfaces(model, opts),
    }
}

fn extract_centerline_curves(
    model: &StepModel,
    opts: &StepImportOptions,
) -> Result<StepImportResult, GeomError> {
    let mut segments: Vec<CenterlineSegment> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut referenced_curves: Vec<u64> = Vec::new();

    for (edge_id, record) in model.records_named("EDGE_CURVE") {
        let Some((_, _, curve_id, _)) = edge_curve_parts(record) else {
            continue;
        };
        referenced_curves.push(curve_id);
        if let Some(segment) = edge_to_segment(model, edge_id, &mut warnings)? {
            segments.push(segment);
        }
    }

    // Самостоятельные TRIMMED/BOUNDED-кривые, не задействованные в рёбрах.
    for name in ["TRIMMED_CURVE", "BOUNDED_CURVE"] {
        for (id, _record) in model.records_named(name) {
            if referenced_curves.contains(&id) {
                continue;
            }
            if let Some(segment) = trimmed_to_segment(model, id, &mut warnings)? {
                segments.push(segment);
            }
        }
    }

    if segments.is_empty() {
        let nurbs = model.nurbs_entity_names();
        if !nurbs.is_empty() {
            return Err(GeomError::UnsupportedStepGeometry {
                entity: format!("{} (NURBS without a centerline)", nurbs.join(", ")),
            });
        }
        return Err(GeomError::StepNoCenterline);
    }

    let centerline = order_and_chain_segments(&segments, &opts.connect_tol)?;
    Ok(StepImportResult {
        centerline,
        pipe_outer_dia_mm: None,
        warnings,
        entity_count: model.entity_count,
    })
}

// ---------------------------------------------------------------------------
// Извлечение осевой: трубочные поверхности
// ---------------------------------------------------------------------------

struct CylinderGeom {
    id: u64,
    point: Point3<f64>,
    dir: Unit<Vector3<f64>>,
    radius: f64,
}

struct TorusGeom {
    id: u64,
    center: Point3<f64>,
    normal: Unit<Vector3<f64>>,
    ref_dir: Vector3<f64>,
    major: f64,
    minor: f64,
}

/// Ось `CYLINDRICAL_SURFACE`: точка + направление + радиус.
fn cylinder_geom(model: &StepModel, id: u64) -> Option<CylinderGeom> {
    let record = model.record(id)?;
    if entity_name(record) != "CYLINDRICAL_SURFACE" {
        return None;
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let placement = axis2_placement(model, as_ref_id(params.get(offset)?)?)?;
    let radius = as_f64(params.get(offset + 1)?)?;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let axis = Unit::try_new(placement.axis, UNIT_MIN_NORM)?;
    Some(CylinderGeom {
        id,
        point: placement.location,
        dir: axis,
        radius,
    })
}

/// Ось `TOROIDAL_SURFACE`: центр + нормаль + большой/малый радиусы.
fn torus_geom(model: &StepModel, id: u64) -> Option<TorusGeom> {
    let record = model.record(id)?;
    if entity_name(record) != "TOROIDAL_SURFACE" {
        return None;
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let placement = axis2_placement(model, as_ref_id(params.get(offset)?)?)?;
    let major = as_f64(params.get(offset + 1)?)?;
    let minor = as_f64(params.get(offset + 2)?)?;
    if !major.is_finite() || major <= 0.0 || !minor.is_finite() || minor < 0.0 {
        return None;
    }
    let axis = Unit::try_new(placement.axis, UNIT_MIN_NORM)?;
    Some(TorusGeom {
        id,
        center: placement.location,
        normal: axis,
        ref_dir: placement.ref_dir,
        major,
        minor,
    })
}

/// Сгруппированный прямой участок (несколько коллинеарных цилиндров).
struct Straight {
    point: Point3<f64>,
    dir: Unit<Vector3<f64>>,
    radius: f64,
    members: Vec<u64>,
    /// Диапазон `[t_min, t_max]` вдоль оси по топологии граней.
    extent: Option<(f64, f64)>,
}

/// Точка стыка «тороид — цилиндр»: точка касания оси цилиндра с окружностью
/// центра тороида + её полярный угол.
struct Junction {
    straight: usize,
    torus: usize,
    point: Point3<f64>,
    angle: f64,
    t_along: f64,
}

fn extract_tubular_surfaces(
    model: &StepModel,
    opts: &StepImportOptions,
) -> Result<StepImportResult, GeomError> {
    let tol = &opts.connect_tol;
    let mut warnings: Vec<String> = Vec::new();

    let cylinders: Vec<CylinderGeom> = model
        .records_named("CYLINDRICAL_SURFACE")
        .into_iter()
        .filter_map(|(id, _)| cylinder_geom(model, id))
        .collect();
    let toruses: Vec<TorusGeom> = model
        .records_named("TOROIDAL_SURFACE")
        .into_iter()
        .filter_map(|(id, _)| torus_geom(model, id))
        .collect();

    if cylinders.is_empty() && toruses.is_empty() {
        let other_surfaces = count_other_surfaces(model);
        return Err(GeomError::UnsupportedStepGeometry {
            entity: format!(
                "no CYLINDRICAL_SURFACE/TOROIDAL_SURFACE (found {other_surfaces} other surface entities)"
            ),
        });
    }

    // 1. Группировка коллинеарных цилиндров в прямые участки.
    let mut straights: Vec<Straight> = Vec::new();
    for cylinder in cylinders {
        let mut merged = false;
        for straight in &mut straights {
            if axes_collinear(straight, &cylinder, tol) {
                straight.members.push(cylinder.id);
                if straight.radius <= 0.0 && cylinder.radius > 0.0 {
                    straight.radius = cylinder.radius;
                }
                merged = true;
                break;
            }
        }
        if !merged {
            straights.push(Straight {
                point: cylinder.point,
                dir: cylinder.dir,
                radius: cylinder.radius,
                members: vec![cylinder.id],
                extent: None,
            });
        }
    }

    // 2. Длины открытых концов по топологии граней (ADVANCED_FACE и др.).
    for straight in &mut straights {
        straight.extent = face_extents(model, &straight.members, &straight.point, &straight.dir);
    }

    // 3. Стыки «тороид — прямой участок».
    let mut all_junctions: Vec<Junction> = Vec::new();
    let mut torus_junctions: Vec<Vec<usize>> = vec![Vec::new(); toruses.len()];
    let mut straight_junctions: Vec<Vec<usize>> = vec![Vec::new(); straights.len()];
    for (torus_index, torus) in toruses.iter().enumerate() {
        for (straight_index, straight) in straights.iter().enumerate() {
            if let Some(junction) =
                torus_straight_junction(torus, straight, tol, straight_index, torus_index)
            {
                let junction_index = all_junctions.len();
                all_junctions.push(junction);
                torus_junctions[torus_index].push(junction_index);
                straight_junctions[straight_index].push(junction_index);
            }
        }
    }

    // 4. Обход графа: самый длинный путь с открытыми концами.
    let mut straight_degree = vec![0usize; straights.len()];
    for junctions in &torus_junctions {
        for junction_index in junctions {
            straight_degree[all_junctions[*junction_index].straight] += 1;
        }
    }

    let mut best_path: Vec<WalkNode> = Vec::new();
    let mut paths_found = 0usize;
    for (start, &degree) in straight_degree.iter().enumerate() {
        if degree != 1 {
            continue;
        }
        let (path, mut path_warnings) =
            walk_from(start, &straight_junctions, &torus_junctions, &all_junctions);
        warnings.append(&mut path_warnings);
        if path.len() > best_path.len() {
            best_path = path;
        }
        paths_found += 1;
    }
    if paths_found > 1 {
        warnings.push(format!(
            "{paths_found} disconnected pipe components found, using the longest"
        ));
    }
    if best_path.is_empty() {
        return Err(GeomError::UnsupportedStepGeometry {
            entity: "tubular surfaces do not form a pipe path with open ends".to_string(),
        });
    }

    // 5. Сегменты пути.
    let segments = path_to_segments(
        &best_path,
        &straights,
        &toruses,
        &all_junctions,
        tol,
        &mut warnings,
    )?;

    if segments.is_empty() {
        return Err(GeomError::UnsupportedStepGeometry {
            entity: "tubular path produced no segments".to_string(),
        });
    }

    let centerline = order_and_chain_segments(&segments, tol)?;
    let pipe_outer_dia_mm = pipe_outer_diameter(&toruses, &straights, &mut warnings);

    Ok(StepImportResult {
        centerline,
        pipe_outer_dia_mm,
        warnings,
        entity_count: model.entity_count,
    })
}

fn axes_collinear(straight: &Straight, cylinder: &CylinderGeom, tol: &GeomTolerance) -> bool {
    let first = straight.dir.into_inner();
    let second = cylinder.dir.into_inner();
    if first.cross(&second).norm() > tol.collinear_rad.max(1e-9) {
        return false;
    }
    let offset = cylinder.point - straight.point;
    let along = offset.dot(&first);
    let perpendicular = offset - along * first;
    perpendicular.norm() <= tol.connect_mm.max(1e-9)
}

/// Точность касания «ось цилиндра — окружность тороида».
fn torus_straight_junction(
    torus: &TorusGeom,
    straight: &Straight,
    tol: &GeomTolerance,
    straight_index: usize,
    torus_index: usize,
) -> Option<Junction> {
    let normal = torus.normal.into_inner();
    let dir = straight.dir.into_inner();
    // Ось цилиндра должна лежать в плоскости тороида (перпендикулярно нормали).
    if dir.dot(&normal).abs() > 1e-6 {
        return None;
    }
    let offset = straight.point - torus.center;
    let along = offset.dot(&dir);
    let perpendicular = offset - along * dir;
    let distance = perpendicular.norm();
    let junction_tol = tol.connect_mm.max(1e-9);
    if distance <= 1e-12 || (distance - torus.major).abs() > junction_tol {
        return None;
    }
    // Точка касания — основание перпендикуляра из центра на ось; snaps на
    // окружность, чтобы следующая цепочка была строго непрерывной.
    let raw = straight.point - along * dir;
    let radial = raw - torus.center;
    let radial_norm = radial.norm();
    if radial_norm <= 1e-12 {
        return None;
    }
    let point = torus.center + torus.major * (radial / radial_norm);
    let (x_hat, y_hat) = plane_basis(&torus.normal, &torus.ref_dir);
    let angle = radial.dot(&y_hat).atan2(radial.dot(&x_hat));
    let t_along = (point - straight.point).dot(&dir);
    Some(Junction {
        straight: straight_index,
        torus: torus_index,
        point,
        angle,
        t_along,
    })
}

/// Топология граней: `[t_min, t_max]` проекции вершин рёбер грани на ось.
fn face_extents(
    model: &StepModel,
    member_ids: &[u64],
    point: &Point3<f64>,
    dir: &Unit<Vector3<f64>>,
) -> Option<(f64, f64)> {
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    let mut found = false;

    for (_, record) in model.records_named("ADVANCED_FACE") {
        let params = params_of(record);
        // ADVANCED_FACE('',(#fb,...),#surface,.T.):surface — Ref, попадающий
        // в member_ids данного прямого участка.
        let surface_matched = params
            .iter()
            .any(|parameter| as_ref_id(parameter).is_some_and(|id| member_ids.contains(&id)));
        if !surface_matched {
            continue;
        }
        let Some(bounds) = params.get(param_offset(record)).and_then(as_ref_list) else {
            continue;
        };
        for bound_id in bounds {
            let Some(loop_ids) = edge_loop_refs(model, bound_id) else {
                continue;
            };
            for loop_id in loop_ids {
                let Some(edge_ids) = oriented_edge_refs(model, loop_id) else {
                    continue;
                };
                for edge_id in edge_ids {
                    for vertex in edge_vertices(model, edge_id) {
                        if let Some(vertex_point) = vertex_point(model, vertex) {
                            let t = (vertex_point - point).dot(&dir.into_inner());
                            t_min = t_min.min(t);
                            t_max = t_max.max(t);
                            found = true;
                        }
                    }
                }
            }
        }
    }

    if found && t_min <= t_max {
        Some((t_min, t_max))
    } else {
        None
    }
}

fn edge_loop_refs(model: &StepModel, bound_id: u64) -> Option<Vec<u64>> {
    let record = model.record(bound_id)?;
    if entity_name(record) != "FACE_BOUND" {
        return None;
    }
    let loop_ref = as_ref_id(params_of(record).get(param_offset(record))?)?;
    let loop_record = model.record(loop_ref)?;
    if entity_name(loop_record) != "EDGE_LOOP" {
        return None;
    }
    // Возвращаем идентификаторы самих EDGE_LOOP: их содержимое (список
    // ORIENTED_EDGE) разбирает `oriented_edge_refs`.
    Some(vec![loop_ref])
}

fn oriented_edge_refs(model: &StepModel, loop_id: u64) -> Option<Vec<u64>> {
    let record = model.record(loop_id)?;
    if entity_name(record) != "EDGE_LOOP" {
        return None;
    }
    let oriented_refs = params_of(record)
        .get(param_offset(record))
        .and_then(as_ref_list)?;
    let mut edge_ids = Vec::with_capacity(oriented_refs.len());
    for oriented_ref in oriented_refs {
        let oriented = model.record(oriented_ref)?;
        let oriented_name = entity_name(oriented);
        if oriented_name == "EDGE_CURVE" {
            // Неканоническая запись: EDGE_LOOP ссылается прямо на ребро.
            edge_ids.push(oriented_ref);
            continue;
        }
        if oriented_name != "ORIENTED_EDGE" {
            continue;
        }
        // Реальный формат ORIENTED_EDGE('',*,*,#edge,.F.) имеет ведущие
        // `*`/имя: ищем Ref, цель которого — именно EDGE_CURVE (позиционно
        // индекс ссылки не фиксирован между экспортерами).
        for parameter in params_of(oriented) {
            let Some(edge_ref) = as_ref_id(parameter) else {
                continue;
            };
            let is_edge = model
                .record(edge_ref)
                .is_some_and(|r| entity_name(r) == "EDGE_CURVE");
            if is_edge {
                edge_ids.push(edge_ref);
                break;
            }
        }
    }
    Some(edge_ids)
}

fn edge_vertices(model: &StepModel, edge_id: u64) -> Vec<u64> {
    let Some(record) = model.record(edge_id) else {
        return Vec::new();
    };
    if entity_name(record) != "EDGE_CURVE" {
        return Vec::new();
    }
    let params = params_of(record);
    let offset = param_offset(record);
    let mut vertices = Vec::with_capacity(2);
    if let Some(v1) = params.get(offset).and_then(as_ref_id) {
        vertices.push(v1);
    }
    if let Some(v2) = params.get(offset + 1).and_then(as_ref_id) {
        vertices.push(v2);
    }
    vertices
}

/// Узел обхода пути.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkNode {
    Straight(usize),
    Torus(usize),
}

/// Обход от прямого участка с открытым концом (degree 1).
fn walk_from(
    start: usize,
    straight_junctions: &[Vec<usize>],
    torus_junctions: &[Vec<usize>],
    all_junctions: &[Junction],
) -> (Vec<WalkNode>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut path = vec![WalkNode::Straight(start)];
    let mut visited_straights = vec![false; straight_junctions.len()];
    let mut visited_toruses = vec![false; torus_junctions.len()];
    visited_straights[start] = true;
    let mut current = start;

    loop {
        let next_torus = straight_junctions[current]
            .iter()
            .map(|junction_index| &all_junctions[*junction_index])
            .find(|junction| !visited_toruses[junction.torus]);
        let Some(junction) = next_torus else {
            break;
        };
        visited_toruses[junction.torus] = true;
        path.push(WalkNode::Torus(junction.torus));

        let other = torus_junctions[junction.torus]
            .iter()
            .map(|junction_index| &all_junctions[*junction_index])
            .find(|candidate| candidate.straight != current);
        match other {
            None => {
                warnings.push(format!(
                    "torus #{} has a single junction: pipe path truncated",
                    junction.torus
                ));
                break;
            }
            Some(other) => {
                visited_straights[other.straight] = true;
                path.push(WalkNode::Straight(other.straight));
                current = other.straight;
            }
        }
    }

    (path, warnings)
}

/// Границы прямого участка вдоль обхода: (вход, выход); `None` — открытый
/// конец неизвестен (нет диапазонов граней).
type StraightEndpoints = (Option<Point3<f64>>, Option<Point3<f64>>);

/// Полилиния пути в сегменты осевой линии: прямые участки (точки входа/выхода
/// из открытых концов и стыков с тороидами) + дуги тороидов со знаком свипа,
/// выбранным по направлению обхода трубы.
fn path_to_segments(
    path: &[WalkNode],
    straights: &[Straight],
    toruses: &[TorusGeom],
    all_junctions: &[Junction],
    tol: &GeomTolerance,
    warnings: &mut Vec<String>,
) -> Result<Vec<CenterlineSegment>, GeomError> {
    // Прямые участки в порядке обхода (чётные позиции пути).
    let straight_order: Vec<usize> = path
        .iter()
        .enumerate()
        .filter_map(|(position, node)| match node {
            WalkNode::Straight(index) if position % 2 == 0 => Some(*index),
            _ => None,
        })
        .collect();

    // Точки входа/выхода каждого прямого участка в порядке обхода.
    let mut endpoints: Vec<StraightEndpoints> = Vec::with_capacity(straight_order.len());
    for (order_index, straight_index) in straight_order.iter().enumerate() {
        let straight = &straights[*straight_index];
        let entry = if order_index == 0 {
            let junction_t = straight_junction_t(all_junctions, *straight_index);
            open_end_point(straight, junction_t)
        } else {
            match path.get(order_index * 2 - 1) {
                Some(WalkNode::Torus(torus_index)) => {
                    junction_between(all_junctions, *straight_index, *torus_index)
                        .map(|junction| junction.point)
                }
                _ => None,
            }
        };
        let exit = if order_index + 1 == straight_order.len() {
            let junction_t = straight_junction_t(all_junctions, *straight_index);
            open_end_point(straight, junction_t)
        } else {
            match path.get(order_index * 2 + 1) {
                Some(WalkNode::Torus(torus_index)) => {
                    junction_between(all_junctions, *straight_index, *torus_index)
                        .map(|junction| junction.point)
                }
                _ => None,
            }
        };
        endpoints.push((entry, exit));
    }

    let mut segments: Vec<CenterlineSegment> = Vec::new();
    for (order_index, straight_index) in straight_order.iter().enumerate() {
        let straight = &straights[*straight_index];
        let (entry, exit) = endpoints[order_index];
        match (entry, exit) {
            (Some(entry), Some(exit)) if (entry - exit).norm() > tol.connect_mm => {
                segments.push(CenterlineSegment::Line(Line {
                    start: entry,
                    end: exit,
                }));
            }
            (Some(_), Some(_)) => {
                warnings.push(format!(
                    "straight {}: degenerate segment skipped",
                    straight.members.first().copied().unwrap_or(0)
                ));
            }
            _ => {
                warnings.push(format!(
                    "straight {}: open end unknown (no face extents), segment skipped",
                    straight.members.first().copied().unwrap_or(0)
                ));
            }
        }
    }

    // Дуги тороидов между соседними прямыми участками (нечётные позиции пути).
    for (position, node) in path.iter().enumerate() {
        if position % 2 != 1 {
            continue;
        }
        let WalkNode::Torus(torus_index) = *node else {
            continue;
        };
        let Some(torus) = toruses.get(torus_index) else {
            continue;
        };
        // Тороид на позиции `position` соединяет прямые с позициями
        // `position / 2` и `position / 2 + 1` в `straight_order`.
        let prev_order = position / 2;
        let next_order = prev_order + 1;
        let Some(prev_index) = straight_order.get(prev_order) else {
            continue;
        };
        let Some(next_index) = straight_order.get(next_order) else {
            continue;
        };
        let Some(entry_junction) = junction_between(all_junctions, *prev_index, torus_index) else {
            continue;
        };
        let Some(exit_junction) = junction_between(all_junctions, *next_index, torus_index) else {
            continue;
        };
        let entry_point = entry_junction.point;
        let exit_point = exit_junction.point;
        let radial_in = entry_point - torus.center;
        let radial_out = exit_point - torus.center;

        // Направления обхода на подступах к тороиду (для выбора знака свипа).
        let incoming = travel_direction(&endpoints, prev_order);
        let outgoing = travel_direction(&endpoints, next_order);

        // Полярные углы стыков в плоскости тороида (вычислены при поиске
        // стыка в `torus_straight_junction`).
        let angle_in = entry_junction.angle;
        let angle_out = exit_junction.angle;
        let sweep_positive = sweep_positive(angle_in, angle_out);
        let sweep_negative = sweep_negative(angle_in, angle_out);

        let normal = torus.normal.into_inner();
        let tangent = |radial: &Vector3<f64>, sign: f64| sign * normal.cross(radial);
        let score = |sweep: f64| -> f64 {
            let sign = sweep.signum();
            let mut score = 0.0;
            if let Some(incoming) = &incoming {
                score += tangent(&radial_in.normalize(), sign).dot(incoming);
            }
            if let Some(outgoing) = &outgoing {
                score += tangent(&radial_out.normalize(), sign).dot(outgoing);
            }
            score
        };
        let sweep_rad = if score(sweep_positive) >= score(sweep_negative) {
            sweep_positive
        } else {
            sweep_negative
        };
        if incoming.is_none() {
            warnings.push(format!(
                "torus #{}: unknown incoming direction, sweep sign guessed",
                torus.id
            ));
        }

        match Arc::new(
            torus.center,
            torus.normal,
            entry_point,
            torus.major,
            sweep_rad,
        ) {
            Ok(arc) => segments.push(CenterlineSegment::Arc(arc)),
            Err(err) => {
                warnings.push(format!(
                    "torus #{}: arc rejected ({err}), skipped",
                    torus.id
                ));
            }
        }
    }

    Ok(segments)
}

/// Направление обхода прямого участка `order` (вход → выход), если обе
/// endpoints известны и различны.
fn travel_direction(endpoints: &[StraightEndpoints], order: usize) -> Option<Vector3<f64>> {
    let (entry, exit) = *endpoints.get(order)?;
    let (entry, exit) = (entry?, exit?);
    let direction = exit - entry;
    let norm = direction.norm();
    if norm > 1e-12 {
        Some(direction / norm)
    } else {
        None
    }
}

/// Точка открытого конца прямого участка: противоположный стыку конец
/// `[t_min, t_max]` (иначе — `None`, длина неизвестна).
fn open_end_point(straight: &Straight, junction_t: Option<f64>) -> Option<Point3<f64>> {
    let (t_min, t_max) = straight.extent?;
    let mid = (t_min + t_max) / 2.0;
    let t_open = match junction_t {
        Some(junction_t) if junction_t > mid => t_min,
        _ => t_max,
    };
    Some(straight.point + straight.dir.into_inner() * t_open)
}

/// Координата `t` вдоль оси первого стыка прямого участка (для выбора
/// открытого конца).
fn straight_junction_t(all_junctions: &[Junction], straight_index: usize) -> Option<f64> {
    all_junctions
        .iter()
        .find(|junction| junction.straight == straight_index)
        .map(|junction| junction.t_along)
}

fn junction_between(
    all_junctions: &[Junction],
    straight_index: usize,
    torus_index: usize,
) -> Option<&Junction> {
    all_junctions
        .iter()
        .find(|junction| junction.straight == straight_index && junction.torus == torus_index)
}

/// Наружный диаметр трубы: `2 * minor` тороидов / `2 * radius` цилиндров.
fn pipe_outer_diameter(
    toruses: &[TorusGeom],
    straights: &[Straight],
    warnings: &mut Vec<String>,
) -> Option<f64> {
    let mut candidates: Vec<f64> = Vec::new();
    for torus in toruses {
        if torus.minor.is_finite() && torus.minor > 0.0 {
            candidates.push(2.0 * torus.minor);
        }
    }
    for straight in straights {
        if straight.radius.is_finite() && straight.radius > 0.0 {
            candidates.push(2.0 * straight.radius);
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let first = candidates[0];
    let inconsistent = candidates
        .iter()
        .any(|candidate| (*candidate - first).abs() > first.abs().max(1.0) * 1e-3);
    if inconsistent {
        warnings.push(format!(
            "inconsistent pipe diameters {candidates:?}, using {first}"
        ));
    }
    Some(first)
}

/// Число прочих сущностей-поверхностей (для диагностики).
fn count_other_surfaces(model: &StepModel) -> usize {
    model
        .all
        .iter()
        .filter(|(_, record)| {
            let name = entity_name(record);
            name.ends_with("_SURFACE")
                && name != "CYLINDRICAL_SURFACE"
                && name != "TOROIDAL_SURFACE"
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-6;

    fn opts(mode: StepCurveMode) -> StepImportOptions {
        StepImportOptions {
            connect_tol: GeomTolerance::default(),
            prefer_mode: mode,
        }
    }

    /// Проволочная осевая модель: два пространственных гиба.
    ///
    /// P0(0,0,0) -> P1(100,0,0) -> дуга +90° вокруг +Z (центр (100,50,0),
    /// R=50) -> P2(150,50,0) -> P3(150,130,0) -> дуга +90° вокруг +X
    /// (центр (150,130,50), R=50) -> P4(150,180,50) -> P5(150,180,120).
    const EDGE_MODEL: &str = r#"ISO-10303-21;
HEADER;
FILE_SCHEMA(('TASK3_TEST'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=CARTESIAN_POINT('',(100.,0.,0.));
#3=CARTESIAN_POINT('',(150.,50.,0.));
#4=CARTESIAN_POINT('',(150.,130.,0.));
#5=CARTESIAN_POINT('',(150.,180.,50.));
#6=CARTESIAN_POINT('',(150.,180.,120.));
#7=CARTESIAN_POINT('',(100.,50.,0.));
#8=CARTESIAN_POINT('',(150.,130.,50.));
#9=DIRECTION('',(1.,0.,0.));
#10=DIRECTION('',(0.,0.,1.));
#11=DIRECTION('',(0.,1.,0.));
#12=AXIS2_PLACEMENT_3D('',#7,#10,#9);
#13=AXIS2_PLACEMENT_3D('',#8,#9,#11);
#14=CIRCLE('',#12,50.);
#15=CIRCLE('',#13,50.);
#16=LINE('',#1,#9);
#17=LINE('',#3,#11);
#18=LINE('',#5,#10);
#19=VERTEX_POINT('',#1);
#20=VERTEX_POINT('',#2);
#21=VERTEX_POINT('',#3);
#22=VERTEX_POINT('',#4);
#23=VERTEX_POINT('',#5);
#24=VERTEX_POINT('',#6);
#25=EDGE_CURVE('',#19,#20,#16,.T.);
#26=EDGE_CURVE('',#20,#21,#14,.T.);
#27=EDGE_CURVE('',#21,#22,#17,.T.);
#28=EDGE_CURVE('',#22,#23,#15,.T.);
#29=EDGE_CURVE('',#23,#24,#18,.T.);
ENDSEC;
END-ISO-10303-21;
"#;

    /// Трубочная B-rep модель: цилиндр по +X, отвод-тороид, цилиндр по +Y.
    ///
    /// cyl1: ось (0,0,0)+x̂, R=25, диапазон [0,100];
    /// тороид: центр (100,50,0), нормаль +Z, major=50, minor=25;
    /// cyl2: ось (150,50,0)+ŷ, R=25, диапазон [25,100].
    /// Ожидается: Line(0,0,0 -> 100,0,0), дуга +90° (100,0,0 -> 150,50,0),
    /// Line(150,50,0 -> 150,150,0); суммарная длина 200 + 25π.
    const TUBULAR_MODEL: &str = r#"ISO-10303-21;
HEADER;
FILE_SCHEMA(('TASK3_TEST'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,25.,0.));
#2=CARTESIAN_POINT('',(100.,25.,0.));
#3=CARTESIAN_POINT('',(150.,75.,0.));
#4=CARTESIAN_POINT('',(150.,150.,0.));
#5=CARTESIAN_POINT('',(0.,0.,0.));
#6=CARTESIAN_POINT('',(150.,50.,0.));
#7=CARTESIAN_POINT('',(100.,50.,0.));
#8=DIRECTION('',(1.,0.,0.));
#9=DIRECTION('',(0.,1.,0.));
#10=DIRECTION('',(0.,0.,1.));
#11=AXIS2_PLACEMENT_3D('',#5,#8,#10);
#12=AXIS2_PLACEMENT_3D('',#6,#9,#8);
#13=AXIS2_PLACEMENT_3D('',#7,#10,#8);
#14=CYLINDRICAL_SURFACE('',#11,25.);
#15=CYLINDRICAL_SURFACE('',#12,25.);
#16=TOROIDAL_SURFACE('',#13,50.,25.);
#17=VERTEX_POINT('',#1);
#18=VERTEX_POINT('',#2);
#19=VERTEX_POINT('',#3);
#20=VERTEX_POINT('',#4);
#21=LINE('',#1,#8);
#22=LINE('',#3,#9);
#23=EDGE_CURVE('',#17,#18,#21,.T.);
#24=EDGE_CURVE('',#19,#20,#22,.T.);
#25=EDGE_LOOP('',(#29));
#26=EDGE_LOOP('',(#30));
#27=FACE_BOUND('',#25,.T.);
#28=FACE_BOUND('',#26,.T.);
#29=ORIENTED_EDGE('',*,*,#23,.T.);
#30=ORIENTED_EDGE('',*,*,#24,.T.);
#31=ADVANCED_FACE('',(#27),#14,.T.);
#32=ADVANCED_FACE('',(#28),#15,.T.);
ENDSEC;
END-ISO-10303-21;
"#;

    #[test]
    fn edge_model_extracts_centerline() {
        let result = import_step_centerline(EDGE_MODEL, &opts(StepCurveMode::CenterlineCurves))
            .expect("edge model must import");
        assert_eq!(result.centerline.len(), 5);
        assert_eq!(result.pipe_outer_dia_mm, None);
        assert_eq!(result.entity_count, 29);
        assert!(
            result.warnings.is_empty(),
            "warnings: {:?}",
            result.warnings
        );

        // Первая и последние — прямые; середина — две дуги.
        assert!(matches!(result.centerline[0], CenterlineSegment::Line(_)));
        assert!(matches!(result.centerline[1], CenterlineSegment::Arc(_)));
        assert!(matches!(result.centerline[2], CenterlineSegment::Line(_)));
        assert!(matches!(result.centerline[3], CenterlineSegment::Arc(_)));
        assert!(matches!(result.centerline[4], CenterlineSegment::Line(_)));

        // Суммарная длина: 100 + 50π/2 + 80 + 50π/2 + 70 = 250 + 50π.
        let expected = 250.0 + 50.0 * std::f64::consts::PI;
        let total = crate::centerline::total_developed_length(&result.centerline);
        assert!(
            (total - expected).abs() < 1e-6,
            "total = {total}, expected {expected}"
        );

        // Концы цепочки.
        let start = result.centerline[0].start_point();
        let end = result.centerline[4].end_point();
        assert!((start - Point3::new(0.0, 0.0, 0.0)).norm() < EPS);
        assert!((end - Point3::new(150.0, 180.0, 120.0)).norm() < EPS);
    }

    #[test]
    fn tubular_model_extracts_centerline_and_dia() {
        let result = import_step_centerline(TUBULAR_MODEL, &opts(StepCurveMode::TubularSurfaces))
            .expect("tubular model must import");
        assert_eq!(result.centerline.len(), 3);
        // Наружный диаметр = 2 * minor = 50.
        assert!((result.pipe_outer_dia_mm.unwrap_or_default() - 50.0).abs() < EPS);

        let expected = 200.0 + 25.0 * std::f64::consts::PI;
        let total = crate::centerline::total_developed_length(&result.centerline);
        assert!(
            (total - expected).abs() < 1e-6,
            "total = {total}, expected {expected}"
        );

        // Геометрия: Line(0,0,0 -> 100,0,0), дуга, Line(150,50,0 -> 150,150,0).
        let first = result.centerline[0].as_line().expect("first is Line");
        assert!((first.start - Point3::new(0.0, 0.0, 0.0)).norm() < EPS);
        assert!((first.end - Point3::new(100.0, 0.0, 0.0)).norm() < EPS);
        let arc = result.centerline[1].as_arc().expect("middle is Arc");
        assert!((arc.start - Point3::new(100.0, 0.0, 0.0)).norm() < EPS);
        assert!((arc.end_point() - Point3::new(150.0, 50.0, 0.0)).norm() < 1e-6);
        assert!((arc.sweep_rad - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        let last = result.centerline[2].as_line().expect("last is Line");
        assert!((last.start - Point3::new(150.0, 50.0, 0.0)).norm() < EPS);
        assert!((last.end - Point3::new(150.0, 150.0, 0.0)).norm() < EPS);
    }

    #[test]
    fn auto_mode_falls_back_to_tubular() {
        // В Auto режиме рёберная модель (две несоединённые линии) проваливается,
        // и импорт откатывается на трубочные поверхности с warning.
        let result = import_step_centerline(TUBULAR_MODEL, &opts(StepCurveMode::Auto))
            .expect("auto mode must fall back");
        assert!(
            result.warnings.iter().any(|w| w.contains("fell back")),
            "expected fallback warning, got {:?}",
            result.warnings
        );
        assert_eq!(result.centerline.len(), 3);
        assert!((result.pipe_outer_dia_mm.unwrap_or_default() - 50.0).abs() < EPS);
    }

    #[test]
    fn auto_mode_prefers_edges_when_possible() {
        // Проволочная модель в Auto режиме берётся из рёбер (без отката).
        let result = import_step_centerline(EDGE_MODEL, &opts(StepCurveMode::Auto))
            .expect("edge model must import in auto mode");
        assert!(
            !result.warnings.iter().any(|w| w.contains("fell back")),
            "unexpected fallback: {:?}",
            result.warnings
        );
        assert_eq!(result.centerline.len(), 5);
    }

    #[test]
    fn nurbs_edge_gives_explicit_error() {
        // EDGE_CURVE поверх B_SPLINE в явном режиме рёбер — явная ошибка.
        let nurbs_entity =
            "#30=B_SPLINE_CURVE_WITH_KNOTS('',3,(#1,#2,#3,#4),(0.,0.,1.,1.),.UNSPECIFIED.,.F.,.F.);\n";
        let nurbs_edge = "#31=EDGE_CURVE('',#19,#20,#30,.T.);\n";
        let (before, after) = EDGE_MODEL.rsplit_once("ENDSEC;").expect("ENDSEC present");
        let text = format!("{before}{nurbs_entity}{nurbs_edge}ENDSEC;{after}");
        match import_step_centerline(&text, &opts(StepCurveMode::CenterlineCurves)) {
            Err(GeomError::UnsupportedStepGeometry { entity }) => {
                assert!(entity.contains("B_SPLINE"), "entity = {entity}");
            }
            other => panic!("expected UnsupportedStepGeometry, got {other:?}"),
        }
    }

    #[test]
    fn empty_data_section_has_no_centerline() {
        let text = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('TASK3_TEST'));\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n";
        match import_step_centerline(text, &opts(StepCurveMode::Auto)) {
            Err(GeomError::StepNoCenterline) => {}
            other => panic!("expected StepNoCenterline, got {other:?}"),
        }
    }

    #[test]
    fn garbage_text_gives_parse_error() {
        match import_step_centerline("NOT A STEP FILE AT ALL", &opts(StepCurveMode::Auto)) {
            Err(GeomError::StepParse { .. }) => {}
            other => panic!("expected StepParse, got {other:?}"),
        }
    }

    #[test]
    fn missing_file_gives_io_error() {
        let path = std::path::Path::new("/tmp/opencode/cnc-geom-definitely-missing.stp");
        match import_step_centerline_file(path, &opts(StepCurveMode::Auto)) {
            Err(GeomError::Io { path: p, .. }) => {
                assert_eq!(p.as_deref(), Some(path));
            }
            other => panic!("expected Io, got {other:?}"),
        }
    }

    #[test]
    fn file_round_trip_via_temp_file() {
        let path = std::path::Path::new("/tmp/opencode/cnc-geom-task3-test.stp");
        std::fs::write(path, EDGE_MODEL).expect("write temp step file");
        let result =
            import_step_centerline_file(path, &opts(StepCurveMode::Auto)).expect("import file");
        std::fs::remove_file(path).ok();
        assert_eq!(result.centerline.len(), 5);
    }
}
