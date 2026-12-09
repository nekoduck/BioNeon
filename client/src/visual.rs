//! 星球的“显示状态”：把战役里的数值平滑地变成着色器参数。
//!
//! 仿真数值一年跳一次，画面不能跟着跳：这里每帧把显示值向目标值靠拢，
//! 年度推演的过场里再按时间轴分段（火箭落地前新菌落不出现）。

use std::collections::HashMap;

use bevy::prelude::*;
use contracts::{PlanetSnapshot, StrainCategory};

use crate::session::{Game, Screen};

/// 着色器里菌落光斑的上限：每株菌 3 个光斑，最多 16 株。
pub const MAX_BLOBS: usize = 48;
const BLOBS_PER_COLONY: usize = 3;

/// 星球图层。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    Surface,
    Thermal,
    Life,
    Toxin,
}

impl Layer {
    pub const ALL: [Layer; 4] = [Layer::Surface, Layer::Thermal, Layer::Life, Layer::Toxin];

    pub fn index(self) -> u32 {
        match self {
            Layer::Surface => 0,
            Layer::Thermal => 1,
            Layer::Life => 2,
            Layer::Toxin => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Layer::Surface => "地表",
            Layer::Thermal => "温度",
            Layer::Life => "生命",
            Layer::Toxin => "毒素",
        }
    }
}

/// 显示用的星球数值（f32，平滑过渡）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Climate {
    pub temp_c: f32,
    pub o2_pct: f32,
    pub ch4_pct: f32,
    pub toxin_idx: f32,
    pub radiation_idx: f32,
    pub soil_fertility: f32,
    pub native_biomass: f32,
    pub habitability: f32,
}

impl Climate {
    pub fn from_snapshot(planet: &PlanetSnapshot) -> Self {
        Self {
            temp_c: planet.temp_c as f32,
            o2_pct: planet.o2_pct as f32,
            ch4_pct: planet.ch4_pct as f32,
            toxin_idx: planet.toxin_idx as f32,
            radiation_idx: planet.radiation_idx as f32,
            soil_fertility: planet.soil_fertility as f32,
            native_biomass: planet.native_biomass as f32,
            habitability: planet.habitability as f32,
        }
    }

    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            temp_c: mix(self.temp_c, other.temp_c),
            o2_pct: mix(self.o2_pct, other.o2_pct),
            ch4_pct: mix(self.ch4_pct, other.ch4_pct),
            toxin_idx: mix(self.toxin_idx, other.toxin_idx),
            radiation_idx: mix(self.radiation_idx, other.radiation_idx),
            soil_fertility: mix(self.soil_fertility, other.soil_fertility),
            native_biomass: mix(self.native_biomass, other.native_biomass),
            habitability: mix(self.habitability, other.habitability),
        }
    }
}

impl Default for Climate {
    fn default() -> Self {
        Self::from_snapshot(&PlanetSnapshot::default())
    }
}

/// 一个菌落光斑。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    /// 星球本地方向（单位向量）。
    pub local: Vec3,
    /// 半径（弦长）。
    pub radius: f32,
    /// 线性颜色。
    pub color: Vec3,
    /// 活力：0 衰退 ~ 1 繁盛。取 0.05 的整数倍：菌落边缘按 1.2 + 活力 rad/s 脉动，
    /// 着色器的动画时间按 40π 秒回绕（scene.rs 的 `PLANET_TIME_WRAP`），这样回绕时脉动正好转满整数圈。
    pub vigor: f32,
}

/// 每帧交给着色器的星球显示状态。
#[derive(Resource, Default)]
pub struct PlanetView {
    pub climate: Climate,
    pub layer: Layer,
    pub blobs: Vec<Blob>,
    /// 高亮的菌落（本地方向）。
    pub focus: Option<Vec3>,
    pub focus_strength: f32,
    /// 各菌株显示中的菌量。
    shown_biomass: HashMap<String, f32>,
}

impl PlanetView {
    /// 冰帽的视觉覆盖（0 无冰，1 全星球封冻），着色器里冰帽从纬度 `1 - 覆盖` 开始。
    /// 仿真的冰盖比例在 -60°C 就封顶了，这里继续往下分档：开局 -45°C 只有极冠，
    /// 跌破 -60°C 冰向中纬蔓延，-90°C 整颗星球封冻。
    pub fn ice_cover(&self) -> f32 {
        const STOPS: [(f32, f32); 5] = [
            (5.0, 0.0),
            (-45.0, 0.225),
            (-60.0, 0.45),
            (-80.0, 0.85),
            (-90.0, 1.0),
        ];
        let t = self.climate.temp_c;
        if t >= STOPS[0].0 {
            return 0.0;
        }
        for pair in STOPS.windows(2) {
            let ((t0, v0), (t1, v1)) = (pair[0], pair[1]);
            if t >= t1 {
                return v0 + (v1 - v0) * (t0 - t) / (t0 - t1);
            }
        }
        1.0
    }

    /// 海洋：只是升温的视觉提示，不对应仿真里的数值。
    pub fn ocean(&self) -> f32 {
        smoothstep(-2.0, 24.0, self.climate.temp_c) * 0.75
    }

    pub fn cloud_cover(&self) -> f32 {
        smoothstep(-25.0, 12.0, self.climate.temp_c) * 0.8
    }

    /// 大气散射色（线性）：甲烷多偏橙，氧气多偏蓝。
    pub fn haze_color(&self) -> Vec3 {
        let o2 = self.climate.o2_pct.max(0.0);
        let ch4 = self.climate.ch4_pct.max(0.0);
        let oxygen = (o2 / (o2 + ch4 * 0.6 + 0.5)).clamp(0.0, 1.0);
        let methane = Vec3::new(1.0, 0.30, 0.06);
        let blue = Vec3::new(0.12, 0.40, 1.0);
        methane.lerp(blue, oxygen)
    }

    pub fn haze_density(&self) -> f32 {
        let gas = self.climate.o2_pct.max(0.0) + self.climate.ch4_pct.max(0.0);
        (0.25 + gas / 30.0).clamp(0.25, 1.0)
    }

    /// 某株菌显示中的菌量。
    pub fn shown_biomass(&self, id: &str) -> f32 {
        self.shown_biomass.get(id).copied().unwrap_or(0.0)
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 菌株类别的霓虹色（线性 HDR）。
pub fn category_glow(category: StrainCategory) -> Vec3 {
    match category {
        StrainCategory::Bacteria => Vec3::new(0.05, 0.85, 1.0),
        StrainCategory::Fungi => Vec3::new(0.85, 0.22, 1.0),
        StrainCategory::Virus => Vec3::new(0.55, 1.0, 0.08),
    }
}

/// 稳定的字符串哈希（FNV-1a），给菌落定位置和配色用。
pub fn hash_str(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// 由哈希取 [0, 1) 的小数。
pub fn unit(hash: u64, salt: u64) -> f32 {
    let mixed =
        (hash ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    ((mixed >> 40) as f32) / ((1u64 << 24) as f32)
}

/// 把方向绕一条与之垂直的轴偏转一个角度：在 `base` 附近按 `(角度, 方位)` 取一点。
pub fn offset_direction(base: Vec3, angle: f32, bearing: f32) -> Vec3 {
    let base = base.normalize_or(Vec3::Z);
    let helper = if base.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let east = helper.cross(base).normalize();
    let north = base.cross(east);
    let axis = east * bearing.cos() + north * bearing.sin();
    (base * angle.cos() + axis * angle.sin()).normalize()
}

/// 限制纬度，避免菌落落在极点冰帽里看不清。
pub fn clamp_latitude(direction: Vec3, max_abs_y: f32) -> Vec3 {
    let mut d = direction.normalize_or(Vec3::Z);
    if d.y.abs() > max_abs_y {
        let horizontal =
            Vec2::new(d.x, d.z).normalize_or(Vec2::X) * (1.0 - max_abs_y * max_abs_y).sqrt();
        d = Vec3::new(horizontal.x, max_abs_y * d.y.signum(), horizontal.y);
    }
    d
}

/// 菌落第 `index` 个光斑相对主光斑的位置与大小。
fn blob_layout(anchor: Vec3, hash: u64, index: usize, main_radius: f32) -> (Vec3, f32) {
    if index == 0 {
        return (anchor, main_radius);
    }
    let bearing = unit(hash, index as u64 * 7 + 1) * std::f32::consts::TAU;
    let distance = main_radius * (0.75 + 0.35 * unit(hash, index as u64 * 7 + 2));
    let size = main_radius * (0.5 + 0.25 * unit(hash, index as u64 * 7 + 3));
    (offset_direction(anchor, distance, bearing), size)
}

/// 菌量 → 主光斑半径（弦长）：5 菌量约 7°，满载 100 约 23°。
pub fn blob_radius(biomass: f32) -> f32 {
    if biomass <= 0.05 {
        return 0.0;
    }
    0.05 + 0.35 * (biomass / 100.0).clamp(0.0, 1.0).sqrt()
}

/// 标题画面用的装饰菌落。
fn title_blobs(time: f32) -> Vec<Blob> {
    let specs = [
        (Vec3::new(0.3, 0.25, 0.9), StrainCategory::Bacteria, 42.0),
        (Vec3::new(-0.7, -0.1, 0.6), StrainCategory::Fungi, 28.0),
        (Vec3::new(0.2, -0.35, -0.9), StrainCategory::Virus, 35.0),
        (Vec3::new(-0.5, 0.45, -0.7), StrainCategory::Bacteria, 18.0),
    ];
    let mut blobs = Vec::new();
    for (index, (anchor, category, biomass)) in specs.iter().enumerate() {
        let hash = index as u64 * 977 + 13;
        let breathe = 1.0 + 0.06 * (time * 0.7 + index as f32).sin();
        let radius = blob_radius(*biomass) * breathe;
        for part in 0..BLOBS_PER_COLONY {
            let (local, size) = blob_layout(anchor.normalize(), hash, part, radius);
            blobs.push(Blob {
                local,
                radius: size,
                color: category_glow(*category),
                vigor: 1.0,
            });
        }
    }
    blobs
}

/// 每帧根据游戏状态更新 [`PlanetView`]。
pub fn sync_planet_view(time: Res<Time>, game: Res<Game>, mut view: ResMut<PlanetView>) {
    let dt = time.delta_secs();
    let now = game.time;
    let view = &mut *view;

    let Some(session) = game
        .session
        .as_ref()
        .filter(|_| game.screen != Screen::Title)
    else {
        // 标题画面：开局状态的 Rust-1 + 几块装饰菌落。
        let target = Climate::default();
        view.climate = view.climate.lerp(&target, 1.0 - (-dt * 2.0).exp());
        view.blobs = title_blobs(time.elapsed_secs());
        view.focus = None;
        view.focus_strength = 0.0;
        view.shown_biomass.clear();
        return;
    };

    // 目标气候：年度过场里按时间轴从去年过渡到今年。
    let campaign = &session.campaign;
    let (target, rate) = match (&session.turnover, campaign.reports().last()) {
        (Some(turnover), Some(report)) if report.turn == turnover.year => {
            let t = turnover.climate_progress(now);
            let before = Climate::from_snapshot(&report.before);
            let after = Climate::from_snapshot(&report.after);
            (before.lerp(&after, t), 12.0)
        }
        _ => (Climate::from_snapshot(campaign.planet()), 3.0),
    };
    view.climate = view.climate.lerp(&target, 1.0 - (-dt * rate).exp());

    // 菌落光斑。
    // 显示值按编号记，而“再来一局”不经过标题画面、新一局的编号又从 S01 数起：
    // 不是这一局菌落的旧值要扔掉，否则新菌落会带着上一局的菌量，火箭没落地就亮起来。
    view.shown_biomass
        .retain(|id, _| campaign.colony(id).is_some());
    let k = 1.0 - (-dt * 2.5).exp();
    let mut blobs = Vec::new();
    let mut colonies: Vec<_> = campaign.colonies().iter().collect();
    // 光斑数量有限：活着的、菌量大的优先。
    colonies.sort_by(|a, b| b.spec.biomass.total_cmp(&a.spec.biomass));
    for colony in colonies {
        let id = colony.id();
        let hidden = session
            .turnover
            .as_ref()
            .is_some_and(|turnover| turnover.hides_colony(id, now));
        let target_biomass = if hidden {
            0.0
        } else {
            colony.spec.biomass as f32
        };
        let shown = view.shown_biomass.entry(id.to_owned()).or_insert(0.0);
        *shown += (target_biomass - *shown) * k;
        if *shown < 0.05 {
            continue;
        }
        if blobs.len() + BLOBS_PER_COLONY > MAX_BLOBS {
            continue;
        }
        let hash = hash_str(id);
        let anchor = session.anchor(id);
        let radius = blob_radius(*shown);
        let tint = (unit(hash, 99) - 0.5) * 0.25;
        let base = category_glow(colony.spec.category);
        let color = (base + Vec3::new(tint, -tint * 0.5, tint * 0.3)).max(Vec3::ZERO);
        let vigor = if colony.last_change >= 0.0 { 1.0 } else { 0.35 };
        for part in 0..BLOBS_PER_COLONY {
            let (local, size) = blob_layout(anchor, hash, part, radius);
            blobs.push(Blob {
                local,
                radius: size,
                color,
                vigor,
            });
        }
    }
    view.blobs = blobs;

    // 高亮：鼠标悬停或选中的菌落。
    let focus_id = session
        .hovered_colony
        .as_ref()
        .or(session.selected_colony.as_ref());
    match focus_id {
        Some(id) if view.shown_biomass(id) > 0.05 => {
            view.focus = Some(session.anchor(id));
            view.focus_strength += (1.0 - view.focus_strength) * (1.0 - (-dt * 8.0).exp());
        }
        _ => {
            view.focus_strength *= (-dt * 6.0).exp();
            if view.focus_strength < 0.01 {
                view.focus = None;
            }
        }
    }
}
