//! Осевая линия трубы (`CenterlineSegment`) на `nalgebra`: прямые и дуги,
//! сшивка неупорядоченных примитивов в непрерывную цепочку, объединение
//! коллинеарных отрезков и развёрнутая длина.
//!
//! Правила `AGENTS.md`: вся линейная алгебра — через `nalgebra` (правило 6);
//! `#![forbid(unsafe_code)]`; без паник (`unwrap`/`expect` только в тестах).

use nalgebra::{Point3, Unit, Vector3};

use crate::error::GeomError;

/// Числовой порог: отрезок/дуга короче этого значения считается нулевой.
const ZERO_LENGTH_EPS: f64 = 1e-9;
/// Относительный допуск проверки «начальная точка дуги лежит на окружности».
const ARC_START_TOL_REL: f64 = 1e-6;
/// Максимум шагов дискретизации дуги (защита от выделения памяти при
/// крошечном `max_step_deg`).
const MAX_DISCRETIZATION_STEPS: f64 = 1e6;

/// Прямой отрезок осевой линии.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// Начало отрезка.
    pub start: Point3<f64>,
    /// Конец отрезка.
    pub end: Point3<f64>,
}

impl Line {
    /// Длина отрезка (мм).
    #[must_use]
    pub fn length(&self) -> f64 {
        (self.end - self.start).norm()
    }

    /// Развёрнутый отрезок (начало/конец меняются местами).
    #[must_use]
    pub fn reversed(&self) -> Self {
        Self {
            start: self.end,
            end: self.start,
        }
    }

    /// Единичный вектор направления движения в начале отрезка.
    ///
    /// Для вырожденного (нулевого) отрезка возвращает `(1, 0, 0)`.
    #[must_use]
    pub fn start_tangent(&self) -> Vector3<f64> {
        direction_or_x(&(self.end - self.start))
    }

    /// Единичный вектор направления движения в конце отрезка.
    #[must_use]
    pub fn end_tangent(&self) -> Vector3<f64> {
        self.start_tangent()
    }
}

/// Дуга осевой линии: центр, единичная нормаль плоскости гиба, начало,
/// радиус и **знаковый** угол свипа (рад). Положительный свип — против
/// часовой стрелки относительно `axis` (правило правой руки).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    /// Центр дуги.
    pub center: Point3<f64>,
    /// Единичная нормаль плоскости гиба.
    pub axis: Unit<Vector3<f64>>,
    /// Начальная точка дуги (лежит на окружности радиуса `radius`).
    pub start: Point3<f64>,
    /// Радиус дуги (мм, строго > 0).
    pub radius: f64,
    /// Знаковый угол дуги (рад): конец = поворот `start` вокруг `axis` на
    /// `sweep_rad`.
    pub sweep_rad: f64,
}

impl Arc {
    /// Создаёт и **валидирует** дугу: радиус конечен и > 0, точки конечны,
    /// `start` лежит на окружности, `|sweep_deg| <= 360`.
    ///
    /// # Errors
    /// [`GeomError::InvalidRadius`], [`GeomError::InvalidAngle`],
    /// [`GeomError::InvalidStructure`] (не-конечные точки, `start` вне
    /// окружности).
    pub fn new(
        center: Point3<f64>,
        axis: Unit<Vector3<f64>>,
        start: Point3<f64>,
        radius: f64,
        sweep_rad: f64,
    ) -> Result<Self, GeomError> {
        let arc = Self {
            center,
            axis,
            start,
            radius,
            sweep_rad,
        };
        arc.validate()?;
        Ok(arc)
    }

    /// Проверка инвариантов дуги (радиус > 0, конечность точек, `start` на
    /// окружности, `|sweep_deg| <= 360`). Используется публичным API и
    /// сшивкой для сегментов, заполненных напрямую через публичные поля.
    ///
    /// # Errors
    /// [`GeomError::InvalidRadius`], [`GeomError::InvalidAngle`],
    /// [`GeomError::InvalidStructure`].
    pub fn validate(&self) -> Result<(), GeomError> {
        check_finite_point(self.center, "arc center")?;
        check_finite_point(self.start, "arc start")?;
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(GeomError::InvalidRadius {
                radius: self.radius,
            });
        }
        if !self.sweep_rad.is_finite() || self.sweep_deg().abs() > 360.0 + 1e-9 {
            return Err(GeomError::InvalidAngle {
                angle_deg: self.sweep_deg(),
            });
        }
        let radial = (self.start - self.center).norm();
        if (radial - self.radius).abs() > self.radius.max(1.0) * ARC_START_TOL_REL {
            return Err(GeomError::InvalidStructure {
                message: format!(
                    "arc start is not on the circle: |start - center| = {radial}, radius = {}",
                    self.radius
                ),
            });
        }
        Ok(())
    }

    /// Угол дуги в градусах (знаковый).
    #[must_use]
    pub fn sweep_deg(&self) -> f64 {
        self.sweep_rad.to_degrees()
    }

    /// Длина дуги (мм): `|sweep_rad| * radius`.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.sweep_rad.abs() * self.radius
    }

    /// Точка дуги на расстоянии `t_rad` от начала (знаковое смещение по
    /// свипу). Опора: `point_at(0.0) == start`, `point_at(sweep_rad) == end`.
    ///
    /// Для вырожденной дуги (`start == center`) возвращает `center`.
    #[must_use]
    pub fn point_at(&self, t_rad: f64) -> Point3<f64> {
        let radial = self.start - self.center;
        let norm = radial.norm();
        if norm <= f64::EPSILON * self.radius.max(1.0) {
            return self.center;
        }
        let x_hat = radial / norm;
        let y_hat = self.axis.into_inner().cross(&x_hat);
        if y_hat.norm() <= f64::EPSILON {
            return self.center;
        }
        let y_hat = y_hat / y_hat.norm();
        let (sin_t, cos_t) = t_rad.sin_cos();
        self.center + self.radius * (cos_t * x_hat + sin_t * y_hat)
    }

    /// Конечная точка дуги.
    #[must_use]
    pub fn end_point(&self) -> Point3<f64> {
        self.point_at(self.sweep_rad)
    }

    /// Единичный вектор движения в начале дуги.
    #[must_use]
    pub fn start_tangent(&self) -> Vector3<f64> {
        let x_hat = unit_radial(self);
        self.axis.into_inner().cross(&x_hat)
    }

    /// Единичный вектор движения в конце дуги.
    #[must_use]
    pub fn end_tangent(&self) -> Vector3<f64> {
        let t = self.sweep_rad;
        let x_hat = unit_radial(self);
        let y_hat = self.axis.into_inner().cross(&x_hat);
        let tangent = -t.sin() * x_hat + t.cos() * y_hat;
        direction_or_x(&tangent)
    }

    /// Развёрнутая дуга: смена направления обхода. Ось остаётся прежней,
    /// свип меняет знак, старт — старый конец (проверка: `reversed`
    /// обходит ту же окружность в обратную сторону).
    #[must_use]
    pub fn reversed(&self) -> Self {
        Self {
            center: self.center,
            axis: self.axis,
            start: self.end_point(),
            radius: self.radius,
            sweep_rad: -self.sweep_rad,
        }
    }

    /// Дискретизация дуги в полилинию `Vec<Point3<f64>>` (включая обе
    /// конечные точки) с настраиваемым максимальным шагом `max_step_deg`.
    ///
    /// # Errors
    /// [`GeomError::InvalidAngle`] — `max_step_deg <= 0`/не-конечный либо
    /// слишком много шагов; [`GeomError::InvalidRadius`] — радиус <= 0.
    pub fn discretize(&self, max_step_deg: f64) -> Result<Vec<Point3<f64>>, GeomError> {
        if !max_step_deg.is_finite() || max_step_deg <= 0.0 {
            return Err(GeomError::InvalidAngle {
                angle_deg: max_step_deg,
            });
        }
        self.validate()?;
        if self.sweep_rad.abs() <= ZERO_LENGTH_EPS {
            return Ok(vec![self.start]);
        }
        let steps_f = (self.sweep_deg().abs() / max_step_deg).ceil();
        if steps_f > MAX_DISCRETIZATION_STEPS {
            return Err(GeomError::InvalidStructure {
                message: format!(
                    "arc discretization requires too many steps: {steps_f} > {MAX_DISCRETIZATION_STEPS:.0e}"
                ),
            });
        }
        let steps = steps_f as usize;
        let steps = steps.max(2);
        let mut points = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            points.push(self.point_at(self.sweep_rad * (i as f64) / (steps as f64)));
        }
        Ok(points)
    }
}

/// Единичный радиальный вектор дуги (`start - center`, нормализованный).
fn unit_radial(arc: &Arc) -> Vector3<f64> {
    let radial = arc.start - arc.center;
    direction_or_x(&radial)
}

/// Сегмент осевой линии.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CenterlineSegment {
    /// Прямой участок.
    Line(Line),
    /// Участок гиба (дуга).
    Arc(Arc),
}

impl CenterlineSegment {
    /// Начальная точка сегмента.
    #[must_use]
    pub fn start_point(&self) -> Point3<f64> {
        match self {
            Self::Line(line) => line.start,
            Self::Arc(arc) => arc.start,
        }
    }

    /// Конечная точка сегмента.
    #[must_use]
    pub fn end_point(&self) -> Point3<f64> {
        match self {
            Self::Line(line) => line.end,
            Self::Arc(arc) => arc.end_point(),
        }
    }

    /// Длина сегмента (мм).
    #[must_use]
    pub fn length(&self) -> f64 {
        match self {
            Self::Line(line) => line.length(),
            Self::Arc(arc) => arc.length(),
        }
    }

    /// Развёрнутый сегмент (смена направления обхода).
    #[must_use]
    pub fn reversed(&self) -> Self {
        match self {
            Self::Line(line) => Self::Line(line.reversed()),
            Self::Arc(arc) => Self::Arc(arc.reversed()),
        }
    }

    /// Единичный вектор движения в начале сегмента.
    #[must_use]
    pub fn start_tangent(&self) -> Vector3<f64> {
        match self {
            Self::Line(line) => line.start_tangent(),
            Self::Arc(arc) => arc.start_tangent(),
        }
    }

    /// Единичный вектор движения в конце сегмента.
    #[must_use]
    pub fn end_tangent(&self) -> Vector3<f64> {
        match self {
            Self::Line(line) => line.end_tangent(),
            Self::Arc(arc) => arc.end_tangent(),
        }
    }

    /// Ссылка на прямой сегмент (иначе `None`).
    #[must_use]
    pub fn as_line(&self) -> Option<&Line> {
        match self {
            Self::Line(line) => Some(line),
            Self::Arc(_) => None,
        }
    }

    /// Ссылка на дуговой сегмент (иначе `None`).
    #[must_use]
    pub fn as_arc(&self) -> Option<&Arc> {
        match self {
            Self::Line(_) => None,
            Self::Arc(arc) => Some(arc),
        }
    }
}

/// Визуальное направление гиба `Sol/Sağ Büküm`: `Left` — зеркальное
/// отражение 3D-геометрии по оси Z (исходные [`cnc_model::BukumStep`] не
/// меняются). По умолчанию — [`BendDirection::Right`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BendDirection {
    /// Правый гиб (`Sağ Büküm`), геометрия без отражения.
    #[default]
    Right,
    /// Левый гиб (`Sol Büküm`), геометрия отражается по оси Z.
    Left,
}

/// Допуски сшивки и коллинеарности осевой линии.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeomTolerance {
    /// Зазор соединения сегментов (мм).
    pub connect_mm: f64,
    /// Угловой допуск коллинеарности соседних отрезков (рад).
    pub collinear_rad: f64,
}

impl Default for GeomTolerance {
    fn default() -> Self {
        Self {
            connect_mm: 0.01,
            collinear_rad: 0.001,
        }
    }
}

/// Сшивает неупорядоченные примитивы осевой линии в одну непрерывную цепочку:
///
/// - сегменты подключаются к концу текущей цепочки по совпадению начальной
///   или конечной точки (с разворотом при необходимости);
/// - коллинеарные соседние `Line`-отрезки объединяются в один;
/// - явные ошибки: [`GeomError::EmptyCenterline`], [`GeomError::Disconnected`],
///   [`GeomError::Branched`], [`GeomError::ClosedLoop`], а также валидация
///   радиусов/углов/структуры каждого сегмента.
///
/// # Errors
/// См. список выше; валидируются и [`GeomTolerance`]
/// (`connect_mm >= 0`, `collinear_rad >= 0`).
pub fn order_and_chain_segments(
    segments: &[CenterlineSegment],
    tol: &GeomTolerance,
) -> Result<Vec<CenterlineSegment>, GeomError> {
    if !tol.connect_mm.is_finite() || tol.connect_mm < 0.0 {
        return Err(GeomError::InvalidStructure {
            message: format!("connect_mm must be finite >= 0, got {}", tol.connect_mm),
        });
    }
    if !tol.collinear_rad.is_finite() || tol.collinear_rad < 0.0 {
        return Err(GeomError::InvalidStructure {
            message: format!(
                "collinear_rad must be finite >= 0, got {}",
                tol.collinear_rad
            ),
        });
    }
    if segments.is_empty() {
        return Err(GeomError::EmptyCenterline);
    }

    // Валидация + отбрасывание нулевых сегментов (нулевая длина не связывает
    // ничего и создаёт ложное ветвление).
    let mut pool: Vec<CenterlineSegment> = Vec::with_capacity(segments.len());
    for segment in segments {
        segment.validate()?;
        if segment.length() > ZERO_LENGTH_EPS {
            pool.push(*segment);
        }
    }
    if pool.is_empty() {
        return Err(GeomError::EmptyCenterline);
    }

    let mut chain: Vec<CenterlineSegment> = Vec::new();
    chain.push(pool.remove(0));

    // Цепочка гарантированно непуста: в неё добавлен первый сегмент до цикла.
    while let Some(current_end_segment) = chain.last() {
        let current_end = current_end_segment.end_point();
        let candidates: Vec<usize> = pool
            .iter()
            .enumerate()
            .filter(|(_, segment)| {
                (segment.start_point() - current_end).norm() <= tol.connect_mm
                    || (segment.end_point() - current_end).norm() <= tol.connect_mm
            })
            .map(|(index, _)| index)
            .collect();

        match candidates.len() {
            0 => break,
            1 => {
                let mut segment = pool.remove(candidates[0]);
                if (segment.end_point() - current_end).norm() <= tol.connect_mm {
                    segment = segment.reversed();
                }
                chain.push(segment);
            }
            count => {
                return Err(GeomError::Branched {
                    index: chain.len(),
                    count,
                });
            }
        }

        // Замкнутый цикл: цепочка вернулась в начало, но примитивы остались.
        if !pool.is_empty() && chain_closed(&chain, tol.connect_mm) {
            return Err(GeomError::ClosedLoop { index: chain.len() });
        }
    }

    if !pool.is_empty() {
        if let Some(last) = chain.last() {
            let current_end = last.end_point();
            let gap_mm = pool
                .iter()
                .flat_map(|segment| [segment.start_point(), segment.end_point()])
                .map(|point| (point - current_end).norm())
                .fold(f64::INFINITY, f64::min);
            return Err(GeomError::Disconnected {
                index: chain.len(),
                gap_mm,
                tol_mm: tol.connect_mm,
            });
        }
    }

    // Цепочка использовала все примитивы: замкнутое кольцо — тоже ошибка.
    if chain_closed(&chain, tol.connect_mm) {
        return Err(GeomError::ClosedLoop { index: chain.len() });
    }

    Ok(merge_collinear_lines(chain, tol))
}

/// Суммарная развёрнутая длина сегментов (мм).
///
/// Для невалидных сегментов (NaN-точки) результат не определён —
/// используйте предварительную валидацию/сшивку.
#[must_use]
pub fn total_developed_length(segments: &[CenterlineSegment]) -> f64 {
    segments.iter().map(CenterlineSegment::length).sum()
}

/// Цепочка замкнута (конец совпал с началом в допуске).
fn chain_closed(chain: &[CenterlineSegment], tol_mm: f64) -> bool {
    match (chain.first(), chain.last()) {
        (Some(first), Some(last)) => (first.start_point() - last.end_point()).norm() <= tol_mm,
        _ => false,
    }
}

/// Объединяет коллинеарные соседние `Line`-отрезки (однонаправленные,
/// соединённые голова-к-хвосту) в один отрезок.
fn merge_collinear_lines(
    chain: Vec<CenterlineSegment>,
    tol: &GeomTolerance,
) -> Vec<CenterlineSegment> {
    let mut merged: Vec<CenterlineSegment> = Vec::with_capacity(chain.len());
    for segment in chain {
        if let CenterlineSegment::Line(next) = &segment {
            if let Some(CenterlineSegment::Line(previous)) = merged.last_mut() {
                let direction_previous = previous.start_tangent();
                let direction_next = next.start_tangent();
                let cross_norm = direction_previous.cross(&direction_next).norm();
                let dot = direction_previous.dot(&direction_next);
                let connected =
                    (previous.end - next.start).norm() <= tol.connect_mm.max(ZERO_LENGTH_EPS);
                if dot > 0.0 && cross_norm <= tol.collinear_rad && connected {
                    previous.end = next.end;
                    continue;
                }
            }
        }
        merged.push(segment);
    }
    merged
}

/// Валидация сегмента перед сшивкой (те же проверки, что в `Arc::validate`).
fn validate_segment(segment: &CenterlineSegment) -> Result<(), GeomError> {
    match segment {
        CenterlineSegment::Line(line) => {
            check_finite_point(line.start, "line start")?;
            check_finite_point(line.end, "line end")?;
            let length = line.length();
            if !length.is_finite() {
                return Err(GeomError::InvalidFeed { feed: length });
            }
        }
        CenterlineSegment::Arc(arc) => arc.validate()?,
    }
    Ok(())
}

impl CenterlineSegment {
    fn validate(&self) -> Result<(), GeomError> {
        validate_segment(self)
    }
}

/// Проверка конечности координат точки.
fn check_finite_point(point: Point3<f64>, context: &str) -> Result<(), GeomError> {
    if point.coords.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(GeomError::InvalidStructure {
            message: format!(
                "non-finite {context}: [{}, {}, {}]",
                point.x, point.y, point.z
            ),
        })
    }
}

/// Нормализация вектора с защитой от нулевой нормы (вырожденные случаи).
fn direction_or_x(vector: &Vector3<f64>) -> Vector3<f64> {
    let norm = vector.norm();
    if norm > f64::EPSILON && norm.is_finite() {
        vector / norm
    } else {
        Vector3::x()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;
    /// Минимальная норма вектора при конструировании `Unit` (`nalgebra`).
    const UNIT_MIN_NORM: f64 = 1e-12;

    fn pt(x: f64, y: f64, z: f64) -> Point3<f64> {
        Point3::new(x, y, z)
    }

    fn dist(a: Point3<f64>, b: Point3<f64>) -> f64 {
        (a - b).norm()
    }

    fn unit_z() -> Unit<Vector3<f64>> {
        Unit::try_new(Vector3::z(), UNIT_MIN_NORM).unwrap()
    }

    fn unit_x() -> Unit<Vector3<f64>> {
        Unit::try_new(Vector3::x(), UNIT_MIN_NORM).unwrap()
    }

    fn line(start: Point3<f64>, end: Point3<f64>) -> CenterlineSegment {
        CenterlineSegment::Line(Line { start, end })
    }

    #[test]
    fn line_length_and_reversed() {
        let line = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        assert!((line.length() - 10.0).abs() < EPS);
        let rev = line.reversed();
        assert!(dist(rev.start_point(), pt(10.0, 0.0, 0.0)) < EPS);
        assert!(dist(rev.end_point(), pt(0.0, 0.0, 0.0)) < EPS);
        assert!((rev.length() - 10.0).abs() < EPS);
    }

    #[test]
    fn arc_discretize_endpoints_and_length() {
        // Дуга R=5, свип +90° вокруг +Z: начало (5,0,0), конец (0,5,0).
        let arc = Arc::new(
            pt(0.0, 0.0, 0.0),
            unit_z(),
            pt(5.0, 0.0, 0.0),
            5.0,
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        assert!(dist(arc.start, pt(5.0, 0.0, 0.0)) < EPS);
        let end = arc.end_point();
        assert!(dist(end, pt(0.0, 5.0, 0.0)) < EPS);
        // Длина дуги = R * |sweep|.
        assert!((arc.length() - 5.0 * std::f64::consts::FRAC_PI_2).abs() < EPS);

        // Дискретизация: обе конечные точки присутствуют, все точки на окружности.
        let pts = arc.discretize(15.0).unwrap();
        assert!(pts.len() >= 3);
        assert!(dist(pts[0], pt(5.0, 0.0, 0.0)) < EPS);
        assert!(dist(pts[pts.len() - 1], end) < EPS);
        for p in &pts {
            let r = (*p - pt(0.0, 0.0, 0.0)).norm();
            assert!((r - 5.0).abs() < 1e-9, "point off the circle: {p:?}");
        }
    }

    #[test]
    fn arc_discretize_rejects_bad_step() {
        let arc = Arc::new(pt(0.0, 0.0, 0.0), unit_z(), pt(5.0, 0.0, 0.0), 5.0, 1.0).unwrap();
        assert!(arc.discretize(0.0).is_err());
        assert!(arc.discretize(-5.0).is_err());
    }

    #[test]
    fn arc_validate_rejects_bad_inputs() {
        // Радиус <= 0.
        assert!(Arc::new(pt(0.0, 0.0, 0.0), unit_z(), pt(5.0, 0.0, 0.0), 0.0, 1.0).is_err());
        // start не на окружности.
        assert!(Arc::new(pt(0.0, 0.0, 0.0), unit_z(), pt(1.0, 0.0, 0.0), 5.0, 1.0).is_err());
        // Свип > 360°.
        assert!(Arc::new(
            pt(0.0, 0.0, 0.0),
            unit_z(),
            pt(5.0, 0.0, 0.0),
            5.0,
            400.0f64.to_radians()
        )
        .is_err());
    }

    #[test]
    fn arc_reversed_consistency() {
        let arc = Arc::new(
            pt(10.0, 5.0, 0.0),
            unit_z(),
            pt(10.0, 0.0, 0.0),
            5.0,
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        let rev = arc.reversed();
        // Развёрнутая дуга: новая точка старта = старый конец, свип меняет знак.
        assert!(dist(rev.start, arc.end_point()) < EPS);
        assert!(dist(rev.end_point(), arc.start) < EPS);
        assert!((rev.sweep_rad + arc.sweep_rad).abs() < EPS);
    }

    #[test]
    fn chain_collinear_lines_merge() {
        let a = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        let b = line(pt(10.0, 0.0, 0.0), pt(25.0, 0.0, 0.0));
        let tol = GeomTolerance::default();
        let chained = order_and_chain_segments(&[a, b], &tol).unwrap();
        assert_eq!(chained.len(), 1, "collinear segments must merge");
        let merged = chained[0].as_line().unwrap();
        assert!(dist(merged.start, pt(0.0, 0.0, 0.0)) < EPS);
        assert!(dist(merged.end, pt(25.0, 0.0, 0.0)) < EPS);
    }

    #[test]
    fn chain_shuffled_and_reversed_segments() {
        // Цепочка: L1 (0,0,0)->(10,0,0), дуга +90° R=5 вокруг +Z (центр (10,5,0)),
        // L2 (15,5,0)->(15,20,0).
        let l1 = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        let bend = CenterlineSegment::Arc(
            Arc::new(
                pt(10.0, 5.0, 0.0),
                unit_z(),
                pt(10.0, 0.0, 0.0),
                5.0,
                std::f64::consts::FRAC_PI_2,
            )
            .unwrap(),
        );
        let l2 = line(pt(15.0, 5.0, 0.0), pt(15.0, 20.0, 0.0));
        // Перемешаем и развернём все сегменты: сшивка должна вернуть
        // исходный порядок и направления.
        let tol = GeomTolerance::default();
        let chained = order_and_chain_segments(&[l2.reversed(), bend, l1.reversed()], &tol)
            .expect("chain must stitch");
        assert_eq!(chained.len(), 3);
        // Цепочка растёт от seed-сегмента (pool[0] = l2.reversed()).
        let first = chained[0].as_line().unwrap();
        assert!(dist(first.start, pt(15.0, 20.0, 0.0)) < EPS);
        assert!(dist(first.end, pt(15.0, 5.0, 0.0)) < EPS);
        let last = chained[2].as_line().unwrap();
        assert!(dist(last.start, pt(10.0, 0.0, 0.0)) < EPS);
        assert!(dist(last.end, pt(0.0, 0.0, 0.0)) < EPS);
        let expected = 15.0 + 5.0 * std::f64::consts::FRAC_PI_2 + 10.0;
        assert!((total_developed_length(&chained) - expected).abs() < 1e-9);
    }

    #[test]
    fn chain_detects_gap() {
        let a = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        // Разрыв: следующий начинается в (20,0,0).
        let b = line(pt(20.0, 0.0, 0.0), pt(30.0, 0.0, 0.0));
        let tol = GeomTolerance {
            connect_mm: 0.01,
            ..GeomTolerance::default()
        };
        match order_and_chain_segments(&[a, b], &tol) {
            Err(GeomError::Disconnected { gap_mm, .. }) => {
                assert!(gap_mm > 0.0);
            }
            other => panic!("expected Disconnected, got {other:?}"),
        }
    }

    #[test]
    fn chain_detects_branch() {
        // Из (10,0,0) расходятся два отрезка.
        let a = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        let b = line(pt(10.0, 0.0, 0.0), pt(20.0, 0.0, 0.0));
        let c = line(pt(10.0, 0.0, 0.0), pt(10.0, 10.0, 0.0));
        let tol = GeomTolerance::default();
        match order_and_chain_segments(&[a, b, c], &tol) {
            Err(GeomError::Branched { count, .. }) => assert!(count >= 2),
            other => panic!("expected Branched, got {other:?}"),
        }
    }

    #[test]
    fn chain_detects_closed_loop() {
        // Квадрат 100x100 в плоскости XY.
        let square = vec![
            line(pt(0.0, 0.0, 0.0), pt(100.0, 0.0, 0.0)),
            line(pt(100.0, 0.0, 0.0), pt(100.0, 100.0, 0.0)),
            line(pt(100.0, 100.0, 0.0), pt(0.0, 100.0, 0.0)),
            line(pt(0.0, 100.0, 0.0), pt(0.0, 0.0, 0.0)),
        ];
        let tol = GeomTolerance::default();
        assert!(matches!(
            order_and_chain_segments(&square, &tol),
            Err(GeomError::ClosedLoop { .. })
        ));
    }

    #[test]
    fn chain_rejects_empty() {
        let tol = GeomTolerance::default();
        assert!(matches!(
            order_and_chain_segments(&[], &tol),
            Err(GeomError::EmptyCenterline)
        ));
    }

    #[test]
    fn chain_filters_zero_length_segments() {
        let zero = line(pt(5.0, 0.0, 0.0), pt(5.0, 0.0, 0.0));
        let a = line(pt(0.0, 0.0, 0.0), pt(10.0, 0.0, 0.0));
        let chained = order_and_chain_segments(&[zero, a], &GeomTolerance::default()).unwrap();
        assert_eq!(chained.len(), 1);
    }

    #[test]
    fn total_developed_length_sums() {
        let segs = vec![
            line(pt(0.0, 0.0, 0.0), pt(3.0, 4.0, 0.0)),
            CenterlineSegment::Arc(
                Arc::new(pt(0.0, 0.0, 0.0), unit_x(), pt(2.0, 0.0, 0.0), 2.0, 1.0).unwrap(),
            ),
        ];
        let expected = 5.0 + 2.0; // отрезок 3-4-5 + дуга R=2, sweep=1 рад
        assert!((total_developed_length(&segs) - expected).abs() < EPS);
    }
}
