//! 星球档案：宜居评估、历年趋势、菌群名录、突变图鉴、事件日志；以及单个菌落的详情。
//!
//! 相当于《瘟疫公司》的“世界”统计页，但这里的统计全是改造工程的数据，
//! 宜居评估逐项列出内核的评分公式，让玩家看得懂每一分是怎么来的。

use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, Id, Layout, Rect, RichText, ScrollArea, Sense,
    TextEdit, Ui, vec2,
};
use contracts::{HABITABILITY_WIN_THRESHOLD, SourceModule};
use eco_sim::ecology::Fitness;
use eco_sim::planet::{
    O2_BAND_PCT, RADIATION_MAX, SOIL_MIN, TEMP_BAND_C, TOXIN_MAX, habitability_checklist,
};
use orchestrator::{LandingOutcome, SynthesisTarget};

use super::Frame;
use super::hud::habitability_color;
use super::report::{mutation_card, patch_summary};
use super::workshop::strain_stats;
use crate::session::{Modal, Session, WorkshopTab};
use crate::text;
use crate::theme::{
    self, Chart, Series, body, bold, category_color, display, line_chart, modal_frame, palette::*,
    sparkline, tab_button, tone_color,
};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Habitability,
    Trends,
    Colonies,
    Mutations,
    Ledger,
}

impl Tab {
    const ALL: [Tab; 5] = [
        Tab::Habitability,
        Tab::Trends,
        Tab::Colonies,
        Tab::Mutations,
        Tab::Ledger,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Habitability => "宜居评估",
            Tab::Trends => "历年趋势",
            Tab::Colonies => "菌群名录",
            Tab::Mutations => "突变图鉴",
            Tab::Ledger => "事件日志",
        }
    }
}

/// 事件日志的筛选条件。
#[derive(Debug, Clone)]
struct LedgerFilter {
    sources: [bool; 4],
    search: String,
}

impl Default for LedgerFilter {
    fn default() -> Self {
        Self {
            sources: [true; 4],
            search: String::new(),
        }
    }
}

const SOURCES: [SourceModule; 4] = [
    SourceModule::EcoSim,
    SourceModule::BioAi,
    SourceModule::EarthAi,
    SourceModule::Orchestrator,
];

pub fn draw(frame: &Frame, session: &mut Session) {
    let tab_id = Id::new("archive_tab");
    let mut tab = frame
        .ctx
        .data_mut(|data| *data.get_temp_mut_or_default::<Tab>(tab_id));
    let screen = frame.ctx.content_rect();
    let width = (screen.width() - 120.0).clamp(820.0, 1100.0);
    let height = (screen.height() - 120.0).clamp(520.0, 760.0);
    let mut close = false;
    let response = egui::Modal::new(Id::new("archive"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(140))
        .show(frame.ctx, |ui| {
            ui.set_width(width);
            ui.set_height(height);
            ui.horizontal(|ui| {
                ui.label(RichText::new("星球档案").font(bold(24.0)).color(INK));
                ui.label(
                    RichText::new("RUST-1 DOSSIER")
                        .font(display(13.0))
                        .color(FAINT),
                );
                ui.add_space(14.0);
                for option in Tab::ALL {
                    if tab_button(ui, option.label(), tab == option, CYAN).clicked() {
                        tab = option;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tab_button(ui, "关闭  Esc", false, DIM).clicked() {
                        close = true;
                    }
                });
            });
            ui.separator();
            match tab {
                Tab::Habitability => habitability(ui, session),
                Tab::Trends => trends(ui, session),
                Tab::Colonies => colonies(ui, session),
                Tab::Mutations => mutations(ui, frame, session),
                Tab::Ledger => ledger(ui, frame, session),
            }
        });
    frame.ctx.data_mut(|data| data.insert_temp(tab_id, tab));
    if close || response.backdrop_response.clicked() {
        session.modal = Modal::None;
    }
}

// ───────────────────────── 宜居评估 ─────────────────────────

fn habitability(ui: &mut Ui, session: &mut Session) {
    let planet = session.campaign.planet().clone();
    let checklist = habitability_checklist(&planet);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("宜居指数").color(DIM));
            ui.label(
                RichText::new(format!("{:.1}", planet.habitability))
                    .font(display(44.0))
                    .color(habitability_color(planet.habitability)),
            );
            ui.label(
                RichText::new(format!(
                    "胜利线 {HABITABILITY_WIN_THRESHOLD:.0} · 第 {} / {} 年",
                    session.campaign.turn().min(session.campaign.total_turns()),
                    session.campaign.total_turns()
                ))
                .font(body(12.0))
                .color(FAINT),
            );
        });
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(
                    "宜居指数是五项指标的加权得分之和（满分 100）。每项在达标区间内拿满分，\
                     区间外按距离线性扣分。",
                )
                .color(DIM),
            );
            ui.label(
                RichText::new(
                    "甲烷不直接计分，但它是 Rust-1 唯一的温室气体：氧气会把它烧掉，均温跌到 -60°C 星球会冻成冰球。",
                )
                .font(body(12.0))
                .color(FAINT),
            );
        });
    });
    ui.add_space(10.0);
    for item in &checklist {
        let color = if item.met {
            NEON
        } else if item.satisfaction > 0.5 {
            AMBER
        } else {
            DANGER
        };
        theme::sub_card(ui, color, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(item.name_zh).font(bold(16.0)).color(INK));
                ui.label(RichText::new(item.name_en).font(display(11.5)).color(FAINT));
                ui.add_space(10.0);
                ui.label(RichText::new(format!("目标 {}", item.target_zh)).color(DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.1} / {:.0} 分", item.score(), item.weight))
                            .font(display(15.0))
                            .color(color),
                    );
                    ui.label(RichText::new(format!("现在 {:.1}", item.value)).color(INK));
                });
            });
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                rect,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(255, 255, 255, 14),
            );
            painter.rect_filled(
                Rect::from_min_size(
                    rect.min,
                    vec2(rect.width() * item.satisfaction as f32, rect.height()),
                ),
                CornerRadius::same(3),
                color,
            );
        });
        ui.add_space(4.0);
    }
    let advice = session.advice();
    if !advice.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, "参谋建议");
        for tip in advice {
            ui.label(RichText::new(format!("◆ {}", tip.text)).color(tone_color(tip.tone)));
        }
    }
}

// ───────────────────────── 历年趋势 ─────────────────────────

fn trends(ui: &mut Ui, session: &Session) {
    let history = session.campaign.history();
    let total = session.campaign.total_turns();
    let pick = |value: fn(&contracts::PlanetSnapshot) -> f64| -> Vec<f64> {
        history.iter().map(value).collect()
    };
    let habitability = pick(|planet| planet.habitability);
    let temp = pick(|planet| planet.temp_c);
    let o2 = pick(|planet| planet.o2_pct);
    let ch4 = pick(|planet| planet.ch4_pct);
    let toxin = pick(|planet| planet.toxin_idx);
    let radiation = pick(|planet| planet.radiation_idx);
    let soil = pick(|planet| planet.soil_fertility);
    let natives = pick(|planet| planet.native_biomass);
    let range = |values: &[f64], floor: f64, ceil: f64| -> (f64, f64) {
        let low = values.iter().copied().fold(floor, f64::min);
        let high = values.iter().copied().fold(ceil, f64::max);
        (low, high)
    };
    ScrollArea::vertical()
        .id_salt("archive_trends")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 两列图表，中间留 20 像素；宽度在滚动区里量，免得把弹窗撑宽。
            let gap = 20.0;
            let width = ((ui.available_width() - gap) / 2.0).floor();
            let size = vec2(width, 150.0);
            let single = |name, color, values| {
                vec![Series {
                    name,
                    color,
                    values,
                }]
            };
            let charts: Vec<(&str, &str, Chart)> = vec![
                (
                    "宜居指数",
                    "琥珀虚线是胜利线",
                    Chart {
                        series: single("宜居指数", NEON, &habitability),
                        y_range: (0.0, 100.0),
                        band: None,
                        threshold: Some(HABITABILITY_WIN_THRESHOLD),
                        unit: "",
                    },
                ),
                (
                    "地表均温",
                    "绿色带是达标区间",
                    Chart {
                        series: single("均温", RUST, &temp),
                        y_range: range(&temp, -70.0, 35.0),
                        band: Some(TEMP_BAND_C),
                        threshold: None,
                        unit: "°C",
                    },
                ),
                (
                    "大气成分",
                    "氧气会烧掉甲烷",
                    Chart {
                        series: vec![
                            Series {
                                name: "氧气",
                                color: CYAN,
                                values: &o2,
                            },
                            Series {
                                name: "甲烷",
                                color: AMBER,
                                values: &ch4,
                            },
                        ],
                        y_range: range(&[o2.as_slice(), ch4.as_slice()].concat(), 0.0, 25.0),
                        band: Some(O2_BAND_PCT),
                        threshold: None,
                        unit: "%",
                    },
                ),
                (
                    "毒素与辐射",
                    "虚线以下才不扣分",
                    Chart {
                        series: vec![
                            Series {
                                name: "毒素",
                                color: VIRUS,
                                values: &toxin,
                            },
                            Series {
                                name: "辐射",
                                color: VIOLET,
                                values: &radiation,
                            },
                        ],
                        y_range: (0.0, 100.0),
                        band: None,
                        threshold: Some(TOXIN_MAX.max(RADIATION_MAX)),
                        unit: "",
                    },
                ),
                (
                    "土壤肥力",
                    "真菌负责造土",
                    Chart {
                        series: single("土壤", FUNGI, &soil),
                        y_range: (0.0, 100.0),
                        band: None,
                        threshold: Some(SOIL_MIN),
                        unit: "",
                    },
                ),
                (
                    "本土菌",
                    "原住民会和外来菌抢地盘",
                    Chart {
                        series: single("本土菌", DIM, &natives),
                        y_range: range(&natives, 0.0, 15.0),
                        band: None,
                        threshold: None,
                        unit: "",
                    },
                ),
            ];
            for row in charts.chunks(2) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (title, note, chart) in row {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(*title).font(bold(14.0)).color(INK));
                                ui.label(RichText::new(*note).font(body(11.5)).color(FAINT));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    for line in chart.series.iter().rev() {
                                        if let Some(last) = line.values.last() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} {last:.1}{}",
                                                    line.name, chart.unit
                                                ))
                                                .font(body(12.0))
                                                .color(line.color),
                                            );
                                        }
                                    }
                                });
                            });
                            line_chart(ui, size, chart, total);
                        });
                    }
                });
                ui.add_space(10.0);
            }
        });
}

// ───────────────────────── 菌群名录 ─────────────────────────

fn colonies(ui: &mut Ui, session: &mut Session) {
    let mut open = None;
    ScrollArea::vertical()
        .id_salt("archive_colonies")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            theme::section(
                ui,
                &format!(
                    "在星球上落过脚的菌株 · {}",
                    session.campaign.colonies().len()
                ),
            );
            if session.campaign.colonies().is_empty() {
                ui.label(RichText::new("还没有菌株在 Rust-1 上着陆。").color(FAINT));
            }
            for colony in session.campaign.colonies() {
                let color = category_color(colony.spec.category);
                let alive = colony.alive();
                let card = theme::sub_card(ui, if alive { color } else { FAINT }, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(colony.id()).font(display(13.0)).color(color));
                        ui.label(
                            RichText::new(&colony.spec.name)
                                .font(bold(15.0))
                                .color(if alive { INK } else { DIM }),
                        );
                        ui.label(
                            RichText::new(text::category_zh(colony.spec.category))
                                .font(body(11.5))
                                .color(FAINT),
                        );
                        if !alive {
                            theme::chip(ui, "已灭绝", DANGER);
                        }
                        for patch in &colony.patches {
                            theme::chip(ui, &patch.trait_name_zh, VIOLET);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.1}", colony.spec.biomass))
                                    .font(display(16.0))
                                    .color(if alive { INK } else { FAINT }),
                            );
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(140.0, 26.0), Sense::hover());
                            let values: Vec<f64> = colony
                                .biomass_history
                                .iter()
                                .map(|(_, biomass)| *biomass)
                                .collect();
                            sparkline(ui, rect, &values, color);
                        });
                    });
                    ui.label(
                        RichText::new(format!(
                            "第 {} 年着陆 · ATP {:.1} · 耐温 {:.0}~{:.0}°C · 抗辐射 {:.0}",
                            colony.landed_turn,
                            colony.spec.atp_cost,
                            colony.spec.temp_min,
                            colony.spec.temp_max,
                            colony.spec.radiation_resist
                        ))
                        .font(body(12.0))
                        .color(DIM),
                    );
                    if let Some(line) = &colony.last_report_zh {
                        ui.label(RichText::new(line).font(body(12.0)).color(FAINT));
                    }
                });
                if ui
                    .interact(
                        card.response.rect,
                        ui.id().with(("colony_card", colony.id())),
                        Sense::click(),
                    )
                    .on_hover_text("点击查看详情")
                    .clicked()
                {
                    open = Some(colony.id().to_owned());
                }
                ui.add_space(4.0);
            }

            ui.add_space(8.0);
            theme::section(
                ui,
                &format!("发射记录 · {}", session.campaign.launches().len()),
            );
            egui::Grid::new("launch_log")
                .num_columns(4)
                .spacing([18.0, 3.0])
                .striped(true)
                .show(ui, |ui| {
                    for launch in session.campaign.launches().iter().rev() {
                        ui.label(RichText::new(format!("第 {} 年", launch.turn)).color(DIM));
                        ui.label(RichText::new(session.strain_name(&launch.design_id)).color(INK));
                        ui.label(RichText::new(text::tier_zh(launch.tier)).color(DIM));
                        let (label, color) = match launch.outcome {
                            LandingOutcome::InTransit => ("在途", CYAN),
                            LandingOutcome::Landed => ("着陆", NEON),
                            LandingOutcome::Crashed => ("坠毁", DANGER),
                        };
                        ui.label(RichText::new(label).color(color));
                        ui.end_row();
                    }
                });
        });
    if let Some(id) = open {
        session.modal = Modal::Colony(id);
    }
}

// ───────────────────────── 突变图鉴 ─────────────────────────

fn mutations(ui: &mut Ui, frame: &Frame, session: &Session) {
    let list = session.campaign.mutations();
    ScrollArea::vertical()
        .id_salt("archive_mutations")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if list.is_empty() {
                ui.add_space(20.0);
                ui.label(
                    RichText::new("还没有发生过异星突变。")
                        .font(bold(16.0))
                        .color(DIM),
                );
                ui.label(
                    RichText::new(
                        "每年结算后，Jev 会评估菌群承受的选择压力；压力够大，AI 就会写出一次突变——\
                         共生、掠食、失控繁殖或寄生逃逸，并给相关菌株打上补丁。",
                    )
                    .color(FAINT),
                );
                return;
            }
            for mutation in list.iter().rev() {
                ui.label(
                    RichText::new(format!("第 {} 年", mutation.turn))
                        .font(display(12.5))
                        .color(FAINT),
                );
                mutation_card(ui, frame, session, mutation, false);
                ui.add_space(8.0);
            }
        });
}

// ───────────────────────── 事件日志 ─────────────────────────

fn ledger(ui: &mut Ui, frame: &Frame, session: &Session) {
    let filter_id = Id::new("archive_ledger_filter");
    let mut filter = frame.ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<LedgerFilter>(filter_id)
            .clone()
    });
    ui.horizontal(|ui| {
        for (index, source) in SOURCES.iter().enumerate() {
            let count = session
                .campaign
                .ledger()
                .iter()
                .filter(|event| event.source_module == *source)
                .count();
            let label = format!("{} {count}", text::source_zh(*source));
            if tab_button(ui, &label, filter.sources[index], CYAN).clicked() {
                filter.sources[index] = !filter.sources[index];
            }
        }
        ui.add_space(10.0);
        ui.add(
            TextEdit::singleline(&mut filter.search)
                .hint_text("搜索……")
                .desired_width(200.0),
        );
    });
    ui.add_space(4.0);
    let search = filter.search.trim().to_owned();
    ScrollArea::vertical()
        .id_salt("archive_ledger")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut last_turn = None;
            let mut shown = 0;
            for event in session.campaign.ledger().iter().rev() {
                let source_index = SOURCES
                    .iter()
                    .position(|source| *source == event.source_module)
                    .unwrap_or(0);
                if !filter.sources[source_index] {
                    continue;
                }
                if !search.is_empty() && !event.display_zh.contains(&search) {
                    continue;
                }
                if last_turn != Some(event.turn) {
                    last_turn = Some(event.turn);
                    ui.add_space(4.0);
                    theme::section(ui, &format!("第 {} 年", event.turn));
                }
                let color = match event.source_module {
                    SourceModule::EcoSim => DIM,
                    SourceModule::BioAi => VIOLET,
                    SourceModule::EarthAi => AMBER,
                    SourceModule::Orchestrator => CYAN,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(text::source_zh(event.source_module))
                            .font(body(11.0))
                            .color(color),
                    );
                    ui.label(
                        RichText::new(&event.display_zh)
                            .font(body(12.5))
                            .color(if event.memory_weight >= 0.7 { INK } else { DIM }),
                    );
                });
                shown += 1;
            }
            if shown == 0 {
                ui.label(RichText::new("没有符合条件的记录。").color(FAINT));
            }
        });
    frame
        .ctx
        .data_mut(|data| data.insert_temp(filter_id, filter));
}

// ───────────────────────── 菌落详情 ─────────────────────────

pub fn draw_colony(frame: &Frame, session: &mut Session, id: &str) {
    let Some(colony) = session.campaign.colony(id).cloned() else {
        session.modal = Modal::None;
        return;
    };
    session.selected_colony = Some(id.to_owned());
    let planet = session.campaign.planet().clone();
    let color = category_color(colony.spec.category);
    let alive = colony.alive();
    let mut close = false;
    let response = egui::Modal::new(Id::new(("colony", id)))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(90))
        .show(frame.ctx, |ui| {
            ui.set_width(720.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(colony.id()).font(display(15.0)).color(color));
                ui.label(RichText::new(&colony.spec.name).font(bold(24.0)).color(INK));
                theme::chip(ui, text::category_zh(colony.spec.category), color);
                if !alive {
                    theme::chip(ui, "已灭绝", DANGER);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tab_button(ui, "关闭  Esc", false, DIM).clicked() {
                        close = true;
                    }
                });
            });
            ui.label(
                RichText::new(format!(
                    "第 {} 年着陆 · {}",
                    colony.landed_turn,
                    text::category_role_zh(colony.spec.category)
                ))
                .color(DIM),
            );
            ui.separator();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(330.0);
                    theme::section(ui, "菌量");
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:.1}", colony.spec.biomass))
                                .font(display(34.0))
                                .color(if alive { color } else { FAINT }),
                        );
                        ui.label(theme::trend(colony.last_change, Some(true), 1));
                        ui.label(RichText::new("/ 100").font(body(12.0)).color(FAINT));
                    });
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 70.0), Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 6),
                    );
                    let values: Vec<f64> = colony
                        .biomass_history
                        .iter()
                        .map(|(_, biomass)| *biomass)
                        .collect();
                    if values.len() >= 2 {
                        sparkline(ui, rect.shrink(6.0), &values, color);
                    } else {
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "再过一年就有菌量曲线",
                            body(12.0),
                            FAINT,
                        );
                    }
                    if let Some(line) = &colony.last_report_zh {
                        ui.label(RichText::new(line).font(body(12.0)).color(DIM));
                    }
                    let fitness = Fitness::of(&colony.spec, &planet);
                    ui.add_space(6.0);
                    theme::section(ui, "眼下的处境");
                    theme::kv(
                        ui,
                        "环境适应度",
                        RichText::new(format!("{:.0}%", fitness.environment() * 100.0))
                            .font(display(14.0))
                            .color(INK),
                    );
                    theme::kv(
                        ui,
                        "代谢活性",
                        RichText::new(format!("{:.0}%", fitness.metabolic() * 100.0))
                            .font(display(14.0))
                            .color(INK),
                    );
                    let queued: Vec<_> = session
                        .campaign
                        .queued_patches()
                        .iter()
                        .filter(|item| item.patch.target_strain_id == colony.spec.id)
                        .collect();
                    if !queued.is_empty() {
                        ui.add_space(6.0);
                        theme::section(ui, "待生效补丁");
                        for item in queued {
                            ui.label(
                                RichText::new(format!(
                                    "「{}」 下一年写入",
                                    item.patch.trait_name_zh
                                ))
                                .color(VIOLET),
                            );
                        }
                    }
                });
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(350.0);
                    theme::section(ui, "性状");
                    strain_stats(ui, &colony.spec, &planet);
                });
            });
            if !colony.patches.is_empty() {
                ui.add_space(6.0);
                theme::section(ui, "已获得的性状补丁");
                for patch in &colony.patches {
                    patch_summary(ui, session, patch);
                    ui.add_space(4.0);
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let over = session.campaign.is_over();
                if alive && !over && tab_button(ui, "基因魔改它", false, VIOLET).clicked() {
                    session.workshop.tab = WorkshopTab::Synthesis;
                    session.workshop.target = Some(SynthesisTarget::Colony(colony.id().to_owned()));
                    session.modal = Modal::Workshop;
                }
                if !over
                    && session.campaign.design(colony.id()).is_some()
                    && tab_button(
                        ui,
                        if alive {
                            "发射增援"
                        } else {
                            "重新投放"
                        },
                        false,
                        NEON,
                    )
                    .clicked()
                {
                    session.launch.design = Some(colony.id().to_owned());
                    session.modal = Modal::Launch;
                }
                if tab_button(ui, "镜头对准", false, CYAN).clicked() {
                    session.camera_request = Some(session.anchor(colony.id()));
                    close = true;
                }
            });
        });
    if close || response.backdrop_response.clicked() {
        session.modal = Modal::None;
    }
    if session.modal != Modal::Colony(id.to_owned()) {
        session.selected_colony = None;
    }
}
