//! Интеграционный тест TASK17: реальный рецепт-фикстура («daf x-g alt boru
//! 24», 26591 B — усечённый хвост `Selections[31]`) через полный исполнитель
//! загрузки `execute_recipe_load` против MockPlc-стенда (реальный станок не
//! трогаем).
//!
//! Цепочка: разбор файла (`cnc_model::binary_recipe`) → гейты (SON, движение)
//! → чанковая запись стратегии A (`BukumData → Settings → Selections`,
//! порядок VB) → read-back → полная верификация с якорями → Success.

use std::time::Duration;

use cnc_hmi::recipe_load::{
    LoadResult, LoadStrategy, SelectionsMode, execute_recipe_load, son_row,
};
use cnc_model::binary_recipe::parse_binary_recipe;
use cnc_plc::cip::{decode_lreal_slice, read_tag_element, read_tag_scalar};
use cnc_plc::eip::EipClient;
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::PlcConfig;
use cnc_plc::tags::{TAG_AXIS_STATUS, TAG_BUKUM_DATA, TAG_SELECTIONS, TAG_SETTINGS};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cnc-model/tests/fixtures/daf_x-g_alt_boru_24"
);

fn fixture_recipe() -> cnc_model::binary_recipe::BinaryRecipe {
    let bytes = std::fs::read(FIXTURE).expect("рецепт-фикстура на месте");
    parse_binary_recipe(&bytes).expect("фикстура парсится")
}

fn client_for(mock: &MockPlc) -> EipClient {
    let mut client = EipClient::with_timeouts(
        ("127.0.0.1", mock.addr().port()),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .expect("connect");
    client.register_session().expect("session");
    client
}

#[test]
fn real_recipe_loads_into_mock_plc_with_anchors() {
    let recipe = fixture_recipe();

    // Гейт SON: в реальном рецепте строка SON есть (RECIPE_LOAD_FLOW §11).
    let son = son_row(&recipe.bukum_rows).expect("SON-строка в реальном рецепте");

    // Стенд: записи принимаются, гейт движения проходит (оверрайд ячеек —
    // базовые значения мока гейт не проходят).
    let mock = MockPlc::start_with_options(
        "127.0.0.1:0".parse::<std::net::SocketAddr>().expect("addr"),
        MockOptions {
            accept_writes: true,
            cell_overrides: vec![
                ((TAG_AXIS_STATUS.to_owned(), 9, 1), 2.0),
                ((TAG_AXIS_STATUS.to_owned(), 9, 2), 0.0),
            ],
            ..MockOptions::default()
        },
    )
    .expect("mock");

    let config = PlcConfig {
        ip: "127.0.0.1".to_owned(),
        port: mock.addr().port(),
        connect_timeout: Duration::from_secs(2),
        io_timeout: Duration::from_secs(2),
        ..PlcConfig::default()
    };

    let report = execute_recipe_load(
        &config,
        "daf x-g alt boru 24",
        &recipe,
        SelectionsMode::Honest,
        None,
    );

    assert_eq!(report.result, LoadResult::Success, "{}", report.message);
    assert_eq!(report.strategy, LoadStrategy::Chunked);
    // 17 чанков BukumData + 7 Settings = 24 подтверждённых чанка (§11.2).
    assert_eq!(report.confirmed.len(), 24);

    // Якоря (§11.3): BukumData[0][0], SON-строка, Settings[9][0..3], маска.
    let mut client = client_for(&mock);
    // BukumData[0][0] из рецепта.
    let reply = read_tag_element(&mut client, TAG_BUKUM_DATA, &[0, 0]).expect("anchor [0][0]");
    assert_eq!(
        decode_lreal_slice(&reply.data).expect("decode"),
        vec![recipe.bukum_rows[0][0]]
    );
    // SON-строка (opcode & 16 = 16).
    let reply =
        read_tag_element(&mut client, TAG_BUKUM_DATA, &[son as u16, 0]).expect("anchor SON");
    assert_eq!(
        decode_lreal_slice(&reply.data).expect("decode"),
        vec![recipe.bukum_rows[son][0]]
    );
    // Settings[9][0..3] — таблица калипов (диаметр + kalıp-радиусы).
    for col in 0..4u16 {
        let reply =
            read_tag_element(&mut client, TAG_SETTINGS, &[9, col]).expect("anchor Settings");
        assert_eq!(
            decode_lreal_slice(&reply.data).expect("decode"),
            vec![recipe.settings[9][usize::from(col)]]
        );
    }
    // Маска Selections — честно из файла (не legacy all-True).
    let reply = read_tag_scalar(&mut client, TAG_SELECTIONS).expect("anchor mask");
    let bits = cnc_plc::cip::decode_bool32_mask(&reply.data).expect("decode mask");
    assert_eq!(bits, recipe.selections, "маска = биты файла");
}
