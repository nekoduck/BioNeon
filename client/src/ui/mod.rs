//! 界面：egui 绘制的全部画面。
//!
//! 布局借鉴《瘟疫公司》一类策略游戏的做法：星球是主角、铺满全屏，
//! 四周是半透明的 HUD 卡片（顶部目标进度、左侧星球体征、右侧在轨菌群、底部新闻条与操作），
//! 关键事件以气泡浮在星球上、点开看详情；回合末有过场和年报。

mod archive;
mod hud;
mod launch;
mod menu;
mod report;
mod title;
mod workshop;

use std::f32::consts::TAU;

use bevy::prelude::*;
use bevy_egui::EguiContexts;
use bevy_egui::egui::{self, Key, Pos2, pos2};

use crate::scene::{MainCamera, OrbitCamera, PLANET_RADIUS, PlanetClock};
use crate::session::{Game, Modal, Screen, Session, Tone};
use crate::theme;
use crate::visual::{Layer, PlanetView};

/// 设置里界面缩放滑块的范围。
pub const UI_SCALE_MIN: f32 = 0.8;
pub const UI_SCALE_MAX: f32 = 1.6;
/// 布局的设计下限（egui 点）：默认的 1600×900 窗口开到滑块最大的 160% 时正好这么大，
/// HUD、暂停菜单和各个弹窗都按不小于它排。再小的话 HUD 各块互相压住，暂停菜单冒出窗口，
/// 所以窗口小到按玩家选的缩放排不下它时，压低实际缩放（见 [`fit_zoom`]）。
pub const MIN_SCREEN: Vec2 = Vec2::new(1000.0, 562.5);

pub fn setup_style(mut contexts: EguiContexts) -> Result {
    theme::install(contexts.ctx_mut()?);
    Ok(())
}

/// 实际用的界面缩放：玩家选的缩放，但界面不能因此小过 [`MIN_SCREEN`]。设置里存的还是玩家选的值，
/// 窗口放大后自动回到它。
pub fn fit_zoom(ctx: &egui::Context, ui_scale: f32) -> f32 {
    // 窗口在缩放 1 时有多少点：这一帧的界面尺寸乘这一帧生效的缩放。新设的缩放下一帧才生效，
    // 生效前尺寸和 zoom_factor() 都还是旧的，乘出来照样是窗口大小，所以压出来的值不会一帧一跳。
    let window = ctx.content_rect().size() * ctx.zoom_factor();
    ui_scale
        .min(window.x / MIN_SCREEN.x)
        .min(window.y / MIN_SCREEN.y)
}

/// 把界面状态同步到场景：自转开关、相机构图、过场开始时的镜头转向。
pub fn sync_scene(
    mut game: ResMut<Game>,
    mut clock: ResMut<PlanetClock>,
    mut orbit: ResMut<OrbitCamera>,
    mut last_screen: Local<Option<Screen>>,
) {
    let game = &mut *game;
    clock.rotating = game.settings.rotate || game.screen != Screen::Playing;
    let entered = *last_screen != Some(game.screen);
    *last_screen = Some(game.screen);
    match game.screen {
        Screen::Title => {
            orbit.goal_shift = Vec2::new(-1.2, 0.05);
            // 拖动转过的圈数一直累积在 yaw 里：转回离现在最近的整圈，构图和 0 一样；
            // 直接设 0 的话，回到标题时镜头会把玩家转过的每一圈都倒着转一遍。
            orbit.goal_yaw = (orbit.yaw / TAU).round() * TAU;
            orbit.interactive = false;
            orbit.goal_distance = 4.4;
            orbit.goal_pitch = 0.18;
        }
        Screen::Briefing => {
            orbit.goal_shift = Vec2::new(0.0, 0.0);
            orbit.interactive = false;
            orbit.goal_distance = 5.2;
        }
        Screen::Playing => {
            orbit.goal_shift = Vec2::new(0.0, -0.06);
            orbit.interactive = true;
            // 进入指挥中心时给一个合适的远近，之后由玩家用滚轮决定。
            if entered {
                orbit.goal_distance = 5.4;
            }
        }
    }
    if let Some(session) = game.session.as_mut()
        && let Some(local) = session.camera_request.take()
    {
        // 目标点会随自转移动，镜头瞄准它一秒后的位置。
        let ahead = PlanetClock {
            spin: clock.spin + if clock.rotating { 0.05 } else { 0.0 },
            ..PlanetClock::default()
        };
        orbit.focus_world(ahead.local_to_world(local));
    }
}

/// 把星球本地方向投影到屏幕（egui 坐标）。
pub struct Projector<'a> {
    camera: &'a Camera,
    transform: &'a GlobalTransform,
    rotation: Quat,
    eye: Vec3,
    zoom: f32,
}

impl Projector<'_> {
    /// 返回屏幕位置，以及这个点是否在朝向相机的半球上。
    pub fn project(&self, local: Vec3, lift: f32) -> Option<(Pos2, bool)> {
        let normal = (self.rotation * local).normalize_or(Vec3::Z);
        let world = normal * (PLANET_RADIUS + lift);
        let facing = normal.dot(self.eye - world) > 0.0;
        let viewport = self.camera.world_to_viewport(self.transform, world).ok()?;
        Some((pos2(viewport.x / self.zoom, viewport.y / self.zoom), facing))
    }

    /// 这个点看不看得见：从相机到它的视线没有穿过星球。
    /// 离地的点（俯冲的火箭）不能只看它在哪个半球：远侧上空的点越过星球边缘时仍然看得见。
    pub fn visible(&self, local: Vec3, lift: f32) -> bool {
        let world = (self.rotation * local).normalize_or(Vec3::Z) * (PLANET_RADIUS + lift);
        let ray = world - self.eye;
        // 视线上离球心最近的一点落在星球里面，就是被挡住了。
        let t = (-self.eye.dot(ray) / ray.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
        // 留一点余量：朝向相机的地表点，最近点就是它自己，浮点误差可能让它比半径短一丝。
        (self.eye + ray * t).length() >= PLANET_RADIUS - 1e-3
    }

    /// 相机正对的星球本地方向。
    pub fn facing_local(&self) -> Vec3 {
        (self.rotation.inverse() * self.eye).normalize_or(Vec3::Z)
    }
}

/// 一帧界面共用的上下文。
pub struct Frame<'a> {
    pub ctx: &'a egui::Context,
    pub now: f64,
    pub projector: Option<Projector<'a>>,
}

pub fn draw(
    mut contexts: EguiContexts,
    mut game: ResMut<Game>,
    clock: Res<PlanetClock>,
    mut view: ResMut<PlanetView>,
    camera: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut exit: MessageWriter<AppExit>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    let zoom = fit_zoom(&ctx, game.settings.ui_scale);
    if (ctx.zoom_factor() - zoom).abs() > 0.001 {
        ctx.set_zoom_factor(zoom);
    }
    let projector = camera.single().ok().map(|(camera, transform)| Projector {
        camera,
        transform,
        rotation: clock.rotation(),
        eye: transform.translation(),
        // 用这一帧生效的缩放，不用上面刚算出的 zoom：set_zoom_factor 下一帧才生效，
        // 这一帧的屏幕尺寸和指针位置都还按旧缩放换算，投影出来的点要和它们对得上。
        zoom: ctx.zoom_factor(),
    });
    let frame = Frame {
        ctx: &ctx,
        now: game.time,
        projector,
    };

    match game.screen {
        Screen::Title => title::draw_title(&frame, &mut game),
        Screen::Briefing => title::draw_briefing(&frame, &mut game),
        Screen::Playing => play(&frame, &mut game, &mut view),
    }
    if game.settings_open {
        menu::draw_settings(&frame, &mut game);
    }
    if game.exit_requested {
        exit.write(AppExit::Success);
    }
    Ok(())
}

fn play(frame: &Frame, game: &mut Game, view: &mut PlanetView) {
    shortcuts(frame, game, view);
    let Some(session) = game.session.as_mut() else {
        game.screen = Screen::Title;
        return;
    };
    // 选中高亮（名牌和星球上的光圈）跟着菌落详情窗口走：按 Esc 关掉详情不经过 draw_colony，
    // 在这里清掉。赶在 HUD 画名牌之前清，关掉的这一帧名牌就不再高亮。
    if !matches!(session.modal, Modal::Colony(_)) {
        session.selected_colony = None;
    }
    hud::draw(frame, session, &game.settings, game.settings_open, view);
    // 工坊里的就地提示只在这次打开工坊期间有效。
    if session.modal != Modal::Workshop {
        session.workshop.message = None;
    }
    // “返回标题”的二次确认也只在这次打开菜单期间有效：按 Esc 关菜单不经过 draw_menu。
    if session.modal != Modal::Menu {
        session.confirm_abandon = false;
    }
    match session.modal.clone() {
        Modal::None => {}
        Modal::Workshop => workshop::draw(frame, session),
        Modal::Launch => launch::draw(frame, session),
        Modal::Report(year) => report::draw_report(frame, session, year),
        Modal::Archive => archive::draw(frame, session),
        Modal::Colony(id) => archive::draw_colony(frame, session, &id),
        Modal::Ending => report::draw_ending(frame, game),
        Modal::Menu => menu::draw_menu(frame, game),
    }
}

/// 这一帧是不是新按下了 `key`。按住不放时系统会连发“按下”，`key_pressed` 连这些也算：
/// 按住空格，过场里每次连发都推进失败、刷一条通知，把真正的通知挤掉；年报弹出后下一次连发就把它关掉，
/// 突变的揭晓根本看不到，接着又推进一年。按住回车启动一局，连发的回车会紧接着把只看得到一次的
/// 任务简报也跳过去。连发一律不算，要松开再按才是下一次。bevy_egui 转进来的连发不带标记，
/// egui 收事件时看这个键是不是还按着，自己补上 `repeat`。
fn fresh_press(ctx: &egui::Context, key: Key) -> bool {
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key { key: down, pressed: true, repeat: false, .. } if *down == key
            )
        })
    })
}

/// 键盘快捷键。
fn shortcuts(frame: &Frame, game: &mut Game, view: &mut PlanetView) {
    if frame.ctx.egui_wants_keyboard_input() {
        return;
    }
    let pressed = |key: Key| fresh_press(frame.ctx, key);
    let escape = pressed(Key::Escape);
    if game.settings_open {
        if escape {
            game.settings_open = false;
        }
        return;
    }
    let Some(session) = game.session.as_mut() else {
        return;
    };
    if escape {
        session.modal = match session.modal {
            Modal::None => Modal::Menu,
            _ => Modal::None,
        };
        return;
    }
    match session.modal {
        Modal::None => {
            if pressed(Key::Space) {
                try_advance(session, frame.now);
            }
            // 结局之后工坊和发射台都关门，和底栏按钮一样。没结局时 L 比底栏的发射台按钮宽：
            // 按钮灰着还能悬停说明原因，按键没有，不能按了没反应。过场里、等演化判定时照样打开发射台，
            // 那里说明为什么还不能发射，判定一回来发射按钮就能按；设计库空着时那里指路去基因工坊。
            if pressed(Key::G) && !session.campaign.is_over() {
                session.modal = Modal::Workshop;
            }
            if pressed(Key::L) && !session.campaign.is_over() {
                session.modal = Modal::Launch;
            }
            if pressed(Key::A) {
                session.modal = Modal::Archive;
            }
            for (key, layer) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4]
                .into_iter()
                .zip(Layer::ALL)
            {
                if pressed(key) {
                    view.layer = layer;
                }
            }
        }
        Modal::Report(_) if pressed(Key::Space) || pressed(Key::Enter) => {
            session.modal = Modal::None;
        }
        _ => {}
    }
}

/// 推进一年；不能推进时给出原因。
pub fn try_advance(session: &mut Session, now: f64) {
    if let Err(reason) = session.advance(now) {
        session.toast(Tone::Warn, "现在不能推进", reason, now);
    }
}
