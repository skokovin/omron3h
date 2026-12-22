//! Регрессия границы чанка: поэлементная запись (стратегия B, TASK17) должна
//! быть видна при ЧАНКОВОМ чтении всего массива.
//!
//! Ловушка: размер чанка чтения 492 B не кратен 8 — LREAL-элемент попадает
//! между границами чанков (элемент 61: байты 488–496, чанки 0–492 и 492–984).
//! Оверлей записанных ячеек при нарезке обязан обрабатывать ЧАСТИЧНОЕ
//! пересечение ячейки с окном чанка, иначе элемент «теряется» (баг,
//! найденный при обкатке стратегии B загрузчика рецепта).

use cnc_plc::cip::{read_bytes_chunked, read_tag_element, write_tag, WriteValue};
use cnc_plc::eip::EipClient;
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use std::time::Duration;

#[test]
fn element_write_visible_in_chunk_read() {
    let mock = MockPlc::start_with_options(
        "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
        MockOptions {
            accept_writes: true,
            reject_chunked_writes: true,
            ..MockOptions::default()
        },
    )
    .expect("mock");

    let mut client = EipClient::with_timeouts(
        ("127.0.0.1", mock.addr().port()),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .expect("connect");
    client.register_session().expect("session");

    // Поэлементные записи: BukumData[0][0..20] = col as f64.
    for col in 0..20u16 {
        write_tag(
            &mut client,
            "BukumData",
            &[0, col],
            WriteValue::Lreal(col as f64),
        )
        .expect("element write");
    }

    // Точечное чтение — должно вернуть записанное.
    let reply = read_tag_element(&mut client, "BukumData", &[0, 7]).expect("element read");
    assert_eq!(reply.data.len(), 8);
    assert_eq!(f64::from_le_bytes(reply.data.try_into().expect("8 B")), 7.0);

    // Чанковое чтение — тоже должно видеть ячейки.
    let chunk = read_bytes_chunked(&mut client, "BukumData", 160, 160).expect("chunk read");
    assert_eq!(chunk.len(), 160);
    for col in 0..20usize {
        let got = f64::from_le_bytes(chunk[col * 8..col * 8 + 8].try_into().expect("8 B"));
        assert_eq!(got, col as f64, "колонка {col}");
    }

    // Полный массив: 1000 элементов, затем полное чанковое чтение 8000 B
    // (как верификация после стратегии B загрузчика рецепта).
    for idx in 0..1000usize {
        let (row, col) = (idx / 20, idx % 20);
        write_tag(
            &mut client,
            "BukumData",
            &[row as u16, col as u16],
            WriteValue::Lreal(idx as f64),
        )
        .expect("element write");
    }
    let full = read_bytes_chunked(&mut client, "BukumData", 8000, 492).expect("full read");
    assert_eq!(full.len(), 8000);
    for idx in 0..1000usize {
        let got = f64::from_le_bytes(full[idx * 8..idx * 8 + 8].try_into().expect("8 B"));
        assert_eq!(got, idx as f64, "элемент {idx}");
    }
}
