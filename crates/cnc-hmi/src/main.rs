//! Точка входа: Bevy-приложение c egui-экраном FormMain (киоск 1024×729).
//!
//! Окно без decorations и нерастягиваемое (аналог FormBorderStyle.None из VB);
//! заголовок «cnc-hmi». Коды работы с ПЛК в приложении нет — только UI.

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass};

use cnc_hmi::form_main::{FormMainAssets, FormMainState, draw_form_main, load_form_main_assets};
use cnc_hmi::layout;

/// Система экрана FormMain: шрифты один раз, затем отрисовка кадра.
/// Клик по любой кнопке — лог и сохранение id в [`FormMainState`];
/// клик по «Çıkış» дополнительно шлёт [`AppExit::Success`] (закрытие окна).
fn form_main_ui_system(
    mut contexts: EguiContexts,
    assets: Res<FormMainAssets>,
    mut state: ResMut<FormMainState>,
    exit_events: MessageWriter<AppExit>,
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
    if let Some(id) = draw_form_main(&mut contexts, &assets, exit_events) {
        state.last_clicked = Some(id);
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
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: layout::WINDOW_TITLE.to_owned(),
                        // Клиентская область FormMain: 1024×729. Override масштаба
                        // 1.0 — чтобы и на HiDPI-экране, и на киоске раскладка была
                        // одинаковой: egui points == пиксели окна.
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
        .add_systems(Startup, (setup, load_form_main_assets))
        // Отрисовка egui — в контекст-пассе bevy_egui (не Update!).
        .add_systems(EguiPrimaryContextPass, form_main_ui_system);
    app.run();
    Ok(())
}
