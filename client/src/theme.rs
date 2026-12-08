//! 视觉风格“生物霓虹”：近黑的半透明面板、荧光绿 / 青色强调、切角按钮，
//! 中文用思源黑体（Noto Sans SC），数字与英文标题用 Chakra Petch。

use std::sync::Arc;

use bevy_egui::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Margin, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shadow, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};
use contracts::StrainCategory;

use crate::session::Tone;

pub mod palette {
    use bevy_egui::egui::Color32;

    pub const INK: Color32 = Color32::from_rgb(226, 240, 234);
    pub const DIM: Color32 = Color32::from_rgb(142, 164, 157);
    pub const FAINT: Color32 = Color32::from_rgb(82, 100, 95);
    pub const NEON: Color32 = Color32::from_rgb(61, 255, 154);
    pub const CYAN: Color32 = Color32::from_rgb(64, 224, 255);
    pub const AMBER: Color32 = Color32::from_rgb(255, 184, 72);
    pub const DANGER: Color32 = Color32::from_rgb(255, 84, 104);
    pub const VIOLET: Color32 = Color32::from_rgb(186, 136, 255);
    pub const RUST: Color32 = Color32::from_rgb(226, 116, 66);
    pub const BACTERIA: Color32 = Color32::from_rgb(70, 226, 255);
    pub const FUNGI: Color32 = Color32::from_rgb(226, 122, 255);
    pub const VIRUS: Color32 = Color32::from_rgb(192, 255, 76);
    pub const PANEL: Color32 = Color32::from_rgba_unmultiplied_const(7, 12, 16, 226);
    pub const PANEL_SOLID: Color32 = Color32::from_rgb(8, 13, 17);
    pub const WELL: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 10);
    pub const LINE: Color32 = Color32::from_rgba_unmultiplied_const(61, 255, 154, 46);
}

use palette::*;

// ───────────────────────── 字体与样式 ─────────────────────────

const NOTO_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Regular.ttf");
const NOTO_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Bold.ttf");
const CHAKRA: &[u8] = include_bytes!("../assets/fonts/ChakraPetch-SemiBold.ttf");

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "noto_sc".into(),
        Arc::new(FontData::from_static(NOTO_REGULAR)),
    );
    fonts.font_data.insert(
        "noto_sc_bold".into(),
        Arc::new(FontData::from_static(NOTO_BOLD)),
    );
    fonts
        .font_data
        .insert("chakra".into(), Arc::new(FontData::from_static(CHAKRA)));
    // egui 自带的字体放在后面兜底（符号、表情）。
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |names: &[&str]| -> Vec<String> {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .chain(fallback.iter().cloned())
            .collect()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family(&["noto_sc"]));
    fonts
        .families
        .insert(FontFamily::Monospace, family(&["chakra", "noto_sc"]));
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), family(&["noto_sc_bold"]));
    fonts.families.insert(
        FontFamily::Name("display".into()),
        family(&["chakra", "noto_sc_bold"]),
    );
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Heading, bold(21.0)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.scroll.bar_width = 6.0;

        let visuals = &mut style.visuals;
        visuals.dark_mode = true;
        visuals.override_text_color = None;
        visuals.panel_fill = PANEL;
        visuals.window_fill = PANEL_SOLID;
        visuals.window_stroke = Stroke::new(1.0, LINE);
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.window_shadow = Shadow {
            offset: [0, 10],
            blur: 30,
            spread: 0,
            color: Color32::from_black_alpha(170),
        };
        visuals.popup_shadow = Shadow {
            offset: [0, 6],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(150),
        };
        visuals.extreme_bg_color = Color32::from_rgb(4, 8, 10);
        visuals.faint_bg_color = WELL;
        visuals.code_bg_color = Color32::from_rgb(14, 22, 26);
        visuals.hyperlink_color = CYAN;
        visuals.selection.bg_fill = NEON.gamma_multiply(0.3);
        visuals.selection.stroke = Stroke::new(1.0, NEON);
        visuals.warn_fg_color = AMBER;
        visuals.error_fg_color = DANGER;

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = PANEL;
        widgets.noninteractive.weak_bg_fill = PANEL;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(34, 52, 48));
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
        widgets.noninteractive.corner_radius = CornerRadius::same(4);

        widgets.inactive.bg_fill = Color32::from_rgb(18, 30, 33);
        widgets.inactive.weak_bg_fill = Color32::from_rgb(18, 30, 33);
        widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(44, 70, 64));
        widgets.inactive.fg_stroke = Stroke::new(1.0, INK);
        widgets.inactive.corner_radius = CornerRadius::same(4);

        widgets.hovered.bg_fill = Color32::from_rgb(22, 46, 42);
        widgets.hovered.weak_bg_fill = Color32::from_rgb(22, 46, 42);
        widgets.hovered.bg_stroke = Stroke::new(1.0, NEON.gamma_multiply(0.7));
        widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        widgets.hovered.corner_radius = CornerRadius::same(4);
        widgets.hovered.expansion = 0.0;

        widgets.active.bg_fill = Color32::from_rgb(28, 64, 54);
        widgets.active.weak_bg_fill = Color32::from_rgb(28, 64, 54);
        widgets.active.bg_stroke = Stroke::new(1.0, NEON);
        widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        widgets.active.corner_radius = CornerRadius::same(4);
        widgets.active.expansion = 0.0;

        widgets.open.bg_fill = Color32::from_rgb(20, 40, 38);
        widgets.open.weak_bg_fill = Color32::from_rgb(20, 40, 38);
        widgets.open.bg_stroke = Stroke::new(1.0, NEON.gamma_multiply(0.6));
    });
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Info => CYAN,
        Tone::Good => NEON,
        Tone::Warn => AMBER,
        Tone::Bad => DANGER,
        Tone::Mutation => VIOLET,
    }
}

pub fn category_color(category: StrainCategory) -> Color32 {
    match category {
        StrainCategory::Bacteria => BACTERIA,
        StrainCategory::Fungi => FUNGI,
        StrainCategory::Virus => VIRUS,
    }
}

// ───────────────────────── 面板 ─────────────────────────

/// HUD 卡片的底板。
pub fn hud_frame() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 10))
}

/// 弹窗的底板。
pub fn modal_frame() -> Frame {
    Frame::new()
        .fill(PANEL_SOLID)
        .stroke(Stroke::new(1.0, NEON.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(20))
        .shadow(Shadow {
            offset: [0, 12],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(190),
        })
}

/// 弹窗离窗口上下边缘至少各留的空。
pub const MODAL_GAP: f32 = 8.0;

/// 弹窗里的内容最多能有多高，整个弹窗（加上底板的边距和描边）才留得在屏幕里、上下各空出 [`MODAL_GAP`]。
/// 各个弹窗都按这一条定高度上限，免得有的贴着屏幕、有的冒出去。
pub fn modal_content_max(ctx: &egui::Context) -> f32 {
    ctx.content_rect().height() - modal_frame().total_margin().sum().y - 2.0 * MODAL_GAP
}

/// 弹窗中间那段滚动区最多能有多高，整个弹窗才留得在屏幕里：弹窗比屏幕高时 egui 让它居中、
/// 两头一起裁到屏幕外，顶上的标题行（有的带“关闭”）和底下的按钮行就都点不到了。
/// 滚动区上面那段量这一帧实际排出来的高度，下面那段由调用方按行距、空当和按钮高度算好，
/// 都不靠估的常数：估少了按钮出屏，估多了明明放得下也要滚动。
/// `top` 是弹窗闭包开头记下的 `ui.cursor().top()`；`below` 是滚动区下面还要排的高度。
pub fn modal_body_max(ui: &Ui, top: f32, below: f32) -> f32 {
    let above = ui.cursor().top() - top;
    // 屏幕矮到这个地步弹窗总归要出屏，至少让正文还有一截能看能滚。
    (modal_content_max(ui.ctx()) - above - below).max(160.0)
}

/// `ui` 所在的窗口是不是这一帧才弹出来：egui 上一帧没画它。第一次弹出时 egui 先排一帧不显示的
/// 量尺寸，那一帧也算。用 egui 自己记的这一笔，不在每个打开窗口的地方各记一次。
pub fn just_opened(ui: &Ui) -> bool {
    ui.ctx()
        .memory(|mem| !mem.areas().visible_last_frame(&ui.layer_id()))
}

/// 弹窗正文的竖向滚动区，`from_top` 时这一帧回到顶上。egui 按 id 记着每个滚动区滚到哪里、
/// 从不清掉，弹窗里的 id 又每一局都一样：不回到顶上，下一局的简报、结局和同一年的年报都停在
/// 上一局滚到的地方，开头藏在上面，浮动滚动条不悬停又看不见，玩家不知道上面还有东西。
pub fn body_scroll(from_top: bool) -> ScrollArea {
    let area = ScrollArea::vertical();
    if from_top {
        area.vertical_scroll_offset(0.0)
    } else {
        area
    }
}

/// 子卡片：深一点的底 + 左侧色条。
pub fn sub_card<R>(
    ui: &mut Ui,
    accent: Color32,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let inner = Frame::new()
        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 8))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin {
            left: 12,
            right: 10,
            top: 8,
            bottom: 8,
        })
        .show(ui, add);
    let rect = inner.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_max(rect.min, pos2(rect.min.x + 3.0, rect.max.y)),
        CornerRadius {
            nw: 5,
            sw: 5,
            ne: 0,
            se: 0,
        },
        accent,
    );
    inner
}

/// 四角的 HUD 括号装饰。
pub fn brackets(ui: &Ui, rect: Rect, color: Color32) {
    let painter = ui.painter();
    let len = 10.0;
    let stroke = Stroke::new(1.5, color);
    let r = rect.expand(2.0);
    for (corner, dx, dy) in [
        (r.left_top(), 1.0, 1.0),
        (r.right_top(), -1.0, 1.0),
        (r.left_bottom(), 1.0, -1.0),
        (r.right_bottom(), -1.0, -1.0),
    ] {
        painter.line_segment([corner, corner + vec2(len * dx, 0.0)], stroke);
        painter.line_segment([corner, corner + vec2(0.0, len * dy)], stroke);
    }
}

/// 小节标题：小号字 + 一条细线。
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(bold(12.5)).color(DIM));
        let rest = ui.available_rect_before_wrap();
        let y = rest.center().y;
        ui.painter().line_segment(
            [pos2(rest.left() + 4.0, y), pos2(rest.right(), y)],
            Stroke::new(1.0, Color32::from_rgb(34, 52, 48)),
        );
    });
}

/// 彩色小标签。
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), body(12.0), color);
    let size = galley.size() + vec2(12.0, 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        color.gamma_multiply(0.14),
        Stroke::new(1.0, color.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

fn chamfer(rect: Rect, cut: f32) -> Vec<Pos2> {
    vec![
        pos2(rect.min.x + cut, rect.min.y),
        pos2(rect.max.x, rect.min.y),
        pos2(rect.max.x, rect.max.y - cut),
        pos2(rect.max.x - cut, rect.max.y),
        pos2(rect.min.x, rect.max.y),
        pos2(rect.min.x, rect.min.y + cut),
    ]
}

/// 切角霓虹按钮。
pub fn neon_button(
    ui: &mut Ui,
    label: &str,
    accent: Color32,
    enabled: bool,
    size: Vec2,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        0.12,
    );
    let pressed = enabled && response.is_pointer_button_down_on();
    let base = if enabled { accent } else { FAINT };
    let painter = ui.painter_at(rect.expand(8.0));
    if enabled {
        for ring in 1..=3 {
            let alpha = (0.05 + 0.1 * hover) / ring as f32;
            painter.add(Shape::convex_polygon(
                chamfer(rect.expand(ring as f32 * 1.6), 7.0 + ring as f32),
                Color32::TRANSPARENT,
                Stroke::new(1.0, base.gamma_multiply(alpha)),
            ));
        }
    }
    let fill = base.gamma_multiply(0.10 + 0.16 * hover + if pressed { 0.12 } else { 0.0 });
    painter.add(Shape::convex_polygon(
        chamfer(rect, 7.0),
        fill,
        Stroke::new(1.2, base.gamma_multiply(if enabled { 0.85 } else { 0.5 })),
    ));
    let text_color = if enabled {
        INK.lerp_to_gamma(Color32::WHITE, hover)
    } else {
        FAINT
    };
    let font = bold((size.y * 0.42).clamp(13.0, 18.0));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// 选项卡按钮文字四周的留白。
const TAB_PADDING: Vec2 = vec2(22.0, 10.0);

fn tab_galley(ui: &Ui, label: &str) -> Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(label.to_owned(), bold(13.5), INK)
}

/// 选项卡按钮会占多大。要给它预留位置的排版（比如底栏）按这个算，才和按钮本身对得上。
pub fn tab_button_size(ui: &Ui, label: &str) -> Vec2 {
    tab_galley(ui, label).size() + TAB_PADDING
}

/// 扁平的选项卡 / 开关按钮。
pub fn tab_button(ui: &mut Ui, label: &str, selected: bool, accent: Color32) -> Response {
    let galley = tab_galley(ui, label);
    let size = galley.size() + TAB_PADDING;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.1);
    let fill = if selected {
        accent.gamma_multiply(0.22)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, (6.0 + 14.0 * hover) as u8)
    };
    let stroke = if selected {
        Stroke::new(1.0, accent)
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 24))
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let color = if selected {
        Color32::WHITE
    } else {
        INK.gamma_multiply(0.85)
    };
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

// ───────────────────────── 数值部件 ─────────────────────────

/// 横向仪表：`value` 与 `band` 都已归一化到 [0, 1]。
pub fn meter(ui: &mut Ui, width: f32, value: f32, band: Option<(f32, f32)>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(255, 255, 255, 16),
    );
    if let Some((low, high)) = band {
        let band_rect = Rect::from_min_max(
            pos2(
                rect.left() + rect.width() * low.clamp(0.0, 1.0),
                rect.top() - 1.0,
            ),
            pos2(
                rect.left() + rect.width() * high.clamp(0.0, 1.0),
                rect.bottom() + 1.0,
            ),
        );
        painter.rect_filled(band_rect, CornerRadius::same(2), NEON.gamma_multiply(0.18));
        painter.rect_stroke(
            band_rect,
            CornerRadius::same(2),
            Stroke::new(1.0, NEON.gamma_multiply(0.45)),
            StrokeKind::Inside,
        );
    }
    let x = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    let fill = Rect::from_min_max(rect.min, pos2(x, rect.max.y));
    painter.rect_filled(fill, CornerRadius::same(3), color.gamma_multiply(0.75));
    painter.circle_filled(pos2(x, rect.center().y), 4.0, color);
    painter.circle_stroke(
        pos2(x, rect.center().y),
        6.5,
        Stroke::new(1.0, color.gamma_multiply(0.35)),
    );
}

/// 变化量：箭头 + 数值，按“涨好还是跌好”着色。
pub fn trend(delta: f64, good_if_up: Option<bool>, decimals: usize) -> RichText {
    if delta.abs() < 0.5 * 10f64.powi(-(decimals as i32)) {
        return RichText::new("—").font(display(13.0)).color(FAINT);
    }
    let arrow = if delta > 0.0 { "▲" } else { "▼" };
    let color = match good_if_up {
        Some(up) if (delta > 0.0) == up => NEON,
        Some(_) => DANGER,
        None => DIM,
    };
    RichText::new(format!("{arrow} {:.decimals$}", delta.abs()))
        .font(display(13.0))
        .color(color)
}

/// 迷你折线。
pub fn sparkline(ui: &Ui, rect: Rect, values: &[f64], color: Color32) {
    if values.len() < 2 {
        return;
    }
    let max = values.iter().copied().fold(f64::MIN, f64::max).max(1e-6);
    let min = values.iter().copied().fold(f64::MAX, f64::min).min(0.0);
    let span = (max - min).max(1e-6);
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = rect.left() + rect.width() * index as f32 / (values.len() - 1) as f32;
            let y = rect.bottom() - rect.height() * ((value - min) / span) as f32;
            pos2(x, y)
        })
        .collect();
    let painter = ui.painter();
    for pair in points.windows(2) {
        painter.add(Shape::convex_polygon(
            vec![
                pair[0],
                pair[1],
                pos2(pair[1].x, rect.bottom()),
                pos2(pair[0].x, rect.bottom()),
            ],
            color.gamma_multiply(0.12),
            Stroke::NONE,
        ));
    }
    painter.add(Shape::line(points, Stroke::new(1.5, color)));
}

/// 旋转的弧形加载圈。
pub fn spinner(ui: &Ui, center: Pos2, radius: f32, time: f64, color: Color32) {
    let start = (time * 4.0) as f32;
    let points: Vec<Pos2> = (0..=24)
        .map(|step| {
            let angle = start + step as f32 / 24.0 * 4.4;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    ui.painter()
        .add(Shape::line(points, Stroke::new(2.0, color)));
    ui.ctx().request_repaint();
}

/// 尖顶六边形的顶点。
pub fn hexagon(center: Pos2, radius: f32) -> Vec<Pos2> {
    (0..6)
        .map(|corner| {
            let angle = std::f32::consts::FRAC_PI_3 * corner as f32 - std::f32::consts::FRAC_PI_2;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

// ───────────────────────── 折线图 ─────────────────────────

pub struct Series<'a> {
    pub name: &'a str,
    pub color: Color32,
    pub values: &'a [f64],
    /// 这条曲线自己的达标虚线，画成曲线的颜色。同一张图里几条曲线的达标线不同时用它，
    /// 一条琥珀线没法同时对上几个上限。
    pub threshold: Option<f64>,
}

/// 一张历年折线图画什么：几条曲线、纵轴范围、达标带或达标线、单位。
pub struct Chart<'a> {
    pub series: Vec<Series<'a>>,
    pub y_range: (f64, f64),
    /// 绿色的达标区间。
    pub band: Option<(f64, f64)>,
    /// 琥珀色的达标虚线。
    pub threshold: Option<f64>,
    pub unit: &'a str,
}

/// 历年折线图。第 0 个点是开局，第 N 个点是第 N 年结算后。
pub fn line_chart(ui: &mut Ui, size: Vec2, chart: &Chart<'_>, total_years: u32) {
    let (series, unit) = (chart.series.as_slice(), chart.unit);
    let (y_range, band, threshold) = (chart.y_range, chart.band, chart.threshold);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + vec2(38.0, 8.0), rect.max - vec2(8.0, 20.0));
    painter.rect_filled(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(255, 255, 255, 6),
    );
    let (y_min, y_max, y_step) = nice_axis(y_range.0, y_range.1);
    let span = (y_max - y_min).max(1e-6);
    let to_y = |value: f64| {
        plot.bottom() - plot.height() * ((value - y_min) / span).clamp(-0.05, 1.05) as f32
    };
    let years = total_years.max(1) as f32;
    let to_x = |index: usize| plot.left() + plot.width() * index as f32 / years;

    if let Some((low, high)) = band {
        let band_rect =
            Rect::from_min_max(pos2(plot.left(), to_y(high)), pos2(plot.right(), to_y(low)));
        painter.rect_filled(band_rect, CornerRadius::ZERO, NEON.gamma_multiply(0.09));
    }
    let ticks = (span / y_step).round() as usize;
    for step in 0..=ticks {
        let value = y_min + y_step * step as f64;
        let y = to_y(value);
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
        );
        painter.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format_axis(value),
            display(11.0),
            FAINT,
        );
    }
    for year in (0..=total_years).step_by(5) {
        let x = to_x(year as usize);
        painter.text(
            pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            if year == 0 {
                "开局".to_owned()
            } else {
                format!("{year}")
            },
            body(10.5),
            FAINT,
        );
    }
    let dashed = |value: f64, color: Color32| {
        let y = to_y(value);
        let mut x = plot.left();
        while x < plot.right() {
            painter.line_segment(
                [pos2(x, y), pos2((x + 6.0).min(plot.right()), y)],
                Stroke::new(1.2, color.gamma_multiply(0.8)),
            );
            x += 10.0;
        }
    };
    if let Some(value) = threshold {
        dashed(value, AMBER);
    }
    for line in series {
        if let Some(value) = line.threshold {
            dashed(value, line.color);
        }
    }
    for line in series {
        let points: Vec<Pos2> = line
            .values
            .iter()
            .enumerate()
            .map(|(index, value)| pos2(to_x(index), to_y(*value)))
            .collect();
        if points.len() >= 2 {
            painter.add(Shape::line(points.clone(), Stroke::new(2.0, line.color)));
        }
        if let Some(last) = points.last() {
            painter.circle_filled(*last, 3.5, line.color);
        }
    }

    if let Some(pointer) = response.hover_pos()
        && plot.expand(4.0).contains(pointer)
    {
        let index = (((pointer.x - plot.left()) / plot.width()) * years)
            .round()
            .max(0.0) as usize;
        let available = series
            .iter()
            .map(|line| line.values.len())
            .max()
            .unwrap_or(0);
        if index < available {
            let x = to_x(index);
            painter.line_segment(
                [pos2(x, plot.top()), pos2(x, plot.bottom())],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 60)),
            );
            let mut lines = vec![if index == 0 {
                "开局".to_owned()
            } else {
                format!("第 {index} 年")
            }];
            for line in series {
                if let Some(value) = line.values.get(index) {
                    painter.circle_filled(pos2(x, to_y(*value)), 4.0, line.color);
                    lines.push(format!("{} {value:.1}{unit}", line.name));
                }
            }
            response.on_hover_ui_at_pointer(|ui| {
                for (row, text) in lines.iter().enumerate() {
                    let color = if row == 0 { DIM } else { INK };
                    ui.label(RichText::new(text).color(color));
                }
            });
        }
    }
}

/// 把坐标轴区间扩到整齐的刻度上：步长取 1 / 2 / 2.5 / 5 × 10ⁿ，3~6 格，
/// 尽量少扩、少出小数。返回 (下限, 上限, 步长)。
fn nice_axis(min: f64, max: f64) -> (f64, f64, f64) {
    let span = (max - min).max(1e-6);
    let magnitude = 10f64.powf((span / 4.0).log10().floor());
    let mut best = (min, max, span / 4.0);
    let mut best_score = f64::INFINITY;
    for scale in [0.1, 1.0, 10.0] {
        for k in [1.0, 2.0, 2.5, 5.0] {
            let step = k * magnitude * scale;
            let low = (min / step).floor() * step;
            let high = (max / step).ceil() * step;
            let intervals = ((high - low) / step).round();
            if !(3.0..=6.0).contains(&intervals) {
                continue;
            }
            let mut score = (high - low) * (1.0 + 0.05 * (intervals - 4.5).abs());
            if k == 2.5 {
                score *= 1.02;
            }
            if score < best_score {
                best = (low, high, step);
                best_score = score;
            }
        }
    }
    best
}

fn format_axis(value: f64) -> String {
    if value.abs() >= 10.0 || (value - value.round()).abs() < 1e-6 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// 一行“标签 …… 数值”。
pub fn kv(ui: &mut Ui, key: &str, value: RichText) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(value);
        });
    });
}
