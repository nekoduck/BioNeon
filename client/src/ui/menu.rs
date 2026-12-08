//! 暂停菜单与设置。

use bevy_egui::egui::{self, Align, Color32, Id, Layout, RichText, Slider, Ui, vec2};

use super::{Frame, UI_SCALE_MAX, UI_SCALE_MIN, fit_zoom};
use crate::session::{Backend, Game, Modal};
use crate::theme::{self, body, bold, display, modal_frame, neon_button, palette::*, tab_button};

pub fn draw_menu(frame: &Frame, game: &mut Game) {
    // 设置从这里打开：开着时菜单先不画，关掉设置（完成、Esc、点背景）再回来。`modal` 一直是 Menu，
    // 这一局照样停着。两个窗口一起画时 egui 按上一帧的先后叠放，点“设置”的按下和松开落在同一帧
    // （触摸板轻点、帧率低时快点）时两个都要置顶，就沿用旧的先后：设置窗口在标题画面开过、排在菜单
    // 底下，就一直压在菜单下面，滑块和勾选框点不到，菜单反倒还能点。
    if game.settings_open {
        return;
    }
    // 二次确认记在这一局上，不记在 egui 的临时内存里：按 Esc 关菜单不经过这里，
    // 由 `play` 在菜单关着的每一帧清掉；放弃本局或新开一局时它跟着旧的一局一起扔掉。
    let mut confirm = game
        .session
        .as_ref()
        .is_some_and(|session| session.confirm_abandon);
    let mut action = None;
    let response = egui::Modal::new(Id::new("pause_menu"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(150))
        .show(frame.ctx, |ui| {
            ui.set_width(360.0);
            let top = ui.cursor().top();
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("PAUSED").font(display(13.0)).color(FAINT));
                ui.label(RichText::new("指挥中心待机").font(bold(24.0)).color(INK));
                if let Some(session) = &game.session {
                    ui.label(
                        RichText::new(format!(
                            "第 {} 年 · 种子 {} · {}",
                            session.campaign.turn().min(session.campaign.total_turns()),
                            session.campaign.seed(),
                            session.backend.label()
                        ))
                        .font(body(12.0))
                        .color(DIM),
                    );
                }
                ui.add_space(14.0);
                let size = vec2(260.0, 40.0);
                if neon_button(ui, "继续", NEON, true, size).clicked() {
                    action = Some(MenuAction::Resume);
                }
                ui.add_space(6.0);
                if neon_button(ui, "设置", CYAN, true, size).clicked() {
                    action = Some(MenuAction::Settings);
                }
                ui.add_space(6.0);
                let title_label = if confirm {
                    "确认放弃本局？"
                } else {
                    "返回标题"
                };
                if neon_button(
                    ui,
                    title_label,
                    if confirm { DANGER } else { DIM },
                    true,
                    size,
                )
                .clicked()
                {
                    action = Some(MenuAction::Title);
                }
                if confirm {
                    ui.label(
                        RichText::new("本局进度不会保存。再点一次确认。")
                            .font(body(12.0))
                            .color(DANGER),
                    );
                }
                ui.add_space(6.0);
                if neon_button(ui, "退出游戏", DIM, true, size).clicked() {
                    action = Some(MenuAction::Quit);
                }
                ui.add_space(14.0);
                // 快捷键表排在最后：量出上面这一帧实际排了多高（确认提示那一行也算上），剩下的才留给它，
                // 整个菜单才和别的弹窗一样留在屏幕里（见 theme::modal_body_max）。
                shortcut_sheet(ui, theme::modal_body_max(ui, top, 0.0));
            });
        });
    if response.backdrop_response.clicked() {
        action = action.or(Some(MenuAction::Resume));
    }
    match action {
        Some(MenuAction::Resume) => {
            confirm = false;
            if let Some(session) = game.session.as_mut() {
                session.modal = Modal::None;
            }
        }
        Some(MenuAction::Settings) => game.settings_open = true,
        Some(MenuAction::Title) => {
            if confirm {
                confirm = false;
                game.back_to_title();
            } else {
                confirm = true;
            }
        }
        Some(MenuAction::Quit) => game.exit_requested = true,
        None => {}
    }
    if let Some(session) = game.session.as_mut() {
        session.confirm_abandon = confirm;
    }
}

enum MenuAction {
    Resume,
    Settings,
    Title,
    Quit,
}

/// 快捷键表的行距。
const SHORTCUT_ROW_GAP: f32 = 3.0;
/// 快捷键表收紧时的行高，比表里一行字（12 号正文约 17.4）略高：表里只有字，
/// 不必按可交互部件的高度（interact_size.y）留行。
const SHORTCUT_ROW_TIGHT: f32 = 20.0;

/// `room`：菜单排到这张表时还剩的高度，按 [`theme::modal_body_max`] 算。
fn shortcut_sheet(ui: &mut Ui, room: f32) {
    let rows = [
        ("空格", "推进一年 / 关闭年报"),
        ("G", "基因工坊"),
        ("L", "发射台"),
        ("A", "星球档案"),
        ("1 ~ 4", "切换图层：地表 / 温度 / 生命 / 毒素"),
        ("拖动 · 滚轮", "转动星球 · 缩放"),
        ("Esc", "暂停 / 关闭窗口"),
    ];
    // 照常每行按 egui 默认的可交互部件高度留，排得松一些。界面最矮时（ui::MIN_SCREEN）这样排，菜单贴着
    // 窗口上下边；点过一次“返回标题”多出确认提示那一行，就比屏幕还高，egui 让它居中、上下两头一起裁掉。
    // 剩的地方不够时把行收紧。只看上面排了多高和屏幕多高，不看这张表自己，收紧了下一帧也不会又放开。
    let roomy = ui.spacing().interact_size.y;
    let count = rows.len() as f32;
    let natural = count * roomy + (count - 1.0) * SHORTCUT_ROW_GAP;
    let row_height = if natural <= room {
        roomy
    } else {
        SHORTCUT_ROW_TIGHT
    };
    egui::Grid::new("shortcut_sheet")
        .num_columns(2)
        .spacing([14.0, SHORTCUT_ROW_GAP])
        .min_row_height(row_height)
        .show(ui, |ui| {
            for (key, action) in rows {
                ui.label(RichText::new(key).font(display(12.5)).color(CYAN));
                ui.label(RichText::new(action).font(body(12.0)).color(DIM));
                ui.end_row();
            }
        });
}

pub fn draw_settings(frame: &Frame, game: &mut Game) {
    let mut close = false;
    let response = egui::Modal::new(Id::new("settings"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(120))
        .show(frame.ctx, |ui| {
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("设置").font(bold(22.0)).color(INK));
                ui.label(RichText::new("SETTINGS").font(display(12.5)).color(FAINT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if tab_button(ui, "完成", false, NEON).clicked() {
                        close = true;
                    }
                });
            });
            ui.separator();
            let settings = &mut game.settings;
            ui.horizontal(|ui| {
                ui.label(RichText::new("界面缩放").color(INK));
                ui.spacing_mut().slider_width = 220.0;
                ui.add(
                    Slider::new(&mut settings.ui_scale, UI_SCALE_MIN..=UI_SCALE_MAX)
                        .step_by(0.05)
                        .custom_formatter(|value, _| format!("{:.0}%", value * 100.0))
                        .custom_parser(|text| {
                            text.trim()
                                .trim_end_matches('%')
                                .parse::<f64>()
                                .ok()
                                .map(|v| v / 100.0)
                        }),
                );
            });
            // 窗口小到按选的缩放排不下时，实际缩放被压低，滑块上还是玩家选的值：说一声实际是多少。
            // 按显示出来的百分数比，免得写出一个和滑块一样的数。
            let actual = fit_zoom(frame.ctx, settings.ui_scale);
            if (actual * 100.0).round() < (settings.ui_scale * 100.0).round() {
                ui.label(
                    RichText::new(format!("窗口较小，界面实际缩放 {:.0}%", actual * 100.0))
                        .font(body(11.5))
                        .color(FAINT),
                );
            }
            ui.add_space(4.0);
            ui.checkbox(&mut settings.yearly_report, "每年结算后弹出年度简报");
            ui.label(
                RichText::new("关掉后（以及自动推进时）只在灭绝或突变时弹出，结局画面照常弹出。")
                    .font(body(11.5))
                    .color(FAINT),
            );
            ui.checkbox(&mut settings.hints, "显示参谋提示");
            ui.checkbox(&mut settings.rotate, "指挥中心里星球缓慢自转");
            ui.add_space(10.0);
            ui.label(RichText::new("实时 AI").font(bold(14.0)).color(INK));
            let keys = &game.live_keys;
            for (name, present, role) in [
                ("JEV_KEY", keys.jev, "Jev 裁判：魔改打分、选择压力评估"),
                ("CLAUDE_KEY", keys.claude, "整理脑洞、写性状补丁与突变"),
                (
                    "DPSK_KEY",
                    keys.deepseek,
                    "可选：Claude 拒答时由 DeepSeek 兜底",
                ),
            ] {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if present { "●" } else { "○" }).color(if present {
                            NEON
                        } else {
                            FAINT
                        }),
                    );
                    ui.label(RichText::new(name).font(display(12.5)).color(INK));
                    ui.label(RichText::new(role).font(body(12.0)).color(DIM));
                });
            }
            let current = game.session.as_ref().map(|session| session.backend);
            ui.label(
                RichText::new(match current {
                    Some(Backend::Live) => "本局使用实时 AI。",
                    Some(Backend::Scripted) => "本局使用剧本 AI（离线，结果固定可复现）。",
                    None => "开局时在标题画面选择 AI 后端。",
                })
                .font(body(12.0))
                .color(FAINT),
            );
        });
    if close || response.should_close() {
        game.settings_open = false;
    }
}
