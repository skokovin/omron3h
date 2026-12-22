//! Точка входа: Bevy-приложение c egui-экраном FormMain (киоск 1024×729)
//! и экраном Otomatik (TASK12).
//!
//! Окно без decorations и нерастягиваемое (аналог FormBorderStyle.None из VB);
//! заголовок «cnc-hmi». Коды работы с ПЛК в приложении нет — только UI.
//! Навигация: FormMain → Otomatik по кнопке «Otomatik Çalışma» (Button2,
//! Tag «Otomatik»); возврат — кнопкой «Menü» на экране Otomatik (аналог
//! оригинального MenuExit → FormMain).

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};

use cnc_hmi::form_main::{FormMainAssets, FormMainState, draw_form_main, load_form_main_assets};
use cnc_hmi::layout;
use cnc_hmi::otomatik_screen::{
    OtomatikScreenAction, ScreenSource, demo_model, draw_otomatik_screen,
};

/// Активный экран приложения (FormMain ↔ Otomatik; TASK12).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Screen {
    /// Главное окно FormMain (VB FormMain).
    #[default]
    FormMain,
    /// Экран «Otomatik Çalışma» (VB FormOtomatik, TASK12).
    Otomatik,
}

/// Статический источник модели экрана Otomatik (TASK12). `Live` (поллер +
/// MockPlc, 100 мс) появится в TASK13.
#[derive(Resource)]
struct OtomatikSource(ScreenSource);

/// Система UI приложения: шрифты один раз, затем отрисовка активного экрана.
/// Клик по любой кнопке FormMain — лог и сохранение id в [`FormMainState`];
/// Tag «Çıkış» шлёт [`AppExit::Success`] (закрытие окна, внутри form_main);
/// Tag «Otomatik» переключает экран на Otomatik; «Menü» на экране Otomatik —
/// возврат на FormMain.
fn app_ui_system(
    mut contexts: EguiContexts,
    assets: Res<FormMainAssets>,
    mut screen: ResMut<Screen>,
    source: Res<OtomatikSource>,
    mut state: ResMut<FormMainState>,
    mut exit_events: MessageWriter<AppExit>,
    mut fonts_ready: Local<bool>,
) {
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
                if layout::button_action(spec.tag) == Some(layout::MainButtonAction::OpenOtomatik) {
                    println!("[App] Кнопка «Otomatik Çalışma» (Button2) → экран Otomatik");
                    *screen = Screen::Otomatik;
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
            if let Some(OtomatikScreenAction::BackToMain) = draw_otomatik_screen(&mut ui, &source.0)
            {
                println!("[App] Кнопка «Menü» → возврат на FormMain");
                *screen = Screen::FormMain;
            }
        }
    }
}

/// Startup: камера (egui рисуется через рендер-пасс камеры) и загрузка assets.
fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn main() -> anyhow::Result<()> {
    // Assets проверены до запуска Bevy — иначе чёрный экран без внятной ошибки.
    for relative in [layout::BACKGROUND_ASSET, layout::FLAG_ASSET] {
        let path = layout::asset_file_path(relative);
        anyhow::ensure!(path.is_file(), "asset не найден: {}", path.display());
    }

    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.08, 0.08, 0.1)))
        .insert_resource(OtomatikSource(ScreenSource::Static(demo_model())))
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
        .add_systems(Startup, (setup, load_form_main_assets))
        // Отрисовка egui — в контекст-пассе bevy_egui (не Update!).
        .add_systems(EguiPrimaryContextPass, app_ui_system);
    app.run();
    Ok(())
}
