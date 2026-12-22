//! Типизированные ошибки крейта `cnc-model` (`thiserror = "2"`).

use std::path::Path;

/// Ошибка предметной модели или кодека рецептов/CSV/журнала аварий.
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// Размер бинарного рецепта отличен от 26591/26592 байт.
    #[error("invalid binary recipe size: {size} bytes (expected 26591 or 26592)")]
    InvalidLength {
        /// Фактический размер файла/буфера в байтах.
        size: usize,
    },

    /// Хвост усечённого рецепта (26591 B) не является `True`/`False`.
    #[error("invalid tail of a truncated recipe: {tail:?}")]
    InvalidTail {
        /// Хвостовые 5 байт как строка.
        tail: String,
    },

    /// Не удалось разобрать число в рекорде бинарного рецепта (или не-конечное
    /// число при кодировании).
    #[error("invalid number in record {record}: {text:?}")]
    InvalidNumber {
        /// Индекс рекорда (1-based нумерация VB не используется; 0-based).
        record: usize,
        /// Текст, не распознанный как число.
        text: String,
    },

    /// Недопустимое значение `Selections` (legacy-баг VB: любая непустая строка
    /// давала `True`; здесь — строгий разбор `"True"`/`"False"`).
    #[error(
        "invalid Selections value in record {record}: {text:?} (expected \"True\" or \"False\")"
    )]
    InvalidSelection {
        /// Индекс рекорда `Selections` (0-based, 4400+i).
        record: usize,
        /// Текст рекорда.
        text: String,
    },

    /// Числовое поле не умещается в фиксированную ASCII-ширину (тихая порча
    /// данных запрещена — явная ошибка).
    #[error("field too wide for {context}: {value:?} (max {max_len} bytes)")]
    FieldTooWide {
        /// Имя поля/контекст (`BukumData[3][5]`, `Ahour`, ...).
        context: String,
        /// Значение, не умещающееся в ширину.
        value: String,
        /// Максимальная ширина в байтах.
        max_len: usize,
    },

    /// База масштабирования скорости `<= 0` (деление в `speed_to_percent`
    /// лишено смысла; VB-аналог делит на `ParSettings(0,0)`).
    #[error("speed scaling base must be > 0, got {base}")]
    InvalidBase {
        /// Неверная база.
        base: f64,
    },

    /// Недопустимое число колонок в строке YBC CSV (ожидаются 2, 5 или 7).
    #[error("line {line}: invalid column count {count} (expected 2, 5 or 7)")]
    InvalidColumnCount {
        /// Номер строки (1-based).
        line: usize,
        /// Фактическое число колонок.
        count: usize,
    },

    /// Неверное число в строке YBC CSV.
    #[error("line {line}, column {column}: invalid number {text:?}")]
    InvalidYbcNumber {
        /// Номер строки (1-based).
        line: usize,
        /// Номер колонки (1-based).
        column: usize,
        /// Текст ячейки.
        text: String,
    },

    /// Файл не является YBC-программой (например, сторонний `xyz.csv`).
    #[error("not a YBC program: {reason}")]
    NotYbcFormat {
        /// Причина отказа.
        reason: String,
    },

    /// Поле HEX-рецепта не является 4-символьным hex-числом.
    #[error("invalid hex field {field:?} at byte offset {offset}")]
    InvalidHexField {
        /// Текст поля.
        field: String,
        /// Смещение поля в файле (байты).
        offset: usize,
    },

    /// Некорректный HEX-рецепт (размер не кратен 4 или меньше заголовка).
    #[error("invalid hex recipe: {reason}")]
    InvalidHexRecipe {
        /// Причина.
        reason: String,
    },

    /// Индекс записи журнала аварий вне диапазона файла.
    #[error("alarm record {index} is out of range (file holds {count} records)")]
    AlarmRecordOutOfRange {
        /// Запрошенный индекс записи.
        index: usize,
        /// Число записей в файле.
        count: usize,
    },

    /// Размер журнала аварий не кратен 22 байтам.
    #[error("alarm file is not a multiple of 22 bytes: {len}")]
    AlarmFileMisaligned {
        /// Фактический размер файла.
        len: usize,
    },

    /// Ошибка ввода-вывода файловой системы.
    #[error("I/O error at {path:?}: {source}")]
    Io {
        /// Путь файла (если известен).
        path: Option<std::path::PathBuf>,
        /// Исходная ошибка.
        #[source]
        source: std::io::Error,
    },
}

impl ModelError {
    /// Обёртка `io::Error` с указанием пути файла (принимает `Option<P: AsRef<Path>>`,
    /// чтобы вызывающий код мог передавать и `Option<&Path>`, и `Option<PathBuf>`).
    pub(crate) fn io<P: AsRef<Path>>(path: Option<P>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.map(|p| p.as_ref().to_path_buf()),
            source,
        }
    }
}

impl From<std::io::Error> for ModelError {
    fn from(source: std::io::Error) -> Self {
        Self::Io { path: None, source }
    }
}
