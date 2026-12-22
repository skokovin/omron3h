//! Точка входа: Bevy-приложение c egui-экраном FormMain (киоск 1024×729),
//! экраном Otomatik (TASK12) и экраном Reçete (TASK17).
//!
//! Окно без decorations и нерастягиваемое (аналог FormBorderStyle.None из VB);
//! заголовок «cnc-hmi». Навигация: FormMain → Otomatik по кнопке
//! «Otomatik Çalışma» (Button2, Tag «Otomatik»); FormMain → Reçete по кнопке
//! «Reçete Sayfası» (Button5, Tag «Reçete», TASK17); возврат — кнопкой «Menü»
//! на экранах Otomatik/Reçete (аналог оригинального MenuExit → FormMain).
//!
//! Источник данных экрана Otomatik (TASK13) — фоновый [`PlcPoller`]
//! (cnc-plc): экран Otomatik получает живую [`OtomatikModel`] из
//! `PlcSnapshot` ([`ScreenSource::Live`]), индикатор связи — в строке статуса.
//! CLI:
//! - `--mock` — in-process `MockPlc` (dynamic) на loopback `127.0.0.1:0`;
//! - `--mock <addr:port>` — подключение к внешнему `mock-plc`;
//! - `--addr <ip:port>` — реальный ПЛК;
//! - без флагов — попытка подключения к configured-адресу по умолчанию
//!   (`PlcConfig::default`, NX102 `192.168.250.1:44818`).
//! - `--field-write` — разрешить write-path (TASK16). Дефолтный запуск —
//!   **read-only**: приложение только мониторит (чтение + анимация); записи
//!   в ПЛК (кнопки экрана Otomatik, загрузка рецепта) невозможны — гейт
//!   [`cnc_hmi::write_path::write_gate`] отказывает с `"WRITE_DISABLED"`.
//!   С `--field-write` каждая запись — по-прежнему только через модальное
//!   подтверждение (TASK15).
//!
//! Безопасность: поллер строго READ-ONLY (`PlcConfig::read_only = true`).
//!
//! Write-path (TASK15/16): запись кнопок экрана Otomatik (сервис CIP `0x4D`) —
//! только при `PlcStatus::Connected` И `--field-write`, через модальное
//! подтверждение, с read-back и откатом UI-состояния при ошибке
//! ([`cnc_hmi::write_path`]); соединение write-path — отдельное (поллер не
//! меняется). Полевой журнал: `--field-log [path]` (дефолт `field_log.txt`
//! рядом с исполняемым файлом) — все операции связи/подтверждения/записи/
//! read-back/откаты с ротацией.
//!
//! 3D-превью трубы (TASK14): `Camera3d` + `DirectionalLight` в общей сцене;
//! меш строится из программы гибки (`cnc_hmi::pipe_preview` →
//! `cnc_model::pipe3d`) с кэшем перестроек; egui-панель «Önizleme 3D»
//! прозрачная — 3D-сцена просвечивает под egui-оверлеем.
//!
//! Экран Reçete (TASK17): список рецептов с диска (`--recipe-dir <path>`,
//! дефолт `C:\Rolling\Recipe`; битые файлы помечаются, не роняют UI),
//! 3D-превью выбранного рецепта вместо `FileListBox1` (ресурс
//! [`RecipePreviewData`] переключает [`pipe_preview_system`] с live-модели
//! на рецепт) и загрузка «Makineye Yükle»
//! ([`cnc_hmi::recipe_load`]: гейты, чанковая `0x4D` + fallback, read-back,
//! верификация с якорями, полевой журнал). `--legacy-selections` — запись
//! `Selections` все-True (старое поведение VB); по умолчанию — честно из
//! файла.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};

use cnc_hmi::form_main::{FormMainAssets, FormMainState, draw_form_main, load_form_main_assets};
use cnc_hmi::layout;
use cnc_hmi::otomatik_screen::{OtomatikScreenAction, ScreenSource, draw_otomatik_screen};
use cnc_hmi::pipe_preview::{PipeScene, PreviewRegion, RecipePreviewData, pipe_preview_system};
use cnc_hmi::recete_screen::{ReceteAction, ReceteUi, draw_recete_screen};
use cnc_hmi::recipe_list::{RecipeStatus, scan_recipe_dir};
use cnc_hmi::recipe_load::SelectionsMode;
use cnc_hmi::write_path::{FieldLog, FieldOp, WriteUi};
use cnc_model::binary_recipe::parse_binary_recipe;
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::{PlcConfig, PlcPoller};
use cnc_plc::tags::{PollScreen, TAG_BUKUM_DATA, TAG_SETTINGS};

/// Активный экран приложения (FormMain ↔ Otomatik ↔ Reçete; TASK12/17).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Screen {
    /// Главное окно FormMain (VB FormMain).
    #[default]
    FormMain,
    /// Экран «Otomatik Çalışma» (VB FormOtomatik, TASK12).
    Otomatik,
    /// Экран «Reçete Sayfası» (VB FormReçete, TASK17): список рецептов,
    /// 3D-превью, загрузка «Makineye Yükle».
    Recete,
}

/// Цель подключения ПЛК из CLI (TASK13).
#[derive(Debug, Clone, PartialEq, Eq)]
enum PlcTarget {
    /// In-process `MockPlc` (dynamic) на loopback — дефолт `--mock`.
    InProcessMock,
    /// Внешний `mock-plc` по адресу `ip:port` (`--mock <addr>`).
    ExternalMock(String),
    /// Реальный ПЛК: `Some("ip:port")` из `--addr`, `None` — configured-адрес
    /// по умолчанию ([`PlcConfig::default`]).
    Plc(Option<String>),
}

/// Разобранные параметры CLI (TASK13/15/16/17).
#[derive(Debug)]
struct CliOptions {
    /// Цель подключения ПЛК.
    target: PlcTarget,
    /// Путь полевого журнала (`--field-log`; `None` — выключен).
    field_log: Option<PathBuf>,
    /// Каталог рецептов (`--recipe-dir`; `None` — дефолт `C:\Rolling\Recipe`).
    recipe_dir: Option<PathBuf>,
    /// `--legacy-selections`: запись `Selections` все-True (старое поведение
    /// VB-бага Trim); по умолчанию — честно из файла.
    legacy_selections: bool,
    /// `--field-write` (TASK16): разрешить write-path. Дефолт `false` —
    /// запуск read-only (только мониторинг; записи в ПЛК невозможны).
    field_write: bool,
}

/// Результат разбора CLI: справка (`-h`/`--help`) или опции.
#[derive(Debug)]
enum ParsedCli {
    /// Запрошена справка (`usage()` + выход — в [`parse_args`]).
    Help,
    /// Опции запуска.
    Options(CliOptions),
}

/// Каталог рецептов по умолчанию (HMI-ПК станка; RECIPE_LOAD_FLOW §11).
const DEFAULT_RECIPE_DIR: &str = r"C:\Rolling\Recipe";

fn usage() {
    println!("cnc-hmi — HMI станка CANSA 217 CNC32R3_5x (TASK13: live-источник Otomatik)");
    println!(
        "использование: cnc-hmi [--mock [<addr:port>] | --addr <ip:port>] [--field-log [<path>]] [--recipe-dir <path>] [--legacy-selections] [--field-write]"
    );
    println!("  --mock [<addr>]  in-process MockPlc (dynamic) на loopback;");
    println!("                   BukumData/Settings из первого валидного рецепта");
    println!("                   (live-превью = реальная труба);");
    println!("                   с адресом — подключение к внешнему mock-plc");
    println!("  --addr <addr>    реальный ПЛК (ip:port)");
    println!("  --field-write    РАЗРЕШИТЬ записи в ПЛК (write-path);");
    println!("                   дефолт — READ-ONLY (мониторинг; каждая запись");
    println!("                   с этим флагом — только через подтверждение);");
    println!("                   при старте автоматически пишется StartEN_psw=1");
    println!("                   (разрешение пуска, как в старом VB HMI)");
    println!("  --field-log [<path>]");
    println!("                   полевой журнал (TASK15): все операции связи/");
    println!("                   записи/read-back; без пути — field_log.txt рядом");
    println!("                   с исполняемым файлом; ротация по размеру");
    println!("  --recipe-dir <path>");
    println!("                   каталог рецептов экрана Reçete (TASK17; по умолчанию —");
    println!("                   assets/recipe рядом с exe/крейтом, затем {DEFAULT_RECIPE_DIR})");
    println!("  --legacy-selections");
    println!("                   запись Selections все-True (старое поведение VB);");
    println!("                   по умолчанию — честно из файла рецепта");
    println!("  (без флагов)     подключение к configured-адресу по умолчанию");
    println!("  -h, --help       эта справка");
}

/// Разбор аргументов CLI (anyhow — бинарь, правило 7 `AGENTS.md`).
fn parse_args() -> anyhow::Result<CliOptions> {
    match parse_args_from(std::env::args().skip(1))? {
        ParsedCli::Help => {
            usage();
            std::process::exit(0);
        }
        ParsedCli::Options(options) => Ok(options),
    }
}

/// Разбор аргументов из итератора (юнит-тестируем без `std::env::args`).
///
/// Аргументы копируются в `Vec` и обходятся индексом: «value-подобный»
/// следующий аргумент берется ТОЛЬКО если он не начинается с «-» — иначе
/// флаг-без-значения (`--mock`, `--field-log`) НЕ проглатывает следующий
/// флаг (latent-баг исходного парсера: `args.next()` извлекал значение из
/// итератора безусловно; найден тестом TASK16 `--mock --field-write`).
fn parse_args_from(args: impl Iterator<Item = String>) -> anyhow::Result<ParsedCli> {
    let args: Vec<String> = args.collect();
    let mut i = 0usize;
    // Следующий аргумент как значение (не начинается с «-»); иначе None.
    // Макрос (не замыкание): тело раскрывается в месте вызова, без
    // постоянного мутабельного borrow на `i`.
    macro_rules! take_value {
        () => {
            match args.get(i) {
                Some(next) if !next.starts_with('-') => {
                    i += 1;
                    Some(next.clone())
                }
                _ => None,
            }
        };
    }
    let mut target: Option<PlcTarget> = None;
    let mut field_log: Option<PathBuf> = None;
    let mut recipe_dir: Option<PathBuf> = None;
    let mut legacy_selections = false;
    let mut field_write = false;
    while i < args.len() {
        let arg = args[i].clone();
        i += 1;
        let slot = |slot: &mut Option<PlcTarget>, value: PlcTarget| -> anyhow::Result<()> {
            if slot.is_some() {
                anyhow::bail!("цель подключения уже задана (одна из --mock/--addr)");
            }
            *slot = Some(value);
            Ok(())
        };
        match arg.as_str() {
            "--mock" => {
                // `--mock [<addr:port>]`: адрес — следующий аргумент, если он
                // не начинается с «-» (иначе — in-process MockPlc).
                match take_value!() {
                    Some(addr) => slot(&mut target, PlcTarget::ExternalMock(addr))?,
                    None => slot(&mut target, PlcTarget::InProcessMock)?,
                }
            }
            other if other.starts_with("--mock=") => {
                let addr = other["--mock=".len()..].to_owned();
                slot(&mut target, PlcTarget::ExternalMock(addr))?;
            }
            "--addr" => {
                let addr = match args.get(i) {
                    Some(addr) => {
                        i += 1;
                        addr.clone()
                    }
                    None => anyhow::bail!("--addr требует ip:port"),
                };
                slot(&mut target, PlcTarget::Plc(Some(addr)))?;
            }
            other if other.starts_with("--addr=") => {
                let addr = other["--addr=".len()..].to_owned();
                slot(&mut target, PlcTarget::Plc(Some(addr)))?;
            }
            // `--field-write` (TASK16): разрешить write-path; дефолт —
            // read-only (записи в ПЛК запрещены).
            "--field-write" => {
                field_write = true;
            }
            // `--field-log [<path>]`: путь — следующий аргумент, если он не
            // начинается с «-» (иначе — дефолт рядом с исполняемым файлом).
            "--field-log" => match take_value!() {
                Some(path) => field_log = Some(PathBuf::from(path)),
                None => field_log = Some(FieldLog::default_path()),
            },
            other if other.starts_with("--field-log=") => {
                field_log = Some(PathBuf::from(other["--field-log=".len()..].to_owned()));
            }
            // `--recipe-dir <path>` (TASK17): каталог рецептов экрана Reçete.
            "--recipe-dir" => {
                let dir = match args.get(i) {
                    Some(dir) => {
                        i += 1;
                        dir.clone()
                    }
                    None => anyhow::bail!("--recipe-dir требует путь"),
                };
                recipe_dir = Some(PathBuf::from(dir));
            }
            other if other.starts_with("--recipe-dir=") => {
                recipe_dir = Some(PathBuf::from(other["--recipe-dir=".len()..].to_owned()));
            }
            // `--legacy-selections` (TASK17, шаг 5): Selections все-True.
            "--legacy-selections" => {
                legacy_selections = true;
            }
            "-h" | "--help" => return Ok(ParsedCli::Help),
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }
    Ok(ParsedCli::Options(CliOptions {
        target: target.unwrap_or(PlcTarget::Plc(None)),
        field_log,
        recipe_dir,
        legacy_selections,
        field_write,
    }))
}

/// Разбор «ip:port» (TASK13: `--mock <addr>` / `--addr <ip:port>`).
fn parse_addr(raw: &str) -> anyhow::Result<(String, u16)> {
    let (ip, port) = anyhow::Context::with_context(raw.rsplit_once(':'), || {
        format!("адрес должен быть ip:port: {raw}")
    })?;
    let port: u16 =
        anyhow::Context::with_context(port.parse(), || format!("некорректный порт в {raw}"))?;
    Ok((ip.to_owned(), port))
}

/// Конфигурация поллера для реального ПЛК (`--addr` / без флагов).
fn plc_config_for(target: &PlcTarget) -> anyhow::Result<PlcConfig> {
    match target {
        PlcTarget::Plc(Some(addr)) => {
            let (ip, port) = parse_addr(addr)?;
            Ok(PlcConfig {
                ip,
                port,
                ..PlcConfig::default()
            })
        }
        // Без флагов — configured-адрес по умолчанию (NX102 192.168.250.1:44818).
        PlcTarget::Plc(None) => Ok(PlcConfig::default()),
        // Mock-ветки настраиваются в `build_screen_source` (адрес известен там).
        PlcTarget::InProcessMock | PlcTarget::ExternalMock(_) => Ok(PlcConfig::default()),
    }
}

/// Программа/параметры для in-process MockPlc (TASK18): первый валидный
/// рецепт каталога (`--recipe-dir`/дефолт) → сырые массивы `BukumData`
/// (50×20 LREAL) и `Settings` (20×20) для [`MockOptions::initial_arrays`].
/// Возвращает (массивы, имя рецепта или `None` — валидных рецептов нет /
/// файл не парсится; тогда mock остаётся с формулой-заглушкой).
fn mock_program_arrays(recipe_dir: &Path) -> (Vec<(String, Vec<u8>)>, Option<String>) {
    let scan = scan_recipe_dir(recipe_dir);
    let Some(entry) = scan
        .entries
        .iter()
        .find(|entry| entry.status == RecipeStatus::Valid)
    else {
        return (Vec::new(), None);
    };
    let Ok(bytes) = std::fs::read(&entry.path) else {
        return (Vec::new(), None);
    };
    let Ok(recipe) = parse_binary_recipe(&bytes) else {
        return (Vec::new(), None);
    };
    let arrays = vec![
        (TAG_BUKUM_DATA.to_owned(), flatten_lreal(&recipe.bukum_rows)),
        (TAG_SETTINGS.to_owned(), flatten_lreal(&recipe.settings)),
    ];
    (arrays, Some(entry.name.clone()))
}

/// 2D-таблица LREAL → байты row-major (представление массива в ПЛК,
/// как в [`cnc_plc`] `MockDb::arrays`).
fn flatten_lreal<const N: usize>(rows: &[[f64; N]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// Живой источник экрана Otomatik (TASK13): poller + (опционально) in-process
/// `MockPlc`, который должен жить всё время работы приложения.
fn build_screen_source(
    target: &PlcTarget,
    recipe_dir: &Path,
) -> anyhow::Result<(ScreenSource, Option<MockPlc>)> {
    let (config, mock) = match target {
        // --mock без адреса: in-process MockPlc (dynamic) на loopback.
        PlcTarget::InProcessMock => {
            // TASK18: mock грузит реальную программу первого валидного рецепта
            // (`BukumData`/`Settings`) — live-превью Otomatik рисует настоящую
            // трубу, а не вырожденный «диск» из формулы-константы мока.
            let (initial_arrays, recipe_name) = mock_program_arrays(recipe_dir);
            if let Some(name) = &recipe_name {
                println!("[App] --mock: BukumData/Settings из рецепта «{name}»");
            }
            let mock = anyhow::Context::context(
                MockPlc::start_with_options(
                    "127.0.0.1:0",
                    MockOptions {
                        dynamic: true,
                        // Локальная отладка write-path (TASK15): in-process
                        // mock принимает записи 0x4D и эхоит их (дефолт
                        // MockOptions — false; реальный ПЛК не затрагивается).
                        accept_writes: true,
                        initial_arrays,
                        ..MockOptions::default()
                    },
                ),
                "не удалось запустить in-process MockPlc",
            )?;
            println!(
                "[App] --mock: in-process MockPlc (dynamic) на {}",
                mock.addr()
            );
            let config = PlcConfig {
                ip: "127.0.0.1".to_owned(),
                port: mock.addr().port(),
                connect_timeout: Duration::from_secs(1),
                io_timeout: Duration::from_secs(1),
                ..PlcConfig::default()
            };
            (config, Some(mock))
        }
        // --mock <addr>: внешний mock-plc (отдельный процесс `mock-plc --dynamic`).
        PlcTarget::ExternalMock(addr) => {
            let (ip, port) = parse_addr(addr)?;
            println!("[App] --mock: внешний MockPlc {ip}:{port}");
            (
                PlcConfig {
                    ip,
                    port,
                    connect_timeout: Duration::from_secs(1),
                    io_timeout: Duration::from_secs(1),
                    ..PlcConfig::default()
                },
                None,
            )
        }
        // --addr <ip:port> / без флагов: реальный ПЛК.
        PlcTarget::Plc(addr) => {
            let config = plc_config_for(target)?;
            match addr {
                Some(raw) => println!("[App] --addr: реальный ПЛК {raw}"),
                None => println!(
                    "[App] без флагов: подключение к configured-адресу {}:{} (default)",
                    config.ip, config.port
                ),
            }
            (config, None)
        }
    };

    let poller =
        anyhow::Context::context(PlcPoller::start(config), "не удалось запустить PlcPoller")?;
    // Экран Otomatik: быстрый цикл + блоки Auto (BukumData/Settings/Selections).
    poller.set_screen(PollScreen::Auto);
    Ok((
        ScreenSource::Live {
            poller: Arc::new(poller),
        },
        mock,
    ))
}

/// Система UI приложения: шрифты один раз, затем отрисовка активного экрана.
/// Клик по любой кнопке FormMain — лог и сохранение id в [`FormMainState`];
/// Tag «Çıkış» шлёт [`AppExit::Success`] (закрытие окна, внутри form_main);
/// Tag «Otomatik» переключает экран на Otomatik, Tag «Reçete» — на экран
/// Reçete (TASK17); «Menü» на экранах Otomatik/Reçete — возврат на FormMain.
///
/// 3D-превью рецепта (TASK17): на экране Reçete при выбранном рецепте
/// устанавливается ресурс [`RecipePreviewData`] — `pipe_preview_system`
/// рисует трубу рецепта вместо live-модели; вне экрана Reçete ресурс
/// снимается (live-превью экрана Otomatik).
#[allow(clippy::too_many_arguments)] // Bevy-система: ресурсы идут параметрами.
fn app_ui_system(
    mut contexts: EguiContexts,
    window: Single<&Window>,
    mut assets: ResMut<FormMainAssets>,
    mut screen: ResMut<Screen>,
    source: Res<ScreenSource>,
    mut state: ResMut<FormMainState>,
    mut write_ui: ResMut<WriteUi>,
    mut recete: ResMut<ReceteUi>,
    mut commands: Commands,
    mut exit_events: MessageWriter<AppExit>,
    mut fonts_ready: Local<bool>,
) {
    // Полевой журнал (TASK15): смена состояния связи — на любом экране.
    if let Some(status) = source.plc_status() {
        write_ui.track_status(&status);
    }
    if !*fonts_ready {
        // egui::Context::set_fonts вступает в силу со следующего пасса —
        // первый кадр пропускаем, иначе отрисовка упадёт на «font family
        // not bound to any fonts».
        if let Ok(ctx) = contexts.ctx_mut() {
            cnc_hmi::form_main::setup_fonts(ctx);
            *fonts_ready = true;
        }
        return;
    }
    // Масштаб UI: дизайн FormMain — 1024×729 точек; растягиваем его на окно
    // (фикс «окно слишком маленькое»). pixels_per_point = физическая ширина /
    // 1024; bevy_egui не сбрасывает это значение сам, поэтому оно попадает в
    // тесселяцию и render-трансформ — весь UI (панели, таблица, шрифты)
    // масштабируется единообразно и следует за ресайзом окна.
    if let Ok(ctx) = contexts.ctx_mut() {
        let scale = (window.physical_width() as f32 / 1024.0).max(0.01);
        ctx.set_pixels_per_point(scale);
    }
    // Review P1/P2: область экрана с 3D-превью — `pipe_preview_system`
    // ограничивает камеру прямоугольником активной панели; на FormMain
    // превью не показывается.
    commands.insert_resource(match *screen {
        Screen::FormMain => PreviewRegion::Hidden,
        Screen::Otomatik => PreviewRegion::Otomatik,
        Screen::Recete => PreviewRegion::Recete,
    });
    match *screen {
        Screen::FormMain => {
            if let Some(spec) = draw_form_main(&mut contexts, &mut assets, &mut exit_events) {
                state.last_clicked = Some(spec.id);
                match layout::button_action(spec.tag) {
                    Some(layout::MainButtonAction::OpenOtomatik) => {
                        println!("[App] Кнопка «Otomatik Çalışma» (Button2) → экран Otomatik");
                        *screen = Screen::Otomatik;
                    }
                    Some(layout::MainButtonAction::OpenRecete) => {
                        println!("[App] Кнопка «Reçete Sayfası» (Button5) → экран Reçete");
                        *screen = Screen::Recete;
                    }
                    _ => {}
                }
            }
        }
        Screen::Otomatik => {
            let Ok(ctx) = contexts.ctx_mut() else {
                return;
            };
            // Полноэкранный Ui (киоск): абсолютные координаты, как в form_main.
            let viewport = ctx.viewport_rect();
            let mut ui = egui::Ui::new(
                ctx.clone(),
                egui::Id::new("otomatik_root"),
                egui::UiBuilder::new().max_rect(viewport),
            );
            if let Some(OtomatikScreenAction::BackToMain) =
                draw_otomatik_screen(&mut ui, &source, Some(&mut write_ui))
            {
                println!("[App] Кнопка «Menü» → возврат на FormMain");
                *screen = Screen::FormMain;
            }
        }
        Screen::Recete => {
            let Ok(ctx) = contexts.ctx_mut() else {
                return;
            };
            let viewport = ctx.viewport_rect();
            let mut ui = egui::Ui::new(
                ctx.clone(),
                egui::Id::new("recete_root"),
                egui::UiBuilder::new().max_rect(viewport),
            );
            if let Some(ReceteAction::BackToMain) =
                draw_recete_screen(&mut ui, &mut recete, &mut write_ui, &source)
            {
                println!("[App] Кнопка «Menü» → возврат на FormMain");
                *screen = Screen::FormMain;
            }
            // 3D-превью выбранного рецепта (TASK17, шаг 2).
            match recete.selection() {
                Some(selection) => commands.insert_resource(RecipePreviewData {
                    name: selection.name.clone(),
                    model: selection.model.clone(),
                    settings: Some(selection.recipe.settings),
                }),
                None => commands.remove_resource::<RecipePreviewData>(),
            }
        }
    }
    // Вне экрана Reçete превью рецепта нет — live-модель (экран Otomatik).
    if *screen != Screen::Recete {
        commands.remove_resource::<RecipePreviewData>();
    }
}

/// Startup: 3D-камера (TASK14: труба «Önizleme 3D») + свет; egui рисуется
/// поверх (пасс bevy_egui идёт после `Core3dSystems::PostProcess`).
fn setup(mut commands: Commands) {
    // Полноэкранная перспективная камера; позиция/ориентация — автокадрирование
    // по описывающей сфере трубы в `pipe_preview_system` (первый кадр).
    commands.spawn((Camera3d::default(), Transform::default()));
    // Направленный свет чуть спереди-сверху (как эталон v2); фоновый
    // `GlobalAmbientLight` (brightness 80) включён дефолтом.
    let mut light = Transform::default();
    light.look_at(Vec3::new(-0.4, -0.7, -0.6), Vec3::Y);
    commands.spawn((DirectionalLight::default(), light));
}

fn main() -> anyhow::Result<()> {
    let cli = parse_args()?;

    // Assets проверены до запуска Bevy — иначе чёрный экран без внятной ошибки.
    for relative in [layout::BACKGROUND_ASSET, layout::FLAG_ASSET] {
        let path = layout::asset_file_path(relative);
        anyhow::ensure!(path.is_file(), "asset не найден: {}", path.display());
    }

    // Каталог рецептов (TASK17/18): резолвится ДО источника экрана —
    // in-process MockPlc грузит программу первого валидного рецепта в
    // BukumData/Settings (live-превью Otomatik = реальная труба).
    let recipe_dir = cli.recipe_dir.unwrap_or_else(layout::default_recipe_dir);
    println!("[App] каталог рецептов: {}", recipe_dir.display());

    // Живой источник экрана Otomatik (TASK13). `mock` держится в `main`,
    // чтобы in-process `MockPlc` жил всё время работы приложения.
    let (source, mock) = build_screen_source(&cli.target, &recipe_dir)?;

    // Write-path (TASK15): конфигурация подключения — у поллера (write-path
    // использует ОТДЕЛЬНОЕ CIP-соединение к тому же адресу; поллер остаётся
    // READ-ONLY); полевой журнал — `--field-log [path]`.
    let write_config = match &source {
        ScreenSource::Live { poller } => poller.config(),
        ScreenSource::Static(_) => PlcConfig::default(),
    };
    let field_log = cli.field_log.map(FieldLog::new);
    if let Some(log) = &field_log {
        println!("[App] полевой журнал: {}", log.path().display());
        log.log(FieldOp::Info, "APP", "start", "OK", None);
        // Режим запуска (TASK16): read-only — дефолт; --field-write — записи.
        log.log(
            FieldOp::Info,
            "APP",
            "mode",
            if cli.field_write {
                "WRITE_ENABLED"
            } else {
                "READ_ONLY"
            },
            None,
        );
    }
    if cli.field_write {
        println!("[App] --field-write: write-path включён (каждая запись — через подтверждение)");
    } else {
        println!(
            "[App] режим READ-ONLY (дефолт): записи в ПЛК запрещены; --field-write включает write-path"
        );
    }

    // StartEN_psw=1 при старте (TASK18): аналог старого VB HMI
    // (FormMain.vb — `WriteVariable("StartEN_psw", 1)` при загрузке формы).
    // Без этого флага лестница ПЛК не разрешает физический Start станка.
    // Пишется ТОЛЬКО в полевом режиме (--field-write); read-only не трогает.
    // Ошибка записи — предупреждение в stdout, приложение не падает.
    if cli.field_write {
        match cnc_hmi::write_path::write_start_en_psw(&write_config, field_log.as_ref()) {
            Ok(rtt) => {
                println!("[App] StartEN_psw=1 записан ({rtt:.1?}) — разрешение пуска установлено")
            }
            Err(err) => println!(
                "[App] ВНИМАНИЕ: не удалось записать StartEN_psw=1: {err} — физический Start может быть недоступен"
            ),
        }
    }

    // Экран Reçete (TASK17): режим Selections (`--legacy-selections` —
    // старое поведение VB, иначе честно из файла). Каталог рецептов уже
    // зарезолвлен выше (нужен и моку — TASK18).
    let selections_mode = if cli.legacy_selections {
        println!("[App] --legacy-selections: Selections все-True (legacy-поведение VB)");
        SelectionsMode::LegacyAllTrue
    } else {
        SelectionsMode::Honest
    };
    let recete_ui = ReceteUi::new(recipe_dir, selections_mode);

    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.08, 0.08, 0.1)))
        .insert_resource(source)
        .insert_resource(WriteUi::with_write_enabled(
            write_config,
            field_log,
            cli.field_write,
        ))
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: layout::WINDOW_TITLE.to_owned(),
                        // Дизайн FormMain — 1024×729 (VB-киоск); окно по умолчанию
                        // в 3 раза крупнее (3072×2187), UI масштабируется под окно
                        // через `pixels_per_point` (см. app_ui_system). Override
                        // масштаба 1.0 — физический размер == resolution, масштаб
                        // задаёт только наш динамический коэффициент.
                        resolution: WindowResolution::new(3072, 2187)
                            .with_scale_factor_override(1.0),
                        // Рамка и ресайз включены (просьба пользователя — растягивание
                        // за угол); прежний киоск-режим FormBorderStyle.None отключён.
                        decorations: true,
                        resizable: true,
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    // Корень assets (TASK16): каталог исполняемого файла, если
                    // рядом лежит `assets/` (полевой бандл `cnc-hmi-field`:
                    // exe + assets в одной папке), иначе каталог крейта
                    // (absolute-путь на этапе компиляции; запуск с места
                    // сборки). Относительные пути вида "assets/..." резолвятся
                    // из него при любом способе запуска. Bevy 0.20 по умолчанию
                    // forbids абсолютные пути в load(), но каталоги file_path —
                    // approved.
                    file_path: layout::asset_root().display().to_string(),
                    ..default()
                }),
        )
        .add_plugins(EguiPlugin::default())
        .init_resource::<FormMainState>()
        .init_resource::<Screen>()
        .init_resource::<PipeScene>()
        .insert_resource(recete_ui)
        .add_systems(Startup, (setup, load_form_main_assets))
        // 3D-превью трубы (TASK14): перестроение по кэшу + фиксированная камера.
        .add_systems(Update, pipe_preview_system)
        // Отрисовка egui — в контекст-пассе bevy_egui (не Update!).
        .add_systems(EguiPrimaryContextPass, app_ui_system);
    app.run();
    // app.run() завершился — poller (ресурс) остановлен по Drop, гасим mock.
    drop(mock);
    Ok(())
}

// ---------------------------------------------------------------------------
// Юнит-тесты парсера CLI (TASK16, шаг 4: read-only по умолчанию, --field-write)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Разобрать аргументы в опции (паника, если справка или ошибка).
    fn opts(args: &[&str]) -> CliOptions {
        match parse_args_from(args.iter().map(|arg| (*arg).to_owned())) {
            Ok(ParsedCli::Options(options)) => options,
            Ok(ParsedCli::Help) => panic!("ожидались опции, получена справка"),
            Err(err) => panic!("ошибка разбора {args:?}: {err}"),
        }
    }

    #[test]
    fn default_is_read_only_and_default_plc_target() {
        // TASK16: дефолтный запуск — read-only (write-path НЕ активен).
        let cli = opts(&[]);
        assert!(!cli.field_write, "дефолт запуска — read-only");
        // Без флагов цель — configured-адрес по умолчанию (NX102).
        assert_eq!(cli.target, PlcTarget::Plc(None));
        assert!(cli.field_log.is_none());
        assert!(cli.recipe_dir.is_none());
        assert!(!cli.legacy_selections);
    }

    #[test]
    fn field_write_enables_write_path() {
        // --field-write — единственное условие включения write-path.
        assert!(opts(&["--field-write"]).field_write);
        // В комбинации с остальными флагами.
        let cli = opts(&["--mock", "--field-write", "--field-log"]);
        assert!(cli.field_write);
        assert!(matches!(cli.target, PlcTarget::InProcessMock));
        assert!(cli.field_log.is_some());
    }

    #[test]
    fn mock_target_forms() {
        assert!(matches!(opts(&["--mock"]).target, PlcTarget::InProcessMock));
        assert!(matches!(
            opts(&["--mock", "192.168.1.10:14481"]).target,
            PlcTarget::ExternalMock(addr) if addr == "192.168.1.10:14481"
        ));
        assert!(matches!(
            opts(&["--mock=10.0.0.5:1"]).target,
            PlcTarget::ExternalMock(addr) if addr == "10.0.0.5:1"
        ));
    }

    #[test]
    fn addr_target_forms() {
        assert!(matches!(
            opts(&["--addr", "192.168.250.1:44818"]).target,
            PlcTarget::Plc(Some(addr)) if addr == "192.168.250.1:44818"
        ));
        assert!(matches!(
            opts(&["--addr=1.2.3.4:1"]).target,
            PlcTarget::Plc(Some(addr)) if addr == "1.2.3.4:1"
        ));
    }

    #[test]
    fn field_log_forms() {
        // Без пути — дефолт field_log.txt рядом с исполняемым файлом.
        let cli = opts(&["--field-log"]);
        assert_eq!(cli.field_log, Some(FieldLog::default_path()));
        // С путём отдельным аргументом и через «=».
        let cli = opts(&["--field-log", "/tmp/x/field_log.txt"]);
        assert_eq!(cli.field_log, Some(PathBuf::from("/tmp/x/field_log.txt")));
        let cli = opts(&["--field-log=/tmp/y/l.txt"]);
        assert_eq!(cli.field_log, Some(PathBuf::from("/tmp/y/l.txt")));
    }

    #[test]
    fn recipe_dir_and_legacy_selections_forms() {
        let cli = opts(&["--recipe-dir", "/r", "--legacy-selections"]);
        assert_eq!(cli.recipe_dir, Some(PathBuf::from("/r")));
        assert!(cli.legacy_selections);
        let cli = opts(&["--recipe-dir=/r2"]);
        assert_eq!(cli.recipe_dir, Some(PathBuf::from("/r2")));
        assert!(!cli.legacy_selections);
    }

    #[test]
    fn flag_without_value_does_not_swallow_next_flag() {
        // Регрессия latent-бага парсера (TASK16): `--mock`/`--field-log`
        // без значения НЕ проглатывают следующий флаг.
        let cli = opts(&["--mock", "--field-write", "--field-log"]);
        assert!(matches!(cli.target, PlcTarget::InProcessMock));
        assert!(cli.field_write);
        assert!(cli.field_log.is_some());
        let cli = opts(&["--field-log", "--legacy-selections"]);
        assert_eq!(cli.field_log, Some(FieldLog::default_path()));
        assert!(cli.legacy_selections);
    }

    #[test]
    fn help_and_error_cases() {
        // Справка — без разбора опций (exit в parse_args не доходит до тестов).
        for flag in ["-h", "--help"] {
            let parsed = parse_args_from([flag.to_owned()].into_iter()).expect("help ok");
            assert!(matches!(parsed, ParsedCli::Help), "{flag}");
        }
        // Неизвестный аргумент.
        assert!(parse_args_from(["--nope".to_owned()].into_iter()).is_err());
        // Флаг без значения.
        assert!(parse_args_from(["--addr".to_owned()].into_iter()).is_err());
        assert!(parse_args_from(["--recipe-dir".to_owned()].into_iter()).is_err());
        // Две цели подключения.
        assert!(
            parse_args_from(
                [
                    "--mock".to_owned(),
                    "--addr".to_owned(),
                    "1.2.3.4:1".to_owned()
                ]
                .into_iter()
            )
            .is_err()
        );
    }

    /// TASK18: mock-программа из первого валидного рецепта — оба массива
    /// (`BukumData` 50×20, `Settings` 20×20) и значения совпадают с рецептом.
    #[test]
    fn mock_program_arrays_loads_first_valid_recipe() {
        let dir = layout::default_recipe_dir();
        let (arrays, name) = mock_program_arrays(&dir);
        let name = name.expect("в репозитории есть валидные рецепты (assets/recipe)");
        assert!(!name.is_empty());
        assert_eq!(arrays.len(), 2, "BukumData + Settings");
        assert_eq!(arrays[0].0, TAG_BUKUM_DATA);
        assert_eq!(arrays[0].1.len(), 50 * 20 * 8, "BukumData 50×20 LREAL");
        assert_eq!(arrays[1].0, TAG_SETTINGS);
        assert_eq!(arrays[1].1.len(), 20 * 20 * 8, "Settings 20×20 LREAL");

        // Сверка значений: первая ненулевая ячейка рецепта == первая
        // ненулевая ячейка массива (row-major LREAL).
        let scan = scan_recipe_dir(&dir);
        let entry = scan
            .entries
            .iter()
            .find(|entry| entry.status == RecipeStatus::Valid)
            .expect("валидный рецепт");
        let recipe = parse_binary_recipe(&std::fs::read(&entry.path).expect("чтение рецепта"))
            .expect("рецепт парсится");
        let expected = recipe
            .bukum_rows
            .iter()
            .flatten()
            .find(|value| **value != 0.0)
            .copied();
        let got = arrays[0]
            .1
            .chunks(8)
            .map(|cell| f64::from_le_bytes(cell.try_into().expect("8 байт")))
            .find(|value| *value != 0.0);
        assert_eq!(expected, got, "первая ненулевая ячейка совпадает");
    }
}
