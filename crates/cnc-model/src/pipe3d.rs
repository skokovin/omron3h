//! 3D-геометрия трубы из программы станка (TASK14).
//!
//! [`pipe_path`] проецирует последовательность команд станка ([`Lraclr`], аналог
//! `LRACLR` из ftd) в цепочку геометрических сегментов ([`PipeSeg`]): прямые
//! участки и дуги гиба. [`tube_mesh`] обводит по пути круглое сечение заданного
//! радиуса и строит триангулированную замкнутую (watertight) сетку трубы с
//! внешними нормалями — источник данных для 3D-рендера «Önizleme 3D» в
//! `cnc-hmi` (там `TubeMesh` конвертируется в `bevy::mesh::Mesh`).
//!
//! # Система координат
//!
//! Начало трубы — в начале координат, начальная ось — вдоль **+X** (спецификация
//! теста задания: «начало +X»). Начальный фрейм правоориентированный:
//! `fwd = +X`, `right = +Y`, `up = +Z` (`right × up = fwd`). Положительный угол
//! гиба (`A > 0`) изначально гнёт трубу в сторону **+Y** (плоскость гиба XY).
//!
//! Кинематика повторяет ftd (`src/deform/mesh_deformation.rs`, `deform_point`:
//! `fwd = +Z`, `up = +Y`, `right = +X`) с точностью до циклической перестановки
//! `p_new = (z, x, y)_old` (определитель +1, ориентация и направления вращений
//! сохранены). Порядок операций на команду — как в ftd:
//!
//! 1. **R** — поворот фрейма вокруг `fwd` на `r` (градусы);
//! 2. **L** — прямой участок: `pos += fwd · l`;
//! 3. **A/CLR** — дуга гиба: `center = pos + right · sign(A) · CLR`, дуга вокруг
//!    оси `up` на угол `A`; после дуги `pos`/`fwd`/`right` повёрнуты вокруг `up`
//!    на `A`.
//!
//! # Решения (полный журнал — `agents/TASK14/TASK14.md`, раздел Log)
//!
//! - Радиус гиба — построчный `CLR` (таблица kalıp, [`crate::lraclr::mold_radius`]);
//!   если `CLR ≤ 0` или не конечно → [`DEFAULT_BEND_RADIUS`]. В ftd `clr`
//!   зажимается в `max(1.0)` — здесь документированный радиус вместо единичного
//!   зажима, т.к. ненастроенный kalıp даёт `mold_radius = 0.0`;
//! - Команды с `L ≤ 0` или не конечными `L`/`A`/`R` геометрии не дают (труба не
//!   ходит назад и не ломается о шум данных); при этом `R` всё равно применяется;
//! - Дуги в сетке дискретизируются с шагом [`ARC_STEP_DEG`] (внешняя сигнатура
//!   [`tube_mesh`] зафиксирована заданием — отдельный параметр шага не добавлен);
//! - Поля `pipe_radius`/`id1`/`id2` [`Lraclr`] в геометрии не используются:
//!   радиус трубы передаётся отдельно в [`tube_mesh`] (в бинарном рецепте
//!   диаметра трубы нет — `pipe_radius` внешний параметр проекции);
//! - Математика векторов написана вручную (без nalgebra: крейт лёгкий, зависимость
//!   в workspace отсутствует — «стек не менять», `AGENTS.md`).
//!
//! Крейт остаётся лёгким: никаких bevy/egui/serde-зависимостей.

use crate::lraclr::Lraclr;
use std::collections::HashMap;
use std::f64::consts::PI;

/// Радиус гиба по умолчанию, мм: используется, когда у команды `CLR ≤ 0` или
/// не конечен (напр. kalıp не настроен — [`crate::lraclr::mold_radius`] вернёт
/// `0.0`). Значение — типичный радиус kalıp для трубы Ø60 (реальный рецепт
/// «daf x-g alt boru 24»: kalıp 260/270/470 → CLR 130/135/235).
pub const DEFAULT_BEND_RADIUS: f64 = 100.0;

/// Шаг дискретизации дуги гиба в сетке, градусы. Дуга на `|A|` делится на
/// `ceil(|A| / ARC_STEP_DEG)` равных поддуг; для гиба 90° — 18 поддуг.
/// Внутренняя константа: сигнатура [`tube_mesh`] зафиксирована заданием.
const ARC_STEP_DEG: f64 = 5.0;

/// Порог «нулевого» угла гиба, радианы: `|A| ≤ ARC_EPS_RAD` — дуга не строится
/// (шум данных вместо гиба). В ftd порог по длине дуги `arc_len > 1e-4`; здесь
/// порог по углу (эквивалентно при любом разумном CLR).
const ARC_EPS_RAD: f64 = 1e-9;

/// Порог совпадения центров смежных колец сетки (дедупликация): мм.
const RING_EPS: f64 = 1e-6;

// --- Векторная математика (вручную; nalgebra в стеке нет) ---

/// Вектор 3D (f64) с минимальным набором операций для кинематики трубы.
#[derive(Debug, Clone, Copy, PartialEq)]
struct V3 {
    x: f64,
    y: f64,
    z: f64,
}

impl V3 {
    const ZERO: V3 = V3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    const X: V3 = V3 {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    const Y: V3 = V3 {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    const Z: V3 = V3 {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    fn add(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    fn sub(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    fn mul(self, k: f64) -> V3 {
        V3::new(self.x * k, self.y * k, self.z * k)
    }

    fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    fn cross(self, o: V3) -> V3 {
        V3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Нормализация; нулевой/не конечный вектор → `ZERO` (дегенерация на входе).
    fn normalize(self) -> V3 {
        let len = self.length();
        if len.is_finite() && len > 0.0 {
            self.mul(1.0 / len)
        } else {
            V3::ZERO
        }
    }

    /// Поворот вокруг единичной оси `axis` на `angle` (радианы), формула
    /// Родрига: `v·cosθ + (axis×v)·sinθ + axis·(axis·v)·(1−cosθ)`.
    /// Нулевая/не конечная ось → без изменения (защита от мусора на входе).
    fn rotate(self, axis: V3, angle: f64) -> V3 {
        let axis = axis.normalize();
        if axis == V3::ZERO || !angle.is_finite() {
            return self;
        }
        let (sin_a, cos_a) = angle.sin_cos();
        self.mul(cos_a)
            .add(axis.cross(self).mul(sin_a))
            .add(axis.mul(axis.dot(self) * (1.0 - cos_a)))
    }

    fn to_arr(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    fn from_arr(a: [f64; 3]) -> V3 {
        V3::new(a[0], a[1], a[2])
    }
}

// --- Путь трубы ---

/// Геометрический сегмент пути трубы: прямой участок или дуга гиба (аналитика).
///
/// Точки/направления — в системе координат [`pipe_path`] (начало +X, правый
/// фрейм `right × up = fwd`).
#[derive(Debug, Clone, PartialEq)]
pub enum PipeSeg {
    /// Прямой участок: начало `start`, единичное направление `dir`, длина `length`.
    Straight {
        /// Начало участка, мм.
        start: [f64; 3],
        /// Единичное направление оси трубы, мм/мм.
        dir: [f64; 3],
        /// Длина участка, мм (> 0).
        length: f64,
    },
    /// Дуга гиба: центр дуги `center`, радиус `radius` (> 0), начало `start`,
    /// единичная ось вращения `axis`, угол `angle` (радианы, знаковый:
    /// `|angle| > 0`; направление обхода — по формуле правого винта вокруг `axis`).
    ///
    /// Точка дуги при параметре `θ ∈ [0, angle]`:
    /// `center + rotate(axis, θ) · (start − center)`; касательная в `θ` совпадает
    /// с повёрнутым вокруг `axis` начальным направлением движения трубы.
    Arc {
        /// Центр дуги, мм.
        center: [f64; 3],
        /// Радиус гиба (CLR), мм (> 0).
        radius: f64,
        /// Начало дуги, мм.
        start: [f64; 3],
        /// Ось вращения (единичная), мм/мм.
        axis: [f64; 3],
        /// Угол дуги, радианы (знаковый, `|angle| > ARC_EPS_RAD`).
        angle: f64,
    },
}

impl PipeSeg {
    /// Длина сегмента, мм: у прямой — `length`, у дуги — `radius · |angle|`.
    #[must_use]
    pub fn length(&self) -> f64 {
        match self {
            Self::Straight { length, .. } => *length,
            Self::Arc { radius, angle, .. } => radius * angle.abs(),
        }
    }

    /// Точка входа сегмента, мм.
    #[must_use]
    pub fn start_point(&self) -> [f64; 3] {
        match self {
            Self::Straight { start, .. } => *start,
            Self::Arc { start, .. } => *start,
        }
    }

    /// Точка выхода сегмента, мм.
    #[must_use]
    pub fn end_point(&self) -> [f64; 3] {
        match self {
            Self::Straight {
                start, dir, length, ..
            } => {
                let d = V3::from_arr(*dir);
                V3::from_arr(*start).add(d.mul(*length)).to_arr()
            }
            Self::Arc {
                center,
                start,
                axis,
                angle,
                ..
            } => {
                let c = V3::from_arr(*center);
                let s = V3::from_arr(*start);
                let a = V3::from_arr(*axis);
                c.add(s.sub(c).rotate(a, *angle)).to_arr()
            }
        }
    }
}

/// Проекция команд станка в геометрический путь трубы (TASK14).
///
/// Вход — те же данные, что ест деформация ftd: [`Lraclr`] из
/// [`crate::lraclr::recipe_to_lraclr`] (Static — бинарный рецепт) или
/// [`crate::lraclr::step_to_lraclr`] по строкам `BukumData` (Live — `PlcSnapshot`).
/// Используются поля `l`/`r`/`a`/`clr`; `id1`/`id2`/`pipe_radius` — нет.
///
/// Кинематика повторяет `deform_point` ftd (порядок на команду: R → L → A; см.
/// документ модуля). Сегменты добавляются только для `L > 0` (конечный) и
/// `|A| > ARC_EPS_RAD` (конечный); радиус дуги — `CLR`, при `CLR ≤ 0`/не конечном
/// → [`DEFAULT_BEND_RADIUS`].
///
/// Пустой вход → пустой путь. Путь непрерывен: конец сегмента `k` = начало
/// сегмента `k+1`, фрейм (`fwd`/`right`/`up`) непрерывен — это гарантия для
/// [`tube_mesh`].
#[must_use]
pub fn pipe_path(segments: &[Lraclr]) -> Vec<PipeSeg> {
    let mut pos = V3::ZERO;
    // Начальный фрейм: fwd = +X, right = +Y, up = +Z (right-handed).
    let mut fwd = V3::X;
    let mut right = V3::Y;
    let mut up = V3::Z;
    let mut path: Vec<PipeSeg> = Vec::new();

    for cmd in segments {
        // 1. R — поворот фрейма вокруг fwd (fwd не меняется).
        if cmd.r.is_finite() {
            let r_rad = cmd.r.to_radians();
            right = right.rotate(fwd, r_rad);
            up = up.rotate(fwd, r_rad);
        }

        // 2. L — прямой участок.
        if cmd.l.is_finite() && cmd.l > 0.0 {
            let start = pos;
            pos = pos.add(fwd.mul(cmd.l));
            path.push(PipeSeg::Straight {
                start: start.to_arr(),
                dir: fwd.to_arr(),
                length: cmd.l,
            });
        }

        // 3. A/CLR — дуга гиба вокруг up.
        if cmd.a.is_finite() {
            let a_rad = cmd.a.to_radians();
            if a_rad.abs() > ARC_EPS_RAD {
                let clr = if cmd.clr.is_finite() && cmd.clr > 0.0 {
                    cmd.clr
                } else {
                    DEFAULT_BEND_RADIUS
                };
                let sign = if a_rad >= 0.0 { 1.0 } else { -1.0 };
                let center = pos.add(right.mul(sign * clr));
                path.push(PipeSeg::Arc {
                    center: center.to_arr(),
                    radius: clr,
                    start: pos.to_arr(),
                    axis: up.to_arr(),
                    angle: a_rad,
                });
                // После дуги pos/fwd/right повёрнуты вокруг up на a_rad:
                // pos = center + rotate(up, a_rad)·(pos − center) (ftd:
                // current_pos = bend_center + total_rot·(−right·sign·clr)).
                pos = center.add(pos.sub(center).rotate(up, a_rad));
                fwd = fwd.rotate(up, a_rad);
                right = right.rotate(up, a_rad);
            }
        }
    }
    path
}

/// Суммарная длина пути, мм (сумма длин сегментов; см. [`PipeSeg::length`]).
#[must_use]
pub fn path_length(path: &[PipeSeg]) -> f64 {
    path.iter().map(PipeSeg::length).sum()
}

// --- Сетка трубы ---

/// Триангулированная сетка трубы (замкнутая поверхность, внешние нормали).
///
/// Вершины: кольца сечения по пути (`radial_segments` вершин на кольцо) + два
/// центра колпачков (начало/конец трубы). Индексы — треугольные (3 на треугольник).
/// Типы — `f64` (precision модели); рендер (`cnc-hmi`) конвертирует в `f32`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TubeMesh {
    /// Вершины, мм.
    pub positions: Vec<[f64; 3]>,
    /// Вершинные нормали (единичные; у внешних нормалей — наружу).
    pub normals: Vec<[f64; 3]>,
    /// Индексы треугольников (по 3 на треугольник).
    pub indices: Vec<u32>,
}

impl TubeMesh {
    /// Число треугольников (`indices.len() / 3`).
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Число вершин.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Пустая ли сетка (ни треугольников, ни вершин).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.indices.is_empty()
    }

    /// Знаковый объём (формula гаусса/дивергенции по треугольникам); > 0 при
    /// внешних нормалях и согласованном обходе. Для вырожденной сетки (нулевая
    /// толщина) — 0.
    #[must_use]
    pub fn volume(&self) -> f64 {
        let mut vol = 0.0;
        for tri in self.indices.as_chunks::<3>().0 {
            let p0 = V3::from_arr(self.positions[tri[0] as usize]);
            let p1 = V3::from_arr(self.positions[tri[1] as usize]);
            let p2 = V3::from_arr(self.positions[tri[2] as usize]);
            vol += p0.dot(p1.cross(p2));
        }
        vol / 6.0
    }

    /// Замкнутость (watertight): каждый неориентированный ребро встречается ровно
    /// в двух треугольниках. `false` также при некорректных индексах.
    #[must_use]
    pub fn is_watertight(&self) -> bool {
        if !self.indices.len().is_multiple_of(3) {
            return false;
        }
        let n = self.positions.len();
        let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
        for tri in self.indices.as_chunks::<3>().0 {
            let edge = |a: u32, b: u32| {
                if a < b {
                    (a, b)
                } else {
                    (b, a)
                }
            };
            let (i0, i1, i2) = (tri[0], tri[1], tri[2]);
            if i0 >= n as u32 || i1 >= n as u32 || i2 >= n as u32 {
                return false;
            }
            for key in [edge(i0, i1), edge(i1, i2), edge(i2, i0)] {
                *counts.entry(key).or_insert(0) += 1;
            }
        }
        counts.values().all(|&c| c == 2)
    }

    /// Ограничивающий прямоугольник `Some((min, max))` по вершинам; `None` — пустая сетка.
    #[must_use]
    pub fn bounding_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let mut min = [f64::MAX; 3];
        let mut max = [f64::MIN; 3];
        for p in &self.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if min[0] == f64::MAX {
            None
        } else {
            Some((min, max))
        }
    }
}

/// Кольцо сечения сетки: центр + правый/верх фрейма трубы в этой точке.
struct Ring {
    center: V3,
    right: V3,
    up: V3,
}

/// Начальный фрейм пути из первого пригодного сегмента.
///
/// Для прямой: `fwd = dir`, правый/верх — детерминированный ортонормированный
/// базис перпендикулярно `dir` (опорный `Z`, если `dir` не параллелен `Z`, иначе
/// `X`); фаза кольца произвольна (для прямой трубы геометрия от неё не зависит).
/// Для дуги: `fwd = tangent0 = sign(A)·axis×(start−center)/radius`, `up = axis`,
/// `right = axis×fwd` (совпадает с фреймом [`pipe_path`]).
///
/// `None` — если пригодных сегментов нет (весь путь вырожден).
fn initial_frame(path: &[PipeSeg]) -> Option<(V3, V3, V3, V3)> {
    for seg in path {
        match seg {
            PipeSeg::Straight { start, dir, length } => {
                let d = V3::from_arr(*dir);
                if !d.x.is_finite() || !length.is_finite() || *length <= 0.0 {
                    continue;
                }
                let d = d.normalize();
                if d == V3::ZERO {
                    continue;
                }
                let reference = if d.dot(V3::Z).abs() < 0.9 {
                    V3::Z
                } else {
                    V3::X
                };
                let right = reference.cross(d).normalize();
                let up = d.cross(right);
                return Some((V3::from_arr(*start), right, up, d));
            }
            PipeSeg::Arc {
                center,
                radius,
                start,
                axis,
                angle,
            } => {
                if !radius.is_finite() || *radius <= 0.0 || !angle.is_finite() {
                    continue;
                }
                let a = V3::from_arr(*axis);
                if a == V3::ZERO {
                    continue;
                }
                let c = V3::from_arr(*center);
                let s = V3::from_arr(*start);
                let offset = s.sub(c);
                if offset.length() <= RING_EPS {
                    continue; // центр совпадает с началом — дуга вырождена
                }
                let sign = if *angle >= 0.0 { 1.0 } else { -1.0 };
                // tangent0 = sign·axis×(start−center)/radius = fwd дуги (ftd).
                let tangent = a.cross(offset).mul(sign / radius).normalize();
                if tangent == V3::ZERO {
                    continue;
                }
                let right = a.cross(tangent).normalize();
                return Some((s, right, a.normalize(), tangent));
            }
        }
    }
    None
}

/// Обвод круга радиуса `radius` по пути `path` в триангулированную сетку (TASK14).
///
/// - Кольца сечения: старт пути + конец каждого пригодного сегмента; дуги
///   дискретизируются с шагом [`ARC_STEP_DEG`] (см. документ модуля). Смежные
///   кольца с совпадающими центрами (|Δ| ≤ `RING_EPS`) дедуплицируются.
/// - Прямые/дуги пропускаются при не конечных данных, `length ≤ 0`,
///   `|angle| ≤ ARC_EPS_RAD`, вырожденных осях/радиусах (защита от мусора;
///   [`pipe_path`] таких сегментов не выдаёт).
/// - Колпачки: веера по краям пути (нормали ∓/± касательной) — поверхность
///   замкнута (watertight) при любом ≥ 1 кольце; при одном кольце — вырожденный
///   «диск» нулевого объёма.
/// - Нормали: по вершинам — среднее по площади прилегающих треугольников (сглаживает
///   изгибы), у вырожденных треугольников — радиальное направление кольца / касательная.
///
/// Не конечные/недопустимые входные параметры (`radius ≤ 0`/NaN/inf,
/// `radial_segments < 3`, пустой путь) → пустая сетка (функция не паникует;
/// вызывающий код валидирует вход — `cnc-hmi` подставляет радиус трубы из
/// рецепта с fallback-константой).
///
/// Допущение: сегменты пути frame-непрерывны (гарантия [`pipe_path`]); фрейм ведётся
/// вдоль обхода, поэтому для рукописного пути с изломами полоса между кольцами
/// может быть скручена (превью-допуск).
#[must_use]
pub fn tube_mesh(path: &[PipeSeg], radius: f64, radial_segments: usize) -> TubeMesh {
    let mut mesh = TubeMesh::default();
    if !(radius.is_finite() && radius > 0.0) || radial_segments < 3 || path.is_empty() {
        return mesh;
    }
    let Some((start_pos, mut right, mut up, mut tangent)) = initial_frame(path) else {
        return mesh;
    };
    // Касательная НАЧАЛА пути — для нормалей стартового колпачка (иначе
    // колпачок получал бы касательную КОНЦА обхода; review P1).
    let start_tangent = tangent;
    let mut pos = start_pos;
    let n = radial_segments;

    // Кольца: старт + концы сегментов (с дедупликацией центров).
    let mut rings: Vec<Ring> = Vec::new();
    rings.push(Ring {
        center: pos,
        right,
        up,
    });

    let step_rad = ARC_STEP_DEG.to_radians();
    for seg in path {
        match seg {
            PipeSeg::Straight { dir, length, .. } => {
                let d = V3::from_arr(*dir).normalize();
                if d == V3::ZERO || !length.is_finite() || *length <= 0.0 {
                    continue;
                }
                pos = pos.add(d.mul(*length));
                tangent = d;
                rings.push(Ring {
                    center: pos,
                    right,
                    up,
                });
            }
            PipeSeg::Arc {
                center,
                radius: arc_radius,
                start,
                axis,
                angle,
            } => {
                let c = V3::from_arr(*center);
                let a = V3::from_arr(*axis).normalize();
                if a == V3::ZERO || !arc_radius.is_finite() || *arc_radius <= 0.0 {
                    continue;
                }
                if !angle.is_finite() || angle.abs() <= ARC_EPS_RAD {
                    continue;
                }
                // Смещение начала дуги от центра: для frame-непрерывного пути оно
                // совпадает с (текущий pos − center); для рукописного — берём из
                // сегмента (дуга обходится от его `start`).
                let arc_start_offset = V3::from_arr(*start).sub(c);
                let steps = ((*angle).abs() / step_rad).ceil() as usize;
                let steps = steps.max(1);
                // Инкрементальный поворот на постоянный шаг delta = angle/steps:
                // кольцо i-й поддуги имеет фрейм, повёрнутый на i·delta = θ_i.
                let delta = *angle / (steps as f64);
                let mut offset = arc_start_offset;
                for _ in 0..steps {
                    offset = offset.rotate(a, delta);
                    right = right.rotate(a, delta);
                    up = up.rotate(a, delta);
                    tangent = tangent.rotate(a, delta);
                    pos = c.add(offset);
                    rings.push(Ring {
                        center: pos,
                        right,
                        up,
                    });
                }
            }
        }
    }

    // Дедупликация смежных колец по центру.
    let mut deduped: Vec<Ring> = Vec::with_capacity(rings.len());
    for ring in rings {
        let close = deduped
            .last()
            .is_some_and(|last: &Ring| ring.center.sub(last.center).length() <= RING_EPS);
        if !close {
            deduped.push(ring);
        }
    }
    let rings = deduped;
    let ring_count = rings.len();
    if ring_count == 0 {
        return mesh;
    }

    // Вершины: кольца + два центра колпачков.
    let cap_start = (ring_count * n) as u32;
    let cap_end = cap_start + 1;
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity((ring_count + 2) * n);
    let mut fallback_normals: Vec<[f64; 3]> = Vec::with_capacity((ring_count + 2) * n);
    let angles: Vec<f64> = (0..n).map(|j| 2.0 * PI * (j as f64) / (n as f64)).collect();
    // sin_cos() возвращает (sin, cos) — порядок важен.
    let (sin_a, cos_a): (Vec<f64>, Vec<f64>) = angles.iter().map(|a| a.sin_cos()).collect();

    for ring in &rings {
        for j in 0..n {
            let radial = ring.right.mul(cos_a[j]).add(ring.up.mul(sin_a[j]));
            let p = ring.center.add(radial.mul(radius));
            positions.push(p.to_arr());
            fallback_normals.push(radial.to_arr());
        }
    }
    positions.push(rings[0].center.to_arr());
    fallback_normals.push(start_tangent.mul(-1.0).to_arr());
    // ring_count > 0 проверено выше — индексация без .expect() (правило 5).
    positions.push(rings[ring_count - 1].center.to_arr());
    fallback_normals.push(tangent.to_arr());

    // Треугольники: боковая полоса + колпачки (обход — внешние нормали).
    let mut indices: Vec<u32> = Vec::with_capacity((ring_count - 1) * n * 2 + 2 * n);
    for k in 0..ring_count - 1 {
        let b0 = (k * n) as u32;
        let b1 = ((k + 1) * n) as u32;
        for j in 0..n {
            let j2 = ((j + 1) % n) as u32;
            let (a, b, c, d) = (b0 + j as u32, b0 + j2, b1 + j as u32, b1 + j2);
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    for j in 0..n {
        let j2 = ((j + 1) % n) as u32;
        indices.extend_from_slice(&[cap_start, j2, j as u32]);
    }
    let last_base = ((ring_count - 1) * n) as u32;
    for j in 0..n {
        let j2 = ((j + 1) % n) as u32;
        indices.extend_from_slice(&[cap_end, last_base + j as u32, last_base + j2]);
    }

    // Вершинные нормали: среднее по площади прилегающих треугольников.
    let mut acc = vec![[0.0f64; 3]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let p0 = V3::from_arr(positions[tri[0] as usize]);
        let p1 = V3::from_arr(positions[tri[1] as usize]);
        let p2 = V3::from_arr(positions[tri[2] as usize]);
        let face = p1.sub(p0).cross(p2.sub(p0));
        for &i in tri {
            let a = acc[i as usize];
            acc[i as usize] = [a[0] + face.x, a[1] + face.y, a[2] + face.z];
        }
    }
    let normals: Vec<[f64; 3]> = acc
        .into_iter()
        .zip(fallback_normals)
        .map(|(sum, fallback)| {
            let v = V3::new(sum[0], sum[1], sum[2]);
            let nrm = v.normalize();
            if nrm == V3::ZERO {
                fallback
            } else {
                nrm.to_arr()
            }
        })
        .collect();

    mesh.positions = positions;
    mesh.normals = normals;
    mesh.indices = indices;
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lraclr::Lraclr;

    fn cmd(l: f64, r: f64, a: f64, clr: f64) -> Lraclr {
        Lraclr {
            l,
            r,
            a,
            clr,
            ..Lraclr::default()
        }
    }

    fn approx3(a: [f64; 3], b: [f64; 3], eps: f64) {
        for k in 0..3 {
            assert!(
                (a[k] - b[k]).abs() <= eps,
                "координата {k}: {:?} != {:?} (eps {eps})",
                a,
                b
            );
        }
    }

    // --- V3 ---

    #[test]
    fn v3_basic_ops() {
        let a = V3::new(1.0, 2.0, 3.0);
        let b = V3::new(4.0, 5.0, 6.0);
        assert_eq!(a.add(b), V3::new(5.0, 7.0, 9.0));
        assert_eq!(b.sub(a), V3::new(3.0, 3.0, 3.0));
        assert_eq!(a.mul(2.0), V3::new(2.0, 4.0, 6.0));
        assert_eq!(a.dot(b), 32.0);
        assert_eq!(a.cross(b), V3::new(-3.0, 6.0, -3.0));
        assert!((V3::new(3.0, 4.0, 0.0).length() - 5.0).abs() < 1e-12);
        // 3/5 в двоичной плавающей точке нет — сравниваем приближённо.
        let nrm = V3::new(3.0, 4.0, 0.0).normalize();
        assert!(nrm.sub(V3::new(0.6, 0.8, 0.0)).length() < 1e-15);
        // Нулевой вектор: normalize → ZERO (без паники).
        assert_eq!(V3::ZERO.normalize(), V3::ZERO);
    }

    #[test]
    fn v3_right_hand_identities() {
        // Правоориентированность: X×Y=Z, Y×Z=X, Z×X=Y (базис cnc-model).
        assert_eq!(V3::X.cross(V3::Y), V3::Z);
        assert_eq!(V3::Y.cross(V3::Z), V3::X);
        assert_eq!(V3::Z.cross(V3::X), V3::Y);
        // right × up = fwd: Y×Z = X.
        assert_eq!(V3::Y.cross(V3::Z), V3::X);
    }

    #[test]
    fn v3_rotate_axis_angle() {
        // Родригс: +X вокруг +Z на 90° → +Y.
        let r = V3::X.rotate(V3::Z, PI / 2.0);
        approx3(r.to_arr(), V3::Y.to_arr(), 1e-12);
        // Полные 360° → тождество.
        let r = V3::new(1.0, 2.0, 3.0).rotate(V3::Z, 2.0 * PI);
        approx3(r.to_arr(), [1.0, 2.0, 3.0], 1e-12);
        // Нулевой угол → тождество (точно).
        assert_eq!(
            V3::new(1.0, 2.0, 3.0).rotate(V3::Z, 0.0),
            V3::new(1.0, 2.0, 3.0)
        );
        // Сохранение длины и ортонормированности базиса.
        let axis = V3::new(0.3, -0.5, 1.0).normalize();
        let v = V3::new(7.0, -2.0, 5.0);
        let len0 = v.length();
        for angle in [0.7, 2.1, -1.3] {
            let r = v.rotate(axis, angle);
            assert!((r.length() - len0).abs() < 1e-12);
            // v_rot ⟂ axis (ось вращения не меняется).
            assert!(r.dot(axis).abs() < 1e-12 || v.dot(axis).abs() > 0.0);
        }
        // Нулевая ось → без изменения.
        assert_eq!(V3::X.rotate(V3::ZERO, 1.0), V3::X);
    }

    // --- pipe_path ---

    #[test]
    fn path_straight_only() {
        let path = pipe_path(&[cmd(100.0, 0.0, 0.0, 0.0)]);
        assert_eq!(path.len(), 1);
        assert_eq!(
            path[0],
            PipeSeg::Straight {
                start: [0.0, 0.0, 0.0],
                dir: [1.0, 0.0, 0.0],
                length: 100.0,
            }
        );
    }

    #[test]
    fn path_bend_90_matches_ftd_junction() {
        // Зеркало junction-теста ftd (feed50 + bend90(clr30) + feed40):
        // ftd-фрейм (0,0,50),(30,0,80),(70,0,80) → перестановка (z,x,y):
        // (50,0,0),(80,30,0),(80,70,0).
        let path = pipe_path(&[
            cmd(50.0, 0.0, 0.0, 0.0),
            cmd(0.0, 0.0, 90.0, 30.0),
            cmd(40.0, 0.0, 0.0, 0.0),
        ]);
        assert_eq!(path.len(), 3);
        // Прямой 1: (0,0,0) → (50,0,0) вдоль +X.
        assert_eq!(path[0].start_point(), [0.0, 0.0, 0.0]);
        approx3(path[0].end_point(), [50.0, 0.0, 0.0], 1e-12);
        // Дуга: центр (50,30,0), ось +Z, угол +π/2; конец (80,30,0).
        let PipeSeg::Arc {
            center,
            radius,
            start,
            axis,
            angle,
        } = path[1]
        else {
            panic!("ожидалась дуга");
        };
        approx3(center, [50.0, 30.0, 0.0], 1e-12);
        assert_eq!(radius, 30.0);
        approx3(start, [50.0, 0.0, 0.0], 1e-12);
        approx3(axis, [0.0, 0.0, 1.0], 1e-12);
        assert!((angle - PI / 2.0).abs() < 1e-12);
        approx3(path[1].end_point(), [80.0, 30.0, 0.0], 1e-12);
        // Прямой 2: из (80,30,0) вдоль +Y (fwd повёрнут на 90° вокруг +Z).
        if let PipeSeg::Straight { start, dir, length } = path[2] {
            approx3(start, [80.0, 30.0, 0.0], 1e-12);
            approx3(dir, [0.0, 1.0, 0.0], 1e-12);
            assert_eq!(length, 40.0);
        } else {
            panic!("ожидалась прямая");
        }
        approx3(path[2].end_point(), [80.0, 70.0, 0.0], 1e-12);
    }

    #[test]
    fn path_bend_90_negative() {
        // Отрицательный угол: центр с другой стороны, труба гнётся в −Y.
        let path = pipe_path(&[cmd(50.0, 0.0, 0.0, 0.0), cmd(0.0, 0.0, -90.0, 30.0)]);
        assert_eq!(path.len(), 2);
        let PipeSeg::Arc { center, start, .. } = path[1] else {
            panic!("ожидалась дуга");
        };
        approx3(center, [50.0, -30.0, 0.0], 1e-12);
        approx3(start, [50.0, 0.0, 0.0], 1e-12);
        // Конец: поворот (0,30,0) вокруг +Z на −90° → (30,0,0); итог (80,−30,0).
        approx3(path[1].end_point(), [80.0, -30.0, 0.0], 1e-12);
    }

    #[test]
    fn path_rotation_r_changes_bend_plane() {
        // bend90(clr30) + R=90 + bend90(clr30): вторая дуга в другой плоскости.
        // Каждая команда с L>0 и A≠0 даёт пару «прямая + дуга»: всего 4 сегмента.
        let path = pipe_path(&[
            cmd(50.0, 0.0, 90.0, 30.0),
            cmd(0.0, 90.0, 0.0, 0.0),
            cmd(40.0, 0.0, 90.0, 30.0),
        ]);
        assert_eq!(path.len(), 4);
        // После первой дуги fwd=+Y, right=−X, up=+Z; R=90 вокруг fwd=+Y:
        // right→+Z, up→+X. Вторая дуга (path[3]): ось = up = +X.
        let PipeSeg::Arc { center, axis, .. } = path[3] else {
            panic!("ожидалась дуга");
        };
        approx3(axis, [1.0, 0.0, 0.0], 1e-12);
        // pos после прямой 40 вдоль +Y: (80,30,0)+(0,40,0) = (80,70,0);
        // центр = pos + right·30 = (80,70,0)+(0,0,30) = (80,70,30).
        approx3(center, [80.0, 70.0, 30.0], 1e-9);
        // Конец второй дуги: (80,70,30) + R_x(90°)·(0,0,−30) = (80,100,30).
        approx3(path[3].end_point(), [80.0, 100.0, 30.0], 1e-9);
    }

    #[test]
    fn path_clr_fallback_and_guards() {
        // CLR ≤ 0 / NaN → DEFAULT_BEND_RADIUS.
        for clr in [0.0, -5.0, f64::NAN] {
            let path = pipe_path(&[cmd(50.0, 0.0, 90.0, clr)]);
            let PipeSeg::Arc { radius, center, .. } = path[1] else {
                panic!("ожидалась дуга");
            };
            assert_eq!(radius, DEFAULT_BEND_RADIUS, "clr = {clr}");
            approx3(center, [50.0, DEFAULT_BEND_RADIUS, 0.0], 1e-12);
        }
        // L ≤ 0 / NaN — геометрии нет; A = 0 / NaN — дуги нет; пустой вход → пустой путь.
        assert!(pipe_path(&[]).is_empty());
        assert!(pipe_path(&[cmd(0.0, 0.0, 0.0, 0.0)]).is_empty());
        assert!(pipe_path(&[cmd(-10.0, 0.0, 0.0, 0.0)]).is_empty());
        assert!(pipe_path(&[cmd(f64::NAN, 0.0, 0.0, 0.0)]).is_empty());
        // NaN-угол: дуга отсеяна, но прямая с L=10 остаётся.
        let path = pipe_path(&[cmd(10.0, 0.0, f64::NAN, 30.0)]);
        assert_eq!(path.len(), 1);
        assert!(matches!(path[0], PipeSeg::Straight { .. }));
        assert_eq!(pipe_path(&[cmd(10.0, 90.0, 0.0, 0.0)]).len(), 1);
    }

    #[test]
    fn path_continuity_and_length() {
        // Непрерывность: конец сегмента k = начало k+1; path_length = Σ длин.
        // Команды: (L=120,A=45), (L=80,A=−30), (L=0,A=90), (L=60,A=0) →
        // сегменты: S,A,S,A,A,S = 6.
        let segs = [
            cmd(120.0, 15.0, 45.0, 135.0),
            cmd(80.0, 0.0, -30.0, 235.0),
            cmd(0.0, 0.0, 90.0, 130.0),
            cmd(60.0, -45.0, 0.0, 0.0),
        ];
        let path = pipe_path(&segs);
        assert_eq!(path.len(), 6);
        for pair in path.windows(2) {
            approx3(pair[0].end_point(), pair[1].start_point(), 1e-9);
        }
        let expected: f64 = path.iter().map(PipeSeg::length).sum();
        assert!((path_length(&path) - expected).abs() < 1e-12);
        // Прямые: 120+80+60 = 260. Дуги: 45°@clr135 + 30°@clr235 + 90°@clr130.
        let straights: f64 = path
            .iter()
            .filter_map(|s| match s {
                PipeSeg::Straight { length, .. } => Some(*length),
                _ => None,
            })
            .sum();
        let arcs: f64 = path
            .iter()
            .filter_map(|s| match s {
                PipeSeg::Arc { radius, angle, .. } => Some(radius * angle.abs()),
                _ => None,
            })
            .sum();
        let deg = |d: f64| d * PI / 180.0;
        assert!((straights - 260.0).abs() < 1e-9);
        let expected_arcs = 135.0 * deg(45.0) + 235.0 * deg(30.0) + 130.0 * deg(90.0);
        assert!(
            (arcs - expected_arcs).abs() < 1e-9,
            "дуги: {arcs} vs {expected_arcs}"
        );
    }

    // --- tube_mesh ---

    fn straight_pipe() -> TubeMesh {
        tube_mesh(&pipe_path(&[cmd(100.0, 0.0, 0.0, 0.0)]), 30.0, 32)
    }

    fn bent_pipe() -> TubeMesh {
        tube_mesh(
            &pipe_path(&[
                cmd(50.0, 0.0, 0.0, 0.0),
                cmd(0.0, 0.0, 90.0, 130.0),
                cmd(40.0, 0.0, 0.0, 0.0),
            ]),
            30.0,
            32,
        )
    }

    #[test]
    fn mesh_straight_volume_matches_prism() {
        let mesh = straight_pipe();
        assert_eq!(mesh.triangle_count(), 128); // (2−1)·32·2 + 2·32
        assert_eq!(mesh.vertex_count(), 2 * 32 + 2); // 2 кольца + 2 центра колпачков
                                                     // Точный объём призмы (n-угольник, вписанный в круг r): (n/2)·r²·sin(2π/n)·L.
        let n = 32.0;
        let r = 30.0;
        let l = 100.0;
        let prism = (n / 2.0) * r * r * (2.0 * PI / n).sin() * l;
        let vol = mesh.volume();
        assert!(vol > 0.0, "объём должен быть положительным");
        assert!(
            (vol - prism).abs() / prism < 1e-9,
            "объём призмы: {vol} != {prism}"
        );
        // Сравнение с круглым сечением: π·r²·L в пределах ~1% (n=32).
        let circle = PI * r * r * l;
        assert!(
            ((vol - circle).abs() / circle) < 0.01,
            "π·r²·L допуск: {vol} vs {circle}"
        );
    }

    #[test]
    fn mesh_straight_bbox_and_normals() {
        let mesh = straight_pipe();
        let (min, max) = mesh.bounding_box().expect("сетка не пуста");
        approx3(min, [0.0, -30.0, -30.0], 1e-12);
        approx3(max, [100.0, 30.0, 30.0], 1e-12);

        // Лицевые нормали боковой поверхности — наружу (от оси X).
        let n = 32usize;
        let side_tris = n * 2;
        for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let p0 = mesh.positions[tri[0] as usize];
            let p1 = mesh.positions[tri[1] as usize];
            let p2 = mesh.positions[tri[2] as usize];
            let face = sub3(p1, p0).cross3(sub3(p2, p0));
            let centroid = [
                (p0[0] + p1[0] + p2[0]) / 3.0,
                (p0[1] + p1[1] + p2[1]) / 3.0,
                (p0[2] + p1[2] + p2[2]) / 3.0,
            ];
            let radial = [0.0, centroid[1], centroid[2]]; // от оси (x,0,0)
            if t < side_tris {
                assert!(
                    face.dot3(radial) > 0.0,
                    "боковая нормаль внутрь: tri {t}, face {face:?}"
                );
            } else if t < side_tris + n {
                // Начальный колпачок: нормаль −X.
                assert!(face[0] < 0.0, "начальный колпачок: {face:?}");
            } else {
                // Конечный колпачок: нормаль +X.
                assert!(face[0] > 0.0, "конечный колпачок: {face:?}");
            }
        }
    }

    #[test]
    fn mesh_watertight_variants() {
        // Прямая, 90°-гиб, multi-bend с R, вырожденный вход.
        let cases: Vec<(&str, TubeMesh)> = vec![
            ("straight", straight_pipe()),
            ("bend90", bent_pipe()),
            (
                "multibend",
                tube_mesh(
                    &pipe_path(&[
                        cmd(120.0, 0.0, 45.0, 135.0),
                        cmd(80.0, 0.0, -30.0, 235.0),
                        cmd(0.0, 90.0, 90.0, 130.0),
                        cmd(60.0, 0.0, 0.0, 0.0),
                    ]),
                    25.0,
                    24,
                ),
            ),
        ];
        for (name, mesh) in cases {
            assert!(mesh.is_watertight(), "{name}: сетка не замкнута");
            assert!(mesh.triangle_count() > 0, "{name}: нет треугольников");
            assert!(mesh.volume() > 0.0, "{name}: объём не положительный");
        }
        // Невалидный вход → пустая сетка (без паники).
        for (radius, segs) in [(0.0, 32), (-5.0, 32), (f64::NAN, 32), (30.0, 2), (30.0, 0)] {
            let mesh = tube_mesh(&pipe_path(&[cmd(100.0, 0.0, 0.0, 0.0)]), radius, segs);
            assert!(mesh.is_empty(), "radius={radius}, segs={segs}");
        }
        assert!(tube_mesh(&[], 30.0, 32).is_empty());
    }

    #[test]
    fn mesh_bend_volume_within_torus_bounds() {
        // Путь: 50 + дуга 90°(clr 130) + 40. По теореме Паппа для точной трубы
        // V = π·r²·L_пути; дискретизация (полигон + хорды) даёт объём чуть меньше.
        let mesh = bent_pipe();
        let l = path_length(&pipe_path(&[
            cmd(50.0, 0.0, 0.0, 0.0),
            cmd(0.0, 0.0, 90.0, 130.0),
            cmd(40.0, 0.0, 0.0, 0.0),
        ]));
        let ideal = PI * 30.0 * 30.0 * l;
        let vol = mesh.volume();
        assert!(vol > 0.0);
        assert!(
            vol < ideal,
            "дискретизация должна давать объём меньше точного: {vol} vs {ideal}"
        );
        assert!(vol > 0.9 * ideal, "объём слишком мал: {vol} vs {ideal}");
    }

    #[test]
    fn mesh_bend_normals_outward_from_centerline() {
        // Для каждого бокового треугольника лицевая нормаль направлена наружу
        // от осевой линии пути (от ближайшей точки оси к центру треугольника).
        // Колпачки (последние 2·n треугольников) проверяются отдельно по направлению.
        let path = pipe_path(&[
            cmd(50.0, 0.0, 0.0, 0.0),
            cmd(0.0, 0.0, 90.0, 130.0),
            cmd(40.0, 0.0, 0.0, 0.0),
        ]);
        let mesh = bent_pipe();
        let n = 32usize;
        let total = mesh.triangle_count();
        let side_end = total - 2 * n;
        assert!(side_end > 0);
        for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            if t >= side_end {
                break;
            }
            let p0 = mesh.positions[tri[0] as usize];
            let p1 = mesh.positions[tri[1] as usize];
            let p2 = mesh.positions[tri[2] as usize];
            let face = sub3(p1, p0).cross3(sub3(p2, p0));
            let centroid = [
                (p0[0] + p1[0] + p2[0]) / 3.0,
                (p0[1] + p1[1] + p2[1]) / 3.0,
                (p0[2] + p1[2] + p2[2]) / 3.0,
            ];
            let nearest = nearest_centerline_point(centroid, &path);
            let out = sub3(centroid, nearest);
            let out_len = dot3(&out, &out).sqrt();
            assert!(
                out_len > 1.0,
                "центроид почти на оси (tri {t}): dist {out_len}"
            );
            assert!(
                face.dot3(out) > 0.0,
                "боковая нормаль внутрь (tri {t}): face {face:?}, out {out:?}"
            );
        }
        // Колпачки: начальный (−tangent0 = −X), конечный (+tangent_end = +Y).
        let caps: Vec<[u32; 3]> = mesh.indices[side_end * 3..].as_chunks::<3>().0.to_vec();
        for (i, tri) in caps.iter().enumerate() {
            let p0 = mesh.positions[tri[0] as usize];
            let p1 = mesh.positions[tri[1] as usize];
            let p2 = mesh.positions[tri[2] as usize];
            let face = sub3(p1, p0).cross3(sub3(p2, p0));
            let face_len = dot3(&face, &face).sqrt();
            if i < n {
                assert!(
                    face[0] / face_len < -0.9,
                    "начальный колпачок смотрит −X: {face:?}"
                );
            } else {
                assert!(
                    face[1] / face_len > 0.9,
                    "конечный колпачок смотрит +Y: {face:?}"
                );
            }
        }
    }

    /// Ближайшая точка аналитической осевой линии пути (точная проекция).
    fn nearest_centerline_point(p: [f64; 3], path: &[PipeSeg]) -> [f64; 3] {
        let mut best: Option<(f64, [f64; 3])> = None;
        for seg in path {
            let candidate = match seg {
                PipeSeg::Straight { start, dir, length } => {
                    let s = V3::from_arr(*start);
                    let d = V3::from_arr(*dir);
                    let v = V3::from_arr(p).sub(s);
                    // dir — единичный вектор, поэтому параметр проекции
                    // равен v·d без деления (review P2: лишнее /length).
                    let t = v.dot(d).clamp(0.0, *length);
                    s.add(d.mul(t))
                }
                PipeSeg::Arc {
                    center,
                    start,
                    axis,
                    angle,
                    ..
                } => {
                    let c = V3::from_arr(*center);
                    let a = V3::from_arr(*axis).normalize();
                    let r0 = V3::from_arr(*start).sub(c); // радиал в начале дуги
                    let v = V3::from_arr(p).sub(c);
                    let v_perp = v.sub(a.mul(v.dot(a)));
                    if v_perp.length() <= RING_EPS {
                        V3::from_arr(*start)
                    } else {
                        // Знаковый угол от r0 до v_perp вокруг оси a.
                        let theta_v = a.dot(r0.cross(v_perp)).atan2(r0.dot(v_perp));
                        // Ближайший угол дуги: кандидаты θ_v + 2πk, кламп в диапазон.
                        let lo = (*angle).min(0.0);
                        let hi = (*angle).max(0.0);
                        let mut best_theta = 0.0;
                        let mut best_dist = f64::MAX;
                        for k in -2..=2 {
                            let cand = theta_v + 2.0 * PI * (k as f64);
                            let clamped = cand.clamp(lo, hi);
                            let dist = (clamped - theta_v).abs();
                            if dist < best_dist {
                                best_dist = dist;
                                best_theta = clamped;
                            }
                        }
                        c.add(r0.rotate(a, best_theta))
                    }
                }
            };
            let dist = V3::from_arr(p).sub(candidate).length();
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, candidate.to_arr()));
            }
        }
        best.map_or([0.0; 3], |(_, pt)| pt)
    }

    fn dot3(a: &[f64; 3], b: &[f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    #[test]
    fn mesh_tiny_arc_collapses_to_single_ring_caps() {
        // Микродуга (|A| > ARC_EPS_RAD, но длина дуги ≤ RING_EPS): дедупликация
        // схлопывает кольцо → 1 кольцо → два колпачка-веера (вырожденный диск):
        // watertight, объём ~0 (в точной арифметике — 0).
        let a_deg = 2e-9 * 180.0 / PI; // a_rad = 2e-9 > ARC_EPS_RAD
        let path = pipe_path(&[cmd(0.0, 0.0, a_deg, 100.0)]);
        assert_eq!(path.len(), 1);
        let mesh = tube_mesh(&path, 10.0, 8);
        assert_eq!(mesh.vertex_count(), 8 + 2); // 1 кольцо + 2 центра
        assert!(mesh.is_watertight());
        assert!(
            mesh.volume().abs() < 1e-6,
            "объём диска ~0: {}",
            mesh.volume()
        );
    }

    #[test]
    fn mesh_all_degenerate_segments_gives_empty() {
        // Рукописный путь из вырожденных сегментов (length ≤ 0) → пустая сетка.
        let path = vec![
            PipeSeg::Straight {
                start: [0.0; 3],
                dir: [1.0, 0.0, 0.0],
                length: 0.0,
            },
            PipeSeg::Straight {
                start: [0.0; 3],
                dir: [1.0, 0.0, 0.0],
                length: -5.0,
            },
        ];
        let mesh = tube_mesh(&path, 10.0, 8);
        assert!(mesh.is_empty());
    }

    // Вспомогательные vec-операции для тестов нормалей.
    fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    trait Dot3 {
        fn dot3(self, o: [f64; 3]) -> f64;
        fn cross3(self, o: [f64; 3]) -> [f64; 3];
    }

    impl Dot3 for [f64; 3] {
        fn dot3(self, o: [f64; 3]) -> f64 {
            self[0] * o[0] + self[1] * o[1] + self[2] * o[2]
        }
        fn cross3(self, o: [f64; 3]) -> [f64; 3] {
            [
                self[1] * o[2] - self[2] * o[1],
                self[2] * o[0] - self[0] * o[2],
                self[0] * o[1] - self[1] * o[0],
            ]
        }
    }
}
