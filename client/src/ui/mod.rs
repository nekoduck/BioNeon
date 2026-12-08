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

use bevy::prelude::*;
use bevy_egui::EguiContexts;
use bevy_egui::egui::{self, Key, Pos2, pos2};
use orchestrator::Phase;

use crate::scene::{MainCamera, OrbitCamera, PLANET_RADIUS, PlanetClock};
use crate::session::{Game, Modal, Screen, Session, Tone};
use crate::theme;
use crate::visual::{Layer, PlanetView};

pub fn setup_style(mut contexts: EguiContexts) -> Result {
    theme::install(contexts.ctx_mut()?);
    Ok(())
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
            orbit.goal_yaw = 0.0;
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
    if (ctx.zoom_factor() - game.settings.ui_scale).abs() > 0.001 {
        ctx.set_zoom_factor(game.settings.ui_scale);
    }
    let projector = camera.single().ok().map(|(camera, transform)| Projector {
        camera,
        transform,
        rotation: clock.rotation(),
        eye: transform.translation(),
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
    hud::draw(frame, session, &game.settings, view);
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

/// 键盘快捷键。
fn shortcuts(frame: &Frame, game: &mut Game, view: &mut PlanetView) {
    if frame.ctx.egui_wants_keyboard_input() {
        return;
    }
    let pressed = |key: Key| frame.ctx.input(|input| input.key_pressed(key));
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
            // 和底栏按钮一样看结局和阶段：结局之后工坊关门；发射台只在备战阶段开，结局也就排除在外。
            // 只有设计库空着时比按钮宽：发射台照样打开，那里会指路去基因工坊。
            if pressed(Key::G) && !session.campaign.is_over() {
                session.modal = Modal::Workshop;
            }
            if pressed(Key::L) && session.campaign.phase() == Phase::Planning {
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
