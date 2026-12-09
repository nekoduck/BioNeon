//! 游戏状态：一局战役（`campaign::Campaign`）+ AI 后台任务 + 界面需要的过场、标记、提示。
//!
//! 规则全在内核里：这里只调用 `campaign::Campaign` 的公开方法，
//! 额外保存的只有表现层的东西（菌落在星球上的位置、过场时间轴、气泡、通知）。

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::ops::Range;
use std::sync::Arc;

use bevy::prelude::*;
use bio_ai::BioAiEngine;
use campaign::{
    AiJob, AiResult, AiTask, Campaign, DesignOrigin, LandingOutcome, Phase, SynthesisTarget,
    shown_habitability,
};
use contracts::{
    HABITABILITY_WIN_THRESHOLD, IBioAIEngine, MutationEvent, PayloadTier, PlanetSnapshot,
    StrainCategory, SynthesisOutcome,
};
use eco_sim::EcoSimEngine;
use eco_sim::atmosphere::{ICEBALL_TEMP_C, O2_BACKGROUND_PCT};
use eco_sim::ecology::{self, ATP_BUDGET, Fitness, TEMP_TOLERANCE_SPAN_C};
use eco_sim::genes;
use eco_sim::launch::{ARK_BIOMASS, PROBE_BIOMASS, PROBE_CRASH_CHANCE};
use eco_sim::planet::habitability_checklist;

use crate::text;
use crate::visual::{clamp_latitude, hash_str, offset_direction, unit};

// ───────────────────────── 全局 ─────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Title,
    Briefing,
    Playing,
}

/// bio_ai 的后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// 硬编码剧本，不联网。
    Scripted,
    /// 真实 Jev + Claude。
    Live,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Scripted => "剧本 AI",
            Backend::Live => "实时 AI",
        }
    }
}

/// 实时 AI 需要的环境变量是否配好（只看有没有，不读值）。
#[derive(Debug, Clone, Copy)]
pub struct LiveKeys {
    pub jev: bool,
    pub claude: bool,
    pub deepseek: bool,
}

impl LiveKeys {
    fn detect() -> Self {
        let present = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        Self {
            jev: present("JEV_KEY"),
            claude: present("CLAUDE_KEY"),
            deepseek: present("DPSK_KEY"),
        }
    }

    pub fn ready(&self) -> bool {
        self.jev && self.claude
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    /// 界面缩放。
    pub ui_scale: f32,
    /// 每年结算后弹出年报。
    pub yearly_report: bool,
    /// 显示参谋提示。
    pub hints: bool,
    /// 指挥中心里星球自转（标题和简报画面总是自转）。
    pub rotate: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            yearly_report: true,
            hints: true,
            // 指挥中心里默认不自转：菌落、着陆点和气泡待在玩家转到的地方。
            rotate: false,
        }
    }
}

/// 标题画面的开局表单。
#[derive(Debug, Clone)]
pub struct SetupForm {
    pub open: bool,
    pub seed_text: String,
    pub backend: Backend,
}

#[derive(Resource)]
pub struct Game {
    pub screen: Screen,
    /// 应用启动以来的秒数。
    pub time: f64,
    pub settings: Settings,
    pub settings_open: bool,
    pub setup: SetupForm,
    pub live_keys: LiveKeys,
    pub session: Option<Session>,
    pub exit_requested: bool,
}

impl Default for Game {
    fn default() -> Self {
        let live_keys = LiveKeys::detect();
        Self {
            screen: Screen::Title,
            time: 0.0,
            settings: Settings::default(),
            settings_open: false,
            setup: SetupForm {
                open: false,
                seed_text: random_seed().to_string(),
                backend: if live_keys.ready() {
                    Backend::Live
                } else {
                    Backend::Scripted
                },
            },
            live_keys,
            session: None,
            exit_requested: false,
        }
    }
}

impl Game {
    /// 按开局表单开一局，进入任务简报。
    pub fn start_campaign(&mut self) {
        let seed = parse_seed(&self.setup.seed_text);
        self.session = Some(Session::new(seed, self.setup.backend, self.time));
        self.screen = Screen::Briefing;
        self.setup.open = false;
    }

    pub fn back_to_title(&mut self) {
        self.screen = Screen::Title;
        self.session = None;
        self.setup.seed_text = random_seed().to_string();
    }
}

/// 从系统时钟取一个种子。
pub fn random_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(20_260_101);
    (nanos ^ (nanos >> 29)) % 1_000_000
}

/// 种子文本：数字直接用，其余文字取哈希。
pub fn parse_seed(text: &str) -> u64 {
    let text = text.trim();
    text.parse::<u64>()
        .unwrap_or_else(|_| hash_str(text) % 1_000_000)
}

// ───────────────────────── 表现层数据 ─────────────────────────

/// 通知与气泡的语气。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
    Mutation,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub tone: Tone,
    pub title: String,
    pub body: String,
    pub born: f64,
    pub ttl: f64,
}

/// 星球上可以点开的信号气泡。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerKind {
    Landing,
    Crash,
    Extinction,
    Patch,
    Mutation,
}

#[derive(Debug, Clone)]
pub struct Marker {
    pub id: u64,
    pub kind: MarkerKind,
    /// 星球本地方向。
    pub local: Vec3,
    pub year: u32,
    pub title: String,
    pub body: String,
    pub born: f64,
    /// 被点开的时刻。
    pub popped: Option<f64>,
}

/// 年度推演过场里的一枚火箭。
#[derive(Debug, Clone)]
pub struct RocketFx {
    pub design_id: String,
    pub category: StrainCategory,
    pub tier: PayloadTier,
    /// 着陆点（星球本地方向）。
    pub site: Vec3,
    pub crashed: bool,
    /// 相对过场开始的发射延迟（秒）。
    pub delay: f64,
}

impl RocketFx {
    /// 从入轨到着陆的飞行时间（秒）。
    pub const FLIGHT: f64 = 1.1;
    /// 着陆闪光和“方舟着陆”字样持续的时间（秒）。
    pub const FLASH: f64 = 1.2;

    pub fn impact(&self) -> f64 {
        self.delay + Self::FLIGHT
    }
}

/// 年度推演的过场：火箭着陆 → 星球数值过渡 → 年报。
#[derive(Debug, Clone)]
pub struct Turnover {
    /// 刚结算的年份。
    pub year: u32,
    pub start: f64,
    pub duration: f64,
    pub rockets: Vec<RocketFx>,
    /// 这一年在星球上从无到有的菌株：第一次落地的，和灭绝后重新投放、又落了地的。
    /// 火箭落地前都不显示。后一种在内核里还是原来那个菌落，不算新菌落，着陆气泡写“复活”。
    pub new_colonies: Vec<String>,
    /// 这一年结算写进事件账本的那几条（下标范围）。过场里快讯先不播它们；推送、合成这些
    /// 备战时就记下的同一年事件不在里面，照常播。
    pub settled_events: Range<usize>,
}

impl Turnover {
    pub fn elapsed(&self, now: f64) -> f64 {
        (now - self.start).max(0.0)
    }

    pub fn progress(&self, now: f64) -> f32 {
        (self.elapsed(now) / self.duration).clamp(0.0, 1.0) as f32
    }

    /// 星球数值从去年过渡到今年的进度（缓入缓出）。
    pub fn climate_progress(&self, now: f64) -> f32 {
        let begin = self.landing_time().min(self.duration * 0.4);
        let t =
            ((self.elapsed(now) - begin) / (self.duration - begin - 0.3).max(0.3)).clamp(0.0, 1.0);
        let t = t as f32;
        t * t * (3.0 - 2.0 * t)
    }

    /// 最后一枚火箭着陆的时刻。
    pub fn landing_time(&self) -> f64 {
        self.rockets
            .iter()
            .map(RocketFx::impact)
            .fold(0.4, f64::max)
    }

    /// 新菌落在自己的火箭落地前不显示。
    pub fn hides_colony(&self, id: &str, now: f64) -> bool {
        if !self.new_colonies.iter().any(|colony| colony == id) {
            return false;
        }
        let impact = self
            .rockets
            .iter()
            .filter(|rocket| rocket.design_id == id && !rocket.crashed)
            .map(RocketFx::impact)
            .fold(f64::INFINITY, f64::min);
        impact.is_finite() && self.elapsed(now) < impact
    }

    pub fn finished(&self, now: f64) -> bool {
        self.elapsed(now) >= self.duration
    }
}

/// 正在基因工坊里合成的一次魔改。
pub struct PendingSynthesis {
    pub ticket: u64,
    pub target: SynthesisTarget,
    pub idea: String,
    pub started: f64,
    job: AiJob,
}

/// 一次只开一个弹窗。系统要弹的窗口（年报、结局）走 [`Session::show_system_modal`]，
/// 不会顶掉玩家自己开着的窗口。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    None,
    Workshop,
    Launch,
    Report(u32),
    Archive,
    Colony(String),
    Menu,
    Ending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkshopTab {
    Designer,
    Synthesis,
}

/// 基因工坊的界面状态。
#[derive(Debug, Clone)]
pub struct WorkshopState {
    pub tab: WorkshopTab,
    pub category: StrainCategory,
    pub picked: Vec<&'static str>,
    /// 基因卡上展示的基因：最后点过的那条（悬停时临时换成悬停的那条）。
    pub focus: Option<&'static str>,
    pub name: String,
    /// 名字是不是玩家自己改过的（改过就不再自动取名）。
    pub name_edited: bool,
    pub target: Option<SynthesisTarget>,
    pub idea: String,
    /// 展开详情的合成记录。
    pub open_ticket: Option<u64>,
    pub message: Option<(Tone, String)>,
}

impl Default for WorkshopState {
    fn default() -> Self {
        Self {
            tab: WorkshopTab::Designer,
            category: StrainCategory::Bacteria,
            picked: Vec::new(),
            focus: None,
            name: String::new(),
            name_edited: false,
            target: None,
            idea: String::new(),
            open_ticket: None,
            message: None,
        }
    }
}

/// 发射台的界面状态。
#[derive(Debug, Clone)]
pub struct LaunchState {
    pub design: Option<String>,
    pub tier: PayloadTier,
    pub count: u32,
}

impl Default for LaunchState {
    fn default() -> Self {
        Self {
            design: None,
            tier: PayloadTier::Ark,
            count: 1,
        }
    }
}

/// 参谋提示。
#[derive(Debug, Clone)]
pub struct Advice {
    pub tone: Tone,
    pub text: String,
}

// ───────────────────────── 一局 ─────────────────────────

pub struct Session {
    pub campaign: Campaign,
    bio: Arc<dyn IBioAIEngine>,
    pub backend: Backend,
    /// 后端装配时的说明（例如实时 AI 装配失败、改用剧本）。
    pub backend_note: Option<String>,
    pub evolution: Option<AiJob>,
    pub evolution_started: f64,
    pub synthesis: Option<PendingSynthesis>,
    /// 各设计 / 菌落在星球上的位置（本地方向）。
    anchors: HashMap<String, Vec3>,
    pub turnover: Option<Turnover>,
    /// 过场开始时请相机转向的位置（本地方向），界面取走后清空。
    pub camera_request: Option<Vec3>,
    pub markers: Vec<Marker>,
    next_marker: u64,
    pub toasts: Vec<Toast>,
    pub modal: Modal,
    /// 系统要弹、但屏上正开着别的窗口，只好排队的那个窗口。见 [`Session::show_system_modal`]。
    pending_modal: Option<Modal>,
    /// 暂停菜单里的“返回标题”已经点过一次，再点一次就放弃本局。只在这次打开菜单期间有效：
    /// 菜单一关（继续、点背景或按 Esc）就清掉，免得下次打开菜单时一点就把这一局扔了。
    pub confirm_abandon: bool,
    pub workshop: WorkshopState,
    pub launch: LaunchState,
    pub auto_advance: bool,
    next_auto_at: f64,
    /// 上一次 `tick` 的时刻：暂停时按两帧的间隔把过场和自动推进的计时往后挪。
    last_tick: f64,
    /// 最近一次突变揭晓：`(年份, 时刻)`，年报里从这一刻起做揭晓动画。
    /// 时刻取玩家在年报里第一次看到这次突变的时候（带着突变的年报弹出，或突变回来时这一年的年报正开着），
    /// 不取 AI 结果回来的时候：结果可能早就回来了，年报却还排在过场或别的窗口后面。
    pub mutation_reveal: Option<(u32, f64)>,
    pub selected_colony: Option<String>,
    pub hovered_colony: Option<String>,
}

impl Session {
    pub fn new(seed: u64, requested: Backend, now: f64) -> Self {
        let (bio, backend, backend_note): (Arc<dyn IBioAIEngine>, Backend, Option<String>) =
            match requested {
                Backend::Scripted => (Arc::new(BioAiEngine::scripted()), Backend::Scripted, None),
                Backend::Live => match BioAiEngine::live_from_env() {
                    Ok(engine) => (Arc::new(engine), Backend::Live, None),
                    Err(error) => (
                        Arc::new(BioAiEngine::scripted()),
                        Backend::Scripted,
                        Some(format!("实时 AI 装配失败（{error}），本局改用剧本 AI。")),
                    ),
                },
            };
        Self {
            campaign: Campaign::new(Box::new(EcoSimEngine::new(seed)), seed),
            bio,
            backend,
            backend_note,
            evolution: None,
            evolution_started: now,
            synthesis: None,
            anchors: HashMap::new(),
            turnover: None,
            camera_request: None,
            markers: Vec::new(),
            next_marker: 1,
            toasts: Vec::new(),
            modal: Modal::None,
            pending_modal: None,
            confirm_abandon: false,
            workshop: WorkshopState::default(),
            launch: LaunchState::default(),
            auto_advance: false,
            next_auto_at: 0.0,
            last_tick: now,
            mutation_reveal: None,
            selected_colony: None,
            hovered_colony: None,
        }
    }

    // ── 读 ──

    /// 设计或菌落在星球上的位置（本地方向）。
    pub fn anchor(&self, id: &str) -> Vec3 {
        self.anchors
            .get(id)
            .copied()
            .unwrap_or_else(|| fallback_anchor(id))
    }

    /// 某株菌（设计或在轨）的名字。
    pub fn strain_name(&self, id: &str) -> String {
        self.campaign
            .colony(id)
            .map(|colony| colony.spec.name.clone())
            .or_else(|| {
                self.campaign
                    .design(id)
                    .map(|design| design.spec.name.clone())
            })
            .unwrap_or_else(|| id.to_owned())
    }

    pub fn strain_category(&self, id: &str) -> Option<StrainCategory> {
        self.campaign
            .colony(id)
            .map(|colony| colony.spec.category)
            .or_else(|| self.campaign.design(id).map(|design| design.spec.category))
    }

    /// 现在能不能推进一年。
    pub fn can_advance(&self) -> Result<(), &'static str> {
        if self.campaign.is_over() {
            return Err("本局已经结束");
        }
        if self.turnover.is_some() {
            return Err("推演中");
        }
        if self.campaign.phase() == Phase::AwaitingEvolution {
            return Err("异星演化判定中");
        }
        Ok(())
    }

    /// 现在为什么不能发射；能发射时为 `None`。底栏的发射台按钮、设计库的卡片和发射台都用这几句：
    /// 同一个状态，几处给的原因要一样。过场播完、演化判定还没回来时，这一年已经结算完了，
    /// 不能再叫玩家等结算。
    pub fn launch_blocked(&self) -> Option<&'static str> {
        if self.campaign.is_over() {
            Some("本局已经结束，不能再发射。")
        } else if self.turnover.is_some() {
            Some("这一年正在结算，等它结束再发射。")
        } else if self.campaign.phase() != Phase::Planning {
            Some("演化判定回来之前不能发射。")
        } else {
            None
        }
    }

    // ── 通知与气泡 ──

    pub fn toast(
        &mut self,
        tone: Tone,
        title: impl Into<String>,
        body: impl Into<String>,
        now: f64,
    ) {
        self.toasts.push(Toast {
            tone,
            title: title.into(),
            body: body.into(),
            born: now,
            ttl: 7.0,
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    fn add_marker(
        &mut self,
        kind: MarkerKind,
        local: Vec3,
        year: u32,
        title: String,
        body: String,
        now: f64,
    ) {
        let id = self.next_marker;
        self.next_marker += 1;
        // 同一处的气泡错开一点，免得叠在一起：从原位起沿螺线一格格往外试，落在第一个空位上。
        // 按气泡的实际位置找空位，不按原位附近数人头：挪开的气泡已经不在原位附近了，
        // 数人头数不到它，第三个起就全挤到同一格。
        let slot = |k: usize| {
            if k == 0 {
                local
            } else {
                offset_direction(local, 0.07 * k as f32, k as f32 * 2.1)
            }
        };
        let vacant = |point: Vec3| {
            !self
                .markers
                .iter()
                .any(|marker| marker.popped.is_none() && marker.local.distance(point) < 0.06)
        };
        // 相邻两格相隔 0.07 弧度，一个气泡最多占住相邻的两格：试 2n + 1 格就有空位。
        let local = (0..=2 * self.markers.len())
            .map(slot)
            .find(|&point| vacant(point))
            .unwrap_or(local);
        self.markers.push(Marker {
            id,
            kind,
            local,
            year,
            title,
            body,
            born: now,
            popped: None,
        });
    }

    // ── 系统弹窗 ──

    /// 系统要弹的窗口（年报、结局）都走这里，不直接改 `modal`：
    /// - 屏上没有窗口：立刻弹出；
    /// - 屏上开着别的窗口（工坊、发射台、档案、菌落详情、暂停菜单，或另一份年报）：先排队，
    ///   等它关掉后的第一帧（`tick` 开头）再弹，不把玩家正在用的窗口顶掉；
    /// - 排队位只有一个，后来的顶掉先来的；但结局压过年报：结局已经在屏上或在排队时，年报不再弹；
    /// - 要弹的窗口已经在屏上（比如同一年的年报），什么也不做。
    pub fn show_system_modal(&mut self, modal: Modal, now: f64) {
        if self.modal == modal
            || self.modal == Modal::Ending
            || self.pending_modal == Some(Modal::Ending)
        {
            return;
        }
        if self.modal == Modal::None {
            // 直接弹出的窗口同样顶掉排着的那个，免得玩家关掉它以后同一个窗口又弹一遍。
            self.pending_modal = None;
            self.present_modal(modal, now);
        } else {
            self.pending_modal = Some(modal);
        }
    }

    /// 把系统窗口放到屏上。年报里已经写着这一年的突变时，揭晓动画从这一刻起算：
    /// 玩家第一次看到这次突变就是现在。
    fn present_modal(&mut self, modal: Modal, now: f64) {
        if let Modal::Report(year) = modal
            && self
                .campaign
                .reports()
                .iter()
                .any(|report| report.turn == year && report.mutation.is_some())
        {
            self.mutation_reveal = Some((year, now));
        }
        self.modal = modal;
    }

    // ── 备战 ──

    /// 用底盘 + 预设基因登记一份设计。
    pub fn register_design(
        &mut self,
        category: StrainCategory,
        genes: &[&str],
        name: &str,
    ) -> Result<String, String> {
        if self.campaign.is_over() {
            return Err("本局已经结束".to_owned());
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("给菌株起个名字".to_owned());
        }
        let spec = genes::assemble_strain("", name, category, genes)?;
        // 工坊里就地提示，不再弹通知。
        Ok(self.campaign.add_design(spec, DesignOrigin::Preset))
    }

    /// 发射。第一次发射某份设计时，在相机正对的一侧给它选定着陆区。
    pub fn launch(
        &mut self,
        design_id: &str,
        tier: PayloadTier,
        count: u32,
        facing_local: Vec3,
        now: f64,
    ) -> Result<(), String> {
        self.campaign.launch(design_id, tier, count)?;
        if !self.anchors.contains_key(design_id) {
            let hash = hash_str(design_id);
            let angle = 0.12 + 0.38 * unit(hash, 11);
            let bearing = unit(hash, 12) * TAU;
            let anchor = clamp_latitude(offset_direction(facing_local, angle, bearing), 0.72);
            self.anchors.insert(design_id.to_owned(), anchor);
        }
        let name = self.strain_name(design_id);
        self.toast(
            Tone::Info,
            format!("{count} 枚{}已升空", text::tier_zh(tier)),
            format!("{name} 正飞往 Rust-1，这一年结算时着陆。"),
            now,
        );
        Ok(())
    }

    /// 提交一次自由魔改，AI 在后台线程合成。
    pub fn submit_synthesis(
        &mut self,
        target: SynthesisTarget,
        idea: &str,
        now: f64,
    ) -> Result<(), String> {
        if self.synthesis.is_some() {
            return Err("基因工坊正忙：上一份魔改还在合成".to_owned());
        }
        if idea.trim().is_empty() {
            return Err("先写下你的改造脑洞".to_owned());
        }
        let task = self.campaign.synthesis_task(target.clone(), idea)?;
        let AiTask::Synthesis { ticket, .. } = &task else {
            return Err("合成任务打包失败".to_owned());
        };
        let ticket = *ticket;
        self.synthesis = Some(PendingSynthesis {
            ticket,
            target,
            idea: idea.trim().to_owned(),
            started: now,
            job: AiJob::spawn(self.bio.clone(), task),
        });
        Ok(())
    }

    /// 把合成结果存成新设计。结果在工坊里就地提示。
    pub fn adopt_synthesis(&mut self, ticket: u64) -> Result<String, String> {
        let id = self.campaign.adopt_synthesis(ticket)?;
        let name = self.strain_name(&id);
        self.workshop.message = Some((
            Tone::Good,
            format!("{id} {name} 带着新性状进入设计库，去发射台就能发射。"),
        ));
        Ok(id)
    }

    /// 把合成结果远程推送给在轨菌群，下一年结算时生效。
    pub fn push_synthesis(&mut self, ticket: u64) -> Result<(), String> {
        self.campaign.push_synthesis(ticket)?;
        if let Some(record) = self.campaign.synthesis(ticket)
            && let Some(patch) = &record.result.patch
        {
            let name = self.strain_name(&patch.target_strain_id);
            self.workshop.message = Some((
                Tone::Good,
                format!(
                    "「{}」已上传，下一年结算时写入 {name}。",
                    patch.trait_name_zh
                ),
            ));
        }
        Ok(())
    }

    // ── 推演 ──

    /// 推进一年：内核结算，演化判定丢到后台，开始过场。
    pub fn advance(&mut self, now: f64) -> Result<(), String> {
        if let Err(reason) = self.can_advance() {
            return Err(reason.to_owned());
        }
        // 灭绝的菌落留在表里，重新投放后战役层照老菌落结算，不记进 new_colonies；
        // 可它在星球上同样是从无到有，要等火箭落地才出现。先记下结算前已经灭绝的。
        let extinct: Vec<String> = self
            .campaign
            .colonies()
            .iter()
            .filter(|colony| !colony.alive())
            .map(|colony| colony.id().to_owned())
            .collect();
        let ledger_before = self.campaign.ledger().len();
        let task = self.campaign.advance_year()?;
        let settled_events = ledger_before..self.campaign.ledger().len();
        // 结局之后合成结果一律作废（战役层不再落账）：现在就丢掉还在跑的合成，别让右栏
        // 一直挂着“基因合成中”，等线程回来再悄无声息地消失。丢掉 AiJob 只是放开线程，它跑完自己退出。
        if self.campaign.is_over() {
            self.synthesis = None;
        }
        if let Some(task) = task {
            self.evolution = Some(AiJob::spawn(self.bio.clone(), task));
            self.evolution_started = now;
        }
        let Some(report) = self.campaign.reports().last() else {
            return Ok(());
        };
        let year = report.turn;
        let mut new_colonies = report.new_colonies.clone();
        for news in &report.landings {
            if news.landed > 0
                && extinct.contains(&news.design_id)
                && !new_colonies.contains(&news.design_id)
            {
                new_colonies.push(news.design_id.clone());
            }
        }

        // 这一年发出的火箭。
        let mut rockets = Vec::new();
        for (index, launch) in self
            .campaign
            .launches()
            .iter()
            .filter(|launch| launch.turn == year)
            .enumerate()
        {
            let anchor = self.anchor(&launch.design_id);
            let hash = hash_str(&launch.design_id) ^ (index as u64).wrapping_mul(0x9e37);
            let site = offset_direction(anchor, 0.03 + 0.07 * unit(hash, 3), unit(hash, 4) * TAU);
            rockets.push(RocketFx {
                design_id: launch.design_id.clone(),
                category: self
                    .strain_category(&launch.design_id)
                    .unwrap_or(StrainCategory::Bacteria),
                tier: launch.tier,
                site,
                crashed: launch.outcome == LandingOutcome::Crashed,
                delay: 0.25 + index as f64 * 0.16,
            });
        }
        let last_impact = rockets.iter().map(RocketFx::impact).fold(0.0, f64::max);
        self.camera_request = rockets.first().map(|rocket| self.anchor(&rocket.design_id));
        self.turnover = Some(Turnover {
            year,
            start: now,
            duration: (last_impact + 1.6).max(2.4),
            rockets,
            new_colonies,
            settled_events,
        });
        // 上上一年的气泡过期。
        self.markers.retain(|marker| marker.year + 1 >= year);
        self.toasts.retain(|toast| toast.tone == Tone::Mutation);
        Ok(())
    }

    /// 每帧：取回 AI 结果、推进过场、自动推进。
    pub fn tick(&mut self, now: f64, settings: &Settings) {
        let dt = (now - self.last_tick).max(0.0);
        self.last_tick = now;
        // 过期的通知和放完爆开动画的气泡每帧都清，暂停时也照清：HUD 在菜单底下照样画它们，
        // 爆开动画按真实时间走，点破的气泡留过 0.6 秒，动画进度就超过 1，颜色系数成了负数。
        self.toasts.retain(|toast| now - toast.born < toast.ttl);
        self.markers
            .retain(|marker| marker.popped.is_none_or(|popped| now - popped < 0.6));
        // 暂停菜单写着 PAUSED：过场和自动推进的计时跟着往后挪，这一局停在原地。
        // 后台的 AI 调用停不下来，照常跑完，结果等回到指挥中心再落账。
        if self.modal == Modal::Menu {
            if let Some(turnover) = self.turnover.as_mut() {
                turnover.start += dt;
            }
            self.next_auto_at += dt;
            return;
        }

        // 排队的系统窗口：玩家关掉手上的窗口后的第一帧弹出，排在这一帧新要弹的窗口前面。
        if self.modal == Modal::None
            && let Some(modal) = self.pending_modal.take()
        {
            self.present_modal(modal, now);
        }

        // 年度过场。排在演化判定前面：过场结束的这一帧就能把判定结果落账，
        // 年报一弹出就是这一年最终的样子。
        if self
            .turnover
            .as_ref()
            .is_some_and(|turnover| turnover.finished(now))
            && let Some(turnover) = self.turnover.take()
        {
            self.finish_turnover(&turnover, now, settings);
        }

        // 演化判定。过场播完才取结果：突变的气泡、通知和年报都排在火箭落地之后，
        // 不会盖住过场，也不会抢在年报前面揭晓。推进和发射在过场里本来就不行，晚几秒落账没有代价。
        if self.turnover.is_none()
            && let Some(job) = self.evolution.as_mut()
            && let Some(result) = job.try_finish()
        {
            self.evolution = None;
            let mutation = match &result {
                AiResult::Evolution { mutation, .. } => mutation.clone(),
                AiResult::Synthesis { .. } => None,
            };
            match self.campaign.apply_ai_result(result) {
                Ok(()) => {
                    if let Some(mutation) = mutation {
                        self.on_mutation(mutation, now);
                    }
                }
                Err(error) => self.toast(Tone::Bad, "演化判定没能落账", error, now),
            }
            if self.auto_advance {
                self.next_auto_at = self.next_auto_at.max(now + 0.9);
            }
        }

        // 基因工坊。
        if let Some(pending) = self.synthesis.as_mut()
            && let Some(result) = pending.job.try_finish()
        {
            let ticket = pending.ticket;
            self.synthesis = None;
            // 结局之后不会有合成回来：advance 在结局那一刻就丢掉了还在跑的合成，之后也提交不了新的。
            match self.campaign.apply_ai_result(result) {
                Ok(()) => self.on_synthesis(ticket, now),
                Err(error) => self.toast(Tone::Bad, "合成结果没能落账", error, now),
            }
        }

        // 自动推进。
        if self.auto_advance
            && self.modal == Modal::None
            && self.can_advance().is_ok()
            && now >= self.next_auto_at
            && let Err(error) = self.advance(now)
        {
            self.auto_advance = false;
            self.toast(Tone::Warn, "自动推进已停止", error, now);
        }
    }

    fn on_mutation(&mut self, mutation: MutationEvent, now: f64) {
        let year = mutation.turn;
        let target = mutation
            .patches
            .first()
            .map(|patch| patch.target_strain_id.clone());
        let local = target
            .as_deref()
            .map(|id| self.anchor(id))
            .unwrap_or_else(|| fallback_anchor(&mutation.name_zh));
        self.add_marker(
            MarkerKind::Mutation,
            local,
            year,
            format!("异星突变「{}」", mutation.name_zh),
            mutation.description_zh.clone(),
            now,
        );
        self.toast(
            Tone::Mutation,
            format!("异星突变：{}", mutation.name_zh),
            format!(
                "{} · {}。补丁下一年生效。",
                text::direction_zh(mutation.direction),
                text::direction_blurb(mutation.direction)
            ),
            now,
        );
        // 突变总要让玩家在年报里看到：不管年报开关、自动推进开没开，都弹出（或排队）这一年的年报，
        // 自动推进也在这里停下。这一年的年报已经开着，就让演化一栏就地翻开。
        self.auto_advance = false;
        if self.modal == Modal::Report(year) {
            self.mutation_reveal = Some((year, now));
        } else {
            self.show_system_modal(Modal::Report(year), now);
        }
    }

    fn on_synthesis(&mut self, ticket: u64, now: f64) {
        let Some(record) = self.campaign.synthesis(ticket) else {
            return;
        };
        let (tone, title) = match record.result.outcome {
            SynthesisOutcome::Synthesized => (
                Tone::Good,
                format!(
                    "合成成功：{}",
                    record
                        .result
                        .patch
                        .as_ref()
                        .map(|patch| patch.trait_name_zh.as_str())
                        .unwrap_or("新性状")
                ),
            ),
            SynthesisOutcome::RejectedAsCheat | SynthesisOutcome::RejectedAsImplausible => (
                Tone::Warn,
                format!("魔改被驳回（{}）", text::outcome_zh(record.result.outcome)),
            ),
            SynthesisOutcome::Unavailable => (Tone::Bad, "这次魔改没有产出".to_owned()),
        };
        let body = record
            .result
            .patch
            .as_ref()
            .map(|patch| patch.mechanism_zh.clone())
            .or_else(|| record.result.rejection_reason_zh.clone())
            .unwrap_or_default();
        self.workshop.open_ticket = Some(ticket);
        // 玩家正看着合成记录时不再弹通知。
        let watching = self.modal == Modal::Workshop && self.workshop.tab == WorkshopTab::Synthesis;
        if !watching {
            self.toast(tone, title, body, now);
        }
    }

    fn finish_turnover(&mut self, turnover: &Turnover, now: f64, settings: &Settings) {
        let Some(report) = self
            .campaign
            .reports()
            .iter()
            .find(|report| report.turn == turnover.year)
            .cloned()
        else {
            return;
        };
        let year = report.turn;

        for news in &report.landings {
            let name = self.strain_name(&news.design_id);
            let anchor = self.anchor(&news.design_id);
            if news.landed > 0 {
                let biomass = self
                    .campaign
                    .colony(&news.design_id)
                    .map(|colony| colony.spec.biomass)
                    .unwrap_or(0.0);
                // 灭绝后重新投放的也在 turnover.new_colonies 里（落地前不显示），可它不是新菌落：
                // eco_sim 把这批菌加回原来那株、事件记作补给，性状和补丁照旧，年报也不把它算作新菌落。
                // 所以只有年报里的新菌落写“建立了新菌落”，重新投放的写“复活”。
                // 送到了、年末却死光的不写这些：刚送到的载荷也算结算前的菌量，战役层照样记作灭绝，
                // 同一处还有一个灭绝气泡讲死因，这里只说送到了、没撑过这一年。
                let (title, body) = if report.extinctions.contains(&news.design_id) {
                    (
                        format!("{name} 着陆"),
                        format!(
                            "{} 枚{}着陆，但没能撑过这一年。",
                            news.landed,
                            text::tier_zh(news.tier)
                        ),
                    )
                } else if report.new_colonies.contains(&news.design_id) {
                    (
                        format!("{name} 着陆"),
                        format!(
                            "{} 枚{}着陆，建立了新菌落，年末菌量 {biomass:.1}。",
                            news.landed,
                            text::tier_zh(news.tier)
                        ),
                    )
                } else if turnover.new_colonies.contains(&news.design_id) {
                    (
                        format!("{name} 复活"),
                        format!(
                            "{} 枚{}着陆，已灭绝的菌落复活了，沿用原来的性状，年末菌量 {biomass:.1}。",
                            news.landed,
                            text::tier_zh(news.tier)
                        ),
                    )
                } else {
                    (
                        format!("{name} 增援抵达"),
                        format!(
                            "{} 枚{}着陆，年末菌量 {biomass:.1}。",
                            news.landed,
                            text::tier_zh(news.tier)
                        ),
                    )
                };
                self.add_marker(MarkerKind::Landing, anchor, year, title, body, now);
            }
            if news.crashed > 0 {
                let site = offset_direction(anchor, 0.12, unit(hash_str(&news.design_id), 5) * TAU);
                self.add_marker(
                    MarkerKind::Crash,
                    site,
                    year,
                    format!("探针坠毁 ×{}", news.crashed),
                    format!("运载 {name} 的探针撞上了地表，什么也没送达。"),
                    now,
                );
            }
        }
        for id in &report.extinctions {
            let name = self.strain_name(id);
            let reason = self
                .campaign
                .colony(id)
                .and_then(|colony| colony.last_report_zh.clone())
                .unwrap_or_else(|| "菌量跌破存活线。".to_owned());
            let anchor = self.anchor(id);
            self.add_marker(
                MarkerKind::Extinction,
                anchor,
                year,
                format!("{name} 灭绝"),
                reason,
                now,
            );
        }
        for item in &report.applied {
            let name = self.strain_name(&item.patch.target_strain_id);
            let anchor = self.anchor(&item.patch.target_strain_id);
            self.add_marker(
                MarkerKind::Patch,
                anchor,
                year,
                format!("{name} 获得「{}」", item.patch.trait_name_zh),
                item.patch.mechanism_zh.clone(),
                now,
            );
        }

        // 这一年的突变要等过场结束才落账，到时由 on_mutation 另外弹年报，这里只看灭绝和结局。
        let notable = !report.extinctions.is_empty() || self.campaign.is_over();
        if self.campaign.is_over() {
            self.auto_advance = false;
            self.show_system_modal(Modal::Ending, now);
        } else if self.auto_advance && !notable {
            self.next_auto_at = now + 1.4;
        } else if settings.yearly_report || notable {
            self.auto_advance = false;
            self.show_system_modal(Modal::Report(year), now);
        }
    }

    // ── 参谋 ──

    /// 参谋提示：按优先级列出，界面只显示第一条。全部来自内核的数值与规则常量。
    pub fn advice(&self) -> Vec<Advice> {
        let campaign = &self.campaign;
        let planet = campaign.planet();
        let mut advice = Vec::new();
        if campaign.is_over() {
            return advice;
        }
        let tip = |tone: Tone, text: String| Advice { tone, text };

        if campaign.designs().is_empty() {
            advice.push(tip(
                Tone::Info,
                "打开【基因工坊】（G）：选一个底盘，勾几条预设基因，登记第一份菌株设计。"
                    .to_owned(),
            ));
        } else if campaign.launches().is_empty() {
            advice.push(tip(
                Tone::Info,
                format!(
                    "点【发射】（L）把设计送上 Rust-1。方舟送达 {ARK_BIOMASS:.0} 菌量，自带营养基质，\
                     着陆当年不受本土菌竞争；探针送达 {PROBE_BIOMASS:.0} 菌量，有 {:.0}% 的概率坠毁。",
                    PROBE_CRASH_CHANCE * 100.0
                ),
            ));
        }
        let transit = campaign.in_transit().count();
        if transit > 0 && campaign.phase() == Phase::Planning {
            advice.push(tip(
                Tone::Info,
                format!("{transit} 枚火箭在途。按【推进一年】（空格）结算，看它们能否站稳脚跟。"),
            ));
        }

        for colony in campaign.colonies().iter().filter(|colony| colony.alive()) {
            let spec = &colony.spec;
            if spec.atp_cost > ATP_BUDGET {
                advice.push(tip(
                    Tone::Bad,
                    format!(
                        "{} 的代谢能耗 {:.1} 超出 ATP 预算 {ATP_BUDGET:.0}，每年都会大批饿死。",
                        spec.name, spec.atp_cost
                    ),
                ));
            } else if planet.temp_c < spec.temp_min || planet.temp_c > spec.temp_max {
                advice.push(tip(
                    Tone::Warn,
                    format!(
                        "地表 {:.1}°C 超出 {} 的耐受区间（{:.0}~{:.0}°C），它在冻死或热死。",
                        planet.temp_c, spec.name, spec.temp_min, spec.temp_max
                    ),
                ));
            } else if planet.radiation_idx > spec.radiation_resist {
                advice.push(tip(
                    Tone::Warn,
                    format!(
                        "辐射 {:.0} 高于 {} 的抗辐射阈值 {:.0}。",
                        planet.radiation_idx, spec.name, spec.radiation_resist
                    ),
                ));
            }
        }

        if let Some(report) = campaign.reports().last()
            && report.delta.ch4_pct < -0.3
            && report.delta.o2_pct > 0.0
            && planet.temp_c < -30.0
        {
            let burn = text::signed(report.delta.ch4_pct, 1);
            if planet.temp_c <= ICEBALL_TEMP_C {
                advice.push(tip(
                    Tone::Bad,
                    format!(
                        "均温 {:.1}°C，已跌破 {ICEBALL_TEMP_C:.0}°C：星球正在冻成冰球，氧气还在烧甲烷（去年 {burn}%）。{}",
                        planet.temp_c,
                        iceball_remedy(planet)
                    ),
                ));
            } else {
                let remedy = match genes::gene_by_id("bac_methanogenesis") {
                    Some(gene) if oxygen_blocks(planet, &[gene.id]) => oxygen_verdict(planet),
                    _ => "产甲烷的细菌能把暖气补回来；它们是严格厌氧菌，氧气越多越难活，要趁早。"
                        .to_owned(),
                };
                advice.push(tip(
                    Tone::Warn,
                    format!(
                        "氧气正在烧掉甲烷（去年 {burn}%），温室效应在减弱。均温跌到 {ICEBALL_TEMP_C:.0}°C 星球就会冻成冰球；{remedy}"
                    ),
                ));
            }
        }

        if !campaign.launches().is_empty()
            && campaign.in_transit().count() == 0
            && !campaign.colonies().iter().any(|colony| colony.alive())
            && !campaign.colonies().is_empty()
        {
            advice.push(tip(
                Tone::Bad,
                "星球上已经没有存活的菌群。翻翻年报和档案找出死因，改进设计后再发射。".to_owned(),
            ));
        }

        // 宜居指数的最大短板。
        let checklist = habitability_checklist(planet);
        if let Some(item) = checklist
            .iter()
            .filter(|item| !item.met)
            .max_by(|a, b| (a.weight - a.score()).total_cmp(&(b.weight - b.score())))
        {
            advice.push(tip(
                Tone::Info,
                format!(
                    "宜居指数 {:.1}/{HABITABILITY_WIN_THRESHOLD:.0}。最大的短板是{}：现在 {:.1}，目标 {}，这一项还差 {:.1} 分。",
                    shown_habitability(planet.habitability),
                    item.name_zh,
                    item.value,
                    item.target_zh,
                    item.weight - item.score()
                ),
            ));
        }
        advice
    }
}

/// 冰球里派什么菌把暖气补回来。冰球线就压在细菌底盘的耐寒下限上，再冷下去，光带产甲烷基因的菌
/// 按内核的适应度公式越冷活性越低、冻死得越多，产的甲烷赶不上氧气烧掉的。所以按现在的均温
/// 对照耐寒下限挑配方；下限和基因名都从底盘表、基因表里取。连抗冻配方的下限也跌破了，就不再按
/// 下限一刀切：过线后还有几度它照样长得起来、产的甲烷压得过烧掉的，这时叫玩家先等一次魔改是错的。
fn iceball_remedy(planet: &PlanetSnapshot) -> String {
    let (Some(methanogen), Some(antifreeze)) = (
        genes::gene_by_id("bac_methanogenesis"),
        genes::gene_by_id("bac_antifreeze"),
    ) else {
        return String::new();
    };
    // 耐寒下限 = 底盘加所带基因的增量，和组装菌株时一样逐项相加；
    // 低于下限后适应度在 TEMP_TOLERANCE_SPAN_C 度内降到 0，不再产气。
    let plain = genes::chassis(StrainCategory::Bacteria).temp_min + methanogen.temp_min;
    let hardy = plain + antifreeze.temp_min;
    let frozen = hardy - TEMP_TOLERANCE_SPAN_C;
    let recipe = [methanogen.id, antifreeze.id];
    let temp_c = planet.temp_c;
    // 氧气先于温度：氧气拦住了，配方再耐寒也没用，下面按温度给的建议就都是送死。
    let warm_enough = if temp_c >= plain {
        &recipe[..1]
    } else {
        &recipe[..]
    };
    if oxygen_blocks(planet, warm_enough) {
        return oxygen_verdict(planet);
    }
    let (methanogen, antifreeze) = (methanogen.name_zh, antifreeze.name_zh);
    if temp_c >= plain {
        format!("派带【{methanogen}】的细菌把暖气补回来。")
    } else if temp_c >= hardy {
        format!(
            "光带【{methanogen}】的细菌只耐到 {plain:.0}°C，到 {:.0}°C 就彻底冻僵：\
             加上【{antifreeze}】再派去把暖气补回来。",
            plain - TEMP_TOLERANCE_SPAN_C
        )
    } else if ark_takes_hold(planet, &recipe) {
        format!(
            "带【{methanogen}】+【{antifreeze}】的细菌也只耐到 {hardy:.0}°C，到 {frozen:.0}°C 就彻底冻僵，\
             好在现在用方舟投下去，落地当年长出来的还比冻死的多：赶紧派去把暖气补回来。"
        )
    } else {
        // 预设基因里没有更耐寒的了，只剩魔改：一次合成能把耐寒下限再压低多少由 bio_ai 的钳制区间定。
        format!(
            "带【{methanogen}】+【{antifreeze}】的细菌也只耐到 {hardy:.0}°C，到 {frozen:.0}°C 就彻底冻僵，\
             现在用方舟投下去，落地当年冻死的就比长出来的多：先用基因魔改把耐寒下限再压低\
             （一次最多 {:.0}°C），再派去补暖气。",
            -bio_ai::policy::SYNTHESIS_LIMITS.temp_min.0
        )
    }
}

/// 派产甲烷菌补暖气，是不是被氧气拦住了。产甲烷的菌是严格厌氧菌（内核的氧气适应度）：氧气高到适应度
/// 归零，或者照内核结算方舟落地那一年现在长不起来、只把氧气换回本底就长得起来，都算。
fn oxygen_blocks(planet: &PlanetSnapshot, recipe: &[&str]) -> bool {
    let anoxic = PlanetSnapshot {
        o2_pct: O2_BACKGROUND_PCT,
        ..planet.clone()
    };
    ecology::anaerobe_o2_stress(planet.o2_pct, ecology::METHANOGEN_O2_TOLERANCE_PCT) >= 1.0
        || (!ark_takes_hold(planet, recipe) && ark_takes_hold(&anoxic, recipe))
}

/// 氧气拦住产甲烷菌时照实说。内核按“产不产甲烷”认严格厌氧菌，耐受线是固定的，
/// 所以预设基因和魔改都造不出耐氧的产甲烷菌。
fn oxygen_verdict(planet: &PlanetSnapshot) -> String {
    format!(
        "产甲烷的细菌本来能把暖气补回来，可它们是严格厌氧菌，氧气比本底 {O2_BACKGROUND_PCT}% 高出 \
         {:.0}% 就活不下去；现在氧气 {:.1}%，用方舟投下去当年也长不起来。\
         预设基因和基因魔改都造不出耐氧的产甲烷菌。",
        ecology::METHANOGEN_O2_TOLERANCE_PCT,
        planet.o2_pct
    )
}

/// 这套细菌配方现在用一艘方舟投下去，落地那年菌量涨不涨。直接套内核结算那一年的式子：适应度按
/// 眼下的星球算，方舟落地当年有营养基质、不受本土菌竞争；宿主量只管病毒的容量，细菌用不上。
fn ark_takes_hold(planet: &PlanetSnapshot, gene_ids: &[&str]) -> bool {
    genes::assemble_strain("", "", StrainCategory::Bacteria, gene_ids).is_ok_and(|mut spec| {
        spec.biomass = ARK_BIOMASS;
        let fitness = Fitness::of(&spec, planet);
        ecology::step_colony(&spec, &fitness, planet.native_biomass, 0.0, true).biomass_after
            > spec.biomass
    })
}

/// 没有记录位置时，按编号哈希出一个位置。
fn fallback_anchor(id: &str) -> Vec3 {
    let hash = hash_str(id);
    let lat = (unit(hash, 1) - 0.5) * 1.5;
    let lon = unit(hash, 2) * TAU;
    Vec3::new(lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos())
}

/// 每帧推进游戏状态（AI 轮询、过场、自动推进）。
pub fn game_tick(time: Res<Time>, mut game: ResMut<Game>) {
    let game = &mut *game;
    game.time = time.elapsed_secs_f64();
    let now = game.time;
    if let Some(session) = game.session.as_mut() {
        session.tick(now, &game.settings);
    }
}
