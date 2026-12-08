//! 标题画面、开局设置与任务简报。

use bevy_egui::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, pos2, vec2,
};
use contracts::{HABITABILITY_WIN_THRESHOLD, MVP_TOTAL_TURNS, PlanetSnapshot};
use eco_sim::atmosphere::ICEBALL_TEMP_C;
use eco_sim::ecology::ATP_BUDGET;
use eco_sim::genes::CHASSIS;
use eco_sim::planet::habitability_checklist;

use super::{Frame, fresh_press};
use crate::session::{Backend, Game, Screen, random_seed};
use crate::theme::{self, body, bold, display, modal_frame, neon_button, palette::*};

/// 标题区离窗口顶边至少留的空。
const EDGE: f32 = 16.0;
/// 标题区离窗口底边至少留的空：让开左下角那行字体署名。
const FOOT: f32 = 40.0;

pub fn draw_title(frame: &Frame, game: &mut Game) {
    let screen = frame.ctx.content_rect();
    let left = screen.left() + screen.width() * 0.07;
    // 整块标题约 300 高，开局面板约 370 高。窗口矮或界面放大到两者摞不下时，打开面板就先收起标题，
    // 让面板完整露出来；再矮就只有面板中间那段滚动，启动 / 返回 一行总在屏幕里。
    let compact = game.setup.open && screen.height() < 300.0 + 370.0 + EDGE + FOOT;
    // 平时从屏幕 20% 高处往下排；照上一帧量出的高度（这一帧还没排）会压住底下的署名时就往上提，
    // 最多提到离顶边 EDGE。
    let block = Id::new("title_block");
    let height = frame
        .ctx
        .memory(|mem| mem.area_rect(block))
        .map_or(0.0, |rect| rect.height());
    let top = screen.top()
        + (screen.height() * 0.2)
            .min(screen.height() - FOOT - height)
            .max(EDGE);
    // 排界面之前看一眼键盘焦点（还是上一帧的）：焦点在种子输入框或某个按钮上时回车归它
    // （输入框确认输入、按钮当作点击），这里就不拿回车去启动。
    let focused = frame.ctx.egui_wants_keyboard_input();

    egui::Area::new(block)
        .fixed_pos(pos2(left, top))
        .order(Order::Middle)
        .movable(false)
        .show(frame.ctx, |ui| {
            ui.set_width(560.0);
            let start = ui.cursor().top();
            if !compact {
                ui.label(
                    RichText::new("RUST-1  TERRAFORMING  PROGRAM")
                        .font(display(14.0))
                        .color(FAINT)
                        .extra_letter_spacing(3.0),
                );
                ui.add_space(6.0);
                let title = ui.label(
                    RichText::new("创世菌株")
                        .font(bold(76.0))
                        .color(Color32::WHITE),
                );
                let rect = title.rect;
                let glow = (frame.now * 1.3).sin() as f32 * 0.5 + 0.5;
                ui.painter().line_segment(
                    [
                        pos2(rect.left(), rect.bottom() + 2.0),
                        pos2(rect.left() + 260.0, rect.bottom() + 2.0),
                    ],
                    Stroke::new(3.0, NEON.gamma_multiply(0.6 + 0.4 * glow)),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("GENESIS  STRAIN")
                        .font(display(24.0))
                        .color(NEON)
                        .extra_letter_spacing(4.0),
                );
                ui.add_space(14.0);
                ui.label(
                    RichText::new(format!(
                        "{MVP_TOTAL_TURNS} 年，把一颗锈红色的死星改造成人类的第二个家园。"
                    ))
                    .font(body(17.0))
                    .color(DIM),
                );
                ui.label(
                    RichText::new("设计微生物，投放到星球上，看它们如何改写大气、土壤与彼此。")
                        .font(body(15.0))
                        .color(FAINT),
                );
                ui.add_space(34.0);
            }

            if game.setup.open {
                // 面板最多占多高：屏幕去掉上下留白，再去掉上面已经排下的标题。
                let room = screen.height() - EDGE - FOOT - (ui.cursor().top() - start);
                setup_panel(ui, game, room);
            } else {
                if neon_button(ui, "开始新战役", NEON, true, vec2(260.0, 48.0)).clicked() {
                    game.setup.open = true;
                }
                ui.add_space(10.0);
                if neon_button(ui, "设置", CYAN, true, vec2(260.0, 40.0)).clicked() {
                    game.settings_open = true;
                }
                ui.add_space(10.0);
                if neon_button(ui, "退出", DIM, true, vec2(260.0, 40.0)).clicked() {
                    game.exit_requested = true;
                }
            }
        });

    egui::Area::new(Id::new("title_footer"))
        .anchor(Align2::LEFT_BOTTOM, vec2(left - screen.left(), -18.0))
        .order(Order::Middle)
        .movable(false)
        .interactable(false)
        .show(frame.ctx, |ui| {
            ui.label(
                RichText::new("阶段四 · 客户端预览    字体：Noto Sans SC、Chakra Petch（SIL Open Font License 1.1）")
                    .font(body(11.5))
                    .color(FAINT),
            );
        });

    // 面板开着时回车 = 启动、Esc = 返回：按钮万一被挤出屏幕，键盘也走得出去。
    // 指挥中心的快捷键只在游戏里生效，这里自己接。
    if game.setup.open && !game.settings_open && !focused {
        let pressed = |key: egui::Key| fresh_press(frame.ctx, key);
        if pressed(egui::Key::Enter) {
            game.start_campaign();
        } else if pressed(egui::Key::Escape) {
            game.setup.open = false;
        }
    }
}

/// `room`：面板最多能占的高度。
fn setup_panel(ui: &mut egui::Ui, game: &mut Game, room: f32) {
    let top = ui.cursor().top();
    let gap = 16.0;
    let button = 42.0;
    modal_frame().show(ui, |ui| {
        ui.set_width(500.0);
        ui.label(RichText::new("新战役").font(bold(20.0)).color(INK));
        ui.add_space(8.0);
        // 种子和 AI 引擎两节放进滚动区，启动 / 返回 一行留在外面：放不下时只有中间这段滚动。
        // 滚动区下面还有一个行距、空当、按钮和面板的下边框。
        let below =
            ui.spacing().item_spacing.y + gap + button + modal_frame().total_margin().bottom;
        let body_max = (room - (ui.cursor().top() - top) - below).max(80.0);
        ScrollArea::vertical()
            .id_salt("setup_body")
            .max_height(body_max)
            // 标题区（Area）只给内容上一帧的大小；不设下限滚动区会一直卡在首帧的高度。
            .min_scrolled_height(body_max)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                theme::section(ui, "星球种子");
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut game.setup.seed_text)
                            .desired_width(200.0)
                            .font(display(16.0)),
                    );
                    if theme::tab_button(ui, "随机", false, CYAN).clicked() {
                        game.setup.seed_text = random_seed().to_string();
                    }
                    ui.label(
                        RichText::new("同一个种子，探针坠毁的运气相同")
                            .font(body(12.0))
                            .color(FAINT),
                    );
                });
                ui.add_space(10.0);
                theme::section(ui, "AI 引擎（基因工坊与异星演化）");
                let keys = game.live_keys;
                ui.horizontal(|ui| {
                    backend_card(
                        ui,
                        game,
                        Backend::Scripted,
                        "剧本 AI",
                        "离线可玩，结果固定。\n魔改与突变来自内置剧本。",
                        true,
                    );
                    let mut missing = Vec::new();
                    if !keys.jev {
                        missing.push("JEV_KEY");
                    }
                    if !keys.claude {
                        missing.push("CLAUDE_KEY");
                    }
                    let note = if missing.is_empty() {
                        if keys.deepseek {
                            "Jev 裁判 + Claude 即兴创作，\nDeepSeek 兜底。\n每次调用约 1~10 秒。"
                                .to_owned()
                        } else {
                            "Jev 裁判 + Claude 即兴创作。\n每次调用约 1~10 秒。".to_owned()
                        }
                    } else {
                        format!("需要环境变量 {}。", missing.join("、"))
                    };
                    backend_card(ui, game, Backend::Live, "实时 AI", &note, keys.ready());
                });
            });
        ui.add_space(gap);
        ui.horizontal(|ui| {
            if neon_button(ui, "启动  ▶", NEON, true, vec2(180.0, button)).clicked() {
                game.start_campaign();
            }
            ui.add_space(8.0);
            if neon_button(ui, "返回", DIM, true, vec2(110.0, button)).clicked() {
                game.setup.open = false;
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("回车 启动 · Esc 返回")
                    .font(body(11.5))
                    .color(FAINT),
            );
        });
    });
}

fn backend_card(
    ui: &mut egui::Ui,
    game: &mut Game,
    backend: Backend,
    title: &str,
    note: &str,
    available: bool,
) {
    let selected = game.setup.backend == backend;
    let size = vec2(226.0, 108.0);
    let (rect, response) = ui.allocate_exact_size(
        size,
        if available {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let accent = if backend == Backend::Live {
        VIOLET
    } else {
        CYAN
    };
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() && available,
        0.1,
    );
    let fill = if selected {
        accent.gamma_multiply(0.16)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, (6.0 + 10.0 * hover) as u8)
    };
    let stroke = if selected {
        Stroke::new(1.5, accent)
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30))
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(6),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let title_color = if available { INK } else { FAINT };
    painter.text(
        rect.min + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        title,
        bold(16.0),
        title_color,
    );
    if selected {
        painter.circle_filled(rect.right_top() + vec2(-16.0, 18.0), 5.0, accent);
    }
    let galley = painter.layout(
        note.to_owned(),
        body(12.0),
        if available { DIM } else { AMBER },
        size.x - 28.0,
    );
    painter.galley(rect.min + vec2(14.0, 40.0), galley, DIM);
    if response.clicked() && available {
        game.setup.backend = backend;
    }
}

pub fn draw_briefing(frame: &Frame, game: &mut Game) {
    let Some(session) = game.session.as_ref() else {
        game.screen = Screen::Title;
        return;
    };
    let backend_note = session.backend_note.clone();
    let backend = session.backend;
    let seed = session.campaign.seed();
    let total = session.campaign.total_turns();
    let start = session.campaign.planet().clone();
    // 简报正文放进滚动区，标题行和按钮行留在外面：界面放大或窗口矮时只有正文滚动，
    // “进入指挥中心”总在屏幕里。
    let mut enter = false;
    let mut back = false;
    egui::Modal::new(Id::new("briefing"))
        .frame(modal_frame())
        .backdrop_color(Color32::from_black_alpha(90))
        .show(frame.ctx, |ui| {
            ui.set_width(860.0);
            let top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.label(RichText::new("任务简报").font(bold(24.0)).color(INK));
                ui.label(RichText::new("MISSION BRIEFING").font(display(13.0)).color(FAINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::chip(ui, &format!("种子 {seed}"), DIM);
                    theme::chip(ui, backend.label(), if backend == Backend::Live { VIOLET } else { CYAN });
                });
            });
            ui.add_space(6.0);
            // 滚动区下面是一个行距、空当和按钮行。
            let gap = 14.0;
            let button = 44.0;
            let body_max =
                theme::modal_body_max(ui, top, ui.spacing().item_spacing.y + gap + button);
            // 每一局只看这一次：从顶上的目标那句看起。
            theme::body_scroll(theme::just_opened(ui))
                .id_salt("briefing_body")
                .max_height(body_max)
                // 弹窗（Area）只给内容上一帧的大小；不设下限滚动区会一直卡在首帧的高度。
                .min_scrolled_height(body_max)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "目标：在 {total} 年内把 Rust-1 的宜居指数提升到 {HABITABILITY_WIN_THRESHOLD:.0}。\
                             每一年你可以设计菌株、发射火箭、请 AI 魔改基因，然后推进一年，看物理与生态如何回应。"
                        ))
                        .font(body(15.0))
                        .color(INK),
                    );
                    ui.add_space(10.0);
                    ui.columns(2, |columns| {
                        start_table(&mut columns[0], &start);
                        steps(&mut columns[1]);
                    });
                    ui.add_space(8.0);
                    theme::section(ui, "关键机制");
                    for line in [
                        format!(
                            "甲烷是星球的暖气；产氧的菌会让氧气烧掉甲烷，气温随之下滑，\
                             跌到 {ICEBALL_TEMP_C:.0}°C 就成了冰球。"
                        ),
                        radiation_note(&start),
                        format!(
                            "每株菌的 ATP 预算是 {ATP_BUDGET:.0}。基因越多能耗越高，超支的菌一年内会大批饿死。"
                        ),
                        "本土的厌氧菌会挤占外来的细菌和真菌（真菌最怕它）。方舟自带营养基质，着陆当年不受影响。"
                            .to_owned(),
                    ] {
                        ui.label(RichText::new(format!("◆ {line}")).font(body(13.5)).color(DIM));
                    }
                    if let Some(note) = &backend_note {
                        ui.add_space(6.0);
                        ui.label(RichText::new(note).color(AMBER));
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("预览版：地球端（资金、舆论、听证会）尚未接入，发射暂不计成本。")
                            .font(body(12.0))
                            .color(FAINT),
                    );
                });
            ui.add_space(gap);
            ui.horizontal(|ui| {
                if neon_button(ui, "进入指挥中心  ▶", NEON, true, vec2(220.0, button)).clicked() {
                    enter = true;
                }
                ui.add_space(8.0);
                if neon_button(ui, "返回标题", DIM, true, vec2(130.0, button)).clicked() {
                    back = true;
                }
            });
        });
    if enter || fresh_press(frame.ctx, egui::Key::Enter) {
        game.screen = Screen::Playing;
    } else if back {
        game.back_to_title();
    }
}

fn start_table(ui: &mut egui::Ui, planet: &PlanetSnapshot) {
    theme::section(ui, "Rust-1 开局状态");
    egui::Grid::new("start_table")
        .num_columns(3)
        .spacing([18.0, 5.0])
        .show(ui, |ui| {
            ui.label(RichText::new("指标").color(FAINT));
            ui.label(RichText::new("现在").color(FAINT));
            ui.label(RichText::new("目标").color(FAINT));
            ui.end_row();
            for item in habitability_checklist(planet) {
                ui.label(
                    RichText::new(format!("{}（权重 {:.0}）", item.name_zh, item.weight))
                        .color(INK),
                );
                ui.label(
                    RichText::new(format!("{:.1}", item.value))
                        .font(display(15.0))
                        .color(RUST),
                );
                ui.label(RichText::new(item.target_zh).color(NEON));
                ui.end_row();
            }
            ui.label(RichText::new("甲烷").color(DIM));
            ui.label(
                RichText::new(format!("{:.1}%", planet.ch4_pct))
                    .font(display(15.0))
                    .color(DIM),
            );
            ui.label(RichText::new("（温室气体）").color(FAINT));
            ui.end_row();
            ui.label(RichText::new("本土菌").color(DIM));
            ui.label(
                RichText::new(format!("{:.1}", planet.native_biomass))
                    .font(display(15.0))
                    .color(DIM),
            );
            ui.label(RichText::new("（竞争者）").color(FAINT));
            ui.end_row();
        });
    ui.label(
        RichText::new(format!(
            "宜居指数 {:.1} / {HABITABILITY_WIN_THRESHOLD:.0}",
            planet.habitability
        ))
        .font(bold(15.0))
        .color(AMBER),
    );
}

/// 关键机制里讲辐射的一条。开局辐射、底盘的抗辐射阈值和扛不扛得住都按内核的数现算：
/// 菌株的抗辐射阈值低于地表辐射就会受损。
fn radiation_note(start: &PlanetSnapshot) -> String {
    let radiation = start.radiation_idx;
    let resist = CHASSIS.map(|chassis| chassis.radiation_resist);
    let low = resist.into_iter().fold(f64::INFINITY, f64::min);
    let threshold = if resist.into_iter().all(|value| value == low) {
        format!("{} 种底盘的抗辐射阈值都是 {low:.0}", CHASSIS.len())
    } else {
        format!("底盘的抗辐射阈值最低是 {low:.0}")
    };
    let verdict = if low > radiation {
        "扛得住"
    } else if low == radiation {
        "刚好扛住"
    } else {
        "扛不住"
    };
    format!("开局辐射约 {radiation:.0}，{threshold}，{verdict}；氧气积累出臭氧层后辐射才会下降。")
}

fn steps(ui: &mut egui::Ui) {
    theme::section(ui, "每一年你能做的事");
    for (index, (title, detail)) in [
        ("基因工坊", "选底盘（细菌 / 真菌 / 病毒）+ 预设基因组装菌株；也可以写一句脑洞让 AI 合成自定义性状，裁判会驳回许愿式的无敌词条。"),
        ("发射台", "用探针或方舟把设计送上星球，着陆结果在这一年结算时揭晓。"),
        ("推进一年", "仿真按物理规则结算：菌群改写大气与地表，宜居指数随之变化。"),
        ("异星演化", "每年末菌群可能突变：共生、掠食、失控繁殖、寄生逃逸。突变补丁下一年生效。"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(format!("{}", index + 1)).font(display(22.0)).color(NEON));
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(bold(14.5)).color(INK));
                ui.label(RichText::new(detail).font(body(12.5)).color(DIM));
            });
        });
        ui.add_space(4.0);
    }
}
