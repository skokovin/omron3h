//! Отрисовка главного окна FormMain в egui (порт VB-формы
//! `217 CNC32R3_5x_NX1_VB/FormMain`, киоск 1024×729).
//!
//! Фон растягивается на всё окно (ImageLayout.Stretch-аналог), справа —
//! панель из 10 кнопок, сверху — 3 кнопки языков и шильдик модели.
//! Кнопка «Çıkış» (Tag «Çıkış») штатно завершает приложение (`AppExit`);
//! остальные кнопки ИНЕРТНЫЕ: клик только пишет в лог; переходы на формы,
//! смена языка и работа с ПЛК — будущие таски.

use std::sync::Arc;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiTextureHandle, egui};

use crate::layout::{self, ButtonSpec, LayoutRect};

/// Имя загруженного шрифта кнопок панели (Liberation Sans Bold Italic —
/// ближайший аналог Microsoft Sans Serif Bold Italic из VB; лицензия SIL OFL,
/// копия в `assets/fonts/OFL-Liberation.txt`).
const BUTTON_FONT_NAME: &str = "cnc_hmi_button_font";

/// Имя семейства шрифта кнопок панели (отдельное семейство — чтобы
/// остальные надписи оставались обычным шрифтом).
const BUTTON_FONT_FAMILY: &str = "cnc_hmi_button_family";

/// Шрифт кнопок правой панели: настоящий Bold Italic (в VB —
/// Microsoft Sans Serif 15.75pt Bold Italic). egui 0.36 не синтезирует
/// жирный курсив сам, поэтому шрифт встроен в крейт.
const BUTTON_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/LiberationSans-BoldItalic.ttf");

/// Классический цвет кнопок WinForms (светло-серый, UseVisualStyleBackColor
/// на светлом фоне FormMain).
const BUTTON_FILL: egui::Color32 = egui::Color32::from_rgb(212, 208, 200);

/// Рамка кнопок WinForms (Stroke::new не const-функция — строим на лету).
fn button_stroke() -> egui::Stroke {
    egui::Stroke::new(1.0, egui::Color32::from_rgb(122, 122, 122))
}

/// Цвет текста кнопок и надписей (по умолчанию ControlText — чёрный).
const TEXT_COLOR: egui::Color32 = egui::Color32::BLACK;

/// Ресурс: картинки интерфейса FormMain (грузятся Bevy AssetServer).
#[derive(Resource)]
pub struct FormMainAssets {
    /// Фон окна (Canva Main_1366x768.jpg), растягивается на весь вьюпорт.
    pub background: Handle<Image>,
    /// Флаг Турции для кнопки Button19.
    pub flag: Handle<Image>,
    /// Дескрипторы текстур egui (регистрируются ОДИН раз при первой
    /// отрисовке; review P2 — не пере-регистрировать каждый кадр).
    pub textures: Option<FormMainTextures>,
}

/// Дескрипторы текстур egui для FormMain (фон + флаг Турции).
#[derive(Clone, Copy)]
pub struct FormMainTextures {
    /// Фон окна.
    pub background: egui::TextureId,
    /// Флаг Турции.
    pub flag: egui::TextureId,
}

/// Состояние экрана FormMain между кадрами.
#[derive(Resource, Default)]
pub struct FormMainState {
    /// id (имя контрола VB) последней нажатой кнопки — для отладки.
    pub last_clicked: Option<&'static str>,
}

/// Startup-система: загрузка assets интерфейса (пути относительные — Bevy 0.20
/// по умолчанию forbids абсолютные; корень assets задан `AssetPlugin::file_path`
/// в main.rs = каталог крейта).
pub fn load_form_main_assets(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.insert_resource(FormMainAssets {
        background: asset_server.load(layout::BACKGROUND_ASSET),
        flag: asset_server.load(layout::FLAG_ASSET),
        textures: None,
    });
}

/// Установка шрифтов (вызывается один раз на контекст egui).
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        BUTTON_FONT_NAME.to_owned(),
        Arc::new(egui::FontData::from_static(BUTTON_FONT_BYTES)),
    );
    fonts.families.insert(
        egui::FontFamily::Name(BUTTON_FONT_FAMILY.into()),
        vec![BUTTON_FONT_NAME.to_owned()],
    );
    ctx.set_fonts(fonts);
}

/// Перевод прямоугольника разметки в координаты egui.
fn egui_rect(rect: LayoutRect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(rect.x, rect.y),
        egui::vec2(rect.width, rect.height),
    )
}

/// Полные UV-координаты (вся картинка) — для Stretch-растяжения.
const FULL_UV: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

/// Лог нажатия кнопки (TASK6; действие «Çıkış» обрабатывается отдельно).
fn log_button_click(spec: &ButtonSpec) {
    println!(
        "[FormMain] Нажата кнопка {}: «{}» (Tag: {}) — действие в будущих тасках",
        spec.id, spec.label, spec.tag
    );
}

/// Диспетчер действия кнопки по её Tag (TASK7): Tag «Çıkış» → штатное
/// завершение приложения (`AppExit::Success`, окно закрывается, процесс
/// завершается без зависаний — AppExit обрабатывает Bevy). Tag «Otomatik»
/// (TASK12) обрабатывается вызывающей стороной (main.rs: переход на экран
/// Otomatik). Остальные теги → `None`: кнопка инертна (клик только
/// логируется; действия — будущие таски).
///
/// Примечание: в Bevy 0.20 `AppExit` — сообщение, поэтому используется
/// `MessageWriter::write` (аналог `EventWriter::send` до 0.20; тот же приём
/// в референсе ftd).
fn dispatch_button_action(tag: &str, exit_events: &mut MessageWriter<AppExit>) {
    if layout::button_action(tag) == Some(layout::MainButtonAction::Exit) {
        println!("[FormMain] Кнопка «Çıkış»: завершение приложения (AppExit)");
        exit_events.write(AppExit::Success);
    }
}

/// Кнопка правой панели: текст Bold Italic, точный rect, классический вид.
fn draw_panel_button(ui: &mut egui::Ui, spec: &ButtonSpec) -> Option<&'static str> {
    let rect = egui_rect(spec.rect);
    let button = egui::Button::new(
        egui::RichText::new(spec.label)
            .family(egui::FontFamily::Name(BUTTON_FONT_FAMILY.into()))
            .size(layout::PANEL_BUTTON_FONT_SIZE)
            .color(TEXT_COLOR),
    )
    .min_size(rect.size())
    .fill(BUTTON_FILL)
    .stroke(button_stroke());
    let clicked = ui.put(rect, button).clicked();
    clicked.then_some(spec.id)
}

/// Языковая кнопка: картинка (флаг, Stretch) или текст.
fn draw_language_button(
    ui: &mut egui::Ui,
    spec: &ButtonSpec,
    flag_texture: egui::TextureId,
) -> Option<&'static str> {
    let rect = egui_rect(spec.rect);
    let clicked = if spec.is_image {
        // Button19: прозрачная кнопка поверх + флаг, растянутый на всю
        // кнопку (VB BackgroundImage + ImageLayout.Stretch).
        let button = egui::Button::new("")
            .min_size(rect.size())
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::NONE);
        let clicked = ui.put(rect, button).clicked();
        ui.painter()
            .image(flag_texture, rect, FULL_UV, egui::Color32::WHITE);
        clicked
    } else {
        let button = egui::Button::new(
            egui::RichText::new(spec.label)
                .size(layout::LANG_BUTTON_FONT_SIZE)
                .color(TEXT_COLOR),
        )
        .min_size(rect.size())
        .fill(BUTTON_FILL)
        .stroke(button_stroke());
        ui.put(rect, button).clicked()
    };
    clicked.then_some(spec.id)
}

/// Отрисовка всего экрана FormMain (вызывается каждый кадр).
/// Возвращает спек последней нажатой кнопки (None — кнопок не нажимали):
/// по `tag` вызывающая сторона (main.rs) диспетчирует навигацию
/// (например, Tag «Otomatik» → экран Otomatik, TASK12). Tag «Çıkış»
/// через [`layout::button_action`] даёт действие Exit: отправляется
/// [`AppExit::Success`] (штатное закрытие окна и процесса) уже здесь.
pub fn draw_form_main(
    contexts: &mut EguiContexts,
    assets: &mut FormMainAssets,
    exit_events: &mut MessageWriter<AppExit>,
) -> Option<ButtonSpec> {
    // Дескрипторы текстур для egui (Strong — удерживают assets живыми):
    // регистрация ОДИН раз (review P2), дальше — кэш в ресурсе.
    let textures = match assets.textures {
        Some(textures) => textures,
        None => {
            let textures = FormMainTextures {
                background: contexts
                    .add_image(EguiTextureHandle::Strong(assets.background.clone())),
                flag: contexts.add_image(EguiTextureHandle::Strong(assets.flag.clone())),
            };
            assets.textures = Some(textures);
            textures
        }
    };
    let background_texture = textures.background;
    let flag_texture = textures.flag;

    let Ok(ctx) = contexts.ctx_mut() else {
        return None;
    };
    let viewport = ctx.viewport_rect();

    // Полноэкранная разметка (киоск): Ui во весь вьюпорт, абсолютные координаты.
    let mut ui = egui::Ui::new(
        ctx.clone(),
        egui::Id::new("form_main_root"),
        egui::UiBuilder::new().max_rect(viewport),
    );

    // Фон: растянуть на всё окно (VB BackgroundImageLayout.Stretch).
    ui.painter()
        .image(background_texture, viewport, FULL_UV, egui::Color32::WHITE);

    // Правая панель: 10 кнопок 314×64 (x=642, y=16+70·n).
    let mut clicked: Option<ButtonSpec> = None;
    for spec in layout::panel_buttons() {
        if draw_panel_button(&mut ui, &spec).is_some() {
            log_button_click(&spec);
            dispatch_button_action(spec.tag, exit_events);
            clicked = Some(spec);
        }
    }

    // Кнопки языков (Button11 «български» скрыт в VB — не рисуем).
    // Их теги («1»/«2»/«3») → None: смена языка — будущий таск.
    for spec in layout::language_buttons() {
        if draw_language_button(&mut ui, &spec, flag_texture).is_some() {
            log_button_click(&spec);
            dispatch_button_action(spec.tag, exit_events);
            clicked = Some(spec);
        }
    }

    // Шильдик модели «217-CNC32R3-5x» в (411, 109), ~12pt, без фона (VB Label1,
    // ForeColor по умолчанию — чёрный, фон светлый).
    ui.painter().text(
        egui::pos2(layout::MODEL_LABEL_POS.0, layout::MODEL_LABEL_POS.1),
        egui::Align2::LEFT_TOP,
        layout::MODEL_LABEL_TEXT,
        egui::FontId::proportional(layout::MODEL_LABEL_FONT_SIZE),
        TEXT_COLOR,
    );

    clicked
}
