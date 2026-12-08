//! 3D 场景：星球、大气、星空三种自定义材质，轨道相机与星球自转。
//!
//! 着色器是纯 WGSL（Bevy 不预处理 .wgsl），以 `embedded://` 资源编进可执行文件，
//! 运行时不需要 assets 目录。星球不转 Transform，自转角在着色器里换算，
//! 界面层用 [`PlanetClock`] 把菌落的本地坐标换成世界坐标再投影到屏幕。

use std::f32::consts::{PI, TAU};

use bevy::asset::embedded_asset;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use bevy_egui::EguiStartupSet;
use bevy_egui::input::EguiWantsInput;

use crate::visual::{MAX_BLOBS, PlanetView};

/// 星球半径（场景单位）。
pub const PLANET_RADIUS: f32 = 1.0;
/// 大气球壳半径。
const ATMOSPHERE_RADIUS: f32 = 1.045;
/// 星空球半径。
const SKY_RADIUS: f32 = 400.0;
/// 地轴倾角。
const AXIAL_TILT: f32 = 0.41;
/// 平时的自转速度（弧度 / 秒）：约两分钟一圈。
const BASE_SPIN: f32 = 0.05;
/// 云层漂移的角速度（弧度 / 秒）。
const CLOUD_DRIFT: f64 = 0.012;
/// 交给着色器的动画时间按周期取余：f32 的时间越大越粗，连开几十个小时后动画会先变快、再冻住。
/// 周期取着色器里各个动画频率的公共周期，回绕时每个动画都正好转满整数圈，画面不跳。
/// 星球：选中光环 4 rad/s，菌落边缘脉动 1.2 + 活力 rad/s（活力取 0.05 的整数倍），
/// 都是 0.05 rad/s 的整数倍，公共周期 2π / 0.05 = 40π 秒。
const PLANET_TIME_WRAP: f64 = 40.0 * std::f64::consts::PI;
/// 星空：星星闪烁 1 + 3k/255 = (85 + k)/85 rad/s（k = 0..255），公共周期 2π × 85 = 170π 秒。
const SKY_TIME_WRAP: f64 = 170.0 * std::f64::consts::PI;

const PLANET_SHADER: &str = "embedded://bioneon/shaders/planet.wgsl";
const ATMOSPHERE_SHADER: &str = "embedded://bioneon/shaders/atmosphere.wgsl";
const SKY_SHADER: &str = "embedded://bioneon/shaders/sky.wgsl";

/// 指向太阳的方向（世界坐标，固定不动）。
pub fn sun_direction() -> Vec3 {
    Vec3::new(0.8, 0.3, 0.45).normalize()
}

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "shaders/planet.wgsl");
        embedded_asset!(app, "shaders/atmosphere.wgsl");
        embedded_asset!(app, "shaders/sky.wgsl");
        app.add_plugins((
            MaterialPlugin::<PlanetMaterial>::default(),
            MaterialPlugin::<AtmosphereMaterial>::default(),
            MaterialPlugin::<SkyMaterial>::default(),
        ))
        .insert_resource(ClearColor(Color::BLACK))
        .init_resource::<PlanetClock>()
        .init_resource::<OrbitCamera>()
        .add_systems(
            PreStartup,
            spawn_camera.before(EguiStartupSet::InitContexts),
        )
        .add_systems(Startup, spawn_world)
        .add_systems(
            Update,
            (orbit_camera, advance_clock, update_materials)
                .chain()
                .in_set(SceneSet),
        );
    }
}

/// 场景更新的系统集：界面逻辑在它之前写好 [`PlanetView`]。
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SceneSet;

// ───────────────────────── 材质 ─────────────────────────

#[derive(Clone, Debug, ShaderType)]
pub struct PlanetParams {
    pub world_to_local: Mat4,
    pub sun: Vec4,
    pub camera: Vec4,
    pub climate: Vec4,
    pub surface: Vec4,
    pub look: Vec4,
    pub focus: Vec4,
    pub blobs: [Vec4; MAX_BLOBS],
    pub blob_colors: [Vec4; MAX_BLOBS],
}

impl Default for PlanetParams {
    fn default() -> Self {
        Self {
            world_to_local: Mat4::IDENTITY,
            sun: sun_direction().extend(0.0),
            camera: Vec4::new(0.0, 0.0, 4.0, 0.0),
            climate: Vec4::new(-45.0, 0.2, 18.0, 65.0),
            surface: Vec4::new(80.0, 5.0, 12.0, 0.0),
            look: Vec4::new(0.75, 0.0, 0.0, 0.0),
            focus: Vec4::ZERO,
            blobs: [Vec4::ZERO; MAX_BLOBS],
            blob_colors: [Vec4::ZERO; MAX_BLOBS],
        }
    }
}

/// 星球地表。
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct PlanetMaterial {
    #[uniform(0)]
    pub params: PlanetParams,
}

impl Material for PlanetMaterial {
    fn fragment_shader() -> ShaderRef {
        PLANET_SHADER.into()
    }
}

#[derive(Clone, Debug, Default, ShaderType)]
pub struct AtmosphereParams {
    pub world_to_local: Mat4,
    pub sun: Vec4,
    pub camera: Vec4,
    pub haze: Vec4,
    pub clouds: Vec4,
}

/// 大气球壳（半透明）。
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct AtmosphereMaterial {
    #[uniform(0)]
    pub params: AtmosphereParams,
}

impl Material for AtmosphereMaterial {
    fn fragment_shader() -> ShaderRef {
        ATMOSPHERE_SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
}

#[derive(Clone, Debug, Default, ShaderType)]
pub struct SkyParams {
    pub sun: Vec4,
    pub nebula: Vec4,
}

/// 星空背景（相机在球内，正反面都画）。
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct SkyMaterial {
    #[uniform(0)]
    pub params: SkyParams,
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        SKY_SHADER.into()
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

// ───────────────────────── 实体 ─────────────────────────

#[derive(Component)]
pub struct MainCamera;

#[derive(Component)]
struct Planet;

#[derive(Component)]
struct Atmosphere;

#[derive(Component)]
struct Sky;

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Projection::from(PerspectiveProjection {
            fov: 0.62,
            ..default()
        }),
        Tonemapping::TonyMcMapface,
        // 只让高于 1 的亮度（夜面的生物霓虹、着陆闪光）出光晕，白天的地表保持清晰。
        Bloom {
            intensity: 0.18,
            low_frequency_boost: 0.5,
            prefilter: BloomPrefilter {
                threshold: 0.8,
                threshold_softness: 0.35,
            },
            composite_mode: BloomCompositeMode::Additive,
            ..Bloom::NATURAL
        },
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        MainCamera,
    ));
}

fn spawn_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut planets: ResMut<Assets<PlanetMaterial>>,
    mut atmospheres: ResMut<Assets<AtmosphereMaterial>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(PLANET_RADIUS).mesh().uv(160, 96))),
        MeshMaterial3d(planets.add(PlanetMaterial::default())),
        Transform::IDENTITY,
        Planet,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(ATMOSPHERE_RADIUS).mesh().uv(128, 80))),
        MeshMaterial3d(atmospheres.add(AtmosphereMaterial::default())),
        Transform::IDENTITY,
        Atmosphere,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(SKY_RADIUS).mesh().uv(48, 24))),
        MeshMaterial3d(skies.add(SkyMaterial::default())),
        Transform::IDENTITY,
        Sky,
    ));
}

// ───────────────────────── 自转 ─────────────────────────

/// 星球自转与动画时钟。
#[derive(Resource)]
pub struct PlanetClock {
    /// 自转角（弧度）。
    pub spin: f32,
    /// 额外的自转速度：年度推演时“延时摄影”式加速。
    pub boost: f32,
    /// 是否自转。
    pub rotating: bool,
    /// 场景时间（秒），给着色器做动画。用 f64 一直累加，交给着色器时再按周期取余成 f32。
    pub time: f64,
}

impl Default for PlanetClock {
    fn default() -> Self {
        Self {
            spin: 0.6,
            boost: 0.0,
            rotating: true,
            time: 0.0,
        }
    }
}

impl PlanetClock {
    /// 星球本地坐标 → 世界坐标的旋转。
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_z(AXIAL_TILT) * Quat::from_rotation_y(self.spin)
    }

    pub fn local_to_world(&self, local: Vec3) -> Vec3 {
        self.rotation() * local
    }
}

fn advance_clock(time: Res<Time>, mut clock: ResMut<PlanetClock>) {
    let dt = time.delta_secs();
    clock.time += time.delta_secs_f64();
    let speed = if clock.rotating { BASE_SPIN } else { 0.0 } + clock.boost;
    clock.spin = (clock.spin + dt * speed) % TAU;
    // 加速自然衰减回去。
    clock.boost *= (-dt * 1.5).exp();
    if clock.boost < 0.001 {
        clock.boost = 0.0;
    }
}

// ───────────────────────── 相机 ─────────────────────────

/// 轨道相机：绕星球转、缩放，并可以把星球推到屏幕一侧（标题画面）。
#[derive(Resource)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub goal_yaw: f32,
    pub goal_pitch: f32,
    pub goal_distance: f32,
    /// 看向点在相机右 / 上方向上的偏移（星球半径为单位）。
    pub shift: Vec2,
    pub goal_shift: Vec2,
    /// 是否接受鼠标拖动与滚轮。
    pub interactive: bool,
    dragging: bool,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.12,
            distance: 6.0,
            goal_yaw: 0.0,
            goal_pitch: 0.12,
            goal_distance: 6.0,
            shift: Vec2::ZERO,
            goal_shift: Vec2::ZERO,
            interactive: true,
            dragging: false,
        }
    }
}

impl OrbitCamera {
    /// 平滑地转到正对某个世界方向。
    pub fn focus_world(&mut self, direction: Vec3) {
        let dir = direction.normalize_or(Vec3::Z);
        let mut yaw = dir.x.atan2(dir.z);
        while yaw - self.goal_yaw > PI {
            yaw -= TAU;
        }
        while yaw - self.goal_yaw < -PI {
            yaw += TAU;
        }
        self.goal_yaw = yaw;
        self.goal_pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-1.1, 1.1);
    }

    pub fn eye(&self) -> Vec3 {
        Vec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ) * self.distance
    }
}

fn orbit_camera(
    time: Res<Time>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    egui_input: Res<EguiWantsInput>,
    mut orbit: ResMut<OrbitCamera>,
    mut camera: Query<&mut Transform, With<MainCamera>>,
) {
    let dt = time.delta_secs();
    let orbit = &mut *orbit;

    let pressed =
        buttons.just_pressed(MouseButton::Left) || buttons.just_pressed(MouseButton::Right);
    if pressed && orbit.interactive && !egui_input.wants_any_pointer_input() {
        orbit.dragging = true;
    }
    if !buttons.pressed(MouseButton::Left) && !buttons.pressed(MouseButton::Right) {
        orbit.dragging = false;
    }
    if orbit.dragging && motion.delta != Vec2::ZERO {
        let speed = 0.0055 * (orbit.distance / 3.4).clamp(0.5, 2.0);
        orbit.goal_yaw -= motion.delta.x * speed;
        orbit.goal_pitch = (orbit.goal_pitch + motion.delta.y * speed).clamp(-1.25, 1.25);
    }
    if orbit.interactive && !egui_input.is_pointer_over_area() && scroll.delta.y != 0.0 {
        let step = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y * 0.12,
            MouseScrollUnit::Pixel => scroll.delta.y * 0.004,
        };
        orbit.goal_distance = (orbit.goal_distance * (1.0 - step)).clamp(1.7, 7.0);
    }

    let k = 1.0 - (-dt * 6.0).exp();
    orbit.yaw += (orbit.goal_yaw - orbit.yaw) * k;
    orbit.pitch += (orbit.goal_pitch - orbit.pitch) * k;
    orbit.distance += (orbit.goal_distance - orbit.distance) * k;
    orbit.shift += (orbit.goal_shift - orbit.shift) * (1.0 - (-dt * 3.0).exp());

    let Ok(mut transform) = camera.single_mut() else {
        return;
    };
    let eye = orbit.eye();
    let forward = (-eye).normalize();
    let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(forward);
    let offset = right * orbit.shift.x + up * orbit.shift.y;
    *transform = Transform::from_translation(eye + offset).looking_at(offset, Vec3::Y);
}

// ───────────────────────── 着色器参数 ─────────────────────────

/// 三种自定义材质的资源表。
#[derive(SystemParam)]
struct MaterialAssets<'w> {
    planets: ResMut<'w, Assets<PlanetMaterial>>,
    atmospheres: ResMut<'w, Assets<AtmosphereMaterial>>,
    skies: ResMut<'w, Assets<SkyMaterial>>,
}

fn update_materials(
    view: Res<PlanetView>,
    clock: Res<PlanetClock>,
    // 读 Transform 不读 GlobalTransform：orbit_camera 刚在这条链上把相机挪到这一帧的位置，
    // GlobalTransform 要到 PostUpdate 才同步，读它拿到的是上一帧的机位，镜头一动边缘辉光就错位。
    // 相机没有父实体，两者等价。
    camera: Query<&Transform, With<MainCamera>>,
    planet: Query<&MeshMaterial3d<PlanetMaterial>, With<Planet>>,
    atmosphere: Query<&MeshMaterial3d<AtmosphereMaterial>, With<Atmosphere>>,
    sky: Query<&MeshMaterial3d<SkyMaterial>, With<Sky>>,
    mut assets: MaterialAssets,
) {
    let camera_pos = camera
        .single()
        .map(|transform| transform.translation)
        .unwrap_or(Vec3::new(0.0, 0.0, 3.4));
    let world_to_local = Mat4::from_quat(clock.rotation().inverse());
    let sun = sun_direction().extend((clock.time % PLANET_TIME_WRAP) as f32);
    let sky_sun = sun_direction().extend((clock.time % SKY_TIME_WRAP) as f32);
    let climate = &view.climate;

    if let Ok(handle) = planet.single()
        && let Some(mut material) = assets.planets.get_mut(&handle.0)
    {
        let params = &mut material.params;
        params.world_to_local = world_to_local;
        params.sun = sun;
        params.camera = camera_pos.extend(view.layer.index() as f32);
        params.climate = Vec4::new(
            climate.temp_c,
            climate.o2_pct,
            climate.ch4_pct,
            climate.toxin_idx,
        );
        params.surface = Vec4::new(
            climate.radiation_idx,
            climate.soil_fertility,
            climate.native_biomass,
            climate.habitability,
        );
        params.look = Vec4::new(
            view.ice_cover(),
            view.ocean(),
            view.cloud_cover(),
            view.blobs.len().min(MAX_BLOBS) as f32,
        );
        params.focus = match view.focus {
            Some(local) => local.extend(view.focus_strength),
            None => Vec4::ZERO,
        };
        params.blobs = [Vec4::ZERO; MAX_BLOBS];
        params.blob_colors = [Vec4::ZERO; MAX_BLOBS];
        for (index, blob) in view.blobs.iter().take(MAX_BLOBS).enumerate() {
            params.blobs[index] = blob.local.extend(blob.radius);
            params.blob_colors[index] = blob.color.extend(blob.vigor);
        }
    }

    if let Ok(handle) = atmosphere.single()
        && let Some(mut material) = assets.atmospheres.get_mut(&handle.0)
    {
        let params = &mut material.params;
        params.world_to_local = world_to_local;
        params.sun = sun;
        params.camera = camera_pos.extend(0.0);
        params.haze = view.haze_color().extend(view.haze_density());
        params.clouds = Vec4::new(
            view.cloud_cover(),
            // 漂移角只进 sin / cos，按一圈取余不跳。
            ((clock.time * CLOUD_DRIFT) % std::f64::consts::TAU) as f32,
            (climate.toxin_idx / 100.0).clamp(0.0, 1.0) * 0.6,
            0.0,
        );
    }

    if let Ok(handle) = sky.single()
        && let Some(mut material) = assets.skies.get_mut(&handle.0)
    {
        material.params.sun = sky_sun;
        material.params.nebula = Vec4::new(0.02, 0.05, 0.07, 1.0);
    }
}
