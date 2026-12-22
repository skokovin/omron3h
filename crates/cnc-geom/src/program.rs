//! Прямой перевод `Centerline → BukumStep[]` (строго `Büküm` + `End`) и
//! построение 3D-превью трубы `PipePreview` из `BukumStep[]`.
//!
//! Правила `AGENTS.md`: вся кинематика — через `nalgebra`
//! ([`Rotation3`], [`Point3`], [`Unit`]); `#![forbid(unsafe_code)]`; без паник.
//!
//! ## Соглашения системы координат превью
//! - труба стартует в начале координат, начальное направление обхода —
//!   локальная ось **+X** (`rotation * Vector3::x()`);
//! - гиb (`Bukum`) поворачивает трубу вокруг локальной оси **+Y** (дуга лежит
//!   в плоскости XZ, положительный угол уходит в `−Z`);
//! - `rotation` (döndürme, col 3) — крен вокруг оси самой трубы (локальный
//!   **+X**): у `Bukum` применяется дискретно после дуги, у `Rolling` —
//!   пред-крен + плавный `smoothstep`-набор `rotation_angle` (col 7) по дуге;
//! - [`BendDirection::Left`] (`Sol Büküm`) — зеркальное отражение готовой
//!   3D-геометрии по оси Z (`z -> -z`); исходные `BukumStep` не меняются.

use cnc_model::{BukumStep, SettingsView, StepOp, BUKUM_ROWS};
use nalgebra::{Point3, Rotation3, Unit, Vector3};

use crate::centerline::{total_developed_length, BendDirection, CenterlineSegment, GeomTolerance};
use crate::error::GeomError;

/// Число kalıp, для которые заданы диаметры в `Settings[9][1..=4]`.
const MOULD_COUNT: usize = 4;
/// Ограничение числа шагов дуги в превью (защита от гигантских полилиний).
const MAX_ARC_POINTS: usize = 100_000;
/// Минимальная норма вектора при конструировании `Unit` (`nalgebra`).
const UNIT_MIN_NORM: f64 = 1e-12;

/// Минимальная длина `End`-хвоста в превью (мм): короче — хвост пропускается.
/// Col 2 строки `End` — итоговая длина трубы (`ToplamBoruBoyu`,
/// `docs/VB_PROTOCOL_MAP.md` §4), поэтому превью дорисовывает только
/// остаток `total_length - уже пройденная длина`.
const END_TAIL_MIN_MM: f64 = 0.5;

/// Опции перевода осевой линии в `BukumStep[]`.
#[derive(Debug, Clone, PartialEq)]
pub struct BukumConvertOptions {
    /// Номер kalıp по умолчанию (`1..=4`), если радиус дуги не подошёл ни к
    /// одной матрице в допуске `mould_clr_tol_mm`.
    pub default_mould_no: u8,
    /// Допуск подбора kalıp по радиусу гиба (мм): `|dia/2 − clr| <= tol`.
    pub mould_clr_tol_mm: f64,
    /// Допуски соединения/коллинеарности осевой линии (используются при
    /// предварительной сшивке, если Segments не сшиты).
    pub connect_tol: GeomTolerance,
}

impl Default for BukumConvertOptions {
    fn default() -> Self {
        Self {
            default_mould_no: 1,
            mould_clr_tol_mm: 1.0,
            connect_tol: GeomTolerance::default(),
        }
    }
}

/// Подбор номера kalıp (`1..=4`) под радиус гиба `clr_mm`: матрица suitable,
/// если её диаметр `settings.mould_dias()[mould - 1] > 0` и
/// `|dia / 2 − clr_mm| <= tol_mm`. Возвращает первый подходящий.
#[must_use]
pub fn match_mould_for_clr(clr_mm: f64, settings: &SettingsView, tol_mm: f64) -> Option<u8> {
    if !clr_mm.is_finite() || clr_mm <= 0.0 {
        return None;
    }
    let tol = if tol_mm.is_finite() && tol_mm >= 0.0 {
        tol_mm
    } else {
        0.0
    };
    settings
        .mould_dias()
        .iter()
        .enumerate()
        .filter(|&(_, dia)| dia.is_finite() && *dia > 0.0)
        .find(|&(_, dia)| ((*dia / 2.0) - clr_mm).abs() <= tol)
        .map(|(index, _)| (index + 1) as u8)
}

/// Прямой перевод осевой линии в программу `BukumData`: **СТРОГО**
/// `StepOp::Bukum` (по одной на каждый `Arc`) + завершающий `StepOp::End`.
/// `Rolling`/`Delme` из STEP не генерируются (они остаются ручными).
///
/// Требуемая структура линии: первый и последний сегменты — `Line`, между
/// дугами — хотя бы один `Line` (подача гиба = длина `Line` перед дугой).
/// Для каждого гиба вычисляются: `feed` (подача), `rotation` (поворот между
/// плоскостями последовательных гиба в `(-180, 180]` через
/// `atan2`/`dot`/`cross` нормалей), `bend_angle` (угол дуги) и `mould_no`
/// (подбор по радиусу дуги либо `opts.default_mould_no`).
///
/// # Errors
/// [`GeomError::EmptyCenterline`], [`GeomError::InvalidStructure`] (нарушена
/// структура линии), [`GeomError::InvalidRadius`]/[`GeomError::InvalidAngle`]/
/// [`GeomError::InvalidFeed`] (невалидные параметры дуг/отрезков),
/// [`GeomError::InvalidMouldNo`], [`GeomError::RowLimitExceeded`]
/// (число строк > [`BUKUM_ROWS`]).
pub fn centerline_to_bukum_steps(
    segments: &[CenterlineSegment],
    settings: &SettingsView,
    opts: &BukumConvertOptions,
) -> Result<Vec<BukumStep>, GeomError> {
    if opts.default_mould_no == 0 || opts.default_mould_no > MOULD_COUNT as u8 {
        return Err(GeomError::InvalidMouldNo {
            mould_no: f64::from(opts.default_mould_no),
        });
    }
    if !opts.mould_clr_tol_mm.is_finite() || opts.mould_clr_tol_mm < 0.0 {
        return Err(GeomError::InvalidStructure {
            message: format!(
                "mould_clr_tol_mm must be finite >= 0, got {}",
                opts.mould_clr_tol_mm
            ),
        });
    }
    if segments.is_empty() {
        return Err(GeomError::EmptyCenterline);
    }

    let mut steps: Vec<BukumStep> = Vec::new();
    let mut pending_feed = 0.0;
    let mut last_line_dir: Option<Vector3<f64>> = None;
    let mut prev_axis: Option<Unit<Vector3<f64>>> = None;
    let mut prev_was_arc = false;

    for (index, segment) in segments.iter().enumerate() {
        match segment {
            CenterlineSegment::Line(line) => {
                let length = line.length();
                if !length.is_finite() || length < 0.0 {
                    return Err(GeomError::InvalidFeed { feed: length });
                }
                pending_feed += length;
                last_line_dir = Some(line.end_tangent());
                prev_was_arc = false;
            }
            CenterlineSegment::Arc(arc) => {
                if index > 0 && prev_was_arc {
                    return Err(GeomError::InvalidStructure {
                        message: format!(
                            "segment {index}: consecutive arcs without a line in between"
                        ),
                    });
                }
                let travel = last_line_dir.ok_or_else(|| GeomError::InvalidStructure {
                    message: format!("segment {index}: arc has no preceding line"),
                })?;
                arc.validate()?;
                let rotation_deg = match prev_axis {
                    None => 0.0,
                    Some(previous) => rotation_between_planes(&previous, &arc.axis, &travel)?,
                };
                let feed = pending_feed;
                if !feed.is_finite() || feed < 0.0 {
                    return Err(GeomError::InvalidFeed { feed });
                }
                let mould_no = match_mould_for_clr(arc.radius, settings, opts.mould_clr_tol_mm)
                    .unwrap_or(opts.default_mould_no);
                steps.push(BukumStep {
                    op: StepOp::Bukum {
                        mould_no: f64::from(mould_no),
                        feed,
                        rotation: rotation_deg,
                        bend_angle: arc.sweep_deg(),
                        springback_angle: 0.0,
                        col6_aux: 0.0,
                        speeds: [0.0; 9],
                        reserved: [0.0; 4],
                    },
                    durma: false,
                    raw_opcode_extra: 0.0,
                });
                prev_axis = Some(arc.axis);
                pending_feed = 0.0;
                prev_was_arc = true;
            }
        }
    }

    if prev_was_arc {
        return Err(GeomError::InvalidStructure {
            message: "centerline must end with a line segment".to_string(),
        });
    }

    steps.push(BukumStep {
        op: StepOp::End {
            mould_no: f64::from(opts.default_mould_no),
            total_length: total_developed_length(segments),
            raw_rest: [0.0; 17],
        },
        durma: false,
        raw_opcode_extra: 0.0,
    });

    if steps.len() > BUKUM_ROWS {
        return Err(GeomError::RowLimitExceeded {
            count: steps.len(),
            limit: BUKUM_ROWS,
        });
    }
    Ok(steps)
}

/// Знаковый поворот между плоскостями двух последовательных гиба (градусы,
/// `(-180, 180]`): угол вокруг направления обхода `travel`, переводящий
/// нормаль `previous` в нормаль `next`.
fn rotation_between_planes(
    previous: &Unit<Vector3<f64>>,
    next: &Unit<Vector3<f64>>,
    travel: &Vector3<f64>,
) -> Result<f64, GeomError> {
    let previous = previous.into_inner();
    let next = next.into_inner();
    let travel = normalize_or_x(travel);
    let sine = previous.cross(&next).dot(&travel);
    let cosine = previous.dot(&next);
    let mut angle_deg = sine.atan2(cosine).to_degrees();
    // atan2 может вернуть ровно -180 при (-0.0, отрицательном) — нормализуем
    // в диапазон (-180, 180].
    if angle_deg <= -180.0 {
        angle_deg = 180.0;
    }
    if !angle_deg.is_finite() {
        return Err(GeomError::InvalidAngle {
            angle_deg: f64::NAN,
        });
    }
    Ok(angle_deg)
}

/// Нормализация вектора с защитой от нулевой нормы.
fn normalize_or_x(vector: &Vector3<f64>) -> Vector3<f64> {
    let norm = vector.norm();
    if norm > f64::EPSILON && norm.is_finite() {
        vector / norm
    } else {
        Vector3::x()
    }
}

/// Опции построения 3D-превью.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewOptions {
    /// Учитывать `springback_angle` (esneme alma) при построении дуг `Bukum`.
    pub include_springback: bool,
    /// Максимальный шаг дискретизации дуг (градусов).
    pub max_step_deg: f64,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            include_springback: false,
            max_step_deg: 5.0,
        }
    }
}

/// Вид сегмента превью.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewOpKind {
    /// Дуга гиба (`StepOp::Bukum`).
    Bukum,
    /// Прямой подвод + дуга rolling (`StepOp::Rolling`).
    Rolling,
    /// Позиционный маркер сверления (`StepOp::Delme`).
    DelmeMarker,
    /// Позиционный маркер специальной операции (`StepOp::Special`).
    SpecialMarker,
    /// Прямой хвост после `End` (`StepOp::End`).
    EndTail,
}

/// Сегмент 3D-превью: полилиния в мировых координатах.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewSegment {
    /// Индекс строки `BukumData`, породившей сегмент.
    pub step_index: usize,
    /// Вид операции.
    pub kind: PreviewOpKind,
    /// Полилиния (>= 1 точка; маркеры — одна точка).
    pub geometry: Vec<Point3<f64>>,
}

/// Готовое 3D-превью трубы для визуализации в `cnc-hmi`.
#[derive(Debug, Clone, PartialEq)]
pub struct PipePreview {
    /// Сегменты превью (в порядке следования строк).
    pub segments: Vec<PreviewSegment>,
    /// Суммарная длина полилиний превью (мм).
    pub total_length_mm: f64,
    /// Минимум габаритного boxes по всем точкам.
    pub bounds_min: Point3<f64>,
    /// Максимум габаритного boxes по всем точкам.
    pub bounds_max: Point3<f64>,
    /// Предупреждения (пропущенные/деградировавшие шаги), без паник.
    pub warnings: Vec<String>,
}

/// [`bukum_steps_to_preview_with_options`] с [`PreviewOptions::default`].
#[must_use]
pub fn bukum_steps_to_preview(
    steps: &[BukumStep],
    settings: &SettingsView,
    direction: BendDirection,
) -> PipePreview {
    bukum_steps_to_preview_with_options(steps, settings, direction, &PreviewOptions::default())
}

/// Построение 3D-превью из `BukumStep[]`: кинематика через `nalgebra`
/// ([`Rotation3`]), `Bukum` — дуга по `settings[9][mould]/2`, `Rolling` —
/// подвод `feed` + дуга по `arc_length`/`dia1` со `smoothstep`-входом,
/// `Delme`/`Special` — позиционные маркеры, `End` — дорисовка остатка
/// итоговой длины (`ToplamBoruBoyu`, col 2).
/// [`BendDirection::Left`] (`Sol Büküm`) отражает готовую геометрию по оси Z
/// (исходные шаги не меняются).
#[must_use]
pub fn bukum_steps_to_preview_with_options(
    steps: &[BukumStep],
    settings: &SettingsView,
    direction: BendDirection,
    opts: &PreviewOptions,
) -> PipePreview {
    let mut builder = PreviewBuilder {
        settings: *settings,
        opts,
        pos: Point3::origin(),
        rot: Rotation3::identity(),
        drawn: 0.0,
        segments: Vec::new(),
        warnings: Vec::new(),
    };
    for (index, step) in steps.iter().enumerate() {
        builder.push_step(index, step);
    }
    builder.finish(direction)
}

/// Пошаговый строитель превью (позиция + ориентация трубы).
struct PreviewBuilder<'a> {
    settings: SettingsView<'a>,
    opts: &'a PreviewOptions,
    pos: Point3<f64>,
    rot: Rotation3<f64>,
    /// Суммарная длина уже построенной полилинии (мм) — для расчёта
    /// остатка `End`-хвоста.
    drawn: f64,
    segments: Vec<PreviewSegment>,
    warnings: Vec<String>,
}

impl<'a> PreviewBuilder<'a> {
    fn push_step(&mut self, index: usize, step: &BukumStep) {
        match &step.op {
            StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                springback_angle,
                ..
            } => self.push_bukum(
                index,
                *mould_no,
                *feed,
                *rotation,
                *bend_angle,
                *springback_angle,
            ),
            StepOp::Rolling {
                feed,
                rotation,
                arc_length,
                rotation_angle,
                dia1,
                ..
            } => self.push_rolling(index, *feed, *rotation, *arc_length, *rotation_angle, *dia1),
            StepOp::Delme { .. } => self.push_marker(index, PreviewOpKind::DelmeMarker),
            StepOp::Special { .. } => self.push_marker(index, PreviewOpKind::SpecialMarker),
            StepOp::End { total_length, .. } => self.push_end(index, *total_length),
            StepOp::NoOp | StepOp::EmptyOrUnknown { .. } => self.warnings.push(format!(
                "step {index}: op {} has no preview geometry",
                step.op_code()
            )),
        }
    }

    /// `Bukum`: прямой подвод `feed` + дуга гиба; крен `rotation` вокруг оси
    /// трубы после дуги. При неизвестном/нулевом диаметре kalıp дуга
    /// заменяется угловым поворотом (warning).
    fn push_bukum(
        &mut self,
        index: usize,
        mould_no: f64,
        feed: f64,
        rotation: f64,
        bend_angle: f64,
        springback_angle: f64,
    ) {
        let angle_deg = bend_angle
            + if self.opts.include_springback {
                springback_angle
            } else {
                0.0
            };
        let mut geometry = vec![self.pos];
        self.push_straight(&mut geometry, feed, "bukum feed");

        if let Some(radius) = self.mould_radius(index, mould_no) {
            let angle_rad = angle_deg.to_radians();
            let steps = arc_point_count(angle_deg.abs(), self.opts.max_step_deg);
            let mut previous_local = Vector3::zeros();
            for i in 1..=steps {
                let phi = angle_rad * (i as f64) / (steps as f64);
                let local = Vector3::new(radius * phi.sin(), 0.0, radius * (phi.cos() - 1.0));
                // Кадр во время дуги неизменен, поэтому хорда в мировых
                // координатах равна хорде в локальных.
                self.drawn += (local - previous_local).norm();
                previous_local = local;
                geometry.push(self.pos + self.rot * local);
            }
        }
        // Позиция трубы — на конец построенной дуги (или на конец пода,
        // если гиb нарисован угловым).
        if let Some(last_point) = geometry.last().copied() {
            self.pos = last_point;
        }
        // Без радиуса (неизвестный kalıp) дуга не рисуется: гиb остаётся
        // угловым (warning уже добавлен в `mould_radius`).

        self.rot = self.rot
            * rot_axis(Vector3::y(), angle_deg.to_radians())
            * rot_axis(Vector3::x(), rotation.to_radians());
        self.segments.push(PreviewSegment {
            step_index: index,
            kind: PreviewOpKind::Bukum,
            geometry,
        });
    }

    /// `Rolling`: прямой подвод `feed`, пред-крен `rotation`, затем дуга по
    /// `arc_length`/`dia1` с плавным `smoothstep`-набором `rotation_angle`
    /// (col 7). При `dia1 <= 0` дуга заменяется прямым участком (warning).
    #[allow(clippy::too_many_arguments)]
    fn push_rolling(
        &mut self,
        index: usize,
        feed: f64,
        rotation: f64,
        arc_length: f64,
        rotation_angle: f64,
        dia1: f64,
    ) {
        let mut geometry = vec![self.pos];
        self.push_straight(&mut geometry, feed, "rolling feed");
        // Пред-крен (döndürme, col 3) вокруг оси трубы.
        self.rot *= rot_axis(Vector3::x(), rotation.to_radians());

        if dia1.is_finite() && dia1 > 0.0 && arc_length.is_finite() && arc_length != 0.0 {
            let radius = dia1 / 2.0;
            let sweep_rad = arc_length / radius;
            let roll_total = rotation_angle.to_radians();
            let steps = arc_point_count(sweep_rad.to_degrees().abs(), self.opts.max_step_deg);
            let mut frame = self.rot;
            let mut previous_roll = 0.0;
            for i in 1..=steps {
                let delta_phi = sweep_rad / (steps as f64);
                let t = (i as f64) / (steps as f64);
                let roll = roll_total * smoothstep(t);
                let delta_roll = roll - previous_roll;
                previous_roll = roll;
                // Точная хорда поддуги в кадре начала шага (для чистой дуги
                // схема точна; крен даёт величину выше первого порядка).
                let chord = Vector3::new(
                    radius * delta_phi.sin(),
                    0.0,
                    radius * (delta_phi.cos() - 1.0),
                );
                self.drawn += chord.norm();
                self.pos += frame * chord;
                frame =
                    frame * rot_axis(Vector3::y(), delta_phi) * rot_axis(Vector3::x(), delta_roll);
                geometry.push(self.pos);
            }
            self.rot = frame;
        } else {
            self.warnings.push(format!(
                "step {index}: rolling dia1/arc_length invalid ({dia1}/{arc_length}), arc replaced by a straight"
            ));
            let travel = self.rot * Vector3::x();
            self.pos += travel * arc_length;
            self.drawn += arc_length;
            geometry.push(self.pos);
        }

        self.segments.push(PreviewSegment {
            step_index: index,
            kind: PreviewOpKind::Rolling,
            geometry,
        });
    }

    /// `Delme`/`Special`: позиционный маркер без ломки общей оси (кадр не
    /// меняется).
    fn push_marker(&mut self, index: usize, kind: PreviewOpKind) {
        self.segments.push(PreviewSegment {
            step_index: index,
            kind,
            geometry: vec![self.pos],
        });
    }

    /// `End`: дорисовка остатка итоговой длины. Col 2 — `ToplamBoruBoyu`
    /// (итоговая длина трубы), поэтому хвост равен
    /// `total_length - уже пройденная длина`, если остаток значителен.
    fn push_end(&mut self, index: usize, total_length: f64) {
        if !total_length.is_finite() || total_length <= 0.0 {
            self.warnings.push(format!(
                "step {index}: End total_length {total_length} is not > 0, tail skipped"
            ));
            return;
        }
        let remaining = total_length - self.drawn;
        if remaining <= END_TAIL_MIN_MM {
            // Программа уже покрывает итоговую длину (хвост не нужен).
            return;
        }
        let start = self.pos;
        let end = start + self.rot * (remaining * Vector3::x());
        self.pos = end;
        self.drawn += remaining;
        self.segments.push(PreviewSegment {
            step_index: index,
            kind: PreviewOpKind::EndTail,
            geometry: vec![start, end],
        });
    }

    /// Прямой участок длины `feed` вдоль текущего направления (при
    /// `feed > 0`); обновляет `self.pos`.
    fn push_straight(&mut self, geometry: &mut Vec<Point3<f64>>, feed: f64, context: &str) {
        if !feed.is_finite() || feed < 0.0 {
            self.warnings
                .push(format!("invalid {context}: {feed} (skipped)"));
            return;
        }
        if feed == 0.0 {
            return;
        }
        let end = self.pos + self.rot * (feed * Vector3::x());
        geometry.push(end);
        self.pos = end;
        self.drawn += feed;
    }

    /// Радиус дуги гиба по kalıp: `settings[9][mould_no] / 2` при
    /// `mould_no ∈ 1..=4` и положительном диаметре; иначе `None` + warning.
    fn mould_radius(&mut self, index: usize, mould_no: f64) -> Option<f64> {
        if !mould_no.is_finite()
            || mould_no.fract() != 0.0
            || !(1.0..=MOULD_COUNT as f64).contains(&mould_no)
        {
            self.warnings.push(format!(
                "step {index}: bukum mould_no {mould_no} out of range 1..={MOULD_COUNT}, bend drawn as a corner"
            ));
            return None;
        }
        let diameter = self.settings.mould_dias()[(mould_no as usize) - 1];
        if !diameter.is_finite() || diameter <= 0.0 {
            self.warnings.push(format!(
                "step {index}: mould {mould_no} diameter not set ({diameter}), bend drawn as a corner"
            ));
            return None;
        }
        Some(diameter / 2.0)
    }

    /// Финализация: зеркало для `Left`, габариты, суммарная длина.
    fn finish(mut self, direction: BendDirection) -> PipePreview {
        let mirror = direction == BendDirection::Left;
        let mut bounds_min = Point3::origin();
        let mut bounds_max = Point3::origin();
        let mut total_length_mm = 0.0;
        let mut have_points = false;

        for segment in &mut self.segments {
            if mirror {
                for point in &mut segment.geometry {
                    *point = Point3::new(point.x, point.y, -point.z);
                }
            }
            for (i, point) in segment.geometry.iter().enumerate() {
                if !have_points {
                    bounds_min = *point;
                    bounds_max = *point;
                    have_points = true;
                } else {
                    bounds_min.x = bounds_min.x.min(point.x);
                    bounds_min.y = bounds_min.y.min(point.y);
                    bounds_min.z = bounds_min.z.min(point.z);
                    bounds_max.x = bounds_max.x.max(point.x);
                    bounds_max.y = bounds_max.y.max(point.y);
                    bounds_max.z = bounds_max.z.max(point.z);
                }
                if i > 0 {
                    total_length_mm += (point - segment.geometry[i - 1]).norm();
                }
            }
        }
        if !have_points {
            self.warnings.push("preview has no geometry".to_string());
        }

        PipePreview {
            segments: self.segments,
            total_length_mm,
            bounds_min,
            bounds_max,
            warnings: self.warnings,
        }
    }
}

/// Число точек дуги: `max(2, ceil(|angle_deg| / max_step_deg))`, с cap.
fn arc_point_count(angle_abs_deg: f64, max_step_deg: f64) -> usize {
    let max_step = if max_step_deg.is_finite() && max_step_deg > 0.0 {
        max_step_deg
    } else {
        5.0
    };
    let steps = (angle_abs_deg / max_step).ceil();
    if !steps.is_finite() || steps > MAX_ARC_POINTS as f64 {
        return MAX_ARC_POINTS;
    }
    (steps as usize).clamp(2, MAX_ARC_POINTS)
}

/// Плавная ступенька `3t² − 2t³` на `[0, 1]` (монотонна, без NaN).
#[must_use]
pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Поворот вокруг оси (единичный вектор должен быть нормализован;
/// `try_new` для базисных векторов не падает — fallback: единичный поворот).
fn rot_axis(axis: Vector3<f64>, angle_rad: f64) -> Rotation3<f64> {
    match Unit::try_new(axis, UNIT_MIN_NORM) {
        Some(unit) => Rotation3::from_axis_angle(&unit, angle_rad),
        None => Rotation3::identity(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::centerline::{Arc, Line};
    use cnc_model::{SETTINGS_COLS, SETTINGS_ROWS};

    const EPS: f64 = 1e-9;

    fn pt(x: f64, y: f64, z: f64) -> Point3<f64> {
        Point3::new(x, y, z)
    }

    fn dist(a: Point3<f64>, b: Point3<f64>) -> f64 {
        (a - b).norm()
    }

    fn unit(axis: [f64; 3]) -> Unit<Vector3<f64>> {
        Unit::try_new(Vector3::new(axis[0], axis[1], axis[2]), UNIT_MIN_NORM).unwrap()
    }

    /// `Settings`: диаметр трубы 25, kalıp 1..3 = {100, 160, 80} (clr 50/80/40),
    /// kalıp 4 не задан (0).
    fn settings_rows() -> [[f64; SETTINGS_COLS]; SETTINGS_ROWS] {
        let mut rows = [[0.0; SETTINGS_COLS]; SETTINGS_ROWS];
        rows[9][0] = 25.0;
        rows[9][1] = 100.0;
        rows[9][2] = 160.0;
        rows[9][3] = 80.0;
        rows[9][4] = 0.0;
        rows
    }

    fn bukum(
        mould_no: f64,
        feed: f64,
        rotation: f64,
        bend_angle: f64,
        springback: f64,
    ) -> BukumStep {
        BukumStep {
            op: StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                springback_angle: springback,
                col6_aux: 0.0,
                speeds: [0.0; 9],
                reserved: [0.0; 4],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        }
    }

    fn end_step(total_length: f64) -> BukumStep {
        BukumStep {
            op: StepOp::End {
                mould_no: 1.0,
                total_length,
                raw_rest: [0.0; 17],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        }
    }

    /// «Черепаха» для сборки осевой линии с непрерывными касательными.
    struct Turtle {
        pos: Point3<f64>,
        dir: Vector3<f64>,
        segments: Vec<CenterlineSegment>,
    }

    impl Turtle {
        fn new() -> Self {
            Self {
                pos: pt(0.0, 0.0, 0.0),
                dir: Vector3::x(),
                segments: Vec::new(),
            }
        }

        fn feed(&mut self, len: f64) {
            let end = self.pos + self.dir * len;
            self.segments.push(CenterlineSegment::Line(Line {
                start: self.pos,
                end,
            }));
            self.pos = end;
        }

        /// Гиb вокруг оси `axis` на `sweep_deg` градусов радиусом `radius`
        /// (входное направление остаётся касательной дуги).
        fn bend(&mut self, axis: [f64; 3], sweep_deg: f64, radius: f64) {
            let axis_unit = unit(axis);
            // x̂ = dir × axis: тогда касание в начале дуги axis × x̂ == dir.
            let x_hat = self.dir.cross(&axis_unit.into_inner());
            assert!(
                x_hat.norm() > 1e-9,
                "bend axis must be perpendicular to travel direction"
            );
            let x_hat = x_hat / x_hat.norm();
            let center = self.pos - x_hat * radius;
            let arc =
                Arc::new(center, axis_unit, self.pos, radius, sweep_deg.to_radians()).unwrap();
            self.segments.push(CenterlineSegment::Arc(arc));
            self.pos = arc.end_point();
            self.dir = arc.end_tangent();
        }
    }

    #[test]
    fn smoothstep_boundaries_and_monotonicity() {
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert!((smoothstep(0.5) - 0.5).abs() < EPS);
        // За пределами отрезка — clamp.
        assert_eq!(smoothstep(-1.0), 0.0);
        assert_eq!(smoothstep(2.0), 1.0);
        // Монотонность на [0, 1].
        let mut previous = 0.0;
        for i in 1..=100 {
            let value = smoothstep(i as f64 / 100.0);
            assert!(value >= previous - EPS);
            assert!(value.is_finite());
            previous = value;
        }
    }

    #[test]
    fn match_mould_picks_by_clearance() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        assert_eq!(match_mould_for_clr(50.0, &settings, 1.0), Some(1));
        // 79.5 в допуске 1.0 от 80 (kalıp 2).
        assert_eq!(match_mould_for_clr(79.5, &settings, 1.0), Some(2));
        assert_eq!(match_mould_for_clr(40.0, &settings, 0.1), Some(3));
        // kalıp 4 с нулевым диаметром пропускается; 41 вне допуска kalıp 3.
        assert_eq!(match_mould_for_clr(41.0, &settings, 0.1), None);
        assert_eq!(match_mould_for_clr(0.0, &settings, 1.0), None);
        assert_eq!(match_mould_for_clr(-5.0, &settings, 1.0), None);
        assert_eq!(match_mould_for_clr(f64::NAN, &settings, 1.0), None);
    }

    #[test]
    fn single_bend_round_trip() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let mut turtle = Turtle::new();
        turtle.feed(100.0);
        turtle.bend([0.0, 0.0, 1.0], 90.0, 50.0);
        turtle.feed(80.0);

        let opts = BukumConvertOptions::default();
        let steps = centerline_to_bukum_steps(&turtle.segments, &settings, &opts).unwrap();
        assert_eq!(steps.len(), 2);
        match &steps[0].op {
            StepOp::Bukum {
                mould_no,
                feed,
                rotation,
                bend_angle,
                ..
            } => {
                assert_eq!(*mould_no, 1.0);
                assert_eq!(*feed, 100.0);
                assert_eq!(*rotation, 0.0);
                assert!((bend_angle - 90.0).abs() < EPS);
            }
            other => panic!("expected Bukum, got {other:?}"),
        }
        let expected_total = 180.0 + 50.0 * std::f64::consts::FRAC_PI_2;
        match &steps[1].op {
            StepOp::End { total_length, .. } => {
                assert!((total_length - expected_total).abs() < EPS);
            }
            other => panic!("expected End, got {other:?}"),
        }

        // Превью: полилиния конечна, конец совпадает с аналитикой.
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert!(
            preview.warnings.is_empty(),
            "warnings: {:?}",
            preview.warnings
        );
        assert_eq!(preview.segments.len(), 2);
        assert_eq!(preview.segments[0].kind, PreviewOpKind::Bukum);
        assert_eq!(preview.segments[1].kind, PreviewOpKind::EndTail);
        // Аналитический конец: гиb вокруг локальной +Y, хвост уходит в −Z:
        // (100,0,0) -> дуга -> (150,0,-50) -> хвост 80 -> (150,0,-130).
        let last = preview.segments[1].geometry.last().unwrap();
        assert!(dist(*last, pt(150.0, 0.0, -130.0)) < 0.5);
        // Длина полилинии ≈ точной (хордовая погрешность дискретизации).
        assert!((preview.total_length_mm - expected_total).abs() < expected_total * 1e-3);
        assert!(preview.bounds_min.x <= preview.bounds_max.x);
        assert!(preview.bounds_min.y <= preview.bounds_max.y);
        assert!(preview.bounds_min.z <= preview.bounds_max.z);
    }

    #[test]
    fn z_shaped_planar_pipe_rotations() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let mut turtle = Turtle::new();
        turtle.feed(100.0);
        turtle.bend([0.0, 0.0, 1.0], 90.0, 50.0); // +X -> +Y
        turtle.feed(80.0);
        turtle.bend([0.0, 0.0, -1.0], 90.0, 50.0); // +Y -> +X, нормаль перевёрнута
        turtle.feed(80.0);

        let opts = BukumConvertOptions::default();
        let steps = centerline_to_bukum_steps(&turtle.segments, &settings, &opts).unwrap();
        assert_eq!(steps.len(), 3);
        let (rotation0, rotation1) = match (&steps[0].op, &steps[1].op) {
            (StepOp::Bukum { rotation: r0, .. }, StepOp::Bukum { rotation: r1, .. }) => (*r0, *r1),
            other => panic!("expected two Bukum steps, got {other:?}"),
        };
        // Параллельные плоскости гиба: 0° и 180° (нормали сонаправлены/противоположны).
        assert!(rotation0.abs() < EPS);
        assert!((rotation1.abs() - 180.0).abs() < EPS);
        assert!(rotation1 > -180.0 && rotation1 <= 180.0);
    }

    #[test]
    fn spatial_3d_pipe_bends() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let mut turtle = Turtle::new();
        turtle.feed(100.0);
        turtle.bend([0.0, 0.0, 1.0], 90.0, 50.0); // +90 вокруг +Z
        turtle.feed(80.0);
        turtle.bend([1.0, 0.0, 0.0], -135.0, 50.0); // -135 вокруг +X
        turtle.feed(80.0);
        turtle.bend([0.0, 1.0, 0.0], 45.0, 40.0); // +45 вокруг +Y
        turtle.feed(60.0);

        let opts = BukumConvertOptions::default();
        let steps = centerline_to_bukum_steps(&turtle.segments, &settings, &opts).unwrap();
        assert_eq!(steps.len(), 4);

        let mut bends: Vec<(f64, f64, f64, f64)> = Vec::new(); // (mould, feed, angle, rotation)
        for step in &steps[..3] {
            match &step.op {
                StepOp::Bukum {
                    mould_no,
                    feed,
                    bend_angle,
                    rotation,
                    ..
                } => bends.push((*mould_no, *feed, *bend_angle, *rotation)),
                other => panic!("expected Bukum, got {other:?}"),
            }
        }
        // Подбор kalıp по радиусу: 50 -> 1 (dia 100), 40 -> 3 (dia 80).
        assert_eq!(bends[0].0, 1.0);
        assert_eq!(bends[1].0, 1.0);
        assert_eq!(bends[2].0, 3.0);
        // Подачи — длины отрезков перед дугами.
        assert_eq!(bends[0].1, 100.0);
        assert_eq!(bends[1].1, 80.0);
        assert_eq!(bends[2].1, 80.0);
        // Углы гиба.
        assert!((bends[0].2 - 90.0).abs() < EPS);
        assert!((bends[1].2 + 135.0).abs() < EPS);
        assert!((bends[2].2 - 45.0).abs() < EPS);
        // Повороты: первый гиb = 0; далее +90 (+Z->+X) и -90 (+X->+Y при
        // направлении обхода с отрицательной Z-составляющей).
        assert!(bends[0].3.abs() < EPS);
        assert!((bends[1].3 - 90.0).abs() < EPS);
        assert!((bends[2].3 + 90.0).abs() < EPS);

        let arc_length = 50.0 * 90.0f64.to_radians()
            + 50.0 * 135.0f64.to_radians()
            + 40.0 * 45.0f64.to_radians();
        let expected = 320.0 + arc_length;
        match &steps[3].op {
            StepOp::End { total_length, .. } => {
                assert!((total_length - expected).abs() < EPS);
            }
            other => panic!("expected End, got {other:?}"),
        }

        // Полное превью пространственной трубы — без warning и без NaN.
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert!(preview.warnings.is_empty());
        for segment in &preview.segments {
            for point in &segment.geometry {
                assert!(point.x.is_finite() && point.y.is_finite() && point.z.is_finite());
            }
        }
    }

    #[test]
    fn sol_sag_preview_mirrors_only_z() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let mut turtle = Turtle::new();
        turtle.feed(60.0);
        turtle.bend([0.0, 0.0, 1.0], 90.0, 50.0);
        turtle.feed(40.0);
        turtle.bend([1.0, 0.0, 0.0], 45.0, 40.0);
        turtle.feed(30.0);
        let opts = BukumConvertOptions::default();
        let steps = centerline_to_bukum_steps(&turtle.segments, &settings, &opts).unwrap();
        let steps_before = steps.clone();

        let right = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        let left = bukum_steps_to_preview(&steps, &settings, BendDirection::Left);

        // Исходные шаги не меняются.
        assert_eq!(steps, steps_before);
        // Длины Sol/Sağ равны.
        assert!((right.total_length_mm - left.total_length_mm).abs() < EPS);
        assert_eq!(right.segments.len(), left.segments.len());
        for (right_segment, left_segment) in right.segments.iter().zip(&left.segments) {
            assert_eq!(right_segment.step_index, left_segment.step_index);
            assert_eq!(right_segment.kind, left_segment.kind);
            assert_eq!(right_segment.geometry.len(), left_segment.geometry.len());
            for (pr, pl) in right_segment.geometry.iter().zip(&left_segment.geometry) {
                assert!((pl.x - pr.x).abs() < EPS);
                assert!((pl.y - pr.y).abs() < EPS);
                assert!((pl.z + pr.z).abs() < EPS, "only Z must change");
            }
        }
        // Габариты зеркальны по Z.
        assert!((left.bounds_min.z + right.bounds_max.z).abs() < EPS);
        assert!((left.bounds_max.z + right.bounds_min.z).abs() < EPS);
        assert!((left.bounds_min.x - right.bounds_min.x).abs() < EPS);
        assert!((left.bounds_min.y - right.bounds_min.y).abs() < EPS);
    }

    #[test]
    fn rolling_preview_smoothstep_no_nan() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let steps = vec![
            BukumStep {
                op: StepOp::Rolling {
                    mould_no: 1.0,
                    feed: 50.0,
                    rotation: 30.0,
                    angle1: 0.0,
                    angle2: 0.0,
                    arc_length: 300.0,
                    rotation_angle: 90.0,
                    rolling_speed: 100.0,
                    dia1: 200.0,
                    dia2: 0.0,
                    pitch: 0.0,
                    tail: [0.0; 8],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            end_step(0.0), // нулевой хвост -> пропуск с warning
        ];
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert_eq!(preview.segments.len(), 1);
        assert!(
            preview.warnings.iter().any(|w| w.contains("tail")),
            "expected tail warning, got {:?}",
            preview.warnings
        );
        let segment = &preview.segments[0];
        assert_eq!(segment.kind, PreviewOpKind::Rolling);
        assert!(segment.geometry.len() >= 3);
        for point in &segment.geometry {
            assert!(point.x.is_finite() && point.y.is_finite() && point.z.is_finite());
        }
        // Длина: подвод 50 + дуга ~300 (хорды чуть короче дуги).
        let mut length = 0.0;
        for window in segment.geometry.windows(2) {
            length += dist(window[0], window[1]);
        }
        assert!((length - 350.0).abs() < 5.0);
    }

    #[test]
    fn rolling_invalid_dia_warns_and_stays_finite() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let steps = vec![BukumStep {
            op: StepOp::Rolling {
                mould_no: 1.0,
                feed: 20.0,
                rotation: 0.0,
                angle1: 0.0,
                angle2: 0.0,
                arc_length: 100.0,
                rotation_angle: 0.0,
                rolling_speed: 0.0,
                dia1: 0.0, // не задан
                dia2: 0.0,
                pitch: 0.0,
                tail: [0.0; 8],
            },
            durma: false,
            raw_opcode_extra: 0.0,
        }];
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert!(
            preview.warnings.iter().any(|w| w.contains("rolling")),
            "expected rolling warning, got {:?}",
            preview.warnings
        );
        // Дуга заменена прямым участком: 3 точки (старт, конец пода, конец
        // дуги), суммарная длина = feed + arc_length.
        let segment = &preview.segments[0];
        assert_eq!(segment.geometry.len(), 3);
        let mut straight = 0.0;
        for window in segment.geometry.windows(2) {
            straight += dist(window[0], window[1]);
        }
        assert!((straight - 120.0).abs() < EPS);
    }

    #[test]
    fn bukum_invalid_mould_warns_and_bends_as_corner() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let steps = vec![bukum(9.0, 10.0, 0.0, 45.0, 0.0), end_step(0.0)];
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert!(
            preview.warnings.iter().any(|w| w.contains("mould")),
            "expected mould warning, got {:?}",
            preview.warnings
        );
        // Гиb нарисован угловым: только подвод, дуги нет.
        let segment = &preview.segments[0];
        assert_eq!(segment.geometry.len(), 2);
    }

    #[test]
    fn delme_special_markers_and_end_tail() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let steps = vec![
            BukumStep {
                op: StepOp::Delme {
                    mould_no: 1.0,
                    feed: 0.0,
                    rotation: 0.0,
                    raw_tail: [0.0; 16],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            BukumStep {
                op: StepOp::Special {
                    mould_no: 1.0,
                    positions: [0.0; 5],
                    axis_codes: [1, 2, 5, 11, 12],
                    speeds: [0.0; 5],
                    tail: [0.0; 3],
                },
                durma: false,
                raw_opcode_extra: 0.0,
            },
            end_step(100.0),
        ];
        let preview = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        assert_eq!(preview.segments.len(), 3);
        assert_eq!(preview.segments[0].kind, PreviewOpKind::DelmeMarker);
        assert_eq!(preview.segments[1].kind, PreviewOpKind::SpecialMarker);
        assert_eq!(preview.segments[2].kind, PreviewOpKind::EndTail);
        // Маркеры — одиночные точки без ломки оси.
        assert_eq!(preview.segments[0].geometry.len(), 1);
        assert_eq!(preview.segments[1].geometry.len(), 1);
        // Хвост: 2 точки длиной 100 вдоль +X.
        let tail = &preview.segments[2].geometry;
        assert_eq!(tail.len(), 2);
        assert!(dist(tail[0], pt(0.0, 0.0, 0.0)) < EPS);
        assert!(dist(tail[1], pt(100.0, 0.0, 0.0)) < EPS);
        assert!((preview.total_length_mm - 100.0).abs() < EPS);
    }

    #[test]
    fn preview_springback_option_extends_arc() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let steps = vec![bukum(1.0, 10.0, 0.0, 90.0, 5.0), end_step(0.0)];
        let without = bukum_steps_to_preview(&steps, &settings, BendDirection::Right);
        let opts = PreviewOptions {
            include_springback: true,
            ..PreviewOptions::default()
        };
        let with =
            bukum_steps_to_preview_with_options(&steps, &settings, BendDirection::Right, &opts);
        assert!(with.total_length_mm > without.total_length_mm);
    }

    #[test]
    fn conversion_rejects_bad_structures() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let opts = BukumConvertOptions::default();

        // Пустая осевая.
        assert!(matches!(
            centerline_to_bukum_steps(&[], &settings, &opts),
            Err(GeomError::EmptyCenterline)
        ));

        let valid_arc = || {
            CenterlineSegment::Arc(
                Arc::new(
                    pt(0.0, 0.0, 0.0),
                    unit([0.0, 0.0, 1.0]),
                    pt(5.0, 0.0, 0.0),
                    5.0,
                    1.0,
                )
                .unwrap(),
            )
        };
        // Дуга первой (нет подающего отрезка).
        let arc_first = vec![valid_arc()];
        assert!(matches!(
            centerline_to_bukum_steps(&arc_first, &settings, &opts),
            Err(GeomError::InvalidStructure { .. })
        ));
        // Две дуги подряд.
        let arc_first_two = vec![valid_arc(), valid_arc()];
        assert!(matches!(
            centerline_to_bukum_steps(&arc_first_two, &settings, &opts),
            Err(GeomError::InvalidStructure { .. })
        ));
        // Осевая обрывается дугой.
        let mut turtle = Turtle::new();
        turtle.feed(10.0);
        turtle.bend([0.0, 0.0, 1.0], 30.0, 5.0);
        let ends_with_arc = turtle.segments;
        assert!(matches!(
            centerline_to_bukum_steps(&ends_with_arc, &settings, &opts),
            Err(GeomError::InvalidStructure { .. })
        ));

        // Некорректный kalıp по умолчанию.
        let mut bad_opts = opts.clone();
        bad_opts.default_mould_no = 0;
        let mut good = Turtle::new();
        good.feed(10.0);
        good.bend([0.0, 0.0, 1.0], 30.0, 5.0);
        good.feed(10.0);
        assert!(matches!(
            centerline_to_bukum_steps(&good.segments, &settings, &bad_opts),
            Err(GeomError::InvalidMouldNo { .. })
        ));
    }

    #[test]
    fn conversion_rejects_too_many_rows() {
        let rows = settings_rows();
        let settings = SettingsView::new(&rows);
        let opts = BukumConvertOptions::default();
        let mut turtle = Turtle::new();
        turtle.feed(10.0);
        for index in 0..50 {
            let axis = if index % 2 == 0 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            turtle.bend(axis, 30.0, 20.0);
            turtle.feed(10.0);
        }
        // 50 гибов + End = 51 строк > BUKUM_ROWS (50).
        match centerline_to_bukum_steps(&turtle.segments, &settings, &opts) {
            Err(GeomError::RowLimitExceeded { count, limit }) => {
                assert_eq!(count, 51);
                assert_eq!(limit, BUKUM_ROWS);
            }
            other => panic!("expected RowLimitExceeded, got {other:?}"),
        }
    }
}
