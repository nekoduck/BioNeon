//! 发射台：选设计、选载荷、定数量。
//!
//! 着陆区不用单独选：第一次发射某份设计时，落在相机正对的那一侧（转动星球就是在挑地方），
//! 之后的增援都落在同一片菌落。

use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, vec2,
};
use contracts::{PayloadTier, StrainSpec};
use eco_sim::ecology::{ATP_BUDGET, Fitness, starvation_survival};
use eco_sim::launch::{ARK_BIOMASS, PROBE_BIOMASS, PROBE_CRASH_CHANCE};
use orchestrator::Phase;

use super::Frame;
use crate::session::{Modal, Session, WorkshopTab};
use crate::text;
use crate::theme::{
    body, bold, category_color, display, modal_frame, neon_button, palette::*, tab_button,
};

const MAX_COUNT: u32 = 5;

pub fn draw(frame: &Frame, session: &mut Session) {
    let mut close = false;
    let response = egui::Modal::new(Id::new("launch"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(110))
        .show(frame.ctx, |ui| {
            ui.set_width(860.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("发射台").font(bold(24.0)).color(INK));
                ui.label(RichText::new("LAUNCH PAD").font(display(13.0)).color(FAINT));
                ui.add_space(12.0);
                ui.label(
                    RichText::new(format!("第 {} 年 · 备战", session.campaign.turn())).color(DIM),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tab_button(ui, "关闭  Esc", false, DIM).clicked() {
                        close = true;
                    }
                });
            });
            ui.separator();
            if session.campaign.designs().is_empty() {
                empty(ui, session);
                return;
            }
            if session
                .launch
                .design
                .as_deref()
                .is_none_or(|id| session.campaign.design(id).is_none())
            {
                session.launch.design = session
                    .campaign
                    .designs()
                    .last()
                    .map(|design| design.id().to_owned());
            }
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(330.0);
                    design_list(ui, session);
                });
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.set_width(500.0);
                    if launch_panel(ui, frame, session) {
                        close = true;
                    }
                });
            });
        });
    if close || response.backdrop_response.clicked() {
        session.modal = Modal::None;
    }
}

fn empty(ui: &mut Ui, session: &mut Session) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("设计库是空的").font(bold(18.0)).color(INK));
        ui.label(RichText::new("先去基因工坊，用底盘和预设基因拼一株菌。").color(DIM));
        ui.add_space(12.0);
        if neon_button(ui, "打开基因工坊", NEON, true, vec2(220.0, 40.0)).clicked() {
            session.workshop.tab = WorkshopTab::Designer;
            session.modal = Modal::Workshop;
        }
    });
    ui.add_space(30.0);
}

fn design_list(ui: &mut Ui, session: &mut Session) {
    theme_section(ui, "① 选择设计");
    let planet = session.campaign.planet().clone();
    ScrollArea::vertical()
        .id_salt("launch_designs")
        .max_height(440.0)
        .min_scrolled_height(440.0)
        .show(ui, |ui| {
            let mut picked = None;
            for design in session.campaign.designs().iter().rev() {
                let selected = session.launch.design.as_deref() == Some(design.id());
                let color = category_color(design.spec.category);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                let painter = ui.painter();
                painter.rect(
                    rect,
                    CornerRadius::same(5),
                    if selected {
                        color.gamma_multiply(0.16)
                    } else {
                        Color32::from_rgba_unmultiplied(
                            255,
                            255,
                            255,
                            if response.hovered() { 14 } else { 6 },
                        )
                    },
                    Stroke::new(
                        if selected { 1.5 } else { 1.0 },
                        if selected {
                            color
                        } else {
                            color.gamma_multiply(0.25)
                        },
                    ),
                    StrokeKind::Inside,
                );
                painter.text(
                    rect.min + vec2(10.0, 8.0),
                    Align2::LEFT_TOP,
                    design.id(),
                    display(13.0),
                    color,
                );
                painter.text(
                    rect.min + vec2(48.0, 7.0),
                    Align2::LEFT_TOP,
                    &design.spec.name,
                    bold(14.5),
                    if selected { Color32::WHITE } else { INK },
                );
                let fit = Fitness::of(&design.spec, &planet).environment();
                let atp_bad = design.spec.atp_cost > ATP_BUDGET;
                let summary = format!(
                    "{} · ATP {:.1}{} · 环境适应 {:.0}%",
                    text::category_zh(design.spec.category),
                    design.spec.atp_cost,
                    if atp_bad { " 超支" } else { "" },
                    fit * 100.0
                );
                painter.text(
                    rect.min + vec2(10.0, 36.0),
                    Align2::LEFT_TOP,
                    summary,
                    body(12.0),
                    if atp_bad || fit < 0.3 { AMBER } else { DIM },
                );
                if session
                    .campaign
                    .colony(design.id())
                    .is_some_and(|colony| colony.alive())
                {
                    painter.text(
                        rect.right_top() + vec2(-10.0, 8.0),
                        Align2::RIGHT_TOP,
                        "在轨",
                        body(11.5),
                        NEON,
                    );
                }
                if response.clicked() {
                    picked = Some(design.id().to_owned());
                }
                ui.add_space(4.0);
            }
            if let Some(id) = picked {
                session.launch.design = Some(id);
            }
        });
}

/// 返回 true 表示已经发射、可以关闭。
fn launch_panel(ui: &mut Ui, frame: &Frame, session: &mut Session) -> bool {
    let Some(design_id) = session.launch.design.clone() else {
        return false;
    };
    let Some(design) = session.campaign.design(&design_id) else {
        return false;
    };
    let spec = design.spec.clone();
    let planet = session.campaign.planet().clone();
    let color = category_color(spec.category);

    theme_section(ui, "② 载荷");
    ui.horizontal(|ui| {
        for tier in [PayloadTier::Probe, PayloadTier::Ark] {
            if tier_card(ui, tier, session.launch.tier == tier).clicked() {
                session.launch.tier = tier;
            }
        }
    });

    ui.add_space(10.0);
    theme_section(ui, "③ 数量");
    ui.horizontal(|ui| {
        for count in 1..=MAX_COUNT {
            let selected = session.launch.count == count;
            if tab_button(ui, &format!("×{count}"), selected, color).clicked() {
                session.launch.count = count;
            }
        }
    });
    let count = session.launch.count;
    let tier = session.launch.tier;
    let expected = match tier {
        PayloadTier::Probe => count as f64 * PROBE_BIOMASS * (1.0 - PROBE_CRASH_CHANCE),
        PayloadTier::Ark => count as f64 * ARK_BIOMASS,
    };
    ui.label(
        RichText::new(format!(
            "预计送达菌量约 {expected:.0}（生态位上限 100）。同一年同一份设计的多发火箭会落进同一片菌落。"
        ))
        .font(body(12.0))
        .color(DIM),
    );

    ui.add_space(10.0);
    theme_section(ui, "④ 着陆前体检");
    forecast(ui, &spec, &planet);

    let anchored = session.campaign.colony(&design_id).is_some()
        || session
            .campaign
            .launches()
            .iter()
            .any(|launch| launch.design_id == design_id);
    ui.add_space(6.0);
    ui.label(
        RichText::new(if anchored {
            "着陆区：沿用这份设计已有的落点。"
        } else {
            "着陆区：屏幕正中朝向你的那一侧。先转动星球挑好地方，再按发射。"
        })
        .font(body(12.0))
        .color(FAINT),
    );

    ui.add_space(10.0);
    let phase_ok = session.campaign.phase() == Phase::Planning && session.turnover.is_none();
    let label = format!("发射 {} ×{count}  ▶", text::tier_zh(tier));
    let mut launched = false;
    if neon_button(
        ui,
        &label,
        color,
        phase_ok,
        vec2(ui.available_width(), 46.0),
    )
    .clicked()
    {
        let facing = frame
            .projector
            .as_ref()
            .map(|projector| projector.facing_local())
            .unwrap_or(bevy::math::Vec3::Z);
        match session.launch(&design_id, tier, count, facing, frame.now) {
            Ok(()) => launched = true,
            Err(error) => {
                session.toast(crate::session::Tone::Bad, "发射失败", error, frame.now);
            }
        }
    }
    if !phase_ok {
        ui.label(RichText::new("这一年正在结算，等它结束再发射。").color(AMBER));
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("预览版：地球端（资金、舆论）尚未接入，发射暂不计成本。")
            .font(body(11.5))
            .color(FAINT),
    );
    launched
}

fn tier_card(ui: &mut Ui, tier: PayloadTier, selected: bool) -> egui::Response {
    let (title, english, lines): (&str, &str, [String; 3]) = match tier {
        PayloadTier::Probe => (
            "小型探针",
            "PROBE",
            [
                format!("送达菌量 {PROBE_BIOMASS:.0}"),
                format!("{:.0}% 概率坠毁", PROBE_CRASH_CHANCE * 100.0),
                "落地就要和本土菌抢地盘".to_owned(),
            ],
        ),
        PayloadTier::Ark => (
            "生态方舟",
            "ARK",
            [
                format!("送达菌量 {ARK_BIOMASS:.0}"),
                "不会坠毁".to_owned(),
                "自带基质，着陆当年不受本土菌排挤".to_owned(),
            ],
        ),
    };
    let accent = match tier {
        PayloadTier::Probe => CYAN,
        PayloadTier::Ark => NEON,
    };
    let (rect, response) = ui.allocate_exact_size(vec2(244.0, 118.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        if selected {
            accent.gamma_multiply(0.14)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, if response.hovered() { 14 } else { 6 })
        },
        Stroke::new(
            if selected { 1.6 } else { 1.0 },
            if selected {
                accent
            } else {
                accent.gamma_multiply(0.3)
            },
        ),
        StrokeKind::Inside,
    );
    painter.text(
        rect.min + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        title,
        bold(16.0),
        if selected { Color32::WHITE } else { INK },
    );
    painter.text(
        rect.right_top() + vec2(-12.0, 13.0),
        Align2::RIGHT_TOP,
        english,
        display(12.0),
        accent,
    );
    for (index, line) in lines.iter().enumerate() {
        painter.text(
            rect.min + vec2(12.0, 42.0 + index as f32 * 22.0),
            Align2::LEFT_TOP,
            format!("· {line}"),
            body(12.0),
            DIM,
        );
    }
    response
}

/// 用内核公式估算着陆后的处境：温度、辐射、ATP。
fn forecast(ui: &mut Ui, spec: &StrainSpec, planet: &contracts::PlanetSnapshot) {
    let fitness = Fitness::of(spec, planet);
    let survival = starvation_survival(spec.atp_cost);
    let rows: [(&str, String, f64); 4] = [
        (
            "温度",
            format!(
                "耐受 {:.0}~{:.0}°C，地表 {:.0}°C",
                spec.temp_min, spec.temp_max, planet.temp_c
            ),
            fitness.temp_fit,
        ),
        (
            "辐射",
            format!(
                "抗性 {:.0}，地表 {:.0}",
                spec.radiation_resist, planet.radiation_idx
            ),
            fitness.rad_fit,
        ),
        (
            "能量",
            if spec.atp_cost > ATP_BUDGET {
                format!(
                    "能耗 {:.1}，每年只剩 {:.1}% 能熬过饥饿",
                    spec.atp_cost,
                    survival * 100.0
                )
            } else {
                format!("能耗 {:.1}，在预算 {ATP_BUDGET:.0} 以内", spec.atp_cost)
            },
            survival,
        ),
        (
            "代谢活性",
            "以上三项相乘：决定它改造大气的力度".to_owned(),
            fitness.metabolic(),
        ),
    ];
    egui::Grid::new("forecast")
        .num_columns(3)
        .spacing([10.0, 5.0])
        .show(ui, |ui| {
            for (label, note, value) in rows {
                let color = if value >= 0.7 {
                    NEON
                } else if value >= 0.3 {
                    AMBER
                } else {
                    DANGER
                };
                ui.label(RichText::new(label).color(INK));
                ui.label(
                    RichText::new(format!("{:.0}%", value * 100.0))
                        .font(display(14.0))
                        .color(color),
                );
                ui.label(RichText::new(note).font(body(12.0)).color(DIM));
                ui.end_row();
            }
        });
    if fitness.environment() < 0.05 {
        ui.label(RichText::new("现在的环境几乎容不下它：落地后很可能一年内灭绝。").color(DANGER));
    }
}

fn theme_section(ui: &mut Ui, title: &str) {
    crate::theme::section(ui, title);
}
