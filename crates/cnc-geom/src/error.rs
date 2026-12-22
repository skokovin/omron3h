//! Типизированные ошибки крейта `cnc-geom` (`thiserror = "2"`).

use std::path::PathBuf;

/// Ошибка геометрии: осевой линии, перевода в `BukumStep`, STEP-импорта или лимитов.
#[derive(Debug, thiserror::Error)]
pub enum GeomError {
    /// Осевая линия пуста (нет ни одного сегмента).
    #[error("centerline is empty")]
    EmptyCenterline,

    /// Разрыв осевой линии: следующий сегмент не соединяется с концом цепочки.
    #[error(
        "centerline gap at segment {index}: distance {gap_mm} mm exceeds tolerance {tol_mm} mm"
    )]
    Disconnected {
        /// Индекс сегмента, с которого цепочка обрывается.
        index: usize,
        /// Расстояние от конца цепочки до ближайшего свободной сегмента.
        gap_mm: f64,
        /// Допустимый зазор соединения.
        tol_mm: f64,
    },

    /// Ветвление: в точке соединения найдено более одного кандидата продолжения.
    #[error("centerline branches at segment {index}: {count} continuation candidates")]
    Branched {
        /// Индекс сегмента, в котором обнаружено ветвление.
        index: usize,
        /// Число кандидатов продолжения.
        count: usize,
    },

    /// Замкнутый цикл: цепочка возвращается в свою начальную точку.
    #[error("centerline forms a closed loop at segment {index}")]
    ClosedLoop {
        /// Индекс сегмента, замыкающего цикл.
        index: usize,
    },

    /// Невалидный радиус (`<= 0` или не-конечный).
    #[error("invalid radius: {radius} (expected finite > 0)")]
    InvalidRadius {
        /// Неверное значение радиуса.
        radius: f64,
    },

    /// Невалидный угол (свод гиба вне `(-360, 360)` градусов либо не-конечный).
    #[error("invalid angle: {angle_deg} degrees")]
    InvalidAngle {
        /// Неверное значение угла в градусах.
        angle_deg: f64,
    },

    /// Невалидная подача (`< 0` или не-конечная длина отрезка).
    #[error("invalid feed: {feed} (expected finite >= 0)")]
    InvalidFeed {
        /// Неверное значение подачи/длины.
        feed: f64,
    },

    /// Невалидный номер kalıp (вне `1..=4`).
    #[error("invalid mould number: {mould_no} (expected 1..=4)")]
    InvalidMouldNo {
        /// Неверный номер матрицы.
        mould_no: f64,
    },

    /// Нарушена структура осевой линии/опций преобразования (см. сообщение).
    #[error("invalid centerline structure: {message}")]
    InvalidStructure {
        /// Человекочитаемое описание нарушения.
        message: String,
    },

    /// Не поддерживаемая STEP-сущность (NURBS/B-rep без осевой линии и т.п.).
    #[error("unsupported STEP geometry: {entity}")]
    UnsupportedStepGeometry {
        /// Имя неподдерживаемой сущности/контекст.
        entity: String,
    },

    /// Ошибка разбора ISO 10303-21 (синтаксис STEP).
    #[error("STEP parse error: {message}")]
    StepParse {
        /// Сообщение парсера.
        message: String,
    },

    /// В STEP-файле нет геометрии осевой линии/трубы.
    #[error("STEP file contains no centerline or tubular geometry")]
    StepNoCenterline,

    /// Превышен лимит строк `BukumData` (50, включая `End`).
    #[error("bukum rows limit exceeded: {count} rows > {limit}")]
    RowLimitExceeded {
        /// Фактическое число строк.
        count: usize,
        /// Разрешённый лимит.
        limit: usize,
    },

    /// Ошибка ввода-вывода файловой системы.
    #[error("I/O error at {path:?}: {source}")]
    Io {
        /// Путь файла (если известен).
        path: Option<PathBuf>,
        /// Исходная ошибка.
        #[source]
        source: std::io::Error,
    },
}

impl GeomError {
    /// Обёртка `io::Error` с указанием пути файла.
    pub(crate) fn io<P: AsRef<std::path::Path>>(path: Option<P>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.map(|p| p.as_ref().to_path_buf()),
            source,
        }
    }
}

impl From<std::io::Error> for GeomError {
    fn from(source: std::io::Error) -> Self {
        Self::Io { path: None, source }
    }
}
