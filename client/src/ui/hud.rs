//! 主界面 HUD：顶部目标进度、左侧星球体征、右侧在轨菌群、底部新闻条与操作，
//! 以及浮在星球上的气泡、火箭过场和通知。

use bevy::prelude::Vec3;
use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Order, Pos2, Rect,
    RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use contracts::{HABITABILITY_WIN_THRESHOLD, PayloadTier, PlanetSnapshot};
use eco_sim::planet::habitability_checklist;
use orchestrator::{PatchSource, Phase};

use super::{Frame, try_advance};
use crate::session::{MarkerKind, Modal, RocketFx, Session, Settings, Tone};
use crate::text;
use crate::theme::{
    self, body, bold, brackets, category_color, display, hud_frame, meter, neon_button, palette::*,
    sparkline, spinner, tab_button, tone_color, trend,
};
use crate::visual::{Layer, PlanetView};

/// 侧栏宽度随窗口变化。
fn column_width(screen: Rect) -> f32 {
    (screen.width() * 0.19).clamp(250.0, 320.0)
}

pub fn draw(frame: &Frame, session: &mut Session, settings: &Settings, view: &mut PlanetView) {
    let screen = frame.ctx.content_rect();
    session.hovered_colony = None;
    overlay(frame, session);
    top_left(frame, session);
    habitability_gauge(frame, session, screen);
    top_right(frame, session, view);
    vitals(frame, session, screen);
    colonies(frame, session, screen);
    bottom_bar(frame, session, screen);
    if settings.hints && session.modal == Modal::None && session.turnover.is_none() {
        advisor(frame, session, screen);
    }
    turnover_banner(frame, session, screen);
    toasts(frame, session, screen);
}

// ───────────────────────── 顶部 ─────────────────────────

fn top_left(frame: &Frame, session: &Session) {
    egui::Area::new(Id::new("hud_top_left"))
        .anchor(Align2::LEFT_TOP, vec2(16.0, 14.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            let inner = hud_frame().show(ui, |ui| {
                ui.set_width(260.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("RUST-1").font(display(24.0)).color(INK));
                    ui.label(RichText::new("锈铁荒漠").font(bold(14.0)).color(RUST));
                });
                let campaign = &session.campaign;
                let settled = campaign.reports().len() as u32;
                let total = campaign.total_turns();
                ui.horizontal(|ui| {
                    let year = if campaign.is_over() {
                        format!("项目结束 · 共 {settled} 年")
                    } else {
                        format!("第 {} 年 / {total}", campaign.turn())
                    };
                    ui.label(RichText::new(year).font(bold(13.0)).color(DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let color = match session.backend {
                            crate::session::Backend::Live => VIOLET,
                            crate::session::Backend::Scripted => CYAN,
                        };
                        theme::chip(ui, session.backend.label(), color).on_hover_text(
                            session
                                .backend_note
                                .clone()
                                .unwrap_or_else(|| match session.backend {
                                    crate::session::Backend::Live => {
                                        "基因工坊与异星演化由真实的 Jev 裁判 + Claude 驱动。"
                                            .to_owned()
                                    }
                                    crate::session::Backend::Scripted => {
                                        "基因工坊与异星演化走内置剧本，不联网。".to_owned()
                                    }
                                }),
                        );
                    });
                });
                // 20 年进度格。
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                let gap = 2.0;
                let cell = (rect.width() - gap * (total as f32 - 1.0)) / total as f32;
                for year in 1..=total {
                    let x = rect.left() + (year - 1) as f32 * (cell + gap);
                    let cell_rect =
                        Rect::from_min_size(pos2(x, rect.top()), vec2(cell, rect.height()));
                    let color = if year <= settled {
                        NEON.gamma_multiply(0.75)
                    } else if year == campaign.turn() && !campaign.is_over() {
                        AMBER
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                    };
                    ui.painter()
                        .rect_filled(cell_rect, CornerRadius::same(1), color);
                }
            });
            brackets(ui, inner.response.rect, NEON.gamma_multiply(0.5));
        });
}

fn habitability_gauge(frame: &Frame, session: &Session, screen: Rect) {
    let width = (screen.width() * 0.34).clamp(360.0, 520.0);
    egui::Area::new(Id::new("hud_habitability"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 14.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            let inner = hud_frame().show(ui, |ui| {
                ui.set_width(width);
                let campaign = &session.campaign;
                let planet = campaign.planet();
                let last_delta = campaign
                    .reports()
                    .last()
                    .map(|report| report.delta.habitability);
                let best = campaign.stats().best_habitability;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("宜居指数").font(bold(14.0)).color(INK));
                    ui.label(
                        RichText::new("HABITABILITY")
                            .font(display(11.0))
                            .color(FAINT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.1}", planet.habitability))
                                .font(display(30.0))
                                .color(habitability_color(planet.habitability)),
                        );
                        if let Some(delta) = last_delta {
                            ui.label(trend(delta, Some(true), 1));
                        }
                    });
                });
                // 进度条 + 胜利线。
                let (rect, response) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(
                    rect,
                    CornerRadius::same(3),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                );
                let frac = (planet.habitability / 100.0).clamp(0.0, 1.0) as f32;
                let fill = Rect::from_min_max(
                    rect.min,
                    pos2(rect.left() + rect.width() * frac, rect.max.y),
                );
                painter.rect_filled(
                    fill,
                    CornerRadius::same(3),
                    habitability_color(planet.habitability).gamma_multiply(0.85),
                );
                // 扫光。
                let sweep = ((frame.now * 0.35).fract() as f32) * fill.width();
                if fill.width() > 8.0 {
                    let x = fill.left() + sweep;
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2((x - 6.0).max(fill.left()), fill.top()),
                            pos2(x.min(fill.right()), fill.bottom()),
                        ),
                        CornerRadius::ZERO,
                        Color32::from_white_alpha(40),
                    );
                }
                let best_x = rect.left() + rect.width() * (best / 100.0).clamp(0.0, 1.0) as f32;
                painter.line_segment(
                    [pos2(best_x, rect.top()), pos2(best_x, rect.bottom())],
                    Stroke::new(1.0, Color32::from_white_alpha(90)),
                );
                let win_x =
                    rect.left() + rect.width() * (HABITABILITY_WIN_THRESHOLD / 100.0) as f32;
                painter.line_segment(
                    [
                        pos2(win_x, rect.top() - 4.0),
                        pos2(win_x, rect.bottom() + 4.0),
                    ],
                    Stroke::new(2.0, AMBER),
                );
                painter.text(
                    pos2(win_x, rect.bottom() + 5.0),
                    Align2::CENTER_TOP,
                    "胜利线 80",
                    body(11.0),
                    AMBER,
                );
                ui.add_space(14.0);
                response.on_hover_ui(|ui| {
                    ui.label(RichText::new("宜居指数 = 五项达标度 × 权重").font(bold(13.0)));
                    for item in habitability_checklist(planet) {
                        ui.label(format!(
                            "{}  {:.1}/{:.0}  （目标 {}）",
                            item.name_zh,
                            item.score(),
                            item.weight,
                            item.target_zh
                        ));
                    }
                    ui.label(RichText::new(format!("历史最高 {best:.1}")).color(DIM));
                });
            });
            brackets(ui, inner.response.rect, NEON.gamma_multiply(0.5));
        });
}

pub fn habitability_color(value: f64) -> Color32 {
    if value >= HABITABILITY_WIN_THRESHOLD {
        NEON
    } else if value >= 40.0 {
        CYAN
    } else if value >= 15.0 {
        AMBER
    } else {
        RUST
    }
}

fn top_right(frame: &Frame, session: &mut Session, view: &mut PlanetView) {
    egui::Area::new(Id::new("hud_top_right"))
        .anchor(Align2::RIGHT_TOP, vec2(-16.0, 14.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    if tab_button(ui, "档案 A", false, CYAN).clicked() {
                        session.modal = Modal::Archive;
                    }
                    if tab_button(ui, "菜单 Esc", false, CYAN).clicked() {
                        session.modal = Modal::Menu;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("图层").font(bold(12.0)).color(DIM));
                    for (index, layer) in Layer::ALL.into_iter().enumerate() {
                        let response = tab_button(ui, layer.label(), view.layer == layer, NEON)
                            .on_hover_text(format!("快捷键 {}", index + 1));
                        if response.clicked() {
                            view.layer = layer;
                        }
                    }
                });
            });
        });
}

// ───────────────────────── 左栏：星球体征 ─────────────────────────

struct Vital {
    name: &'static str,
    unit: &'static str,
    value: f64,
    delta: Option<f64>,
    range: (f64, f64),
    band: Option<(f64, f64)>,
    good_if_up: Option<bool>,
    met: Option<bool>,
    score: Option<(f64, f64)>,
    help: &'static str,
}

fn vitals_of(planet: &PlanetSnapshot, previous: Option<&PlanetSnapshot>) -> Vec<Vital> {
    let checklist = habitability_checklist(planet);
    let delta = |f: fn(&PlanetSnapshot) -> f64| previous.map(|before| f(planet) - f(before));
    let item = |index: usize| {
        (
            checklist[index].met,
            checklist[index].score(),
            checklist[index].weight,
        )
    };
    let (temp_met, temp_score, temp_weight) = item(0);
    let (o2_met, o2_score, o2_weight) = item(1);
    let (toxin_met, toxin_score, toxin_weight) = item(2);
    let (rad_met, rad_score, rad_weight) = item(3);
    let (soil_met, soil_score, soil_weight) = item(4);
    vec![
        Vital {
            name: "温度",
            unit: "°C",
            value: planet.temp_c,
            delta: delta(|p| p.temp_c),
            range: (-80.0, 50.0),
            band: Some((5.0, 30.0)),
            good_if_up: Some(planet.temp_c < 17.5),
            met: Some(temp_met),
            score: Some((temp_score, temp_weight)),
            help: "温室效应主要靠甲烷，其次是二氧化碳；冰盖越大反照率越高、越冷。均温跌到 -60°C 星球冻成冰球。",
        },
        Vital {
            name: "氧气",
            unit: "%",
            value: planet.o2_pct,
            delta: delta(|p| p.o2_pct),
            range: (0.0, 30.0),
            band: Some((16.0, 24.0)),
            good_if_up: Some(planet.o2_pct < 20.0),
            met: Some(o2_met),
            score: Some((o2_score, o2_weight)),
            help: "产氧的菌按菌量释放氧气；氧气会和甲烷反应把它烧掉（大氧化）。氧气越多臭氧越厚、辐射越低；到 28% 光合产氧停止。",
        },
        Vital {
            name: "毒素",
            unit: "",
            value: planet.toxin_idx,
            delta: delta(|p| p.toxin_idx),
            range: (0.0, 100.0),
            band: Some((0.0, 20.0)),
            good_if_up: Some(false),
            met: Some(toxin_met),
            score: Some((toxin_score, toxin_weight)),
            help: "硫氧化细菌、降解真菌按菌量降毒；毒素浓度越低，降得越慢。",
        },
        Vital {
            name: "辐射",
            unit: "",
            value: planet.radiation_idx,
            delta: delta(|p| p.radiation_idx),
            range: (0.0, 100.0),
            band: Some((0.0, 25.0)),
            good_if_up: Some(false),
            met: Some(rad_met),
            score: Some((rad_score, rad_weight)),
            help: "没有臭氧层时地表辐射约 82。氧气每多约 7%，辐射降到一半左右。菌株的抗辐射阈值低于辐射就会受损。",
        },
        Vital {
            name: "土壤",
            unit: "",
            value: planet.soil_fertility,
            delta: delta(|p| p.soil_fertility),
            range: (0.0, 100.0),
            band: Some((40.0, 100.0)),
            good_if_up: Some(true),
            met: Some(soil_met),
            score: Some((soil_score, soil_weight)),
            help: "风化造土的真菌按菌量造土，越接近 100 越慢。",
        },
        Vital {
            name: "甲烷",
            unit: "%",
            value: planet.ch4_pct,
            delta: delta(|p| p.ch4_pct),
            range: (0.0, 40.0),
            band: None,
            good_if_up: None,
            met: None,
            score: None,
            help: "星球的“暖气”：主要的温室气体。产甲烷的菌会补充它，被氧气烧掉后气温会下滑。不计入宜居指数。",
        },
        Vital {
            name: "本土菌",
            unit: "",
            value: planet.native_biomass,
            delta: delta(|p| p.native_biomass),
            range: (0.0, 20.0),
            band: None,
            good_if_up: None,
            met: None,
            score: None,
            help: "厌氧的本土微生物，会和外来细菌、真菌抢地盘（真菌最怕它）。氧气升高会毒死它们；抗生素真菌、裂解病毒能压制它们，病毒也靠它们当宿主。",
        },
    ]
}

fn vitals(frame: &Frame, session: &Session, screen: Rect) {
    let width = column_width(screen);
    let campaign = &session.campaign;
    let planet = campaign.planet();
    let history = campaign.history();
    let previous = history
        .len()
        .checked_sub(2)
        .and_then(|index| history.get(index));
    egui::Area::new(Id::new("hud_vitals"))
        .anchor(Align2::LEFT_TOP, vec2(16.0, 112.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.set_width(width);
                theme::section(ui, "星球体征 · VITALS");
                for vital in vitals_of(planet, previous) {
                    let row = ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let name_color = match vital.met {
                                Some(true) => NEON,
                                Some(false) => INK,
                                None => DIM,
                            };
                            ui.label(RichText::new(vital.name).font(bold(13.5)).color(name_color));
                            if vital.met == Some(true) {
                                ui.label(RichText::new("达标").font(body(11.0)).color(NEON));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.1}{}", vital.value, vital.unit))
                                        .font(display(16.0))
                                        .color(INK),
                                );
                                if let Some(delta) = vital.delta {
                                    ui.label(trend(delta, vital.good_if_up, 1));
                                }
                            });
                        });
                        let (low, high) = vital.range;
                        let norm = |value: f64| ((value - low) / (high - low)) as f32;
                        let color = match vital.met {
                            Some(true) => NEON,
                            Some(false) => AMBER,
                            None => {
                                if vital.name == "甲烷" {
                                    RUST
                                } else {
                                    VIOLET
                                }
                            }
                        };
                        meter(
                            ui,
                            width,
                            norm(vital.value),
                            vital.band.map(|(a, b)| (norm(a), norm(b))),
                            color,
                        );
                        ui.add_space(3.0);
                    });
                    row.response.on_hover_ui(|ui| {
                        ui.set_max_width(300.0);
                        ui.label(RichText::new(vital.name).font(bold(14.0)));
                        if let (Some((low, high)), Some((score, weight))) =
                            (vital.band, vital.score)
                        {
                            ui.label(
                                RichText::new(format!(
                                    "达标区间 {low:.0}~{high:.0}{} · 得分 {score:.1}/{weight:.0}",
                                    vital.unit
                                ))
                                .color(NEON),
                            );
                        }
                        ui.label(vital.help);
                    });
                }
            });
        });
}

// ───────────────────────── 右栏：在轨菌群 ─────────────────────────

fn colonies(frame: &Frame, session: &mut Session, screen: Rect) {
    let width = column_width(screen);
    let max_height = (screen.height() - 112.0 - 110.0).max(200.0);
    let now = frame.now;
    egui::Area::new(Id::new("hud_colonies"))
        .anchor(Align2::RIGHT_TOP, vec2(-16.0, 112.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.set_width(width);
                let alive = session
                    .campaign
                    .colonies()
                    .iter()
                    .filter(|c| c.alive())
                    .count();
                let total = session.campaign.colonies().len();
                ui.horizontal(|ui| {
                    theme::section(ui, &format!("在轨菌群 · {alive}/{total}"));
                });
                // Area 只给内容上一帧的大小：设下限，内容变多时滚动区才长得开（再按内容收缩）。
                ScrollArea::vertical()
                    .max_height(max_height)
                    .min_scrolled_height(max_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        colony_list(ui, session, width);
                        transit_list(ui, session);
                        queued_list(ui, session);
                        jobs_status(ui, session, now);
                    });
            });
        });
}

fn colony_list(ui: &mut Ui, session: &mut Session, width: f32) {
    let mut colonies: Vec<_> = session.campaign.colonies().iter().collect();
    colonies.sort_by(|a, b| {
        b.alive()
            .cmp(&a.alive())
            .then(b.spec.biomass.total_cmp(&a.spec.biomass))
    });
    if colonies.is_empty() {
        ui.label(RichText::new("还没有菌株落地。先在基因工坊设计，再从发射台送上去。").color(DIM));
        return;
    }
    let mut hovered = None;
    let mut clicked = None;
    for colony in colonies {
        let color = if colony.alive() {
            category_color(colony.spec.category)
        } else {
            FAINT
        };
        let card = theme::sub_card(ui, color, |ui| {
            ui.set_width(width - 22.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&colony.spec.name)
                        .font(bold(14.0))
                        .color(if colony.alive() { INK } else { DIM }),
                );
                ui.label(RichText::new(colony.id()).font(display(11.0)).color(FAINT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if colony.alive() {
                        ui.label(
                            RichText::new(format!("{:.1}", colony.spec.biomass))
                                .font(display(16.0))
                                .color(color),
                        );
                        ui.label(trend(colony.last_change, Some(true), 1));
                    } else {
                        ui.label(RichText::new("已灭绝").font(bold(12.0)).color(DANGER));
                    }
                });
            });
            if colony.alive() {
                let history: Vec<f64> = colony
                    .biomass_history
                    .iter()
                    .map(|(_, value)| *value)
                    .collect();
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                if history.len() >= 2 {
                    sparkline(ui, rect, &history, color);
                } else {
                    let frac = (colony.spec.biomass / 100.0).clamp(0.0, 1.0) as f32;
                    let bar = Rect::from_min_size(
                        pos2(rect.left(), rect.center().y - 2.0),
                        vec2(rect.width() * frac, 4.0),
                    );
                    ui.painter()
                        .rect_filled(bar, CornerRadius::same(2), color.gamma_multiply(0.7));
                }
            }
            if let Some(report) = &colony.last_report_zh {
                ui.label(RichText::new(report).font(body(11.5)).color(DIM));
            }
        });
        let response = ui
            .interact(
                card.response.rect,
                ui.id().with(("colony_card", colony.id())),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if response.hovered() {
            hovered = Some(colony.id().to_owned());
        }
        if response.clicked() {
            clicked = Some(colony.id().to_owned());
        }
        ui.add_space(4.0);
    }
    if hovered.is_some() {
        session.hovered_colony = hovered;
    }
    if let Some(id) = clicked {
        session.selected_colony = Some(id.clone());
        session.modal = Modal::Colony(id);
    }
}

fn transit_list(ui: &mut Ui, session: &Session) {
    let campaign = &session.campaign;
    let mut groups: Vec<(String, PayloadTier, u32)> = Vec::new();
    for launch in campaign.in_transit() {
        match groups
            .iter_mut()
            .find(|(id, tier, _)| *id == launch.design_id && *tier == launch.tier)
        {
            Some(group) => group.2 += 1,
            None => groups.push((launch.design_id.clone(), launch.tier, 1)),
        }
    }
    if groups.is_empty() {
        return;
    }
    ui.add_space(6.0);
    theme::section(ui, "在途火箭");
    for (id, tier, count) in groups {
        ui.horizontal(|ui| {
            let color = session
                .strain_category(&id)
                .map(category_color)
                .unwrap_or(CYAN);
            ui.label(RichText::new("▲").color(color));
            ui.label(RichText::new(session.strain_name(&id)).color(INK));
            ui.label(RichText::new(format!("{} ×{count}", text::tier_zh(tier))).color(DIM));
        });
    }
}

fn queued_list(ui: &mut Ui, session: &Session) {
    let queued = session.campaign.queued_patches();
    if queued.is_empty() {
        return;
    }
    ui.add_space(6.0);
    theme::section(ui, "待生效补丁（下一年）");
    for item in queued {
        let (label, color) = match &item.source {
            PatchSource::Mutation { .. } => ("突变", VIOLET),
            PatchSource::RemotePush => ("推送", CYAN),
        };
        ui.horizontal_wrapped(|ui| {
            theme::chip(ui, label, color);
            ui.label(RichText::new(format!("「{}」", item.patch.trait_name_zh)).color(INK));
            ui.label(
                RichText::new(format!(
                    "→ {}",
                    session.strain_name(&item.patch.target_strain_id)
                ))
                .color(DIM),
            );
        });
    }
}

fn jobs_status(ui: &mut Ui, session: &Session, now: f64) {
    if session.evolution.is_some() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            spinner(ui, rect.center(), 6.0, now, VIOLET);
            ui.label(
                RichText::new(format!(
                    "异星演化判定中 {:.0}s",
                    now - session.evolution_started
                ))
                .color(VIOLET),
            );
        });
    }
    if let Some(pending) = &session.synthesis {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            spinner(ui, rect.center(), 6.0, now, CYAN);
            ui.label(
                RichText::new(format!("基因合成中 {:.0}s", now - pending.started)).color(CYAN),
            );
        });
    }
}

// ───────────────────────── 底栏 ─────────────────────────

fn bottom_bar(frame: &Frame, session: &mut Session, screen: Rect) {
    let height = 58.0;
    let now = frame.now;
    egui::Area::new(Id::new("hud_bottom"))
        .fixed_pos(pos2(screen.left() + 16.0, screen.bottom() - height - 14.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            let width = screen.width() - 32.0;
            hud_frame().show(ui, |ui| {
                ui.set_width(width - 24.0);
                ui.set_height(height - 20.0);
                ui.horizontal_centered(|ui| {
                    // 新闻条。
                    let ticker_width = (width * 0.42).max(260.0);
                    news_ticker(ui, session, ticker_width, now);
                    ui.add_space(8.0);
                    let planning = session.campaign.phase() == Phase::Planning;
                    let over = session.campaign.is_over();
                    if neon_button(ui, "基因工坊  G", NEON, !over, vec2(132.0, 36.0)).clicked()
                    {
                        session.modal = Modal::Workshop;
                    }
                    let can_launch = planning && !session.campaign.designs().is_empty();
                    let launch = neon_button(ui, "发射台  L", CYAN, can_launch, vec2(118.0, 36.0));
                    if launch.clicked() {
                        session.modal = Modal::Launch;
                    }
                    if !can_launch {
                        // 结局先说：那时没有判定要等，基因工坊也关门了，后两句都不成立。
                        launch.on_hover_text(if over {
                            "本局已经结束，不能再发射。"
                        } else if session.campaign.designs().is_empty() {
                            "设计库是空的：先去基因工坊登记一份设计。"
                        } else {
                            "演化判定回来之前不能发射。"
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        end_turn(ui, session, now);
                    });
                });
            });
        });
}

fn news_ticker(ui: &mut Ui, session: &mut Session, width: f32, now: f64) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(255, 255, 255, 8),
    );
    let label_rect = Rect::from_min_size(rect.min, vec2(58.0, rect.height()));
    painter.rect_filled(label_rect, CornerRadius::same(4), RUST.gamma_multiply(0.85));
    painter.text(
        label_rect.center(),
        Align2::CENTER_CENTER,
        "快讯",
        bold(13.0),
        Color32::BLACK,
    );

    let ledger = session.campaign.ledger();
    let mut items: Vec<String> = ledger
        .iter()
        .rev()
        .take(10)
        .map(|event| format!("第 {} 年 · {}", event.turn, event.display_zh))
        .collect();
    if items.is_empty() {
        items.push("RUST-1 轨道指挥中心上线".to_owned());
        items.push("地表均温 -45°C，大气以甲烷为主，辐射强烈".to_owned());
        items.push("二十年内把宜居指数推到 80，人类就能移民".to_owned());
    }
    let line = items.join("     ◆     ");
    let galley = painter.layout_no_wrap(line, body(13.0), INK);
    let span = galley.size().x + 80.0;
    let speed = 55.0;
    let offset = ((now * speed) % span as f64) as f32;
    let clip = Rect::from_min_max(pos2(label_rect.right() + 8.0, rect.top()), rect.max);
    let text_painter = painter.with_clip_rect(clip);
    let y = rect.center().y - galley.size().y / 2.0;
    let x0 = clip.left() + clip.width() * 0.0 - offset + 20.0;
    text_painter.galley(pos2(x0, y), galley.clone(), INK);
    text_painter.galley(pos2(x0 + span, y), galley, INK);
    if response.clicked() {
        session.modal = Modal::Archive;
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("点开星球档案，查看完整事件日志");
}

fn end_turn(ui: &mut Ui, session: &mut Session, now: f64) {
    if session.campaign.is_over() {
        if neon_button(ui, "查看结局", VIOLET, true, vec2(158.0, 38.0)).clicked() {
            session.modal = Modal::Ending;
        }
        return;
    }
    let (label, enabled, reason) = match session.can_advance() {
        Ok(()) => ("推进一年  ▶", true, None),
        Err(reason) => (
            if session.campaign.is_over() {
                "项目结束"
            } else {
                "推演中…"
            },
            false,
            Some(reason),
        ),
    };
    let response = neon_button(ui, label, AMBER, enabled, vec2(158.0, 38.0));
    if response.clicked() {
        try_advance(session, now);
    }
    response.on_hover_text(reason.unwrap_or("结算这一年（空格）"));
    ui.add_space(6.0);
    let auto_label = if session.auto_advance {
        "自动 ■"
    } else {
        "自动 ▶▶"
    };
    if tab_button(ui, auto_label, session.auto_advance, AMBER)
        .on_hover_text("连续推进，直到出现突变、灭绝或结局才停下")
        .clicked()
    {
        session.auto_advance = !session.auto_advance;
    }
}

// ───────────────────────── 参谋提示 ─────────────────────────

fn advisor(frame: &Frame, session: &Session, screen: Rect) {
    let Some(advice) = session.advice().into_iter().next() else {
        return;
    };
    let width = (screen.width() * 0.3).clamp(300.0, 440.0);
    egui::Area::new(Id::new("hud_advisor"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -88.0))
        .order(Order::Middle)
        .movable(false)
        .interactable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.set_max_width(width);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("参谋")
                            .font(bold(12.5))
                            .color(tone_color(advice.tone)),
                    );
                    ui.label(RichText::new("ADVISOR").font(display(10.5)).color(FAINT));
                });
                ui.label(RichText::new(advice.text).font(body(13.0)).color(INK));
            });
        });
}

// ───────────────────────── 通知 ─────────────────────────

fn toasts(frame: &Frame, session: &Session, screen: Rect) {
    if session.toasts.is_empty() {
        return;
    }
    let width = (screen.width() * 0.26).clamp(300.0, 400.0);
    egui::Area::new(Id::new("hud_toasts"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 112.0))
        .order(Order::Foreground)
        .movable(false)
        .interactable(false)
        .show(frame.ctx, |ui| {
            ui.set_width(width);
            for toast in session.toasts.iter().rev() {
                let age = frame.now - toast.born;
                let fade_in = (age / 0.25).clamp(0.0, 1.0) as f32;
                let fade_out = ((toast.ttl - age) / 0.6).clamp(0.0, 1.0) as f32;
                let alpha = fade_in.min(fade_out);
                let color = tone_color(toast.tone);
                ui.scope(|ui| {
                    ui.set_opacity(alpha);
                    let inner = egui::Frame::new()
                        .fill(PANEL_SOLID)
                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(14, 9))
                        .show(ui, |ui| {
                            ui.set_width(width - 28.0);
                            ui.label(RichText::new(&toast.title).font(bold(14.0)).color(color));
                            if !toast.body.is_empty() {
                                ui.label(RichText::new(&toast.body).font(body(12.5)).color(INK));
                            }
                        });
                    let rect = inner.response.rect;
                    ui.painter().rect_filled(
                        Rect::from_min_max(rect.min, pos2(rect.min.x + 3.0, rect.max.y)),
                        CornerRadius::same(2),
                        color,
                    );
                });
                ui.add_space(6.0);
            }
            frame.ctx.request_repaint();
        });
}

// ───────────────────────── 年度过场横幅 ─────────────────────────

fn turnover_banner(frame: &Frame, session: &Session, screen: Rect) {
    let Some(turnover) = &session.turnover else {
        return;
    };
    let progress = turnover.progress(frame.now);
    let painter = frame.ctx.layer_painter(egui::LayerId::new(
        Order::Middle,
        Id::new("turnover_banner"),
    ));
    // 扫描线。
    let y = screen.top() + screen.height() * progress;
    painter.line_segment(
        [pos2(screen.left(), y), pos2(screen.right(), y)],
        Stroke::new(1.5, NEON.gamma_multiply(0.25)),
    );
    let center = pos2(screen.center().x, screen.top() + 150.0);
    let rect = Rect::from_center_size(center, vec2(360.0, 64.0));
    painter.rect(
        rect,
        CornerRadius::same(6),
        PANEL_SOLID,
        Stroke::new(1.0, AMBER.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.center().x, rect.top() + 20.0),
        Align2::CENTER_CENTER,
        format!("第 {} 年 · 推演中", turnover.year),
        bold(18.0),
        INK,
    );
    let bar = Rect::from_min_size(
        pos2(rect.left() + 20.0, rect.bottom() - 18.0),
        vec2(rect.width() - 40.0, 5.0),
    );
    painter.rect_filled(bar, CornerRadius::same(2), Color32::from_white_alpha(20));
    painter.rect_filled(
        Rect::from_min_size(bar.min, vec2(bar.width() * progress, bar.height())),
        CornerRadius::same(2),
        AMBER,
    );
    frame.ctx.request_repaint();
}

// ───────────────────────── 星球上的叠加层 ─────────────────────────

fn marker_style(kind: MarkerKind) -> (Color32, &'static str) {
    match kind {
        MarkerKind::Landing => (NEON, "▼"),
        MarkerKind::Crash => (DANGER, "×"),
        MarkerKind::Extinction => (DIM, "†"),
        MarkerKind::Patch => (CYAN, "◆"),
        MarkerKind::Mutation => (VIOLET, "※"),
    }
}

fn marker_tone(kind: MarkerKind) -> Tone {
    match kind {
        MarkerKind::Landing => Tone::Good,
        MarkerKind::Crash => Tone::Bad,
        MarkerKind::Extinction => Tone::Warn,
        MarkerKind::Patch => Tone::Info,
        MarkerKind::Mutation => Tone::Mutation,
    }
}

fn overlay(frame: &Frame, session: &mut Session) {
    let Some(projector) = &frame.projector else {
        return;
    };
    let painter = frame.ctx.layer_painter(egui::LayerId::new(
        Order::Background,
        Id::new("planet_overlay"),
    ));
    let now = frame.now;
    let pointer = frame.ctx.pointer_hover_pos();
    let over_ui = frame.ctx.is_pointer_over_egui();
    let clicked = frame.ctx.input(|input| input.pointer.primary_clicked());
    let modal_open = session.modal != Modal::None;

    // 菌落名牌。
    let mut hovered_colony: Option<String> = None;
    let mut clicked_colony: Option<String> = None;
    let colonies: Vec<_> = session
        .campaign
        .colonies()
        .iter()
        .filter(|colony| colony.alive())
        .map(|colony| {
            (
                colony.id().to_owned(),
                colony.spec.name.clone(),
                colony.spec.category,
                colony.spec.biomass,
            )
        })
        .collect();
    for (id, name, category, biomass) in &colonies {
        if session
            .turnover
            .as_ref()
            .is_some_and(|turnover| turnover.hides_colony(id, now))
        {
            continue;
        }
        let Some((pos, facing)) = projector.project(session.anchor(id), 0.02) else {
            continue;
        };
        if !facing {
            continue;
        }
        let color = category_color(*category);
        let hot = pointer.is_some_and(|p| p.distance(pos) < 26.0) && !over_ui && !modal_open;
        let highlight = hot || session.selected_colony.as_deref() == Some(id.as_str());
        painter.circle_filled(pos, 3.0, color);
        let label_pos = pos + vec2(10.0, -16.0);
        painter.line_segment(
            [pos, label_pos + vec2(-2.0, 8.0)],
            Stroke::new(1.0, color.gamma_multiply(0.6)),
        );
        let text = format!("{name}  {biomass:.0}");
        let galley = painter.layout_no_wrap(
            text,
            bold(if highlight { 13.0 } else { 11.5 }),
            if highlight {
                Color32::WHITE
            } else {
                INK.gamma_multiply(0.85)
            },
        );
        let bg = Rect::from_min_size(label_pos, galley.size()).expand2(vec2(5.0, 2.0));
        painter.rect_filled(
            bg,
            CornerRadius::same(3),
            Color32::from_black_alpha(if highlight { 200 } else { 130 }),
        );
        painter.rect_stroke(
            bg,
            CornerRadius::same(3),
            Stroke::new(
                1.0,
                color.gamma_multiply(if highlight { 0.9 } else { 0.35 }),
            ),
            StrokeKind::Inside,
        );
        painter.galley(label_pos, galley, INK);
        if hot {
            hovered_colony = Some(id.clone());
            if clicked {
                clicked_colony = Some(id.clone());
            }
        }
    }

    // 信号气泡。
    let mut popped: Option<usize> = None;
    for (index, marker) in session.markers.iter().enumerate() {
        let Some((base, facing)) = projector.project(marker.local, 0.03) else {
            continue;
        };
        if !facing {
            continue;
        }
        let (color, glyph) = marker_style(marker.kind);
        let age = (now - marker.born) as f32;
        if let Some(when) = marker.popped {
            // 点破的爆开动画。
            let t = ((now - when) / 0.6) as f32;
            let radius = 14.0 + 30.0 * t;
            painter.circle_stroke(
                base + vec2(0.0, -26.0),
                radius,
                Stroke::new(2.0 * (1.0 - t), color.gamma_multiply(1.0 - t)),
            );
            continue;
        }
        let appear = (age / 0.35).clamp(0.0, 1.0);
        let bob = (now as f32 * 2.2 + marker.id as f32).sin() * 3.0;
        let pos = base + vec2(0.0, -26.0 + bob);
        let radius = 13.0 * appear;
        let hot =
            pointer.is_some_and(|p| p.distance(pos) < radius + 4.0) && !over_ui && !modal_open;
        painter.line_segment(
            [base, pos + vec2(0.0, radius)],
            Stroke::new(1.0, color.gamma_multiply(0.5)),
        );
        let pulse = ((now as f32 * 1.6 + marker.id as f32 * 0.7).fract()) * 1.0;
        painter.circle_stroke(
            pos,
            radius + 4.0 + 10.0 * pulse,
            Stroke::new(1.5, color.gamma_multiply(0.5 * (1.0 - pulse))),
        );
        painter.circle_filled(pos, radius, Color32::from_black_alpha(210));
        painter.circle_stroke(pos, radius, Stroke::new(if hot { 2.5 } else { 1.8 }, color));
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            glyph,
            bold(13.0 * appear.max(0.1)),
            color,
        );
        if hot {
            painter.text(
                pos + vec2(radius + 8.0, 0.0),
                Align2::LEFT_CENTER,
                &marker.title,
                bold(12.5),
                Color32::WHITE,
            );
            frame.ctx.set_cursor_icon(CursorIcon::PointingHand);
            if clicked {
                popped = Some(index);
            }
        }
    }
    if let Some(index) = popped {
        let marker = &mut session.markers[index];
        marker.popped = Some(now);
        let (tone, title, body) = (
            marker_tone(marker.kind),
            marker.title.clone(),
            marker.body.clone(),
        );
        session.toast(tone, title, body, now);
    } else if let Some(id) = clicked_colony {
        session.selected_colony = Some(id.clone());
        session.modal = Modal::Colony(id);
    }
    if hovered_colony.is_some() {
        frame.ctx.set_cursor_icon(CursorIcon::PointingHand);
        session.hovered_colony = hovered_colony;
    }

    // 年度过场里的火箭。
    if let Some(turnover) = &session.turnover {
        let elapsed = turnover.elapsed(now);
        for rocket in &turnover.rockets {
            draw_rocket(&painter, projector, rocket, elapsed);
        }
        landing_captions(&painter, projector, session, &turnover.rockets, elapsed);
    }
    frame.ctx.request_repaint();
}

/// 火箭俯冲的起始高度（星球半径的倍数）。
const ROCKET_ALTITUDE: f32 = 1.1;

fn draw_rocket(
    painter: &egui::Painter,
    projector: &super::Projector,
    rocket: &RocketFx,
    elapsed: f64,
) {
    let t = (elapsed - rocket.delay) / RocketFx::FLIGHT;
    let color = category_color(rocket.category);
    if t < 0.0 {
        return;
    }
    if t <= 1.0 {
        // 从高轨俯冲到着陆点：高度按 (1-t)^1.6 下降，同时绕着陆点略微偏转。
        let t = t as f32;
        let height = ROCKET_ALTITUDE * (1.0 - t).powf(1.6);
        let samples: Vec<Pos2> = (0..=12)
            .filter_map(|step| {
                let s = (t - step as f32 * 0.035).max(0.0);
                let h = ROCKET_ALTITUDE * (1.0 - s).powf(1.6);
                projector
                    .project(swirl(rocket.site, s), h)
                    .map(|(pos, _)| pos)
            })
            .collect();
        if samples.len() >= 2 {
            painter.add(Shape::line(
                samples.clone(),
                Stroke::new(2.0, color.gamma_multiply(0.6)),
            ));
        }
        if let Some((head, _)) = projector.project(swirl(rocket.site, t), height) {
            painter.circle_filled(head, 4.0, Color32::WHITE);
            painter.circle_stroke(head, 7.0, Stroke::new(1.5, color));
            if rocket.tier == PayloadTier::Ark {
                painter.circle_stroke(head, 10.0, Stroke::new(1.0, color.gamma_multiply(0.5)));
            }
        }
        return;
    }
    let after = (t - 1.0) * RocketFx::FLIGHT;
    if after > RocketFx::FLASH {
        return;
    }
    let Some((site, facing)) = projector.project(rocket.site, 0.0) else {
        return;
    };
    if !facing {
        return;
    }
    let k = (after / RocketFx::FLASH) as f32;
    if rocket.crashed {
        painter.circle_filled(
            site,
            18.0 * (1.0 - k) + 2.0,
            DANGER.gamma_multiply(0.7 * (1.0 - k)),
        );
        for spoke in 0..8 {
            let angle = spoke as f32 * 0.785 + 0.3;
            let dir = vec2(angle.cos(), angle.sin());
            painter.line_segment(
                [
                    site + dir * (6.0 + 20.0 * k),
                    site + dir * (12.0 + 34.0 * k),
                ],
                Stroke::new(2.0, AMBER.gamma_multiply(1.0 - k)),
            );
        }
        painter.text(
            site + vec2(0.0, -30.0),
            Align2::CENTER_CENTER,
            "坠毁",
            bold(14.0),
            DANGER.gamma_multiply(1.0 - k),
        );
    } else {
        painter.circle_stroke(
            site,
            6.0 + 40.0 * k,
            Stroke::new(2.5 * (1.0 - k) + 0.5, color.gamma_multiply(1.0 - k)),
        );
        painter.circle_filled(
            site,
            5.0 * (1.0 - k) + 2.0,
            Color32::WHITE.gamma_multiply(1.0 - k),
        );
    }
}

/// 着陆字样：每份设计只写一行（“方舟着陆 ×4”），写在菌落图钉左侧：
/// 右边是菌落标签、正上方是去年的信号气泡，都不会叠在一起；多枚火箭也不会叠出一串字。
fn landing_captions(
    painter: &egui::Painter,
    projector: &super::Projector,
    session: &Session,
    rockets: &[RocketFx],
    elapsed: f64,
) {
    let mut done: Vec<&str> = Vec::new();
    for rocket in rockets.iter().filter(|rocket| !rocket.crashed) {
        let id = rocket.design_id.as_str();
        if done.contains(&id) {
            continue;
        }
        done.push(id);
        let landed: Vec<&RocketFx> = rockets
            .iter()
            .filter(|other| other.design_id == id && !other.crashed)
            .collect();
        let first = landed
            .iter()
            .map(|other| other.impact())
            .fold(f64::INFINITY, f64::min);
        let after = elapsed - first;
        if !(0.0..=RocketFx::FLASH).contains(&after) {
            continue;
        }
        let Some((pos, facing)) = projector.project(session.anchor(id), 0.02) else {
            continue;
        };
        if !facing {
            continue;
        }
        let arks = landed
            .iter()
            .filter(|other| other.tier == PayloadTier::Ark)
            .count();
        let what = if arks == landed.len() {
            "方舟着陆"
        } else if arks == 0 {
            "探针着陆"
        } else {
            "着陆"
        };
        let caption = if landed.len() > 1 {
            format!("{what} ×{}", landed.len())
        } else {
            what.to_owned()
        };
        let k = (after / RocketFx::FLASH) as f32;
        painter.text(
            pos + vec2(-16.0, -6.0 - 10.0 * k),
            Align2::RIGHT_CENTER,
            caption,
            bold(13.0),
            category_color(rocket.category).gamma_multiply(1.0 - k * 0.7),
        );
    }
}

/// 下降轨迹：高处时从着陆点的一侧切入。
fn swirl(site: Vec3, t: f32) -> Vec3 {
    let k = (1.0 - t).powf(1.3) * 0.6;
    crate::visual::offset_direction(site, k, 1.2)
}
