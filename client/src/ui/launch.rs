//! 发射台：选设计、选载荷、定数量。
//!
//! 着陆区不用单独选：第一次发射某份设计时，落在相机正对的那一侧（转动星球就是在挑地方），
//! 之后的增援都落在同一片菌落。

use bevy_egui::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextStyle, Ui, vec2,
};
use campaign::{Campaign, Design, apply_modifiers};
use contracts::{PayloadTier, StrainCategory, StrainSpec};
use eco_sim::atmosphere::O2_BACKGROUND_PCT;
use eco_sim::ecology::{
    ATP_BUDGET, BIOMASS_CAP, Fitness, METHANOGEN_O2_TOLERANCE_PCT, VIRUS_HOST_YIELD, is_anaerobe,
    starvation_survival,
};
use eco_sim::genes;
use eco_sim::launch::{ARK_BIOMASS, PROBE_BIOMASS, PROBE_CRASH_CHANCE};

use super::Frame;
use crate::session::{Modal, Session, WorkshopTab};
use crate::text;
use crate::theme::{
    self, body, bold, category_color, display, modal_frame, neon_button, palette::*, tab_button,
};

const MAX_COUNT: u32 = 5;

pub fn draw(frame: &Frame, session: &mut Session) {
    let mut close = false;
    let response = egui::Modal::new(Id::new("launch"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(110))
        .show(frame.ctx, |ui| {
            ui.set_width(860.0);
            let top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.label(RichText::new("发射台").font(bold(24.0)).color(INK));
                ui.label(RichText::new("LAUNCH PAD").font(display(13.0)).color(FAINT));
                ui.add_space(12.0);
                // 兜底，现在走不到：结局之后发射台的入口（底栏按钮、快捷键 L、菌落详情、设计库）全都关了。
                // 万一走到，那时 turn() 已经是最后结算的那年再加一，没有下一年要备战。
                let status = if session.campaign.is_over() {
                    "本局已经结束".to_owned()
                } else {
                    format!("第 {} 年 · 备战", session.campaign.turn())
                };
                ui.label(RichText::new(status).color(DIM));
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
            // 两栏都限在弹窗放得下的高度里：弹窗比屏幕高时 egui 让它居中、两头一起裁，
            // 标题行的“关闭”和底下的发射按钮就点不到了。窗口矮或界面放大时两栏各自滚动。
            let body_max = theme::modal_body_max(ui, top, 0.0);
            // 发射台刚打开、或者在左栏换了一份设计时，右栏从顶上的载荷看起。打开发射台的地方很多
            // （底栏、快捷键、菌落详情、设计库），刚打开只在这里认一次。
            let opened = theme::just_opened(ui);
            let shown = session.launch.design.clone();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(330.0);
                    design_list(ui, session, body_max);
                });
                ui.add_space(14.0);
                let from_top = opened || session.launch.design != shown;
                ui.vertical(|ui| {
                    ui.set_width(500.0);
                    if launch_panel(ui, frame, session, body_max, from_top) {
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
        // 兜底，现在走不到：结局之后发射台的入口全都关了。万一走到，基因工坊也已关门，不再指路过去。
        if session.campaign.is_over() {
            ui.label(RichText::new("本局已经结束，不能再发射。").color(DIM));
            return;
        }
        ui.label(RichText::new("先去基因工坊，用底盘和预设基因拼一株菌。").color(DIM));
        ui.add_space(12.0);
        if neon_button(ui, "打开基因工坊", NEON, true, vec2(220.0, 40.0)).clicked() {
            session.workshop.tab = WorkshopTab::Designer;
            session.modal = Modal::Workshop;
        }
    });
    ui.add_space(30.0);
}

/// `room`：这一栏最多能占的高度。
fn design_list(ui: &mut Ui, session: &mut Session, room: f32) {
    let top = ui.cursor().top();
    theme_section(ui, "① 选择设计");
    // 列表平时最高 440；窗口矮时连同上面的小标题一起限在 room 里。
    let height = (room - (ui.cursor().top() - top)).min(440.0);
    let planet = session.campaign.planet().clone();
    ScrollArea::vertical()
        .id_salt("launch_designs")
        .max_height(height)
        .min_scrolled_height(height)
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
                // 摘要和右边的体检用同一套数值：落过地的设计按菌落现在的性状结算，不按蓝图。
                let spec = settled_spec(&session.campaign, design);
                let fit = Fitness::of(&spec, &planet).environment();
                let atp_bad = spec.atp_cost > ATP_BUDGET;
                let summary = format!(
                    "{} · ATP {:.1}{} · 环境适应 {:.0}%",
                    text::category_zh(spec.category),
                    spec.atp_cost,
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

/// 右栏：载荷、数量、着陆前体检放进滚动区，发射按钮和它下面那一行钉在滚动区下面。窗口矮或界面
/// 放大时只有上面这些滚动，发射按钮总在眼前，不用先把这一栏滚到底才找得到。
/// `room`：这一栏最多能占的高度；`from_top`：滚动区这一帧回到顶上。返回 true 表示已经发射、可以关闭。
fn launch_panel(
    ui: &mut Ui,
    frame: &Frame,
    session: &mut Session,
    room: f32,
    from_top: bool,
) -> bool {
    let Some(design_id) = session.launch.design.clone() else {
        return false;
    };
    let Some(design) = session.campaign.design(&design_id) else {
        return false;
    };
    let spec = settled_spec(&session.campaign, design);
    let inherited = inherited_note(&session.campaign, design, &spec);
    let color = category_color(spec.category);
    // 滚动区下面是一个行距、空当、发射按钮、一个行距和按钮下面那一行。那一行按正文字号留一行：
    // 不能发射的原因都只有一行；能发射时换成预览版说明，字更小，不会更高。
    let gap = 10.0;
    let button = 46.0;
    let below =
        2.0 * ui.spacing().item_spacing.y + gap + button + ui.text_style_height(&TextStyle::Body);
    let info_max = room - below;
    theme::body_scroll(from_top)
        .id_salt("launch_panel")
        .max_height(info_max)
        // 弹窗（Area）只给内容上一帧的大小；不设下限滚动区会一直卡在首帧的高度。
        .min_scrolled_height(info_max)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            launch_info(ui, session, &design_id, &spec, inherited)
        });

    ui.add_space(gap);
    let blocked = session.launch_blocked();
    let (tier, count) = (session.launch.tier, session.launch.count);
    let label = format!("发射 {} ×{count}  ▶", text::tier_zh(tier));
    let mut launched = false;
    if neon_button(
        ui,
        &label,
        color,
        blocked.is_none(),
        vec2(ui.available_width(), button),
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
    // 不能发射时写原因；能发射时写预览版说明，这时它才用得上。
    let status = match blocked {
        Some(reason) => RichText::new(reason).color(AMBER),
        None => RichText::new("预览版：地球端（资金、舆论）尚未接入，发射暂不计成本。")
            .font(body(11.5))
            .color(FAINT),
    };
    ui.label(status);
    launched
}

/// 右栏滚动区里的载荷、数量、着陆前体检和着陆区。`spec` 是这份设计落地后按哪套性状结算
/// （见 [`settled_spec`]），`inherited` 是那套性状和蓝图不一样时的说明（见 [`inherited_note`]）。
fn launch_info(
    ui: &mut Ui,
    session: &mut Session,
    design_id: &str,
    spec: &StrainSpec,
    inherited: Option<String>,
) {
    let planet = session.campaign.planet().clone();
    let color = category_color(spec.category);
    let no_rivalry = no_native_rivalry(spec, &planet);
    // eco_sim 按菌株编号记下这一年来过方舟的菌株，结算时整片菌落都不计本土菌竞争，后发的探针送下去的
    // 菌也在里面。所以这一年已经发过这份设计的方舟，探针卡就不能再说要抢地盘；方舟卡那句本来就对。
    let arks_this_year = session
        .campaign
        .in_transit()
        .filter(|launch| launch.design_id == design_id && launch.tier == PayloadTier::Ark)
        .count();
    let ark_this_year = arks_this_year > 0;
    let probe_no_rivalry = match no_rivalry {
        None if ark_this_year => Some("这一年已发方舟，整片菌落不受排挤"),
        reason => reason,
    };

    theme_section(ui, "② 载荷");
    ui.horizontal(|ui| {
        for tier in [PayloadTier::Probe, PayloadTier::Ark] {
            let reason = match tier {
                PayloadTier::Probe => probe_no_rivalry,
                PayloadTier::Ark => no_rivalry,
            };
            if tier_card(ui, tier, session.launch.tier == tier, reason).clicked() {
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
    let expected = expected_delivery(tier, count);
    // 病毒养不到生态位上限：eco_sim 按宿主多少给它定容量，这里照同一个式子算这一年结算时的上限。
    let hosts = (spec.category == StrainCategory::Virus).then(|| virus_hosts(&session.campaign));
    let cap = match hosts {
        Some(hosts) => format!("病毒上限约 {:.0}", virus_cap(hosts)),
        None => format!("生态位上限 {BIOMASS_CAP:.0}"),
    };
    // 这一批会并进同编号的菌落：eco_sim 投放时就把菌量加上去、封顶在生态位上限（病毒也一样，
    // 病毒上限要到结算时才管）。菌落已经在了、或者这一年已经往它发过火箭时，只写送达多少会让人
    // 以为全都用得上，所以写明落地后菌落有多少；被生态位上限截掉的那截单独用琥珀色说出来。
    let now = session
        .campaign
        .colony(design_id)
        .map_or(0.0, |colony| colony.spec.biomass);
    let on_way = in_transit_payload(&session.campaign, design_id);
    let before = landed_biomass(&session.campaign, design_id);
    let after = (before + expected).min(BIOMASS_CAP);
    let joined = match (now > 0.0, on_way > 0.0) {
        (true, true) => Some(format!(
            "菌落现有的 {now:.1} 和这一年已经发出的约 {on_way:.0}"
        )),
        (true, false) => Some(format!("菌落现有的 {now:.1}")),
        (false, true) => Some(format!("这一年已经发出的约 {on_way:.0}")),
        (false, false) => None,
    };
    let note = match joined {
        Some(joined) => format!(
            "预计送达菌量约 {expected:.0}；加上{joined}，落地后菌落约 {after:.0}（{cap}）。"
        ),
        None => format!(
            "预计送达菌量约 {expected:.0}（{cap}）。同一年同一份设计的多发火箭会落进同一片菌落。"
        ),
    };
    ui.label(RichText::new(note).font(body(12.0)).color(DIM));
    // 截掉的不到 0.5，取整写出来是 0，不必提。
    let lost = before + expected - after;
    if lost >= 0.5 {
        // 说菌落“已经到了上限”得有十足把握：这一年发出的探针坠没坠要到结算才公布，上面只能按期望算；
        // 镜像里的菌量加上不会坠毁的方舟，才是引擎里实打实有的。只是按期望顶到上限时，照期望说截掉多少。
        let full = now + arks_this_year as f64 * ARK_BIOMASS >= BIOMASS_CAP;
        // 营养基质不看菌量：eco_sim 投放方舟时就记下这株菌，这一年结算时整片菌落都不计本土菌竞争。
        // 要和本土菌抢地盘、这一年又还没发过这份设计的方舟时，菌落满了，这批方舟也不算白发。
        let shelters = tier == PayloadTier::Ark && no_rivalry.is_none() && !ark_this_year;
        let warning = if !full {
            format!("超出生态位上限的约 {lost:.0} 会白白浪费。")
        } else if shelters {
            format!(
                "菌落已经到了生态位上限 {BIOMASS_CAP:.0}，这批方舟送下去的菌量全部白白浪费，\
                 只有营养基质还管用：这一年整片菌落不受本土菌排挤。"
            )
        } else {
            format!("菌落已经到了生态位上限 {BIOMASS_CAP:.0}，这一批送下去全部白白浪费。")
        };
        ui.label(RichText::new(warning).font(body(12.0)).color(AMBER));
    }
    if let Some(hosts) = hosts {
        ui.label(
            RichText::new(format!(
                "病毒靠宿主繁殖：宿主是本土菌和己方的细菌、真菌，这一年结算时约 {hosts:.0}；\
                 上限是宿主的 {VIRUS_HOST_YIELD:.0} 倍、不超过 {BIOMASS_CAP:.0}，\
                 菌量超过上限就会因宿主不足而萎缩。"
            ))
            .font(body(12.0))
            .color(DIM),
        );
    }

    ui.add_space(10.0);
    theme_section(ui, "④ 着陆前体检");
    forecast(ui, spec, &planet);
    if let Some(note) = inherited {
        ui.label(RichText::new(note).font(body(12.0)).color(VIOLET));
    }

    let anchored = session.campaign.colony(design_id).is_some()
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
}

/// `no_rivalry`：这一档载荷送下去的菌落地后不用和本土菌抢地盘的原因（见 [`no_native_rivalry`]；
/// 探针卡还要算上这一年已经发过的方舟，见 [`launch_info`]）。
fn tier_card(
    ui: &mut Ui,
    tier: PayloadTier,
    selected: bool,
    no_rivalry: Option<&str>,
) -> egui::Response {
    let (title, english, lines): (&str, &str, [String; 3]) = match tier {
        PayloadTier::Probe => (
            "小型探针",
            "PROBE",
            [
                format!("送达菌量 {PROBE_BIOMASS:.0}"),
                format!("{:.0}% 概率坠毁", PROBE_CRASH_CHANCE * 100.0),
                no_rivalry.unwrap_or("落地就要和本土菌抢地盘").to_owned(),
            ],
        ),
        PayloadTier::Ark => (
            "生态方舟",
            "ARK",
            [
                format!("送达菌量 {ARK_BIOMASS:.0}"),
                "不会坠毁".to_owned(),
                no_rivalry
                    .unwrap_or("自带基质，着陆当年不受本土菌排挤")
                    .to_owned(),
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

/// 用内核公式估算着陆后的处境：温度、辐射、氧气（只有产甲烷的严格厌氧菌怕它）、ATP。
fn forecast(ui: &mut Ui, spec: &StrainSpec, planet: &contracts::PlanetSnapshot) {
    let fitness = Fitness::of(spec, planet);
    let survival = starvation_survival(spec.atp_cost);
    let anaerobe = is_anaerobe(spec);
    let mut rows: Vec<(&str, String, f64)> = vec![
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
            "氧气",
            format!(
                "产甲烷的菌是严格厌氧菌：氧气 {:.1}%，比本底 {O2_BACKGROUND_PCT}% 高出 \
                 {METHANOGEN_O2_TOLERANCE_PCT:.0}% 就活不下去",
                planet.o2_pct
            ),
            fitness.o2_fit,
        ),
        // 这一行的百分比是饥饿存活率，不是代谢活性里的能量项：超支时两者不同（存活率按世代连乘，
        // 掉得快得多），所以把超支比例也写出来，下面代谢活性的式子才对得上。
        (
            "能量",
            if spec.atp_cost > ATP_BUDGET {
                format!(
                    "能耗 {:.1}，超支 {:.0}%，每年只剩 {:.1}% 能熬过饥饿",
                    spec.atp_cost,
                    fitness.atp_overload * 100.0,
                    survival * 100.0
                )
            } else {
                format!("能耗 {:.1}，在预算 {ATP_BUDGET:.0} 以内", spec.atp_cost)
            },
            survival,
        ),
        // 内核里 (1 − 超支比例) 最低取零（Fitness::metabolic）：超支过一倍时代谢活性是 0 而不是负数，
        // 式子里不写明，就又和旁边的数对不上。
        (
            "代谢活性",
            format!(
                "温度 × 辐射{} × (1 − ATP 超支比例，不低于零)：决定它改造大气的力度",
                if anaerobe { " × 氧气" } else { "" }
            ),
            fitness.metabolic(),
        ),
    ];
    // 不产甲烷的菌不怕氧气（内核里氧气适应度恒为 1），不占一行。
    if !anaerobe {
        rows.retain(|(label, ..)| *label != "氧气");
    }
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

/// 这份设计现在发射，落地后 eco_sim 按哪套性状结算。
///
/// eco_sim 投放时先按编号找已有的那株菌（活着的、灭绝的都算），找到了就只加菌量，送上去的菌沿用
/// 它落地后打上的补丁；结算时排队的补丁又赶在算适应度之前写进去。所以落过地的设计要按菌落的数值、
/// 再叠上排队的补丁来算。没落过地的按蓝图：这一年先发的火箭在引擎里建的那株也是照蓝图建的，
/// 补丁又只排给活着的菌落，轮不到它。菌量照蓝图记 0：体检只看性状，也好直接和蓝图比有没有变。
fn settled_spec(campaign: &Campaign, design: &Design) -> StrainSpec {
    let Some(colony) = campaign.colony(design.id()) else {
        return design.spec.clone();
    };
    let mut spec = StrainSpec {
        biomass: design.spec.biomass,
        ..colony.spec.clone()
    };
    for item in campaign
        .queued_patches()
        .iter()
        .filter(|item| item.patch.target_strain_id == design.id())
    {
        apply_modifiers(&mut spec, &item.patch.modifiers);
    }
    spec
}

/// 这批菌沿用已有菌落的性状、而那套性状又和蓝图不一样时，体检的数就和设计库里的对不上，要说清楚。
fn inherited_note(campaign: &Campaign, design: &Design, settled: &StrainSpec) -> Option<String> {
    let colony = campaign.colony(design.id())?;
    if *settled == design.spec {
        return None;
    }
    let pending = campaign
        .queued_patches()
        .iter()
        .any(|item| item.patch.target_strain_id == design.id());
    let patches = match (!colony.patches.is_empty(), pending) {
        (true, true) => "落地后获得的和待生效的补丁",
        (true, false) => "落地后获得的补丁",
        (false, _) => "待生效的补丁",
    };
    let joins = if colony.alive() {
        "增援会并入在轨的菌落"
    } else {
        "重新投放会让已灭绝的菌落复活"
    };
    Some(format!(
        "{joins}，沿用菌落的性状（含{patches}），不按设计蓝图结算；上面的体检就是按这套数值算的。"
    ))
}

/// 落地后为什么不用和本土菌抢地盘；`None` 表示要抢。照 eco_sim `step_colony` 的竞争项：
/// 病毒、带压制本土菌基因的菌株不计竞争，其余按本土菌量算，本土菌绝迹后也是 0。
/// 竞争项里还有方舟基质那一条（`sheltered`），它只管着陆那一年、看发了什么载荷，不在这里算，
/// 见 [`launch_info`]。
/// 不用抢的时候，探针“抢地盘”和方舟营养基质“挡住排挤”都无从谈起，卡片上换成原因。
fn no_native_rivalry(
    spec: &StrainSpec,
    planet: &contracts::PlanetSnapshot,
) -> Option<&'static str> {
    if spec.category == StrainCategory::Virus {
        Some("病毒靠宿主繁殖，不和本土菌抢地盘")
    } else if genes::native_suppress_rate(spec) > 0.0 {
        Some("它能压制本土菌，不怕被挤占")
    } else if planet.native_biomass <= 0.0 {
        Some("本土菌已经绝迹，没有谁来抢地盘")
    } else {
        None
    }
}

/// 期望送达的菌量：探针扣掉坠毁的概率。
fn expected_delivery(tier: PayloadTier, count: u32) -> f64 {
    let each = match tier {
        PayloadTier::Probe => PROBE_BIOMASS * (1.0 - PROBE_CRASH_CHANCE),
        PayloadTier::Ark => ARK_BIOMASS,
    };
    count as f64 * each
}

/// `design_id` 这一年已经发出、还没结算的火箭期望送达的菌量（探针扣掉坠毁的概率：
/// 坠没坠要到结算才公布）。
fn in_transit_payload(campaign: &Campaign, design_id: &str) -> f64 {
    campaign
        .in_transit()
        .filter(|launch| launch.design_id == design_id)
        .map(|launch| expected_delivery(launch.tier, 1))
        .sum()
}

/// 这一年已经发出的火箭都落地以后，`design_id` 那片菌落在引擎里的菌量（期望值）。
/// eco_sim 投放时就把送达的菌量并进同编号的菌落（灭绝的菌落菌量是 0，就此复活），每发都封顶在
/// 生态位上限，和全加上再封顶一次是一回事；镜像的菌量要到结算才更新，所以把这一年的期望送达量补上。
fn landed_biomass(campaign: &Campaign, design_id: &str) -> f64 {
    let now = campaign
        .colony(design_id)
        .map_or(0.0, |colony| colony.spec.biomass);
    (now + in_transit_payload(campaign, design_id)).min(BIOMASS_CAP)
}

/// 这一年结算时病毒能感染的宿主，照 eco_sim `step_turn`：本土菌加己方细菌、真菌的菌量。
/// 这一年发出的火箭投放时就在引擎里加上了菌量，结算时一并算作宿主（见 [`landed_biomass`]）。
/// 每片菌落都出自一份设计，所以按设计逐个算，还没落过地、只在路上的也算进去。
pub(super) fn virus_hosts(campaign: &Campaign) -> f64 {
    campaign.planet().native_biomass
        + campaign
            .designs()
            .iter()
            .filter(|design| design.spec.category != StrainCategory::Virus)
            .map(|design| landed_biomass(campaign, design.id()))
            .sum::<f64>()
}

/// 病毒菌落的上限，照 eco_sim `step_colony`：宿主菌量的 VIRUS_HOST_YIELD 倍，不超过生态位上限。
pub(super) fn virus_cap(hosts: f64) -> f64 {
    (hosts * VIRUS_HOST_YIELD).min(BIOMASS_CAP)
}

fn theme_section(ui: &mut Ui, title: &str) {
    crate::theme::section(ui, title);
}
