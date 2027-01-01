//! The shared look of Lunge's pop-ups: a navy title bar you can drag, a close
//! button, and enough border and shadow to stand apart from the window behind.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, RichText, Sense,
    Shadow, Stroke, Ui, Vec2,
};

use crate::style;

pub struct Shown<T> {
    pub inner: T,
    /// Escape, the close button, or a click outside.
    pub close: bool,
}

/// How far a pop-up has been dragged from the center. Kept in egui's
/// in-memory state, so a pop-up opens centered again next time.
#[derive(Clone, Copy, Default)]
struct Drag {
    offset: Vec2,
    last_pass: u64,
}

/// Shows a pop-up over the window, which ignores input until it closes.
pub fn show<T>(
    ctx: &egui::Context,
    id: &'static str,
    title: &str,
    width: f32,
    content: impl FnOnce(&mut Ui) -> T,
) -> Shown<T> {
    let id = Id::unique(id);
    let pass = ctx.cumulative_pass_nr();
    let mut drag = ctx
        .data(|d| d.get_temp::<Drag>(id))
        .filter(|d| d.last_pass + 1 >= pass)
        .unwrap_or_default();

    let visuals = &ctx.global_style().visuals;
    let dark = visuals.dark_mode;
    let frame = Frame::new()
        .fill(style::popup_fill(dark))
        .stroke(Stroke::new(1.0, style::popup_border(dark)))
        .corner_radius(RADIUS)
        .shadow(Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 2,
            color: Color32::from_black_alpha(if dark { 180 } else { 90 }),
        });

    let mut close = false;
    let modal = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).anchor(Align2::CENTER_CENTER, drag.offset))
        .backdrop_color(Color32::from_black_alpha(if dark { 150 } else { 90 }))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width + 2.0 * f32::from(PADDING));
            ui.spacing_mut().item_spacing.y = 0.0;
            let bar = title_bar(ui, title, &mut close);
            drag.offset += bar.drag_delta();
            Frame::new()
                .inner_margin(PADDING)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y =
                        ui.ctx().global_style().spacing.item_spacing.y;
                    ui.set_width(width);
                    lift_contrast(ui.visuals_mut());
                    content(ui)
                })
                .inner
        });

    // Keep the stored offset to where the pop-up can actually go, so dragging
    // back from an edge responds at once.
    let room = ((ctx.content_rect().size() - modal.response.rect.size()) / 2.0).max(Vec2::ZERO);
    drag.offset = drag.offset.clamp(-room, room);
    drag.last_pass = pass;
    ctx.data_mut(|d| d.insert_temp(id, drag));

    Shown {
        close: close || modal.should_close(),
        inner: modal.inner,
    }
}

/// A block of literal text: a command, or lines of a file.
pub fn code_frame<T>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> T) -> T {
    Frame::new()
        .inner_margin(8.0)
        .corner_radius(4.0)
        .fill(ui.visuals().code_bg_color)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

/// egui's grays are tuned for its panels. On a pop-up's lighter fill, secondary
/// text, buttons and code blocks need more contrast to stay readable.
fn lift_contrast(visuals: &mut egui::Visuals) {
    if !visuals.dark_mode {
        visuals.weak_text_color = Some(Color32::from_gray(100));
        visuals.code_bg_color = Color32::from_gray(238);
        return;
    }
    visuals.code_bg_color = visuals.extreme_bg_color;
    visuals.weak_text_color = Some(Color32::from_gray(165));
    visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(210);
    let button = Color32::from_rgb(68, 73, 88);
    visuals.widgets.inactive.weak_bg_fill = button;
    visuals.widgets.inactive.bg_fill = button;
}

const RADIUS: u8 = 8;
const PADDING: i8 = 18;

fn title_bar(ui: &mut Ui, title: &str, close: &mut bool) -> egui::Response {
    let (rect, bar) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), Sense::drag());
    let cursor = if bar.dragged() {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Grab
    };
    let bar = bar.on_hover_and_drag_cursor(cursor);
    ui.painter().rect_filled(
        rect,
        CornerRadius {
            nw: RADIUS,
            ne: RADIUS,
            sw: 0,
            se: 0,
        },
        style::BRAND_NAVY,
    );
    let inner = rect.shrink2(egui::vec2(f32::from(PADDING), 0.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            // Navy in both themes, like the header, so dark styling throughout.
            ui.style_mut().visuals = egui::Visuals::dark();
            if ui
                .button(RichText::new("×").size(18.0))
                .on_hover_text("Close (Esc)")
                .clicked()
            {
                *close = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(title).size(15.0).strong())
                        .selectable(false)
                        .truncate(),
                );
            });
        },
    );
    bar
}
