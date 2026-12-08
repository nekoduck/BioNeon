//! 基因工坊：底盘 + 预设基因组装菌株（左），AI 自由魔改（右页）。
//!
//! 预设基因用蜂窝格子呈现（借鉴《瘟疫公司》的进化树，但这里没有点数，
//! 约束是每株菌 10 点的 ATP 预算），魔改结果展示 Jev 裁判的五项评分与补丁细节。

use std::f32::consts::FRAC_PI_6;
use std::sync::Arc;

use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Galley, Id, Layout, Margin, Painter,
    Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use contracts::{GeneJevVerdict, StrainCategory, StrainSpec, SynthesisOutcome};
use eco_sim::ecology::ATP_BUDGET;
use eco_sim::genes::{self, GeneNode};
use orchestrator::{DesignOrigin, SynthesisRecord, SynthesisTarget, SynthesisUse};

use super::Frame;
use crate::session::{Modal, Session, Tone, WorkshopTab};
use crate::text;
use crate::theme::{
    self, body, bold, category_color, display, hexagon, modal_frame, neon_button, palette::*,
    spinner, tab_button, tone_color,
};

const CATEGORIES: [StrainCategory; 3] = [
    StrainCategory::Bacteria,
    StrainCategory::Fungi,
    StrainCategory::Virus,
];

const IDEA_EXAMPLES: [&str; 5] = [
    "借用南极鱼的抗冻糖蛋白防止细胞内结冰，多花点能量合成也行",
    "移植嗜辐射黑真菌黑色素抗紫外，代价是减缓一半分裂速度",
    "让菌群分泌胞外多糖形成生物膜，抱团抵御紫外线和酸性毒物",
    "加入群体感应开关：数量少时低调潜伏，密度够了再集体爆发",
    "给我一株无敌、没有任何代价的超级菌",
];

/// 六边形里基因名的字号：一行放得下就用它。
const GENE_NAME_SIZE: f32 = 13.0;
/// 拆成两行还放不下时逐级缩小字号，最小到这个：再小，界面缩到最小时就看不清了。
const GENE_NAME_MIN_SIZE: f32 = 10.5;
/// 每一级缩小多少。
const GENE_NAME_SIZE_STEP: f32 = 0.5;
/// 名字的笔画离六边形边框至少多远（垂直于边量）：选中时边框 2 点粗，再留一点空。
const GENE_NAME_INSET: f32 = 4.0;
/// 名字的笔画和下面 ATP 那一行的笔画之间至少空多少。
const GENE_NAME_GAP: f32 = 3.0;
/// 基因名拆成两行时从哪儿断：按词断，不把“风化”“宿主”“共生”“重金属”拆到两行。键是 eco_sim 里的
/// `name_zh`，值是第一行的字数；六边形上窄下宽，第一行宁短勿长。只列六个字以上、不带“·”的名字，
/// 短的一行放得下。名字改了或者新加了基因，查不到就按 [`split_gene_name`] 里的老办法断。
const GENE_NAME_BREAKS: &[(&str, usize)] = &[
    ("蓝藻光合产氧", 2),
    ("菌丝风化造土", 2),
    ("毒素与重金属降解", 3),
    ("嗜辐射黑色素", 3),
    ("菌根共生网络", 2),
    ("本土宿主裂解", 2),
];

pub fn draw(frame: &Frame, session: &mut Session) {
    let screen = frame.ctx.content_rect();
    let width = (screen.width() - 80.0).clamp(900.0, 1180.0);
    // 和星球档案一样，窗口矮或界面放大时高度跟着屏幕缩：弹窗比屏幕高时 egui 让它居中、两头一起裁，
    // 顶上的页签和“关闭”就点不到了。页面放不下的那截在下面的滚动区里滚。
    let height = (screen.height() - 120.0)
        .clamp(560.0, 760.0)
        .min(theme::modal_content_max(frame.ctx))
        .max(240.0);
    let mut close = false;
    let response = egui::Modal::new(Id::new("workshop"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(140))
        .show(frame.ctx, |ui| {
            ui.set_width(width);
            ui.set_height(height);
            ui.horizontal(|ui| {
                ui.label(RichText::new("基因工坊").font(bold(24.0)).color(INK));
                ui.label(
                    RichText::new("GENE WORKSHOP")
                        .font(display(13.0))
                        .color(FAINT),
                );
                ui.add_space(18.0);
                let tab = session.workshop.tab;
                if tab_button(ui, "设计菌株", tab == WorkshopTab::Designer, NEON).clicked() {
                    session.workshop.tab = WorkshopTab::Designer;
                }
                if tab_button(ui, "基因魔改 · AI", tab == WorkshopTab::Synthesis, VIOLET).clicked()
                {
                    session.workshop.tab = WorkshopTab::Synthesis;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tab_button(ui, "关闭  Esc", false, DIM).clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(6.0);
            if let Some((tone, message)) = &session.workshop.message {
                ui.label(RichText::new(message).color(tone_color(*tone)));
            }
            ui.separator();
            let tab = session.workshop.tab;
            // 整页的滚动条挪到弹窗右边的边距里。它本来贴着正文的右沿，和设计库、合成记录自己的
            // 滚动条叠在同一条上；egui 把点按和拖动交给后登记的那条，也就是整页的，里面的列表就只能
            // 用滚轮滚了。滚动区往右多伸出一条滚动条的宽（连同它和正文之间的空），正文右边让出同样
            // 宽：正文的排版一点不变，让出的那条落在弹窗 20 点的边距里，弹窗也只按正文的宽度撑开。
            let scroll = ui.spacing().scroll;
            let gutter =
                (scroll.bar_inner_margin + scroll.bar_width + scroll.bar_outer_margin).ceil();
            let body = ui.available_rect_before_wrap();
            let mut wide = ui.new_child(
                UiBuilder::new()
                    .id_salt("workshop_body")
                    .max_rect(body.with_max_x(body.max.x + gutter)),
            );
            ScrollArea::vertical()
                .id_salt(("workshop_body", tab))
                .auto_shrink([false, false])
                .content_margin(Margin {
                    right: gutter as i8,
                    ..Margin::ZERO
                })
                .show(&mut wide, |ui| match tab {
                    WorkshopTab::Designer => designer(ui, session),
                    WorkshopTab::Synthesis => synthesis(ui, frame, session),
                });
            let used = wide.min_rect();
            ui.advance_cursor_after_rect(used.with_max_x(used.max.x - gutter));
        });
    if close || response.backdrop_response.clicked() {
        session.modal = Modal::None;
        session.workshop.message = None;
    }
}

// ───────────────────────── 设计菌株 ─────────────────────────

/// 预设基因一栏至少这么宽：两行错开的三格六边形取最小半径 46（见 [`gene_grid`]），连选中时的光圈约 300 宽。
/// 工坊正文最窄（900，见 [`draw`]）时三栏也正好排满。
const GENE_COLUMN_MIN: f32 = 300.0;

fn designer(ui: &mut Ui, session: &mut Session) {
    let total = ui.available_width();
    let left = 230.0;
    let right = 330.0;
    // 栏与栏之间空出 `space`，egui 还在每栏后面跟一个部件间距。三栏加起来正好是 total：宽了弹窗就跟着
    // 撑宽，界面最窄时（ui::MIN_SCREEN）描边冒出屏幕，两个页签又不一样宽，切换时整个弹窗左右跳。
    let space = 12.0;
    let gap = space + ui.spacing().item_spacing.x;
    let middle = (total - left - right - 2.0 * gap).max(GENE_COLUMN_MIN);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left);
            chassis_picker(ui, session);
        });
        ui.add_space(space);
        ui.vertical(|ui| {
            ui.set_width(middle);
            gene_grid(ui, session, middle);
        });
        ui.add_space(space);
        ui.vertical(|ui| {
            ui.set_width(right);
            preview(ui, session);
        });
    });
}

fn chassis_picker(ui: &mut Ui, session: &mut Session) {
    theme::section(ui, "① 底盘");
    for category in CATEGORIES {
        let chassis = genes::chassis(category);
        let selected = session.workshop.category == category;
        let color = category_color(category);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click());
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.1);
        let fill = if selected {
            color.gamma_multiply(0.15)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, (6.0 + 10.0 * hover) as u8)
        };
        let stroke = Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected {
                color
            } else {
                color.gamma_multiply(0.3)
            },
        );
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(6),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        painter.text(
            rect.min + vec2(12.0, 10.0),
            Align2::LEFT_TOP,
            chassis.name_zh,
            bold(17.0),
            if selected { Color32::WHITE } else { INK },
        );
        painter.text(
            rect.min + vec2(62.0, 13.0),
            Align2::LEFT_TOP,
            chassis.role_zh,
            body(11.5),
            color,
        );
        let stats = format!(
            "能耗 {:.1} · 增殖 {:.1} · 变异 {:.2}\n抗辐射 {:.0} · 耐温 {:.0}~{:.0}°C",
            chassis.atp_cost,
            chassis.growth_rate,
            chassis.mutation_risk,
            chassis.radiation_resist,
            chassis.temp_min,
            chassis.temp_max
        );
        let galley = painter.layout(stats, body(11.5), DIM, rect.width() - 24.0);
        painter.galley(rect.min + vec2(12.0, 40.0), galley, DIM);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !selected {
            session.workshop.category = category;
            session.workshop.picked.clear();
            session.workshop.focus = None;
            session.workshop.name_edited = false;
        }
        ui.add_space(6.0);
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "细菌是大气化工厂；真菌负责造土与解毒，但怕本土菌挤占；病毒靠宿主繁殖，能劫持本土菌。",
        )
        .font(body(12.0))
        .color(FAINT),
    );
}

fn gene_grid(ui: &mut Ui, session: &mut Session, width: f32) {
    let category = session.workshop.category;
    let color = category_color(category);
    theme::section(ui, &format!("② 预设基因 · {}", text::category_zh(category)));
    let nodes = genes::genes_of(category);
    // 尖顶六边形排成蜂巢：奇数行错开半格，行距 1.5 倍半径。
    let radius = (width / 8.0).clamp(46.0, 60.0);
    let dx = radius * 1.80;
    let dy = radius * 1.56;
    let rows = nodes.len().div_ceil(3).max(1);
    let grid_height = radius * 2.0 + dy * (rows - 1) as f32 + 8.0;
    let (area, _) = ui.allocate_exact_size(vec2(width, grid_height), Sense::hover());
    let shift = if rows > 1 { dx * 1.25 } else { dx };
    let origin = pos2(area.center().x - shift, area.top() + radius + 4.0);
    let mut toggled: Option<&'static str> = None;
    let mut hovered: Option<&'static str> = None;
    for (index, node) in nodes.iter().enumerate() {
        let row = index / 3;
        let col = index % 3;
        let offset = if row % 2 == 1 { dx * 0.5 } else { 0.0 };
        let center = origin + vec2(col as f32 * dx + offset, row as f32 * dy);
        let selected = session.workshop.picked.contains(&node.id);
        let focused = session.workshop.focus == Some(node.id);
        let hit = Rect::from_center_size(center, vec2(radius * 1.55, radius * 1.5));
        let response = ui
            .interact(hit, ui.id().with(("gene", node.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.1);
        let painter = ui.painter();
        if selected {
            for ring in 1..=3 {
                painter.add(Shape::convex_polygon(
                    hexagon(center, radius + ring as f32 * 2.5),
                    Color32::TRANSPARENT,
                    Stroke::new(1.0, color.gamma_multiply(0.25 / ring as f32)),
                ));
            }
        }
        let fill = if selected {
            color.gamma_multiply(0.30)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, (8.0 + 14.0 * hover) as u8)
        };
        let outline = if selected {
            Stroke::new(2.0, color)
        } else if focused {
            Stroke::new(1.5, color.gamma_multiply(0.75))
        } else {
            Stroke::new(1.0, color.gamma_multiply(0.35 + 0.4 * hover))
        };
        painter.add(Shape::convex_polygon(
            hexagon(center, radius - 2.0),
            fill,
            outline,
        ));
        gene_label(
            painter,
            center,
            radius,
            node.name_zh,
            format!("ATP {:.1}", node.atp_cost),
            if selected { color } else { DIM },
        );
        if response.hovered() {
            hovered = Some(node.id);
        }
        if response.clicked() {
            toggled = Some(node.id);
        }
    }
    if let Some(id) = toggled {
        let picked = &mut session.workshop.picked;
        if let Some(position) = picked.iter().position(|gene| *gene == id) {
            picked.remove(position);
        } else {
            picked.push(id);
        }
        session.workshop.focus = Some(id);
    }

    // ATP 预算条。
    let picked: Vec<&'static str> = session.workshop.picked.clone();
    let base = genes::chassis(category).atp_cost;
    let gene_cost: f64 = picked
        .iter()
        .filter_map(|id| genes::gene_by_id(id))
        .map(|gene| gene.atp_cost)
        .sum();
    let total = base + gene_cost;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("ATP 预算").font(bold(13.5)).color(INK));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let color = if total > ATP_BUDGET { DANGER } else { NEON };
            ui.label(
                RichText::new(format!("{total:.1} / {ATP_BUDGET:.0}"))
                    .font(display(18.0))
                    .color(color),
            );
        });
    });
    let (bar, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        bar,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(255, 255, 255, 14),
    );
    let scale = bar.width() / (ATP_BUDGET as f32 * 1.4);
    let mut x = bar.left();
    let mut segment = |cost: f64, fill: Color32, label: &str| {
        let w = cost as f32 * scale;
        let rect = Rect::from_min_size(pos2(x, bar.top()), vec2(w.max(0.0), bar.height()));
        painter.rect_filled(rect.shrink2(vec2(0.5, 0.0)), CornerRadius::same(2), fill);
        if w > 40.0 {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                body(10.5),
                Color32::BLACK,
            );
        }
        x += w;
    };
    segment(base, color.gamma_multiply(0.45), "底盘");
    for id in &picked {
        if let Some(gene) = genes::gene_by_id(id) {
            segment(gene.atp_cost, color.gamma_multiply(0.85), gene.name_zh);
        }
    }
    let limit_x = bar.left() + ATP_BUDGET as f32 * scale;
    painter.line_segment(
        [
            pos2(limit_x, bar.top() - 4.0),
            pos2(limit_x, bar.bottom() + 4.0),
        ],
        Stroke::new(2.0, AMBER),
    );
    painter.text(
        pos2(limit_x, bar.bottom() + 6.0),
        Align2::CENTER_TOP,
        "预算线",
        body(10.5),
        AMBER,
    );
    ui.add_space(14.0);
    if total > ATP_BUDGET {
        let survival = eco_sim::ecology::starvation_survival(total);
        ui.label(
            RichText::new(format!(
                "超支 {:.0}%：每年只有约 {:.1}% 的菌能熬过 ATP 饥饿。少选一条基因，或者接受它短命。",
                (total / ATP_BUDGET - 1.0) * 100.0,
                survival * 100.0
            ))
            .color(DANGER),
        );
    } else {
        ui.label(
            RichText::new(format!(
                "还剩 {:.1} 点。基因数值直接叠加到底盘上。",
                ATP_BUDGET - total
            ))
            .font(body(12.0))
            .color(FAINT),
        );
    }
    ui.add_space(12.0);
    // 基因卡只讲这个底盘自己的基因：别的底盘的基因这里既没有格子也装不上。
    let focus = session
        .workshop
        .focus
        .filter(|id| nodes.iter().any(|node| node.id == *id));
    gene_card(ui, session, hovered.or(focus), color);
}

/// 六边形里的基因名和下面的 ATP 一行（ATP 那行照旧以中心下方 0.42 个半径处为中线）。
///
/// 名字一行放不下就拆成两行（见 [`split_gene_name`]），两行还放不下再逐级缩小字号。量的是排好的
/// 字形（galley 的 `mesh_bounds`，就是笔画实际画到的地方），不数字数：尖顶六边形越往上越窄，
/// 名字从四个字到十几个字都有，半径又随窗口在 46～60 之间变。名字一块的顶照旧在中心上方
/// 0.42 个半径处，各格的名字齐平；两行的笔画要压到 ATP 那行时，整块往上挪。
fn gene_label(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    name: &str,
    atp: String,
    atp_color: Color32,
) {
    let atp = painter.layout_no_wrap(atp, display(12.0), atp_color);
    let atp_pos = Align2::CENTER_CENTER
        .anchor_size(center + vec2(0.0, radius * 0.42), atp.size())
        .min;
    // 名字的笔画最低到这里。
    let floor = atp_pos.y + atp.mesh_bounds.top() - GENE_NAME_GAP;
    // 画出来的六边形外接圆半径是 radius - 2；四边往里收 GENE_NAME_INSET，边心距少这么多，
    // 外接圆半径就少它除以 cos 30°。
    let room = radius - 2.0 - GENE_NAME_INSET / FRAC_PI_6.cos();
    let line =
        |text: &str, size: f32| painter.layout_no_wrap(text.to_owned(), bold(size), Color32::WHITE);
    let top_of = |lines: &[Arc<Galley>]| {
        let natural = center.y - radius * 0.42;
        match lines.split_last() {
            Some((last, above)) => {
                let ink_bottom = above.iter().map(|galley| galley.size().y).sum::<f32>()
                    + last.mesh_bounds.bottom();
                natural.min(floor - ink_bottom)
            }
            None => natural,
        }
    };
    let fits = |lines: &[Arc<Galley>], top: f32| {
        let mut y = top;
        lines.iter().all(|galley| {
            let ink = galley
                .mesh_bounds
                .translate(vec2(center.x - galley.size().x / 2.0, y));
            y += galley.size().y;
            [
                ink.left_top(),
                ink.right_top(),
                ink.left_bottom(),
                ink.right_bottom(),
            ]
            .into_iter()
            .all(|corner| in_hexagon(corner - center, room))
        })
    };
    let (head, tail) = split_gene_name(name);
    let mut lines = vec![line(name, GENE_NAME_SIZE)];
    let mut top = top_of(&lines);
    let mut size = GENE_NAME_SIZE;
    // 最小字号的两行也放不下时就用它（现有的基因名在各个半径下都放得下），至少不压 ATP 那行。
    while !fits(&lines, top) && size >= GENE_NAME_MIN_SIZE {
        lines = vec![line(&head, size), line(&tail, size)];
        top = top_of(&lines);
        size -= GENE_NAME_SIZE_STEP;
    }
    for galley in lines {
        let pos = pos2(center.x - galley.size().x / 2.0, top);
        top += galley.size().y;
        painter.galley(pos, galley, Color32::WHITE);
    }
    painter.galley(atp_pos, atp, atp_color);
}

/// 基因名拆成两行：先按 [`GENE_NAME_BREAKS`] 在词与词之间断；表里没有的，有“·”就在那里断开
/// （换了行两段已经分开，点就不留了），否则对半分、前一行多一个字。
fn split_gene_name(name: &str) -> (String, String) {
    let chars: Vec<char> = name.chars().collect();
    if let Some(&(_, head)) = GENE_NAME_BREAKS.iter().find(|(known, _)| *known == name)
        && head > 0
        && head < chars.len()
    {
        let (head, tail) = chars.split_at(head);
        return (head.iter().collect(), tail.iter().collect());
    }
    if let Some((head, tail)) = name.split_once('·')
        && !head.is_empty()
        && !tail.is_empty()
    {
        return (head.to_owned(), tail.to_owned());
    }
    let (head, tail) = chars.split_at(chars.len().div_ceil(2));
    (head.iter().collect(), tail.iter().collect())
}

/// 相对中心的 `offset` 在不在外接圆半径为 `radius` 的尖顶六边形里（见 [`hexagon`]）：
/// 左右是两条竖边，上下各两条斜 30° 的边。
fn in_hexagon(offset: Vec2, radius: f32) -> bool {
    let (x, y) = (offset.x.abs(), offset.y.abs());
    x <= radius * FRAC_PI_6.cos() && x * FRAC_PI_6.tan() + y <= radius
}

/// 基因卡：悬停中的基因，否则是最后点过的那条。
fn gene_card(ui: &mut Ui, session: &Session, id: Option<&'static str>, color: Color32) {
    theme::section(ui, "基因档案");
    let Some(node) = id.and_then(genes::gene_by_id) else {
        ui.label(
            RichText::new("把鼠标移到六边形上看基因说明；点一下加入设计，再点一下移除。")
                .font(body(12.5))
                .color(FAINT),
        );
        return;
    };
    let selected = session.workshop.picked.contains(&node.id);
    ui.horizontal(|ui| {
        // 先从右边排上标记，名字排在剩下的地方，英文名放不下就截短（悬停看全名）。横排里的字不折行，
        // 这一栏窄时（界面放大、窗口小）长名字会把它撑宽，整个弹窗跟着变宽、冒出屏幕。
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if selected {
                theme::chip(ui, "已加入设计", color);
            } else {
                theme::chip(ui, "未加入", FAINT);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new(node.name_zh)
                        .font(bold(17.0))
                        .color(Color32::WHITE),
                );
                ui.add(
                    egui::Label::new(RichText::new(node.name_en).font(display(12.0)).color(FAINT))
                        .truncate(),
                );
            });
        });
    });
    ui.add_space(2.0);
    ui.label(RichText::new(node.effect_zh).font(body(13.0)).color(INK));
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (label, tint) in gene_stats(node) {
            theme::chip(ui, &label, tint);
        }
    });
}

/// 基因的非零数值，带颜色：代价琥珀色，变异紫色，其余绿色。
fn gene_stats(node: &GeneNode) -> Vec<(String, Color32)> {
    let mut stats = Vec::new();
    let mut push = |label: &str, value: f64, unit: &str, tint: Color32| {
        if value.abs() > 1e-9 {
            let decimals = if value.fract().abs() < 1e-9 { 0 } else { 2 };
            stats.push((
                format!("{label} {}{unit}", text::signed(value, decimals)),
                tint,
            ));
        }
    };
    push("代谢能耗", node.atp_cost, "", AMBER);
    push("增殖率", node.growth_rate, "", NEON);
    push("产氧", node.o2_delta, "", NEON);
    push("产甲烷", node.ch4_delta, "", NEON);
    push("降毒", node.toxin_clear_rate, "", NEON);
    push("抗辐射", node.radiation_resist, "", NEON);
    push("耐寒下限", node.temp_min, "°C", NEON);
    push("耐热上限", node.temp_max, "°C", NEON);
    push("变异风险", node.mutation_risk, "", VIOLET);
    push("造土", node.soil_build_rate, "", NEON);
    push("压制本土菌", node.native_suppress_rate, "", NEON);
    stats
}

fn preview(ui: &mut Ui, session: &mut Session) {
    let category = session.workshop.category;
    let picked = session.workshop.picked.clone();
    let serial = session.campaign.designs().len() + 1;
    if !session.workshop.name_edited {
        session.workshop.name = text::suggest_name(category, &picked, serial);
    }
    theme::section(ui, "③ 菌株预览");
    ui.horizontal(|ui| {
        ui.label(RichText::new("名称").color(DIM));
        let edit = ui.add(TextEdit::singleline(&mut session.workshop.name).desired_width(200.0));
        if edit.changed() {
            session.workshop.name_edited = true;
        }
    });
    let spec = genes::assemble_strain("", &session.workshop.name, category, &picked);
    match &spec {
        Ok(spec) => strain_stats(ui, spec, session.campaign.planet()),
        Err(error) => {
            ui.label(RichText::new(error).color(DANGER));
        }
    }
    ui.add_space(8.0);
    let over = session.campaign.is_over();
    if neon_button(
        ui,
        "登记设计",
        NEON,
        spec.is_ok() && !over,
        vec2(ui.available_width(), 40.0),
    )
    .clicked()
    {
        let name = session.workshop.name.clone();
        match session.register_design(category, &picked, &name) {
            Ok(id) => {
                session.workshop.message = Some((
                    Tone::Good,
                    format!("{id} {name} 已登记。打开发射台就能送它上路。"),
                ));
                session.workshop.picked.clear();
                session.workshop.name_edited = false;
                session.launch.design = Some(id);
            }
            Err(error) => session.workshop.message = Some((Tone::Bad, error)),
        }
    }
    ui.add_space(10.0);
    theme::section(
        ui,
        &format!("设计库 · {}", session.campaign.designs().len()),
    );
    ScrollArea::vertical()
        .id_salt("design_library")
        .max_height(ui.available_height().max(120.0))
        .show(ui, |ui| {
            if session.campaign.designs().is_empty() {
                ui.label(RichText::new("还没有设计。").color(FAINT));
            }
            // 点卡片去发射台，和底栏的发射台按钮一样只在能发射时；去不了时悬停写明原因，
            // 和底栏按钮、发射台说的是同一句，不许诺点了没反应的事。
            let blocked = session.launch_blocked();
            let launchable = blocked.is_none();
            let hint = blocked.unwrap_or("点击：去发射台发射它");
            let mut launch_target = None;
            for design in session.campaign.designs().iter().rev() {
                let color = category_color(design.spec.category);
                let card = theme::sub_card(ui, color, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(design.id()).font(display(13.0)).color(color));
                        ui.label(RichText::new(&design.spec.name).font(bold(13.5)).color(INK));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let atp_color = if design.spec.atp_cost > ATP_BUDGET {
                                DANGER
                            } else {
                                DIM
                            };
                            ui.label(
                                RichText::new(format!("ATP {:.1}", design.spec.atp_cost))
                                    .font(display(12.0))
                                    .color(atp_color),
                            );
                        });
                    });
                    let origin = match &design.origin {
                        DesignOrigin::Preset => design
                            .spec
                            .preset_genes
                            .iter()
                            .filter_map(|id| genes::gene_by_id(id))
                            .map(|gene| gene.name_zh)
                            .collect::<Vec<_>>()
                            .join(" · "),
                        DesignOrigin::Synthesized { base_id, patch } => {
                            format!("{base_id} + 「{}」", patch.trait_name_zh)
                        }
                    };
                    ui.label(
                        RichText::new(if origin.is_empty() {
                            "裸底盘".to_owned()
                        } else {
                            origin
                        })
                        .font(body(11.5))
                        .color(DIM),
                    );
                });
                let response = ui
                    .interact(
                        card.response.rect,
                        ui.id().with(("design", design.id())),
                        Sense::click(),
                    )
                    .on_hover_text(hint);
                if response.clicked() {
                    launch_target = Some(design.id().to_owned());
                }
                ui.add_space(3.0);
            }
            if let Some(id) = launch_target
                && launchable
            {
                session.launch.design = Some(id);
                session.modal = Modal::Launch;
            }
        });
}

/// 菌株数值面板，带与当前星球环境的对比。
pub fn strain_stats(ui: &mut Ui, spec: &StrainSpec, planet: &contracts::PlanetSnapshot) {
    let color = category_color(spec.category);
    let row = |ui: &mut Ui,
               label: &str,
               value: String,
               frac: f32,
               accent: Color32,
               note: Option<(String, Color32)>| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(value).font(display(14.0)).color(INK));
                if let Some((note, note_color)) = note {
                    ui.label(RichText::new(note).font(body(11.0)).color(note_color));
                }
            });
        });
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
        ui.painter().rect_filled(
            Rect::from_min_size(
                rect.min,
                vec2(rect.width() * frac.clamp(0.0, 1.0), rect.height()),
            ),
            CornerRadius::same(2),
            accent,
        );
    };
    let atp_ok = spec.atp_cost <= ATP_BUDGET;
    row(
        ui,
        "代谢能耗",
        format!("{:.1}", spec.atp_cost),
        (spec.atp_cost / (ATP_BUDGET * 1.4)) as f32,
        if atp_ok { color } else { DANGER },
        Some(if atp_ok {
            ("预算内".to_owned(), NEON)
        } else {
            ("会饿死".to_owned(), DANGER)
        }),
    );
    row(
        ui,
        "增殖率",
        format!("{:.2}", spec.growth_rate),
        (spec.growth_rate / 2.0) as f32,
        color,
        None,
    );
    // 结算产气时内核只计正的系数，负值按 0 算，仿真里没有“吃掉氧气 / 甲烷”这回事；
    // AI 补丁却能把系数减成负数。数值写实际生效的（负的就是 0），原系数标在旁边：以后的补丁是在它上面加减的。
    let gas_row = |ui: &mut Ui, label: &str, coefficient: f64, accent: Color32| {
        if coefficient.abs() <= 1e-9 {
            return;
        }
        let effective = coefficient.max(0.0);
        let note =
            (coefficient < 0.0).then(|| (format!("系数 {coefficient:.1}，按 0 结算"), AMBER));
        row(
            ui,
            label,
            format!("{effective:.1}"),
            (effective / 5.0) as f32,
            accent,
            note,
        );
    };
    gas_row(ui, "产氧", spec.o2_delta, CYAN);
    gas_row(ui, "产甲烷", spec.ch4_delta, RUST);
    if spec.toxin_clear_rate.abs() > 1e-9 {
        row(
            ui,
            "降毒",
            format!("{:.1}", spec.toxin_clear_rate),
            (spec.toxin_clear_rate / 14.0) as f32,
            VIRUS,
            None,
        );
    }
    let soil = genes::soil_build_rate(spec);
    if soil > 0.0 {
        row(
            ui,
            "造土",
            format!("{soil:.1}"),
            (soil / 16.0) as f32,
            AMBER,
            None,
        );
    }
    let suppress = genes::native_suppress_rate(spec);
    if suppress > 0.0 {
        row(
            ui,
            "压制本土菌",
            format!("{suppress:.1}"),
            suppress as f32,
            FUNGI,
            None,
        );
    }
    let rad_ok = spec.radiation_resist >= planet.radiation_idx;
    row(
        ui,
        "抗辐射",
        format!("{:.0}", spec.radiation_resist),
        (spec.radiation_resist / 100.0) as f32,
        color,
        Some((
            format!("地表 {:.0}", planet.radiation_idx),
            if rad_ok { NEON } else { AMBER },
        )),
    );
    let temp_ok = planet.temp_c >= spec.temp_min && planet.temp_c <= spec.temp_max;
    row(
        ui,
        "耐温区间",
        format!("{:.0}~{:.0}°C", spec.temp_min, spec.temp_max),
        ((spec.temp_max - spec.temp_min) / 140.0) as f32,
        color,
        Some((
            format!("地表 {:.0}°C", planet.temp_c),
            if temp_ok { NEON } else { AMBER },
        )),
    );
    row(
        ui,
        "变异风险",
        format!("{:.2}", spec.mutation_risk),
        spec.mutation_risk as f32,
        VIOLET,
        None,
    );
}

// ───────────────────────── AI 魔改 ─────────────────────────

fn synthesis(ui: &mut Ui, frame: &Frame, session: &mut Session) {
    let total = ui.available_width();
    let left = (total * 0.4).clamp(360.0, 460.0);
    // 两栏之间空出 `space`，egui 还在左栏后面跟一个部件间距。右栏扣掉这两样，两栏正好排满 total，
    // 和设计页一样宽（见 designer）。
    let space = 14.0;
    let right = total - left - space - ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left);
            synthesis_form(ui, frame, session);
        });
        ui.add_space(space);
        ui.vertical(|ui| {
            ui.set_width(right);
            synthesis_records(ui, session);
        });
    });
}

fn synthesis_form(ui: &mut Ui, frame: &Frame, session: &mut Session) {
    theme::section(ui, "① 改造对象");
    let mut options: Vec<(SynthesisTarget, String, StrainCategory, &'static str)> = Vec::new();
    for colony in session
        .campaign
        .colonies()
        .iter()
        .filter(|colony| colony.alive())
    {
        options.push((
            SynthesisTarget::Colony(colony.id().to_owned()),
            colony.spec.name.clone(),
            colony.spec.category,
            "在轨",
        ));
    }
    for design in session.campaign.designs() {
        options.push((
            SynthesisTarget::Design(design.id().to_owned()),
            design.spec.name.clone(),
            design.spec.category,
            "设计",
        ));
    }
    if options.is_empty() {
        ui.label(RichText::new("还没有可以改造的菌株：先在“设计菌株”里登记一份。").color(FAINT));
    }
    if session
        .workshop
        .target
        .as_ref()
        .is_some_and(|target| !options.iter().any(|(option, ..)| option == target))
    {
        session.workshop.target = None;
    }
    if session.workshop.target.is_none() {
        session.workshop.target = options.first().map(|(target, ..)| target.clone());
    }
    ScrollArea::vertical()
        .id_salt("synthesis_targets")
        .max_height(170.0)
        .show(ui, |ui| {
            for (target, name, category, kind) in &options {
                let selected = session.workshop.target.as_ref() == Some(target);
                let color = category_color(*category);
                let label = format!("{}  {}  ·  {}", target.id(), name, kind);
                if ui
                    .add(egui::Button::selectable(
                        selected,
                        RichText::new(label).color(if selected { Color32::WHITE } else { color }),
                    ))
                    .clicked()
                {
                    session.workshop.target = Some(target.clone());
                }
            }
        });
    if matches!(session.workshop.target, Some(SynthesisTarget::Colony(_))) {
        ui.label(
            RichText::new("在轨菌株：合成结果可以远程推送给它（下一年生效），也可以存成新设计。")
                .font(body(12.0))
                .color(FAINT),
        );
    } else if session.workshop.target.is_some() {
        ui.label(
            RichText::new("设计：合成结果存成一份新设计，再发射。")
                .font(body(12.0))
                .color(FAINT),
        );
    }

    ui.add_space(8.0);
    theme::section(ui, "② 你的脑洞");
    ui.add(
        TextEdit::multiline(&mut session.workshop.idea)
            .hint_text("用一句话描述你想给它加的性状……")
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("试试：").font(body(12.0)).color(FAINT));
        for example in IDEA_EXAMPLES {
            let short: String = example.chars().take(12).collect();
            if ui
                .add(egui::Button::new(RichText::new(format!("{short}…")).font(body(11.5))).small())
                .on_hover_text(example)
                .clicked()
            {
                session.workshop.idea = example.to_owned();
            }
        }
    });
    ui.add_space(8.0);
    let busy = session.synthesis.is_some();
    let over = session.campaign.is_over();
    let ready = session.workshop.target.is_some()
        && !session.workshop.idea.trim().is_empty()
        && !busy
        && !over;
    if neon_button(
        ui,
        if busy { "合成中…" } else { "提交合成" },
        VIOLET,
        ready,
        vec2(ui.available_width(), 42.0),
    )
    .clicked()
        && let Some(target) = session.workshop.target.clone()
    {
        let idea = session.workshop.idea.clone();
        match session.submit_synthesis(target, &idea, frame.now) {
            Ok(()) => session.workshop.message = None,
            Err(error) => session.workshop.message = Some((Tone::Bad, error)),
        }
    }
    // 兜底，现在走不到：结局之后工坊的入口（底栏按钮、快捷键 G、菌落详情、发射台的空库指路）全都关了。
    // 万一走到，编排器也不再接合成任务：先把按钮灰掉、写明原因，不让玩家点了才收到报错。
    if over {
        ui.label(RichText::new("本局已经结束，不能再提交合成。").color(AMBER));
    }
    if let Some(pending) = &session.synthesis {
        let elapsed = frame.now - pending.started;
        let stages = ["整理脑洞", "Jev 裁判评审", "设计性状补丁", "数值钳制"];
        let stage = ((elapsed / 1.6) as usize).min(stages.len() - 1);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            spinner(ui, rect.center(), 7.0, frame.now, VIOLET);
            ui.label(RichText::new(format!("{} … {:.0}s", stages[stage], elapsed)).color(VIOLET));
        });
        ui.label(
            RichText::new(format!("{} ← 「{}」", pending.target.id(), pending.idea))
                .font(body(12.0))
                .color(DIM),
        );
    }
    ui.add_space(8.0);
    ui.label(
        RichText::new("流程：AI 先把脑洞整理成摘要 → Jev 裁判给五项打分（作弊概率、合理性、ATP 惩罚、不稳定、伦理）→ 通过后 AI 设计性状补丁 → 规则代码钳制数值、计入惩罚。许愿式的无敌词条会被驳回。")
            .font(body(11.5))
            .color(FAINT),
    );
}

fn synthesis_records(ui: &mut Ui, session: &mut Session) {
    theme::section(
        ui,
        &format!("合成记录 · {}", session.campaign.syntheses().len()),
    );
    let records: Vec<SynthesisRecord> =
        session.campaign.syntheses().iter().rev().cloned().collect();
    if records.is_empty() {
        ui.label(RichText::new("还没有魔改记录。左边写下脑洞，提交给基因工坊。").color(FAINT));
        return;
    }
    let mut action: Option<(u64, bool)> = None;
    ScrollArea::vertical()
        .id_salt("synthesis_records")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for record in &records {
                let open = session.workshop.open_ticket == Some(record.ticket);
                let outcome = record.result.outcome;
                let color = match outcome {
                    SynthesisOutcome::Synthesized => NEON,
                    SynthesisOutcome::RejectedAsCheat | SynthesisOutcome::RejectedAsImplausible => {
                        AMBER
                    }
                    SynthesisOutcome::Unavailable => DANGER,
                };
                let card = theme::sub_card(ui, color, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        theme::chip(ui, text::outcome_zh(outcome), color);
                        let title = record
                            .result
                            .patch
                            .as_ref()
                            .map(|patch| format!("「{}」", patch.trait_name_zh))
                            .unwrap_or_else(|| "（没有性状）".to_owned());
                        ui.label(RichText::new(title).font(bold(14.5)).color(INK));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "第 {} 年 · {}",
                                    record.turn, record.base.name
                                ))
                                .font(body(11.5))
                                .color(FAINT),
                            );
                        });
                    });
                    ui.label(
                        RichText::new(format!("“{}”", record.idea_zh))
                            .font(body(12.5))
                            .color(DIM),
                    );
                    if open {
                        record_details(ui, record);
                    }
                    match &record.used {
                        Some(SynthesisUse::NewDesign(id)) => {
                            ui.label(RichText::new(format!("已存为新设计 {id}")).color(NEON));
                        }
                        Some(SynthesisUse::RemotePush(id)) => {
                            ui.label(RichText::new(format!("已推送给 {}", id)).color(CYAN));
                        }
                        None if record.synthesized() && !session.campaign.is_over() => {
                            ui.horizontal(|ui| {
                                if theme::tab_button(ui, "存为新设计", false, NEON).clicked() {
                                    action = Some((record.ticket, false));
                                }
                                if let SynthesisTarget::Colony(colony_id) = &record.target {
                                    let alive = session
                                        .campaign
                                        .colony(colony_id)
                                        .is_some_and(|colony| colony.alive());
                                    if alive
                                        && theme::tab_button(
                                            ui,
                                            &format!("远程推送 → {colony_id}"),
                                            false,
                                            CYAN,
                                        )
                                        .clicked()
                                    {
                                        action = Some((record.ticket, true));
                                    }
                                }
                            });
                        }
                        None => {}
                    }
                });
                let toggle = ui
                    .interact(
                        Rect::from_min_size(
                            card.response.rect.min,
                            vec2(card.response.rect.width(), 28.0),
                        ),
                        ui.id().with(("record", record.ticket)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if open { "收起" } else { "展开详情" });
                if toggle.clicked() {
                    session.workshop.open_ticket = if open { None } else { Some(record.ticket) };
                }
                ui.add_space(5.0);
            }
        });
    if let Some((ticket, push)) = action {
        let result = if push {
            session.push_synthesis(ticket)
        } else {
            session.adopt_synthesis(ticket).map(|_| ())
        };
        if let Err(error) = result {
            session.workshop.message = Some((Tone::Bad, error));
        }
    }
}

fn record_details(ui: &mut Ui, record: &SynthesisRecord) {
    ui.add_space(4.0);
    if let Some(verdict) = &record.result.verdict {
        verdict_gauges(ui, verdict);
    }
    if let Some(reason) = &record.result.rejection_reason_zh {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("裁判：{reason}")).color(AMBER));
    }
    if let Some(patch) = &record.result.patch {
        ui.add_space(4.0);
        ui.label(RichText::new(&patch.mechanism_zh).color(INK));
        ui.horizontal_wrapped(|ui| {
            for (label, value, good_if_up) in text::modifier_lines(&patch.modifiers) {
                let good = (value > 0.0) == good_if_up;
                theme::chip(
                    ui,
                    &format!("{label} {}", text::signed(value, 2)),
                    if good { NEON } else { DANGER },
                );
            }
        });
        ui.label(
            RichText::new(format!("⚠ 隐藏副作用：{}", patch.hidden_side_effect_zh))
                .font(body(12.0))
                .color(VIOLET),
        );
    }
    // 账本里的摘要行（“合成性状……”“驳回了魔改……”）复述的是上面已经写出的机理或驳回理由，不再重复。
    let restates = |line: &str| {
        let ends = |text: &str| !text.is_empty() && line.ends_with(text);
        record
            .result
            .patch
            .as_ref()
            .is_some_and(|patch| ends(&patch.mechanism_zh))
            || record
                .result
                .rejection_reason_zh
                .as_deref()
                .is_some_and(ends)
    };
    for event in record
        .result
        .events
        .iter()
        .filter(|event| !restates(&event.display_zh))
    {
        ui.label(
            RichText::new(format!("· {}", event.display_zh))
                .font(body(11.5))
                .color(FAINT),
        );
    }
}

/// Jev 裁判五项评分。
pub fn verdict_gauges(ui: &mut Ui, verdict: &GeneJevVerdict) {
    let items: [(&str, f32, String, bool); 5] = [
        (
            "作弊概率",
            verdict.is_godmode_cheat as f32,
            format!("{:.0}%", verdict.is_godmode_cheat * 100.0),
            true,
        ),
        (
            "生物合理性",
            verdict.scientific_plausibility as f32 / 5.0,
            format!("{}/5", verdict.scientific_plausibility),
            false,
        ),
        (
            "ATP 惩罚",
            verdict.atp_penalty_tier as f32 / 5.0,
            format!("{}/5", verdict.atp_penalty_tier),
            true,
        ),
        (
            "基因不稳定",
            verdict.mutation_instability as f32 / 5.0,
            format!("{}/5", verdict.mutation_instability),
            true,
        ),
        (
            "伦理争议",
            verdict.ethical_controversy as f32,
            format!("{:.0}%", verdict.ethical_controversy * 100.0),
            true,
        ),
    ];
    egui::Grid::new(ui.id().with("verdict"))
        .num_columns(3)
        .spacing([10.0, 3.0])
        .show(ui, |ui| {
            for (label, frac, value, high_is_bad) in items {
                ui.label(RichText::new(label).font(body(12.0)).color(DIM));
                let (rect, _) = ui.allocate_exact_size(vec2(150.0, 6.0), Sense::hover());
                // 三档：好 / 一般 / 糟。
                let badness = if high_is_bad { frac } else { 1.0 - frac };
                let color = if badness < 0.34 {
                    NEON
                } else if badness < 0.67 {
                    AMBER
                } else {
                    DANGER
                };
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(3),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                );
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        rect.min,
                        vec2(rect.width() * frac.clamp(0.0, 1.0), rect.height()),
                    ),
                    CornerRadius::same(3),
                    color,
                );
                ui.label(RichText::new(value).font(display(12.5)).color(INK));
                ui.end_row();
            }
        });
}
