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
//!
//! Безопасность: поллер строго READ-ONLY (`PlcConfig::read_only = true`).
//!
//! Write-path (TASK15): запись кнопок экрана Otomatik (сервис CIP `0x4D`) —
//! только при `PlcStatus::Connected`, через модальное подтверждение, с
//! read-back и откатом UI-состояния при ошибке ([`cnc_hmi::write_path`]);
//! соединение write-path — отдельное (поллер не меняется). Полевой журнал:
//! `--field-log [path]` (дефолт `field_log.txt` рядом с исполняемым файлом) —
//! все операции связи/подтверждения/записи/read-back/откаты с ротацией.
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

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};

use cnc_hmi::form_main::{FormMainAssets, FormMainState, draw_form_main, load_form_main_assets};
use cnc_hmi::layout;
use cnc_hmi::otomatik_screen::{OtomatikScreenAction, ScreenSource, draw_otomatik_screen};
use cnc_hmi::pipe_preview::{PipeScene, RecipePreviewData, pipe_preview_system};
use cnc_hmi::recete_screen::{ReceteAction, ReceteUi, draw_recete_screen};
use cnc_hmi::recipe_load::SelectionsMode;
use cnc_hmi::write_path::{FieldLog, FieldOp, WriteUi};
use cnc_plc::mock_plc::{MockOptions, MockPlc};
use cnc_plc::poller::{PlcConfig, PlcPoller};
use cnc_plc::tags::PollScreen;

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

/// Разобранные параметры CLI (TASK13/15/17).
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
}

/// Каталог рецептов по умолчанию (HMI-ПК станка; RECIPE_LOAD_FLOW §11).
const DEFAULT_RECIPE_DIR: &str = r"C:\Rolling\Recipe";

fn usage() {
    println!("cnc-hmi — HMI станка CANSA 217 CNC32R3_5x (TASK13: live-источник Otomatik)");
    println!(
        "использование: cnc-hmi [--mock [<addr:port>] | --addr <ip:port>] [--field-log [<path>]] [--recipe-dir <path>] [--legacy-selections]"
    );
    println!("  --mock [<addr>]  in-process MockPlc (dynamic) на loopback;");
    println!("                   с адресом — подключение к внешнему mock-plc");
    println!("  --addr <addr>    реальный ПЛК (ip:port)");
    println!("  --field-log [<path>]");
    println!("                   полевой журнал (TASK15): все операции связи/");
    println!("                   записи/read-back; без пути — field_log.txt рядом");
    println!("                   с исполняемым файлом; ротация по размеру");
    println!("  --recipe-dir <path>");
    println!(
        "                   каталог рецептов экрана Reçete (TASK17; дефолт {DEFAULT_RECIPE_DIR})"
    );
    println!("  --legacy-selections");
    println!("                   запись Selections все-True (старое поведение VB);");
    println!("                   по умолчанию — честно из файла рецепта");
    println!("  (без флагов)     подключение к configured-адресу по умолчанию");
    println!("  -h, --help       эта справка");
}

/// Разбор аргументов CLI (anyhow — бинарь, правило 7 `AGENTS.md`).
fn parse_args() -> anyhow::Result<CliOptions> {
    let mut args = std::env::args().skip(1);
    let mut target: Option<PlcTarget> = None;
    let mut field_log: Option<PathBuf> = None;
    let mut recipe_dir: Option<PathBuf> = None;
    let mut legacy_selections = false;
    while let Some(arg) = args.next() {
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
                match args.next() {
                    Some(next) if !next.starts_with('-') => {
                        slot(&mut target, PlcTarget::ExternalMock(next))?
                    }
                    _ => slot(&mut target, PlcTarget::InProcessMock)?,
                }
            }
            other if other.starts_with("--mock=") => {
                let addr = other["--mock=".len()..].to_owned();
                slot(&mut target, PlcTarget::ExternalMock(addr))?;
            }
            "--addr" => {
                let addr = anyhow::Context::context(args.next(), "--addr требует ip:port")?;
                slot(&mut target, PlcTarget::Plc(Some(addr)))?;
            }
            other if other.starts_with("--addr=") => {
                let addr = other["--addr=".len()..].to_owned();
                slot(&mut target, PlcTarget::Plc(Some(addr)))?;
            }
            // `--field-log [<path>]`: путь — следующий аргумент, если он не
            // начинается с «-» (иначе — дефолт рядом с исполняемым файлом).
            "--field-log" => match args.next() {
                Some(next) if !next.starts_with('-') => {
                    field_log = Some(PathBuf::from(next));
                }
                _ => field_log = Some(FieldLog::default_path()),
            },
            other if other.starts_with("--field-log=") => {
                field_log = Some(PathBuf::from(other["--field-log=".len()..].to_owned()));
            }
            // `--recipe-dir <path>` (TASK17): каталог рецептов экрана Reçete.
            "--recipe-dir" => {
                let dir = anyhow::Context::context(args.next(), "--recipe-dir требует путь")?;
                recipe_dir = Some(PathBuf::from(dir));
            }
            other if other.starts_with("--recipe-dir=") => {
                recipe_dir = Some(PathBuf::from(other["--recipe-dir=".len()..].to_owned()));
            }
            // `--legacy-selections` (TASK17, шаг 5): Selections все-True.
            "--legacy-selections" => {
                legacy_selections = true;
            }
            "-h" | "--help" => {
                usage();
                std::process::exit(0);
            }
            other => anyhow::bail!("неизвестный аргумент: {other}"),
        }
    }
    Ok(CliOptions {
        target: target.unwrap_or(PlcTarget::Plc(None)),
        field_log,
        recipe_dir,
        legacy_selections,
    })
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

/// Живой источник экрана Otomatik (TASK13): poller + (опционально) in-process
/// `MockPlc`, который должен жить всё время работы приложения.
fn build_screen_source(target: &PlcTarget) -> anyhow::Result<(ScreenSource, Option<MockPlc>)> {
    let (config, mock) = match target {
        // --mock без адреса: in-process MockPlc (dynamic) на loopback.
        PlcTarget::InProcessMock => {
            let mock = anyhow::Context::context(
                MockPlc::start_with_options(
                    "127.0.0.1:0",
                    MockOptions {
                        dynamic: true,
                        // Локальная отладка write-path (TASK15): in-process
                        // mock принимает записи 0x4D и эхоит их (дефолт
                        // MockOptions — false; реальный ПЛК не затрагивается).
                        accept_writes: true,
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
    assets: Res<FormMainAssets>,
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
    match *screen {
        Screen::FormMain => {
            if let Some(spec) = draw_form_main(&mut contexts, &assets, &mut exit_events) {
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

    // Живой источник экрана Otomatik (TASK13). `mock` держится в `main`,
    // чтобы in-process `MockPlc` жил всё время работы приложения.
    let (source, mock) = build_screen_source(&cli.target)?;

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
    }

    // Экран Reçete (TASK17): каталог рецептов (`--recipe-dir`; дефолт —
    // HMI-ПК станка `C:\Rolling\Recipe`) и режим Selections
    // (`--legacy-selections` — старое поведение VB, иначе честно из файла).
    let recipe_dir = cli
        .recipe_dir
        .unwrap_or_else(|| PathBuf::from(DEFAULT_RECIPE_DIR));
    let selections_mode = if cli.legacy_selections {
        println!("[App] --legacy-selections: Selections все-True (legacy-поведение VB)");
        SelectionsMode::LegacyAllTrue
    } else {
        SelectionsMode::Honest
    };
    println!("[App] каталог рецептов: {}", recipe_dir.display());
    let recete_ui = ReceteUi::new(recipe_dir, selections_mode);

    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.08, 0.08, 0.1)))
        .insert_resource(source)
        .insert_resource(WriteUi::new(write_config, field_log))
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: layout::WINDOW_TITLE.to_owned(),
                        // Клиентская область FormMain: 1024×729. Override масштаба
                        // 1.0 — чтобы и на HiDPI-экране, и на киоске раскладка была
                        // одинаковая: egui points == пиксели окна.
                        resolution: WindowResolution::new(1024, 729)
                            .with_scale_factor_override(1.0),
                        // Киоск: без рамки окна и без изменения размера (VB FormBorderStyle.None).
                        decorations: false,
                        resizable: false,
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    // Корень assets — каталог крейта (абсолютный путь на этапе
                    // компиляции): относительные пути вида "assets/..." резолвятся
                    // из него при любом способе запуска. Bevy 0.20 по умолчанию
                    // forbids абсолютные пути в load(), но каталоги file_path —
                    // approved. Для релокации/Windows (PLAN.md TASK17) стратегию
                    // пересмотреть (см. README).
                    file_path: layout::crate_dir().display().to_string(),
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
