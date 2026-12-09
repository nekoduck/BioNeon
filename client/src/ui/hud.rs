//! 主界面 HUD：顶部目标进度、左侧星球体征、右侧在轨菌群、底部新闻条与操作，
//! 以及浮在星球上的气泡、火箭过场和通知。

use std::sync::Arc;

use bevy::prelude::Vec3;
use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Order, Pos2, Rect,
    Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetText, pos2,
    vec2,
};
use contracts::{HABITABILITY_WIN_THRESHOLD, PayloadTier, PlanetSnapshot};
use eco_sim::atmosphere::{
    ICEBALL_TEMP_C, O2_PRODUCTION_CEILING, OZONE_K_O2, RADIATION_UNSHIELDED,
};
use eco_sim::ecology::BIOMASS_CAP;
use eco_sim::engine::SOIL_MAX;
use eco_sim::planet::{
    O2_BAND_PCT, RADIATION_MAX, SOIL_MIN, TEMP_BAND_C, TOXIN_MAX, habitability_checklist,
};
use orchestrator::{Colony, PatchSource, YearReport, shown_habitability};

use super::{Frame, try_advance};
use crate::session::{Marker, MarkerKind, Modal, RocketFx, Session, Settings, Tone, Turnover};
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

/// HUD 这一帧挂不挂悬停说明。有窗口开着（弹窗或设置）时一条也不挂：egui 让已经弹出的说明
/// 在指针还落在部件上时一直留着，不管部件是不是被窗口盖住了；用快捷键开窗口时指针没动，
/// 那条说明就一直浮在窗口上面。HUD 的悬停说明都经过这里，不在各处另加判断。
#[derive(Clone, Copy)]
struct Tips(bool);

impl Tips {
    fn text(self, response: Response, text: impl Into<WidgetText>) -> Response {
        if self.0 {
            response.on_hover_text(text)
        } else {
            response
        }
    }

    fn ui(self, response: Response, add_contents: impl FnOnce(&mut Ui)) -> Response {
        if self.0 {
            response.on_hover_ui(add_contents)
        } else {
            response
        }
    }
}

/// 年度过场里 HUD 停在哪一刻。内核在过场开始时就把这一年结算完了，星球画面（visual.rs）再按
/// [`Turnover::climate_progress`] 从结算前过渡到结算后。HUD 跟着同一条时间轴：年份停在正在推演的这一年，
/// 宜居指数、体征和菌量从结算前滚到结算后，新菌落等自己的火箭落地才进列表，快讯不提前播这一年的事件。
/// 过场播完、年报弹出时，HUD 正好停在这一年最终的样子。不在过场里时没有 `Roll`，一律照当前状态画。
#[derive(Clone, Copy)]
struct Roll<'a> {
    turnover: &'a Turnover,
    report: &'a YearReport,
    /// 从结算前到结算后的进度（0~1）。
    t: f64,
    now: f64,
}

impl<'a> Roll<'a> {
    fn of(session: &'a Session, now: f64) -> Option<Self> {
        let turnover = session.turnover.as_ref()?;
        let report = session
            .campaign
            .reports()
            .last()
            .filter(|report| report.turn == turnover.year)?;
        Some(Self {
            turnover,
            report,
            t: f64::from(turnover.climate_progress(now)),
            now,
        })
    }

    fn year(&self) -> u32 {
        self.report.turn
    }

    /// 这一刻的星球数值。
    fn planet(&self) -> PlanetSnapshot {
        let (before, after) = (&self.report.before, &self.report.after);
        let mix = |from: f64, to: f64| from + (to - from) * self.t;
        PlanetSnapshot {
            turn: before.turn,
            temp_c: mix(before.temp_c, after.temp_c),
            o2_pct: mix(before.o2_pct, after.o2_pct),
            ch4_pct: mix(before.ch4_pct, after.ch4_pct),
            toxin_idx: mix(before.toxin_idx, after.toxin_idx),
            radiation_idx: mix(before.radiation_idx, after.radiation_idx),
            soil_fertility: mix(before.soil_fertility, after.soil_fertility),
            native_biomass: mix(before.native_biomass, after.native_biomass),
            habitability: mix(before.habitability, after.habitability),
        }
    }

    /// 第一次落地的菌落等自己的火箭落地才进列表，和星球上的光斑一起出现。
    /// 灭绝后重新投放的本来就在列表里（写着“已灭绝”），不藏，菌量等火箭落地才从 0 涨起来。
    fn hides(&self, colony: &Colony) -> bool {
        colony.landed_turn == self.year() && self.turnover.hides_colony(colony.id(), self.now)
    }

    /// 这一年有没有它的结算记录：灭绝着、也没有补给的菌落没有。
    fn settled(&self, colony: &Colony) -> bool {
        colony
            .biomass_history
            .last()
            .is_some_and(|&(year, _)| year == self.year())
    }

    /// 菌落这一刻的菌量：从去年年末滚到今年年末。这一年才落地或复活的从 0 起，火箭落地前按 0 算。
    fn biomass(&self, colony: &Colony) -> f64 {
        if !self.settled(colony) {
            return colony.spec.biomass;
        }
        if self.turnover.hides_colony(colony.id(), self.now) {
            return 0.0;
        }
        let history = &colony.biomass_history;
        let before = history
            .len()
            .checked_sub(2)
            .and_then(|index| history.get(index))
            .filter(|&&(year, _)| year + 1 == self.year())
            .map_or(0.0, |&(_, value)| value);
        before + (colony.spec.biomass - before) * self.t
    }

    /// 这一年的净增殖跟着滚：过场开始时是 0，播完时就是年报里的数。
    fn last_change(&self, colony: &Colony) -> f64 {
        if self.settled(colony) {
            colony.last_change * self.t
        } else {
            colony.last_change
        }
    }
}

/// 菌落这一帧显示的菌量；不在过场里就是当前菌量。
fn shown_biomass(roll: Option<Roll>, colony: &Colony) -> f64 {
    roll.map_or(colony.spec.biomass, |roll| roll.biomass(colony))
}

/// `settings_open`：设置窗口开着（它不算 `session.modal`）。
pub fn draw(
    frame: &Frame,
    session: &mut Session,
    settings: &Settings,
    settings_open: bool,
    view: &mut PlanetView,
) {
    let screen = frame.ctx.content_rect();
    let tips = Tips(session.modal == Modal::None && !settings_open);
    session.hovered_colony = None;
    overlay(frame, session);
    top_left(frame, session, tips);
    habitability_gauge(frame, session, screen, tips);
    top_right(frame, session, view, tips);
    vitals(frame, session, screen, tips);
    // 参谋提示先画，量出它的顶边：它在右下角、比右栏还宽，右栏的菌群列表要停在它上面。
    let advisor_top = if settings.hints {
        let visible = session.modal == Modal::None && session.turnover.is_none();
        advisor(frame, session, screen, visible)
    } else {
        None
    };
    colonies(frame, session, screen, advisor_top);
    bottom_bar(frame, session, screen, tips);
    turnover_banner(frame, session, screen);
    toasts(frame, session, screen);
}

// ───────────────────────── 顶部 ─────────────────────────

fn top_left(frame: &Frame, session: &Session, tips: Tips) {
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
                let roll = Roll::of(session, frame.now);
                // 过场里还停在正在推演的这一年：它不算结算完，最后一年的过场里本局也还没结束。
                let settled = campaign.reports().len() as u32 - u32::from(roll.is_some());
                let current = match roll {
                    Some(roll) => Some(roll.year()),
                    None => (!campaign.is_over()).then(|| campaign.turn()),
                };
                let total = campaign.total_turns();
                ui.horizontal(|ui| {
                    let year = match current {
                        Some(turn) => format!("第 {turn} 年 / {total}"),
                        None => format!("项目结束 · 共 {settled} 年"),
                    };
                    ui.label(RichText::new(year).font(bold(13.0)).color(DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let color = match session.backend {
                            crate::session::Backend::Live => VIOLET,
                            crate::session::Backend::Scripted => CYAN,
                        };
                        tips.text(
                            theme::chip(ui, session.backend.label(), color),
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
                    } else if current == Some(year) {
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

fn habitability_gauge(frame: &Frame, session: &Session, screen: Rect, tips: Tips) {
    let width = (screen.width() * 0.34).clamp(360.0, 520.0);
    egui::Area::new(Id::new("hud_habitability"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 14.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            let inner = hud_frame().show(ui, |ui| {
                ui.set_width(width);
                let campaign = &session.campaign;
                let (planet, last_delta, best) = match Roll::of(session, frame.now) {
                    // 过场里：指数和它的变化一起从结算前滚起，历史最高的刻度等指数越过它才挪。
                    Some(roll) => {
                        let planet = roll.planet();
                        let delta = planet.habitability - roll.report.before.habitability;
                        let history = campaign.history();
                        let best = history[..history.len().saturating_sub(1)]
                            .iter()
                            .map(|before| before.habitability)
                            .fold(planet.habitability, f64::max);
                        (planet, Some(delta), best)
                    }
                    None => (
                        campaign.planet().clone(),
                        campaign
                            .reports()
                            .last()
                            .map(|report| report.delta.habitability),
                        campaign.stats().best_habitability,
                    ),
                };
                let planet = &planet;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("宜居指数").font(bold(14.0)).color(INK));
                    ui.label(
                        RichText::new("HABITABILITY")
                            .font(display(11.0))
                            .color(FAINT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{:.1}",
                                shown_habitability(planet.habitability)
                            ))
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
                    format!("胜利线 {HABITABILITY_WIN_THRESHOLD:.0}"),
                    body(11.0),
                    AMBER,
                );
                ui.add_space(14.0);
                tips.ui(response, |ui| {
                    let checklist = habitability_checklist(planet);
                    ui.label(
                        RichText::new(format!("宜居指数 = {} 项达标度 × 权重", checklist.len()))
                            .font(bold(13.0)),
                    );
                    for item in checklist {
                        ui.label(format!(
                            "{}  {:.1}/{:.0}  （目标 {}）",
                            item.name_zh,
                            item.score(),
                            item.weight,
                            item.target_zh
                        ));
                    }
                    ui.label(
                        RichText::new(format!("历史最高 {:.1}", shown_habitability(best)))
                            .color(DIM),
                    );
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

fn top_right(frame: &Frame, session: &mut Session, view: &mut PlanetView, tips: Tips) {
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
                        let response = tips.text(
                            tab_button(ui, layer.label(), view.layer == layer, NEON),
                            format!("快捷键 {}", index + 1),
                        );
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
    help: String,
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
    // 臭氧屏蔽是双曲线，不是“每多一截氧气减半”：把 eco_sim 的屏蔽公式倒过来，算辐射压到达标线要多少氧气。
    let o2_for_radiation = OZONE_K_O2 * (RADIATION_UNSHIELDED / RADIATION_MAX - 1.0);
    vec![
        Vital {
            name: "温度",
            unit: "°C",
            value: planet.temp_c,
            delta: delta(|p| p.temp_c),
            range: (-80.0, 50.0),
            band: Some(TEMP_BAND_C),
            good_if_up: Some(planet.temp_c < (TEMP_BAND_C.0 + TEMP_BAND_C.1) / 2.0),
            met: Some(temp_met),
            score: Some((temp_score, temp_weight)),
            help: format!(
                "温室效应主要靠甲烷，其次是二氧化碳；冰盖越大反照率越高、越冷。\
                 均温跌到 {ICEBALL_TEMP_C:.0}°C 星球冻成冰球。"
            ),
        },
        Vital {
            name: "氧气",
            unit: "%",
            value: planet.o2_pct,
            delta: delta(|p| p.o2_pct),
            range: (0.0, 30.0),
            band: Some(O2_BAND_PCT),
            good_if_up: Some(planet.o2_pct < (O2_BAND_PCT.0 + O2_BAND_PCT.1) / 2.0),
            met: Some(o2_met),
            score: Some((o2_score, o2_weight)),
            help: format!(
                "产氧的菌按菌量释放氧气；氧气会和甲烷反应把它烧掉（大氧化）。\
                 氧气越多臭氧越厚、辐射越低；到 {O2_PRODUCTION_CEILING:.0}% 光合产氧停止。"
            ),
        },
        Vital {
            name: "毒素",
            unit: "",
            value: planet.toxin_idx,
            delta: delta(|p| p.toxin_idx),
            range: (0.0, 100.0),
            band: Some((0.0, TOXIN_MAX)),
            good_if_up: Some(false),
            met: Some(toxin_met),
            score: Some((toxin_score, toxin_weight)),
            help: "硫氧化细菌、降解真菌按菌量降毒；毒素浓度越低，降得越慢。".into(),
        },
        Vital {
            name: "辐射",
            unit: "",
            value: planet.radiation_idx,
            delta: delta(|p| p.radiation_idx),
            range: (0.0, 100.0),
            band: Some((0.0, RADIATION_MAX)),
            good_if_up: Some(false),
            met: Some(rad_met),
            score: Some((rad_score, rad_weight)),
            help: format!(
                "氧气形成臭氧层、挡住辐射：地表辐射 = {RADIATION_UNSHIELDED:.1} ÷ (1 + 氧气% ÷ {OZONE_K_O2:.1})。\
                 氧气 {OZONE_K_O2:.1}% 时辐射降到一半，再往上降得越来越慢，\
                 要到约 {o2_for_radiation:.1}% 才降到达标线 {RADIATION_MAX:.0}。菌株的抗辐射阈值低于辐射就会受损。"
            ),
        },
        Vital {
            name: "土壤",
            unit: "",
            value: planet.soil_fertility,
            delta: delta(|p| p.soil_fertility),
            range: (0.0, 100.0),
            band: Some((SOIL_MIN, SOIL_MAX)),
            good_if_up: Some(true),
            met: Some(soil_met),
            score: Some((soil_score, soil_weight)),
            help: format!("风化造土的真菌按菌量造土，越接近 {SOIL_MAX:.0} 越慢。"),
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
            help: "星球的“暖气”：主要的温室气体。产甲烷的菌会补充它，被氧气烧掉后气温会下滑。不计入宜居指数。".into(),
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
            help: "厌氧的本土微生物，会和外来细菌、真菌抢地盘（真菌最怕它）。氧气升高会毒死它们；抗生素真菌、裂解病毒能压制它们，病毒也靠它们当宿主。".into(),
        },
    ]
}

/// 体征行放不下时收紧到的部件间距（主题里是 6）。行内、行间的空一起缩小，名字和自己的仪表条
/// 仍比和下一行挨得近。收紧后七行在界面最矮时（ui::MIN_SCREEN）正好不用滚动。
const VITALS_TIGHT_SPACING: f32 = 3.0;

fn vitals(frame: &Frame, session: &Session, screen: Rect, tips: Tips) {
    let width = column_width(screen);
    let campaign = &session.campaign;
    // 变化量都从上一年年末算起：过场里就是结算前，数值和变化一起从那里滚起。
    let (planet, previous) = match Roll::of(session, frame.now) {
        Some(roll) => (roll.planet(), Some(&roll.report.before)),
        None => {
            let history = campaign.history();
            let previous = history
                .len()
                .checked_sub(2)
                .and_then(|index| history.get(index));
            (campaign.planet().clone(), previous)
        }
    };
    let planet = &planet;
    let id = Id::new("hud_vitals");
    // 照常排时各行有多高。只在照常排的那些帧量、记下来：收紧后量出来的高度不拿来比，
    // 不然一收紧就显得放得下，下一帧又放开，两种排法一帧一换。
    let natural_id = id.with("natural_height");
    let natural = frame.ctx.data(|data| data.get_temp::<f32>(natural_id));
    egui::Area::new(id)
        .anchor(Align2::LEFT_TOP, vec2(16.0, 112.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.set_width(width);
                theme::section(ui, "星球体征 · VITALS");
                // 这一栏停在底栏上面，不压到它下面去。界面最矮时（ui::MIN_SCREEN）照常排放不下七行，
                // 先收紧行距；再矮、或者以后行多了，就像右栏一样滚动。
                let room = (bottom_bar_top(screen)
                    - BOTTOM_BAR_GAP
                    - ui.cursor().top()
                    - hud_frame().total_margin().bottom)
                    .max(0.0);
                let tight = natural.is_some_and(|height| height > room);
                // Area 只给内容上一帧的大小：设下限，滚动区才长得开（再按内容收缩），和右栏一样。
                let output = ScrollArea::vertical()
                    .max_height(room)
                    .min_scrolled_height(room)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if tight {
                            ui.spacing_mut().item_spacing.y = VITALS_TIGHT_SPACING;
                        }
                        for vital in vitals_of(planet, previous) {
                            let row = ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    let name_color = match vital.met {
                                        Some(true) => NEON,
                                        Some(false) => INK,
                                        None => DIM,
                                    };
                                    ui.label(
                                        RichText::new(vital.name)
                                            .font(bold(13.5))
                                            .color(name_color),
                                    );
                                    if vital.met == Some(true) {
                                        ui.label(
                                            RichText::new("达标").font(body(11.0)).color(NEON),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{:.1}{}",
                                                vital.value, vital.unit
                                            ))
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
                            tips.ui(row.response, |ui| {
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
                if !tight {
                    frame
                        .ctx
                        .data_mut(|data| data.insert_temp(natural_id, output.content_size.y));
                }
            });
        });
}

// ───────────────────────── 右栏：在轨菌群 ─────────────────────────

/// 右栏菌群和它下面的参谋提示之间的空隙。
const ADVISOR_GAP: f32 = 12.0;
/// 给参谋提示或底栏让位时，菌群滚动区至少留这么高（大约一张卡片）；窗口再矮就只好叠着。
const COLONY_SCROLL_MIN: f32 = 100.0;

/// `advisor_top`：参谋提示的顶边（弹窗、过场期间暂时收起时也有），没有提示时为 `None`。
fn colonies(frame: &Frame, session: &mut Session, screen: Rect, advisor_top: Option<f32>) {
    let width = column_width(screen);
    let now = frame.now;
    egui::Area::new(Id::new("hud_colonies"))
        .anchor(Align2::RIGHT_TOP, vec2(-16.0, 112.0))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            hud_frame().show(ui, |ui| {
                ui.set_width(width);
                let roll = Roll::of(session, now);
                let listed: Vec<_> = session
                    .campaign
                    .colonies()
                    .iter()
                    .filter(|colony| !roll.is_some_and(|roll| roll.hides(colony)))
                    .collect();
                let alive = listed
                    .iter()
                    .filter(|colony| shown_biomass(roll, colony) > 0.0)
                    .count();
                let total = listed.len();
                ui.horizontal(|ui| {
                    theme::section(ui, &format!("在轨菌群 · {alive}/{total}"));
                });
                // 参谋提示出现时，列表停在它上面：提示比这一栏宽，关掉弹窗后又总浮在上层，
                // 不让开的话，滚到底的最后几张卡片和在途火箭、待生效补丁、判定进度都被它盖住。
                // 没有提示时停在底栏上面，和左栏一样，列表再长也不压到底栏下面。
                let floor = match advisor_top {
                    Some(top) => top - ADVISOR_GAP,
                    None => bottom_bar_top(screen) - BOTTOM_BAR_GAP,
                };
                let room = floor - ui.cursor().top() - hud_frame().total_margin().bottom;
                let max_height = room.max(COLONY_SCROLL_MIN);
                // Area 只给内容上一帧的大小：设下限，内容变多时滚动区才长得开（再按内容收缩）。
                ScrollArea::vertical()
                    .max_height(max_height)
                    .min_scrolled_height(max_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        colony_list(ui, session, width, now);
                        transit_list(ui, session, now);
                        queued_list(ui, session);
                        jobs_status(ui, session, now);
                    });
            });
        });
}

fn colony_list(ui: &mut Ui, session: &mut Session, width: f32, now: f64) {
    let roll = Roll::of(session, now);
    // 过场里按这一刻的菌量排、画：数字、涨跌、走势线和“已灭绝”都跟着时间轴走。
    let mut colonies: Vec<_> = session
        .campaign
        .colonies()
        .iter()
        .filter(|colony| !roll.is_some_and(|roll| roll.hides(colony)))
        .map(|colony| (colony, shown_biomass(roll, colony)))
        .collect();
    colonies.sort_by(|(_, a), (_, b)| (*b > 0.0).cmp(&(*a > 0.0)).then(b.total_cmp(a)));
    if colonies.is_empty() {
        let empty = if in_flight(session, now).is_empty() {
            "还没有菌株落地。先在基因工坊设计，再从发射台送上去。"
        } else {
            "还没有菌株落地，火箭还在路上。"
        };
        ui.label(RichText::new(empty).color(DIM));
        return;
    }
    let mut hovered = None;
    let mut clicked = None;
    for (colony, biomass) in colonies {
        let alive = biomass > 0.0;
        let color = if alive {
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
                        .color(if alive { INK } else { DIM }),
                );
                ui.label(RichText::new(colony.id()).font(display(11.0)).color(FAINT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if alive {
                        ui.label(
                            RichText::new(format!("{biomass:.1}"))
                                .font(display(16.0))
                                .color(color),
                        );
                        let change =
                            roll.map_or(colony.last_change, |roll| roll.last_change(colony));
                        ui.label(trend(change, Some(true), 1));
                    } else {
                        ui.label(RichText::new("已灭绝").font(bold(12.0)).color(DANGER));
                    }
                });
            });
            if alive {
                let mut history: Vec<f64> = colony
                    .biomass_history
                    .iter()
                    .map(|(_, value)| *value)
                    .collect();
                // 这一年的点跟着菌量一起走。
                if roll.is_some_and(|roll| roll.settled(colony))
                    && let Some(last) = history.last_mut()
                {
                    *last = biomass;
                }
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                if history.len() >= 2 {
                    sparkline(ui, rect, &history, color);
                } else {
                    // 各张卡片都按生态位上限这一把尺子画，不按病毒自己随宿主变的上限（详情里写着）：
                    // 列表按菌量排序，同一把尺子画出来的条才和数字一样从长到短。
                    let frac = (biomass / BIOMASS_CAP).clamp(0.0, 1.0) as f32;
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

/// 还在飞的火箭：`(设计编号, 载荷)`。过场开始时内核已经公布了这一年的着陆结果，在途表也就空了；
/// 可过场里的火箭还在飞，落地之前照样算在途。
fn in_flight(session: &Session, now: f64) -> Vec<(&str, PayloadTier)> {
    match Roll::of(session, now) {
        Some(roll) => {
            let elapsed = roll.turnover.elapsed(now);
            roll.turnover
                .rockets
                .iter()
                .filter(|rocket| elapsed < rocket.impact())
                .map(|rocket| (rocket.design_id.as_str(), rocket.tier))
                .collect()
        }
        None => session
            .campaign
            .in_transit()
            .map(|launch| (launch.design_id.as_str(), launch.tier))
            .collect(),
    }
}

fn transit_list(ui: &mut Ui, session: &Session, now: f64) {
    let mut groups: Vec<(String, PayloadTier, u32)> = Vec::new();
    for (design_id, tier) in in_flight(session, now) {
        match groups
            .iter_mut()
            .find(|(id, group_tier, _)| *id == design_id && *group_tier == tier)
        {
            Some(group) => group.2 += 1,
            None => groups.push((design_id.to_owned(), tier, 1)),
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

/// 底栏连底板的边距和描边一共多高，和它离屏幕底边的距离。要停在底栏上面的（两侧的栏、参谋提示）
/// 都按 [`bottom_bar_top`] 算，不另写一遍。
const BOTTOM_BAR_HEIGHT: f32 = 60.0;
const BOTTOM_BAR_MARGIN: f32 = 12.0;
/// 两侧的栏、参谋提示和底栏之间至少空出的距离，和右栏让参谋提示的空一样宽。
const BOTTOM_BAR_GAP: f32 = ADVISOR_GAP;

/// 底栏顶边的 y。
fn bottom_bar_top(screen: Rect) -> f32 {
    screen.bottom() - BOTTOM_BAR_MARGIN - BOTTOM_BAR_HEIGHT
}

/// 底栏按钮的尺寸。新闻条的宽度按它们排完剩下的地方算，改尺寸只改这里。
const WORKSHOP_BUTTON: Vec2 = vec2(132.0, 36.0);
const LAUNCH_BUTTON: Vec2 = vec2(118.0, 36.0);
const END_TURN_BUTTON: Vec2 = vec2(158.0, 38.0);
/// 新闻条后面在部件间距之外再多留的空。
const TICKER_GAP: f32 = 8.0;
/// “推进一年”和自动开关之间在部件间距之外再多留的空。
const AUTO_GAP: f32 = 6.0;
/// 自动推进开关的两种文字。
const AUTO_ON: &str = "自动 ■";
const AUTO_OFF: &str = "自动 ▶▶";
/// 新闻条窄过这个宽度就只露得出几个字，不如不画，把地方让给按钮。
const TICKER_MIN_WIDTH: f32 = 160.0;

fn bottom_bar(frame: &Frame, session: &mut Session, screen: Rect, tips: Tips) {
    let now = frame.now;
    egui::Area::new(Id::new("hud_bottom"))
        .fixed_pos(pos2(screen.left() + 16.0, bottom_bar_top(screen)))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            let width = screen.width() - 32.0;
            // 底板的边距和描边排在内容外面：扣掉它们，整条才正好这么宽、这么高，左右离屏幕边一样远。
            let margin = hud_frame().total_margin().sum();
            hud_frame().show(ui, |ui| {
                ui.set_width(width - margin.x);
                ui.set_height(BOTTOM_BAR_HEIGHT - margin.y);
                ui.horizontal_centered(|ui| {
                    // 新闻条只用按钮排完剩下的宽度，窄了就不画。右边那组从右往左排、不看左边还剩多少：
                    // 窄窗口或界面放大时它会压到发射台上，后画的自动开关抢走点击，一点就开始连续推进。
                    // 每个部件后面跟一个部件间距；自动开关按两种文字里宽的那种预留，切换时新闻条不跟着伸缩。
                    let spacing = ui.spacing().item_spacing.x;
                    let auto_width = theme::tab_button_size(ui, AUTO_ON)
                        .x
                        .max(theme::tab_button_size(ui, AUTO_OFF).x);
                    let left = WORKSHOP_BUTTON.x + spacing + LAUNCH_BUTTON.x + spacing;
                    let right = END_TURN_BUTTON.x + spacing + AUTO_GAP + auto_width;
                    // 新闻条全让出来按钮也排不下时（窄窗口配上大号界面），自动开关就不画，见 end_turn。
                    // 界面不会窄过 ui::MIN_SCREEN（见 ui::fit_zoom），那么宽时按钮排完还宽裕得很，
                    // 这里实际不会为假：推进一年越过左边界、压到发射台上抢点击的窄度碰不到，
                    // 所以不给按钮另排第二行，这个判断只是兜底。
                    let controls_fit = ui.available_width() >= left + right;
                    let room = ui.available_width() - left - right - (spacing + TICKER_GAP);
                    let ticker_width = (width * 0.42).max(260.0).min(room);
                    if ticker_width >= TICKER_MIN_WIDTH {
                        news_ticker(ui, session, ticker_width, now, tips);
                        ui.add_space(TICKER_GAP);
                    }
                    let over = session.campaign.is_over();
                    if neon_button(ui, "基因工坊  G", NEON, !over, WORKSHOP_BUTTON).clicked() {
                        session.modal = Modal::Workshop;
                    }
                    let blocked = session.launch_blocked();
                    let empty = session.campaign.designs().is_empty();
                    let can_launch = blocked.is_none() && !empty;
                    let launch = neon_button(ui, "发射台  L", CYAN, can_launch, LAUNCH_BUTTON);
                    if launch.clicked() {
                        session.modal = Modal::Launch;
                    }
                    if !can_launch {
                        // 结局之后基因工坊也关门了，不能再叫玩家去登记设计；除此之外设计库空着先说这个。
                        // 其余的原因和发射台、设计库卡片上的是同一句。
                        tips.text(
                            launch,
                            if empty && !over {
                                "设计库是空的：先去基因工坊登记一份设计。"
                            } else {
                                blocked.unwrap_or_default()
                            },
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        end_turn(ui, session, now, controls_fit, tips);
                    });
                });
            });
        });
}

fn news_ticker(ui: &mut Ui, session: &mut Session, width: f32, now: f64, tips: Tips) {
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
    // 这一年结算出的事件等过场播完再播，不抢在火箭落地前面。
    let roll = Roll::of(session, now);
    let mut items: Vec<String> = ledger
        .iter()
        .enumerate()
        .rev()
        .filter(|(index, _)| roll.is_none_or(|roll| !roll.turnover.settled_events.contains(index)))
        .take(10)
        .map(|(_, event)| format!("第 {} 年 · {}", event.turn, event.display_zh))
        .collect();
    if items.is_empty() {
        items.push("RUST-1 轨道指挥中心上线".to_owned());
        let temp_c = roll.map_or(session.campaign.planet().temp_c, |roll| {
            roll.report.before.temp_c
        });
        items.push(format!("地表均温 {temp_c:.0}°C，大气以甲烷为主，辐射强烈"));
        items.push(format!(
            "{} 年内把宜居指数推到 {HABITABILITY_WIN_THRESHOLD:.0}，人类就能移民",
            session.campaign.total_turns()
        ));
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
    tips.text(
        response.on_hover_cursor(CursorIcon::PointingHand),
        "点开星球档案，查看完整事件日志",
    );
}

/// `controls_fit`：底栏排得下全部按钮。
fn end_turn(ui: &mut Ui, session: &mut Session, now: f64, controls_fit: bool, tips: Tips) {
    // 最后一年在过场开始时就结算完了，可结局要等过场播完才揭晓：过场里按钮照样写推演中。
    if session.campaign.is_over() && session.turnover.is_none() {
        if neon_button(ui, "查看结局", VIOLET, true, END_TURN_BUTTON).clicked() {
            session.modal = Modal::Ending;
        }
        return;
    }
    let reason = if session.turnover.is_some() {
        Some("推演中")
    } else {
        session.can_advance().err()
    };
    let (label, enabled) = match reason {
        None => ("推进一年  ▶", true),
        Some(_) => ("推演中…", false),
    };
    let response = neon_button(ui, label, AMBER, enabled, END_TURN_BUTTON);
    if response.clicked() {
        try_advance(session, now);
    }
    tips.text(response, reason.unwrap_or("结算这一年（空格）"));
    // 排不下时这一组照样从右往左排、越过左边界：自动开关会压在发射台上、抢走那里的点击，
    // 一点就开始连续推进，所以不画它。已经开着时照画，玩家随时关得掉。
    if !controls_fit && !session.auto_advance {
        return;
    }
    ui.add_space(AUTO_GAP);
    let auto_label = if session.auto_advance {
        AUTO_ON
    } else {
        AUTO_OFF
    };
    if tips
        .text(
            tab_button(ui, auto_label, session.auto_advance, AMBER),
            "连续推进，直到出现突变、灭绝或结局才停下",
        )
        .clicked()
    {
        session.auto_advance = !session.auto_advance;
    }
}

// ───────────────────────── 参谋提示 ─────────────────────────

/// 参谋提示底边的 y：和两侧的栏一样停在底栏上面，空出 [`BOTTOM_BAR_GAP`]。
fn advisor_bottom(screen: Rect) -> f32 {
    bottom_bar_top(screen) - BOTTOM_BAR_GAP
}

/// 画参谋提示，返回它的顶边；没有提示可给时什么也不画，返回 `None`。
/// `visible` 为假（弹窗、过场期间）时提示只是暂时收起：不画，顶边按它上次画出来的高度算。
fn advisor(frame: &Frame, session: &Session, screen: Rect, visible: bool) -> Option<f32> {
    let advice = session.advice().into_iter().next()?;
    let id = Id::new("hud_advisor");
    if !visible {
        // 收起时右栏照样给它让位：右栏一变高，egui 就把滚动位置夹进变高的视口，
        // 关掉弹窗、看完年报后，原本滚到底的最后几行又落回视口下面。
        return frame
            .ctx
            .memory(|memory| memory.area_rect(id))
            .map(|rect| advisor_bottom(screen) - rect.height());
    }
    let width = (screen.width() * 0.3).clamp(300.0, 440.0);
    let shown = egui::Area::new(id)
        // 锚点的偏移从屏幕底边量起（egui 按 content_rect 摆锚定的 Area，就是这里的 `screen`）。
        .anchor(
            Align2::RIGHT_BOTTOM,
            vec2(-16.0, advisor_bottom(screen) - screen.bottom()),
        )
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
    // 用这一帧的高度从锚点往上量，不直接取返回的位置：提示换了行数、或第一次出现时，
    // egui 这一帧还按上一帧的尺寸摆它。
    Some(advisor_bottom(screen) - shown.response.rect.height())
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

/// 名牌图钉画出来的半径。
const PIN_RADIUS: f32 = 3.0;
/// 指针离图钉这么近就算指着它：图钉只有几个像素，不放宽很难点中。
const PIN_REACH: f32 = 26.0;

/// 星球上的一块菌落名牌，先摆好位置，定下指针指着哪一块再画。
struct ColonyTag<'a> {
    id: &'a str,
    /// 图钉。
    pos: Pos2,
    label_pos: Pos2,
    color: Color32,
    text: String,
    /// 没高亮时的排版。
    plain: Arc<egui::Galley>,
    /// 命中区：没高亮时的底板。
    hit: Rect,
}

/// 指针指着的星球叠加层元素：一块菌落名牌（连同它的图钉），或者一个信号气泡（`Session::markers` 里的下标）。
#[derive(Clone, Copy)]
enum Pick<'a> {
    Colony(&'a str),
    Marker(usize),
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

    // 菌落名牌。先把每块名牌摆好，和气泡一起挑出指针指着的那一个，再画。
    let tag_rect =
        |label_pos: Pos2, size: Vec2| Rect::from_min_size(label_pos, size).expand2(vec2(5.0, 2.0));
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
    let mut tags = Vec::new();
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
        let label_pos = pos + vec2(10.0, -16.0);
        let text = format!("{name}  {biomass:.0}");
        let plain = painter.layout_no_wrap(text.clone(), bold(11.5), INK.gamma_multiply(0.85));
        // 名牌看着就能点，底板也算命中区。底板按没高亮时的大小算：
        // 高亮会把名牌放大，命中区跟着变的话，指针停在边缘时高亮会一闪一闪。
        let hit = tag_rect(label_pos, plain.size());
        tags.push(ColonyTag {
            id,
            pos,
            label_pos,
            color: category_color(*category),
            text,
            plain,
            hit,
        });
    }

    // 信号气泡。
    // 气泡浮在落点上方，按编号错开节奏上下浮动，刚冒出来时由小变大：返回圆心、冒出来的进度和半径。
    let bubble = |marker: &Marker, base: Pos2| {
        let appear = (((now - marker.born) as f32) / 0.35).clamp(0.0, 1.0);
        let bob = (now as f32 * 2.2 + marker.id as f32).sin() * 3.0;
        (base + vec2(0.0, -26.0 + bob), appear, 13.0 * appear)
    };
    // 点破的不算。
    let live: Vec<(usize, Pos2, f32)> = session
        .markers
        .iter()
        .enumerate()
        .filter(|(_, marker)| marker.popped.is_none())
        .filter_map(|(index, marker)| {
            let (base, facing) = projector.project(marker.local, 0.03)?;
            let (pos, _, radius) = bubble(marker, base);
            facing.then_some((index, pos, radius))
        })
        .collect();

    // 名牌、图钉和气泡一起挑，只挑出一个。感应圈会互相叠着：名牌和名牌、气泡和气泡（同一处的气泡
    // 只错开一点，界面放大、镜头拉远、靠近星球边缘时挨得更近），还有气泡和名牌：落地、补丁、突变的气泡
    // 就浮在菌落图钉正上方，圆盘压着名牌的左上角，下半截也在图钉的感应圈里。各挑各的话几个一起亮，
    // 点下去却只认其中一个，其余的白亮着，名牌和星球上的光圈许诺的窗口也打不开。
    // 先看直接压在指针下的：气泡画在名牌上面，先看气泡，再看名牌和图钉，同类里后画的盖在上面、从后往前找；
    // 都不在指针下才看感应圈：气泡的圈只比圆盘宽一点，先看它，最后是图钉四周放宽的那一圈，各挑离指针最近的。
    let pick = pointer.filter(|_| !over_ui && !modal_open).and_then(|p| {
        live.iter()
            .rev()
            .find(|(_, pos, radius)| p.distance(*pos) <= *radius)
            .map(|&(index, ..)| Pick::Marker(index))
            .or_else(|| {
                tags.iter()
                    .rev()
                    .find(|tag| tag.hit.contains(p) || tag.pos.distance(p) <= PIN_RADIUS)
                    .map(|tag| Pick::Colony(tag.id))
            })
            .or_else(|| {
                live.iter()
                    .filter(|(_, pos, radius)| p.distance(*pos) < radius + 4.0)
                    .min_by(|a, b| p.distance(a.1).total_cmp(&p.distance(b.1)))
                    .map(|&(index, ..)| Pick::Marker(index))
            })
            .or_else(|| {
                tags.iter()
                    .filter(|tag| tag.pos.distance(p) < PIN_REACH)
                    .min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))
                    .map(|tag| Pick::Colony(tag.id))
            })
    });
    let target = match pick {
        Some(Pick::Colony(id)) => Some(id),
        _ => None,
    };
    let hot_marker = match pick {
        Some(Pick::Marker(index)) => Some(index),
        _ => None,
    };

    for tag in tags {
        let highlight =
            target == Some(tag.id) || session.selected_colony.as_deref() == Some(tag.id);
        painter.circle_filled(tag.pos, PIN_RADIUS, tag.color);
        painter.line_segment(
            [tag.pos, tag.label_pos + vec2(-2.0, 8.0)],
            Stroke::new(1.0, tag.color.gamma_multiply(0.6)),
        );
        let galley = if highlight {
            painter.layout_no_wrap(tag.text, bold(13.0), Color32::WHITE)
        } else {
            tag.plain
        };
        let bg = tag_rect(tag.label_pos, galley.size());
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
                tag.color.gamma_multiply(if highlight { 0.9 } else { 0.35 }),
            ),
            StrokeKind::Inside,
        );
        painter.galley(tag.label_pos, galley, INK);
    }
    let hovered_colony = target.map(str::to_owned);
    let clicked_colony = target.filter(|_| clicked).map(str::to_owned);

    let mut popped: Option<usize> = None;
    for (index, marker) in session.markers.iter().enumerate() {
        let Some((base, facing)) = projector.project(marker.local, 0.03) else {
            continue;
        };
        if !facing {
            continue;
        }
        let (color, glyph) = marker_style(marker.kind);
        if let Some(when) = marker.popped {
            // 点破的爆开动画。放完的气泡由 Session::tick 每帧清掉，这里再兜一道底：
            // 进度一过 1，下面的线宽和颜色系数就成了负数。
            let t = (((now - when) / 0.6) as f32).min(1.0);
            let radius = 14.0 + 30.0 * t;
            painter.circle_stroke(
                base + vec2(0.0, -26.0),
                radius,
                Stroke::new(2.0 * (1.0 - t), color.gamma_multiply(1.0 - t)),
            );
            continue;
        }
        let (pos, appear, radius) = bubble(marker, base);
        let hot = hot_marker == Some(index);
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
        // 界面层叠在整个 3D 画面上面，被星球挡住的点要自己剔掉，否则飞向远侧的火箭会画在星球正面、
        // 落在正面某处后凭空消失。轨迹按看得见的几段分开画，不隔着星球把两段连起来。
        let samples: Vec<Option<Pos2>> = (0..=12)
            .map(|step| {
                let s = (t - step as f32 * 0.035).max(0.0);
                let h = ROCKET_ALTITUDE * (1.0 - s).powf(1.6);
                let local = swirl(rocket.site, s);
                projector
                    .project(local, h)
                    .filter(|_| projector.visible(local, h))
                    .map(|(pos, _)| pos)
            })
            .collect();
        for run in samples.split(Option::is_none) {
            if run.len() >= 2 {
                painter.add(Shape::line(
                    run.iter().flatten().copied().collect(),
                    Stroke::new(2.0, color.gamma_multiply(0.6)),
                ));
            }
        }
        let head = swirl(rocket.site, t);
        if projector.visible(head, height)
            && let Some((head, _)) = projector.project(head, height)
        {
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
