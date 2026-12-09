//! 年度简报与结局。
//!
//! 年报相当于《瘟疫公司》里每次弹出的新闻：先给一句头条，再列这一年星球和菌群的变化；
//! 异星演化判定在后台跑，结果出来后年报里的“演化”一栏会翻开。

use bevy_egui::egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Rect, RichText, Sense, Ui, pos2, vec2,
};
use contracts::{HABITABILITY_WIN_THRESHOLD, MutationEvent, PlanetSnapshot, StrainPatch};
use eco_sim::ecology::BIOMASS_CAP;
use orchestrator::{Ending, PatchSource, Phase, YearReport, shown_habitability};

use super::Frame;
use super::hud::habitability_color;
use crate::session::{Game, Modal, Session, random_seed};
use crate::text;
use crate::theme::{
    self, Chart, Series, body, bold, category_color, display, line_chart, modal_frame, neon_button,
    palette::*, spinner, tab_button, trend,
};

// ───────────────────────── 年报 ─────────────────────────

pub fn draw_report(frame: &Frame, session: &mut Session, year: u32) {
    let Some(report) = session
        .campaign
        .reports()
        .iter()
        .find(|report| report.turn == year)
        .cloned()
    else {
        session.modal = Modal::None;
        return;
    };
    let screen = frame.ctx.content_rect();
    let height = (screen.height() - 140.0).clamp(420.0, 720.0);
    let mut close = false;
    let response = egui::Modal::new(Id::new(("report", year)))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(120))
        .show(frame.ctx, |ui| {
            ui.set_width(820.0);
            let top = ui.cursor().top();
            header(ui, &report, session.campaign.total_turns());
            ui.add_space(4.0);
            ui.label(
                RichText::new(headline(session, &report))
                    .font(bold(17.0))
                    .color(Color32::WHITE),
            );
            ui.separator();
            // 窗口矮或界面放大时正文再压到弹窗放得下的高度（见 theme::modal_body_max），
            // 头条和“继续”一行总在屏幕里。滚动区下面是一个行距、空当和按钮行。
            let gap = 8.0;
            let button = 38.0;
            let body_max = (height - 150.0).min(theme::modal_body_max(
                ui,
                top,
                ui.spacing().item_spacing.y + gap + button,
            ));
            // 弹出来时从顶上的异星演化看起。年报开着等判定时，突变揭晓的那一帧也回到顶上：
            // 演化一节从等待的两行就地换成整张突变卡，玩家这时要是往下翻着两栏或记录，
            // 卡片就在视口上方展开，正在读的东西被推下去一大截，揭晓的闪光也看不到。
            // 揭晓时刻就是那一帧 tick 用的 game.time，frame.now 也是它，以后的帧只会更大：
            // 用 >= 认出揭晓的那一帧，不拿浮点数比相等。
            let revealing = session
                .mutation_reveal
                .is_some_and(|(turn, at)| turn == year && at >= frame.now);
            theme::body_scroll(theme::just_opened(ui) || revealing)
                .id_salt(("report_body", year))
                .max_height(body_max)
                // 弹窗（Area）只给内容上一帧的大小；不设下限滚动区会一直卡在首帧的高度。
                .min_scrolled_height(body_max)
                .show(ui, |ui| {
                    // 异星演化排在最前：突变那一年 AI 写的突变是这一年的主角，揭晓的闪光转瞬即逝，
                    // 排在两栏后面时窗口一矮就落到滚动区下面，玩家看不到它翻开。每年都排在这里：
                    // 年报开着时判定结果回来，这一节就地翻开，不会换到别处。
                    evolution(ui, frame, session, &report);
                    ui.add_space(8.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(390.0);
                            planet_changes(ui, &report.before, &report.after);
                        });
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.set_width(390.0);
                            colony_changes(ui, session, &report);
                        });
                    });
                    if !report.events.is_empty() {
                        ui.add_space(8.0);
                        theme::section(ui, "这一年的记录");
                        for event in &report.events {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(text::source_zh(event.source_module))
                                        .font(body(11.0))
                                        .color(FAINT),
                                );
                                ui.label(
                                    RichText::new(&event.display_zh).font(body(12.5)).color(DIM),
                                );
                            });
                        }
                    }
                });
            ui.add_space(gap);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("空格 / 回车 继续")
                        .font(body(11.5))
                        .color(FAINT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if neon_button(ui, "继续  ▶", NEON, true, vec2(160.0, button)).clicked() {
                        close = true;
                    }
                    if tab_button(ui, "星球档案", false, CYAN).clicked() {
                        session.modal = Modal::Archive;
                    }
                });
            });
        });
    if close || response.backdrop_response.clicked() {
        session.modal = Modal::None;
    }
}

fn header(ui: &mut Ui, report: &YearReport, total: u32) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("YEAR {:02} / {total}", report.turn))
                    .font(display(13.0))
                    .color(FAINT),
            );
            ui.label(
                RichText::new(format!("第 {} 年 · 年度简报", report.turn))
                    .font(bold(24.0))
                    .color(INK),
            );
        });
        // 宜居指数这一块贴着右边。不能用 ui.vertical：它是左对齐、占满标题右边剩下的整个宽度，
        // 字会紧跟在标题后面。右对齐的竖排里，横排也从右往左排：读数贴右边、正好在“宜居指数”下面，
        // 变化量在它左边，和 HUD 顶上的宜居指数一样。
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            let after = report.after.habitability;
            ui.label(RichText::new("宜居指数").font(body(12.0)).color(DIM));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{:.1}", shown_habitability(after)))
                        .font(display(30.0))
                        .color(habitability_color(after)),
                );
                ui.label(trend(after - report.before.habitability, Some(true), 1));
            });
        });
    });
}

/// 一句头条：灭绝 > 胜利 > 新菌落 > 突变 > 补丁 > 星球最大的变化。
fn headline(session: &Session, report: &YearReport) -> String {
    if let Some(id) = report.extinctions.first() {
        return format!("{} 在 Rust-1 上灭绝了。", session.strain_name(id));
    }
    if report.after.habitability >= HABITABILITY_WIN_THRESHOLD {
        return "宜居指数越过胜利线：Rust-1 可以迎接第一批移民了。".to_owned();
    }
    if !report.new_colonies.is_empty() {
        let names: Vec<String> = report
            .new_colonies
            .iter()
            .map(|id| session.strain_name(id))
            .collect();
        return format!("{} 在锈色荒原上扎下了根。", names.join("、"));
    }
    let crashed: u32 = report.landings.iter().map(|news| news.crashed).sum();
    let landed: u32 = report.landings.iter().map(|news| news.landed).sum();
    if crashed > 0 && landed == 0 {
        return format!("{crashed} 枚探针全部坠毁，什么也没送到。");
    }
    if let Some(item) = report.applied.first() {
        return format!(
            "{} 获得了新性状「{}」。",
            session.strain_name(&item.patch.target_strain_id),
            item.patch.trait_name_zh
        );
    }
    let before = &report.before;
    let after = &report.after;
    let changes = [
        (after.temp_c - before.temp_c, 3.0, "地表均温", "°C"),
        (after.o2_pct - before.o2_pct, 1.0, "氧气", "%"),
        (after.ch4_pct - before.ch4_pct, 1.0, "甲烷", "%"),
        (after.toxin_idx - before.toxin_idx, 3.0, "地表毒素", ""),
        (
            after.soil_fertility - before.soil_fertility,
            3.0,
            "土壤肥力",
            "",
        ),
    ];
    let biggest = changes
        .iter()
        .max_by(|a, b| (a.0.abs() / a.1).total_cmp(&(b.0.abs() / b.1)));
    match biggest {
        Some((delta, scale, name, unit)) if delta.abs() / scale >= 0.3 => {
            let verb = if *delta > 0.0 { "上升" } else { "下降" };
            format!("{name}{verb} {:.1}{unit}。", delta.abs())
        }
        _ => {
            if session
                .campaign
                .colonies()
                .iter()
                .any(|colony| colony.alive())
            {
                "平静的一年：菌群在默默干活，星球几乎没动。".to_owned()
            } else {
                "又一个死寂的年份：星球上还没有我们的生命。".to_owned()
            }
        }
    }
}

/// 年报里的一行星球体征：名称、前后数值、单位、小数位、升高算好还是坏（`None` 不评判）。
type VitalRow = (&'static str, f64, f64, &'static str, usize, Option<bool>);

fn planet_changes(ui: &mut Ui, before: &PlanetSnapshot, after: &PlanetSnapshot) {
    theme::section(ui, "星球体征");
    let rows: [VitalRow; 7] = [
        (
            "地表均温",
            before.temp_c,
            after.temp_c,
            "°C",
            1,
            Some(before.temp_c < 17.5),
        ),
        (
            "氧气",
            before.o2_pct,
            after.o2_pct,
            "%",
            2,
            Some(before.o2_pct < 20.0),
        ),
        ("甲烷", before.ch4_pct, after.ch4_pct, "%", 2, None),
        (
            "地表毒素",
            before.toxin_idx,
            after.toxin_idx,
            "",
            1,
            Some(false),
        ),
        (
            "辐射",
            before.radiation_idx,
            after.radiation_idx,
            "",
            1,
            Some(false),
        ),
        (
            "土壤肥力",
            before.soil_fertility,
            after.soil_fertility,
            "",
            1,
            Some(true),
        ),
        (
            "本土菌",
            before.native_biomass,
            after.native_biomass,
            "",
            1,
            None,
        ),
    ];
    egui::Grid::new("planet_changes")
        .num_columns(3)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            for (label, from, to, unit, decimals, good_if_up) in rows {
                ui.label(RichText::new(label).color(DIM));
                ui.label(
                    RichText::new(format!("{from:.decimals$} → {to:.decimals$}{unit}"))
                        .font(display(13.5))
                        .color(INK),
                );
                ui.label(trend(to - from, good_if_up, decimals));
                ui.end_row();
            }
        });
}

fn colony_changes(ui: &mut Ui, session: &Session, report: &YearReport) {
    theme::section(ui, "菌群");
    let mut any = false;
    for news in &report.landings {
        any = true;
        let name = session.strain_name(&news.design_id);
        let color = session
            .strain_category(&news.design_id)
            .map(category_color)
            .unwrap_or(INK);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("着陆").font(body(11.5)).color(FAINT));
            ui.label(RichText::new(&name).color(color));
            let mut parts = Vec::new();
            if news.landed > 0 {
                parts.push(format!(
                    "{} 枚{}送达",
                    news.landed,
                    text::tier_zh(news.tier)
                ));
            }
            if news.crashed > 0 {
                parts.push(format!("{} 枚坠毁", news.crashed));
            }
            ui.label(RichText::new(parts.join("，")).color(if news.landed == 0 {
                DANGER
            } else {
                DIM
            }));
        });
    }
    for change in &report.delta.strain_biomass {
        any = true;
        let name = session.strain_name(&change.strain_id);
        let color = session
            .strain_category(&change.strain_id)
            .map(category_color)
            .unwrap_or(INK);
        let extinct = report.extinctions.contains(&change.strain_id);
        let fresh = report.new_colonies.contains(&change.strain_id);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&name).color(color));
            if fresh {
                theme::chip(ui, "新菌落", NEON);
            }
            if extinct {
                theme::chip(ui, "灭绝", DANGER);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(trend(change.after - change.before, Some(true), 1));
                ui.label(
                    RichText::new(format!("{:.1} → {:.1}", change.before, change.after))
                        .font(display(13.0))
                        .color(INK),
                );
            });
        });
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(255, 255, 255, 12),
        );
        // 各株菌都按生态位上限这一把尺子画，彼此比得出多少；不按病毒自己的上限，它随宿主逐年变。
        let before_w = rect.width() * (change.before / BIOMASS_CAP).clamp(0.0, 1.0) as f32;
        let after_w = rect.width() * (change.after / BIOMASS_CAP).clamp(0.0, 1.0) as f32;
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(before_w, rect.height())),
            CornerRadius::same(2),
            color.gamma_multiply(0.3),
        );
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(after_w, rect.height())),
            CornerRadius::same(2),
            if extinct { DANGER } else { color },
        );
        if let Some(colony) = session.campaign.colony(&change.strain_id)
            && let Some(line) = &colony.last_report_zh
            && session.campaign.reports().last().map(|last| last.turn) == Some(report.turn)
        {
            ui.label(RichText::new(line).font(body(11.5)).color(FAINT));
        }
        ui.add_space(3.0);
    }
    if !report.applied.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, "生效的基因补丁");
        for item in &report.applied {
            let source = match &item.source {
                PatchSource::Mutation { name_zh } => format!("突变「{name_zh}」"),
                PatchSource::RemotePush => "远程推送".to_owned(),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(session.strain_name(&item.patch.target_strain_id)).color(INK),
                );
                ui.label(RichText::new(format!("「{}」", item.patch.trait_name_zh)).color(VIOLET));
                ui.label(RichText::new(source).font(body(11.5)).color(FAINT));
            });
        }
    }
    if !any {
        // 这一年既没有着陆，也没有一株活着的菌进结算（eco_sim 只结算活着的菌落）：
        // 要么还没发过，要么发过的都已经灭绝了。
        let empty = if session.campaign.colonies().is_empty() {
            "星球上还没有我们的菌。打开发射台送一批上去。"
        } else {
            "我们的菌群都已灭绝。打开发射台再送一批上去。"
        };
        ui.label(RichText::new(empty).color(FAINT));
    }
}

fn evolution(ui: &mut Ui, frame: &Frame, session: &Session, report: &YearReport) {
    theme::section(ui, "异星演化");
    if let Some(mutation) = &report.mutation {
        let fresh = session
            .mutation_reveal
            .is_some_and(|(year, at)| year == report.turn && frame.now - at < 1.5);
        mutation_card(ui, frame, session, mutation, fresh);
    } else if !report.evolution_resolved {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            spinner(ui, rect.center(), 7.0, frame.now, VIOLET);
            ui.label(
                RichText::new(format!(
                    "Jev 正在评估这一年的选择压力…… {:.0}s",
                    frame.now - session.evolution_started
                ))
                .color(VIOLET),
            );
        });
        ui.label(
            RichText::new(
                "压力够大时，AI 会为菌群写出一次突变：可能是共生、掠食、失控繁殖或寄生逃逸。",
            )
            .font(body(12.0))
            .color(FAINT),
        );
    } else if session
        .campaign
        .colonies()
        .iter()
        .any(|colony| colony.alive())
    {
        ui.label(RichText::new("风平浪静：这一年的选择压力不足以催生突变。").color(DIM));
    } else {
        ui.label(RichText::new("星球上没有活着的菌群，演化无从谈起。").color(FAINT));
    }
}

pub fn mutation_card(
    ui: &mut Ui,
    frame: &Frame,
    session: &Session,
    mutation: &MutationEvent,
    fresh: bool,
) {
    let glow = if fresh {
        let t = (frame.now * 6.0).sin() as f32 * 0.5 + 0.5;
        VIOLET.gamma_multiply(0.6 + 0.4 * t)
    } else {
        VIOLET
    };
    theme::sub_card(ui, glow, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::chip(ui, text::direction_zh(mutation.direction), VIOLET);
            ui.label(
                RichText::new(format!("「{}」", mutation.name_zh))
                    .font(bold(18.0))
                    .color(Color32::WHITE),
            );
        });
        ui.label(
            RichText::new(text::direction_blurb(mutation.direction))
                .font(body(12.0))
                .color(DIM),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("选择压力").font(body(12.0)).color(DIM));
            ui.label(
                RichText::new(format!("{:.0}%", mutation.selection_pressure * 100.0))
                    .font(display(13.0))
                    .color(INK),
            );
            ui.add_space(16.0);
            ui.label(RichText::new("生态崩溃风险").font(body(12.0)).color(DIM));
            risk_pips(ui, mutation.collapse_risk);
        });
        ui.add_space(4.0);
        ui.label(RichText::new(&mutation.description_zh).color(INK));
        for patch in &mutation.patches {
            ui.add_space(4.0);
            patch_summary(ui, session, patch);
        }
        if !mutation.patches.is_empty() {
            ui.label(
                RichText::new("补丁在下一年结算时写入菌株。")
                    .font(body(11.5))
                    .color(FAINT),
            );
        }
    });
}

fn risk_pips(ui: &mut Ui, risk: u8) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0 * 10.0, 10.0), Sense::hover());
    let painter = ui.painter();
    for index in 0..10u8 {
        let x = rect.left() + index as f32 * 10.0;
        let cell = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(7.0, 8.0));
        let on = index < risk;
        let color = if !on {
            Color32::from_rgba_unmultiplied(255, 255, 255, 18)
        } else if index >= 7 {
            DANGER
        } else if index >= 4 {
            AMBER
        } else {
            NEON
        };
        painter.rect_filled(cell, CornerRadius::same(1), color);
    }
    ui.label(
        RichText::new(format!("{risk}/10"))
            .font(display(12.5))
            .color(INK),
    );
}

pub fn patch_summary(ui: &mut Ui, session: &Session, patch: &StrainPatch) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(session.strain_name(&patch.target_strain_id)).color(INK));
        ui.label(
            RichText::new(format!("「{}」", patch.trait_name_zh))
                .font(bold(13.5))
                .color(VIOLET),
        );
    });
    ui.label(
        RichText::new(&patch.mechanism_zh)
            .font(body(12.0))
            .color(DIM),
    );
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
            .font(body(11.5))
            .color(AMBER),
    );
}

// ───────────────────────── 结局 ─────────────────────────

/// 没能达标时的尾声：按星球最后的样子和还活着的菌群写一句，和画面上的冰盖对得上。
fn epilogue(session: &Session) -> &'static str {
    let planet = session.campaign.planet();
    let start_temp = session
        .campaign
        .history()
        .first()
        .map_or(planet.temp_c, |first| first.temp_c);
    let alive = session
        .campaign
        .colonies()
        .iter()
        .any(|colony| colony.alive());
    let frozen = planet.temp_c <= eco_sim::atmosphere::ICEBALL_TEMP_C;
    // 比开局冷了一截：画面上的冰帽已经明显往赤道推。
    let icing = planet.temp_c <= start_temp - 8.0;
    // 一枚火箭也没发过，就没有“送去的菌群”可说。
    let sent = !session.campaign.launches().is_empty();
    match (frozen, icing, alive, sent) {
        (true, _, true, _) => "Rust-1 冻成了一颗冰球，但冰层下还有你的菌群在呼吸。",
        (true, _, false, _) => "Rust-1 冻成了一颗冰球，冰层下再没有活物。",
        (false, true, true, _) => "Rust-1 的冰盖一路向赤道推进，你留下的菌群还在冰缘坚持。",
        (false, true, false, true) => "Rust-1 的冰盖一路向赤道推进，你送去的菌群一株也没能留下。",
        (false, true, false, false) => "Rust-1 的冰盖一路向赤道推进，而你一株菌也没有送上去。",
        (false, false, true, _) => "Rust-1 仍是一颗锈色的星球，但你留下的菌群还在那里。",
        (false, false, false, true) => "Rust-1 仍是一颗锈色的星球，你送去的菌群一株也没能留下。",
        (false, false, false, false) => "Rust-1 仍是一颗锈色的星球，你一株菌也没有送上去。",
    }
}

pub fn draw_ending(frame: &Frame, game: &mut Game) {
    let Some(session) = game.session.as_mut() else {
        return;
    };
    let Phase::Ended(ending) = session.campaign.phase() else {
        session.modal = Modal::None;
        return;
    };
    // 活到最后的菌群、补丁、突变越多，“留在星球上的生命”越长：曲线和两栏统计放进滚动区，
    // 标题导语和底部按钮留在外面，否则结局比屏幕高时“再来一局”这一行会被裁到屏幕外。
    let mut choice = None;
    egui::Modal::new(Id::new("ending"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(170))
        .show(frame.ctx, |ui| {
            ui.set_width(860.0);
            let top = ui.cursor().top();
            let (title, english, color, lead) = match ending {
                Ending::Terraformed { turn, habitability } => (
                    "Rust-1 苏醒了",
                    "TERRAFORMED",
                    NEON,
                    format!(
                        "第 {turn} 年，宜居指数 {habitability:.1} 越过 {HABITABILITY_WIN_THRESHOLD:.0} 的胜利线。\
                         锈色荒原上第一次有了能呼吸的空气，移民船可以启航了。"
                    ),
                ),
                Ending::Deadline {
                    habitability,
                    best_habitability,
                } => (
                    "项目期满",
                    "WINDOW CLOSED",
                    AMBER,
                    format!(
                        "{} 年过去，宜居指数停在 {:.1}（最高 {:.1}），没能越过 {HABITABILITY_WIN_THRESHOLD:.0}。{}",
                        session.campaign.total_turns(),
                        shown_habitability(habitability),
                        shown_habitability(best_habitability),
                        epilogue(session),
                    ),
                ),
            };
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(english).font(display(15.0)).color(color));
                ui.label(RichText::new(title).font(bold(36.0)).color(Color32::WHITE));
                ui.add_space(4.0);
                ui.label(RichText::new(lead).color(INK));
            });
            ui.add_space(10.0);
            // 滚动区下面是一个行距、空当和按钮行（按钮是这一行里最高的）。
            let gap = 14.0;
            let button = 40.0;
            let body_max =
                theme::modal_body_max(ui, top, ui.spacing().item_spacing.y + gap + button);
            // 弹出来时从顶上的宜居指数曲线看起。
            theme::body_scroll(theme::just_opened(ui))
                .id_salt("ending_body")
                .max_height(body_max)
                // 弹窗（Area）只给内容上一帧的大小；不设下限滚动区会一直卡在首帧的高度。
                .min_scrolled_height(body_max)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    // 曲线的悬停读数也是一位小数，和导语一样不能把没过线的值写成胜利线。
                    let history: Vec<f64> = session
                        .campaign
                        .history()
                        .iter()
                        .map(|planet| shown_habitability(planet.habitability))
                        .collect();
                    let chart = Chart {
                        series: vec![Series {
                            name: "宜居指数",
                            color,
                            values: &history,
                            threshold: None,
                        }],
                        y_range: (0.0, 100.0),
                        band: None,
                        threshold: Some(HABITABILITY_WIN_THRESHOLD),
                        unit: "",
                    };
                    let size = vec2(ui.available_width(), 170.0);
                    line_chart(ui, size, &chart, session.campaign.total_turns());
                    ui.add_space(10.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(400.0);
                            stats(ui, session);
                        });
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.set_width(400.0);
                            legacy(ui, session);
                        });
                    });
                });
            ui.add_space(gap);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("种子 {} · {}", session.campaign.seed(), session.backend.label()))
                        .font(body(11.5))
                        .color(FAINT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if neon_button(ui, "再来一局", NEON, true, vec2(150.0, button)).clicked() {
                        choice = Some(EndingChoice::Restart);
                    }
                    if neon_button(ui, "返回标题", DIM, true, vec2(130.0, button)).clicked() {
                        choice = Some(EndingChoice::Title);
                    }
                    if tab_button(ui, "留下来看看", false, CYAN).clicked() {
                        choice = Some(EndingChoice::Stay);
                    }
                });
            });
        });
    match choice {
        Some(EndingChoice::Stay) => session.modal = Modal::None,
        Some(EndingChoice::Title) => game.back_to_title(),
        Some(EndingChoice::Restart) => {
            let backend = session.backend;
            game.setup.backend = backend;
            game.setup.seed_text = random_seed().to_string();
            game.start_campaign();
        }
        None => {}
    }
}

enum EndingChoice {
    Stay,
    Title,
    Restart,
}

fn stats(ui: &mut Ui, session: &Session) {
    let stats = session.campaign.stats();
    theme::section(ui, "战役统计");
    let rows = [
        (
            "发射",
            format!("探针 {} · 方舟 {}", stats.probes, stats.arks),
        ),
        ("坠毁", format!("{}", stats.crashes)),
        ("登记设计", format!("{}", stats.designs)),
        (
            "基因魔改",
            format!(
                "{} 次（成功 {} · 驳回 {}）",
                stats.syntheses, stats.synthesized, stats.rejected
            ),
        ),
        ("异星突变", format!("{}", stats.mutations)),
        ("灭绝", format!("{}", stats.extinctions)),
        (
            "最高宜居指数",
            format!(
                "{:.1}（第 {} 年）",
                shown_habitability(stats.best_habitability),
                stats.best_turn
            ),
        ),
    ];
    egui::Grid::new("ending_stats")
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (key, value) in rows {
                ui.label(RichText::new(key).color(DIM));
                ui.label(RichText::new(value).color(INK));
                ui.end_row();
            }
        });
}

fn legacy(ui: &mut Ui, session: &Session) {
    theme::section(ui, "留在星球上的生命");
    let alive: Vec<_> = session
        .campaign
        .colonies()
        .iter()
        .filter(|colony| colony.alive())
        .collect();
    if alive.is_empty() {
        ui.label(RichText::new("没有菌群活到最后。").color(FAINT));
    }
    for colony in alive {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&colony.spec.name).color(category_color(colony.spec.category)));
            ui.label(
                RichText::new(text::category_zh(colony.spec.category))
                    .font(body(11.5))
                    .color(FAINT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.1}", colony.spec.biomass))
                        .font(display(13.0))
                        .color(INK),
                );
            });
        });
        for patch in &colony.patches {
            ui.label(
                RichText::new(format!("  · 「{}」", patch.trait_name_zh))
                    .font(body(11.5))
                    .color(VIOLET),
            );
        }
    }
    let mutations = session.campaign.mutations();
    if !mutations.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, "这颗星球上诞生过的突变");
        ui.horizontal_wrapped(|ui| {
            for mutation in mutations {
                theme::chip(
                    ui,
                    &format!("第{}年 {}", mutation.turn, mutation.name_zh),
                    VIOLET,
                )
                .on_hover_text(&mutation.description_zh);
            }
        });
    }
}
