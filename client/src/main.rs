//! [阶段四 · 游戏客户端] 《创世菌株》原生游戏界面。
//!
//! - 3D 场景（[`scene`]）：程序化着色的星球 Rust-1、大气层、星空；
//! - 游戏状态（[`session`]）：编排器 `orchestrator::Campaign` + bio_ai 后台任务 + 过场；
//! - 界面（[`ui`]）：egui 绘制的 HUD、基因工坊、发射台、年报、档案、结局。
//!
//! 规则与数值全部来自内核（eco_sim / bio_ai / orchestrator），客户端只负责呈现与操作。

mod scene;
mod session;
mod text;
mod theme;
mod ui;
mod visual;

use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "创世菌株 · Genesis Strain".into(),
                resolution: WindowResolution::new(1600, 900),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .add_plugins(scene::ScenePlugin)
        .init_resource::<session::Game>()
        .init_resource::<visual::PlanetView>()
        .add_systems(Startup, ui::setup_style)
        .add_systems(
            Update,
            (session::game_tick, visual::sync_planet_view, ui::sync_scene)
                .chain()
                .before(scene::SceneSet),
        )
        .add_systems(EguiPrimaryContextPass, ui::draw)
        .run();
}
