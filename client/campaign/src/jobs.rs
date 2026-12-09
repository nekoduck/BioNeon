//! AI 调用的打包与后台执行。
//!
//! bio_ai 的两个接口方法会走网络（真实后端一次 1~10 秒），不能卡住渲染主循环。
//! 战役层把每一次调用打包成 [`AiTask`]（入参是调用当时的快照拷贝），调用方决定在哪执行：
//! - 无界面的场合直接 [`AiTask::run`]；
//! - 游戏客户端用 [`AiJob::spawn`] 丢到后台线程，每帧 [`AiJob::try_finish`] 轮询。
//!
//! 结果 [`AiResult`] 交回 `Campaign::apply_ai_result` 落账。接口方法本身不返回错误；
//! 后台线程万一异常退出，这里按接口的降级约定补一份“没有产出”的结果。

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use contracts::{
    IBioAIEngine, MutationEvent, PlanetDelta, PlanetSnapshot, StrainSpec, StrainSynthesisResult,
    SynthesisOutcome, WorldEvent,
};

/// 自定义性状要合成到哪里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SynthesisTarget {
    /// 以一份菌株设计为底，合成结果可以存成新设计。
    Design(String),
    /// 以一株在轨菌株为底，合成结果可以远程推送给它，也可以存成新设计。
    Colony(String),
}

impl SynthesisTarget {
    pub fn id(&self) -> &str {
        match self {
            Self::Design(id) | Self::Colony(id) => id,
        }
    }
}

/// 一次待执行的 AI 调用。
#[derive(Debug, Clone, PartialEq)]
pub enum AiTask {
    /// 回合末的异星演化判定：`evaluate_and_spawn_mutation`。
    Evolution {
        turn: u32,
        planet: PlanetSnapshot,
        delta: PlanetDelta,
        strains: Vec<StrainSpec>,
        /// 这一年结算写下的事件：bio_ai 从里面读菌株的死因。
        events: Vec<WorldEvent>,
    },
    /// 基因工坊的自由魔改：`synthesize_custom_strain`。
    Synthesis {
        ticket: u64,
        target: SynthesisTarget,
        base: StrainSpec,
        idea_zh: String,
        planet: PlanetSnapshot,
    },
}

/// AI 调用的类别，界面用来区分“演化判定中”和“基因合成中”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiTaskKind {
    Evolution,
    Synthesis,
}

/// 一次 AI 调用的结果。
#[derive(Debug, Clone, PartialEq)]
pub enum AiResult {
    Evolution {
        turn: u32,
        mutation: Option<MutationEvent>,
    },
    Synthesis {
        ticket: u64,
        /// 提交的年份，取自任务的星球快照：结果回来时玩家可能已经推进了几年。
        turn: u32,
        target: SynthesisTarget,
        base: Box<StrainSpec>,
        idea_zh: String,
        result: Box<StrainSynthesisResult>,
    },
}

impl AiTask {
    pub fn kind(&self) -> AiTaskKind {
        match self {
            Self::Evolution { .. } => AiTaskKind::Evolution,
            Self::Synthesis { .. } => AiTaskKind::Synthesis,
        }
    }

    /// 在当前线程同步执行。
    pub fn run(self, bio: &dyn IBioAIEngine) -> AiResult {
        match self {
            Self::Evolution {
                turn,
                planet,
                delta,
                strains,
                events,
            } => AiResult::Evolution {
                turn,
                mutation: bio.evaluate_and_spawn_mutation(&planet, &delta, &strains, &events),
            },
            Self::Synthesis {
                ticket,
                target,
                base,
                idea_zh,
                planet,
            } => {
                let result = bio.synthesize_custom_strain(&base, &idea_zh, &planet);
                AiResult::Synthesis {
                    ticket,
                    turn: planet.turn,
                    target,
                    base: Box::new(base),
                    idea_zh,
                    result: Box::new(result),
                }
            }
        }
    }

    /// 后台线程异常退出时的降级结果：演化判定按“没有突变”，魔改按“没有产出”。
    fn degraded(&self) -> AiResult {
        match self {
            Self::Evolution { turn, .. } => AiResult::Evolution {
                turn: *turn,
                mutation: None,
            },
            Self::Synthesis {
                ticket,
                target,
                base,
                idea_zh,
                planet,
            } => AiResult::Synthesis {
                ticket: *ticket,
                turn: planet.turn,
                target: target.clone(),
                base: Box::new(base.clone()),
                idea_zh: idea_zh.clone(),
                result: Box::new(StrainSynthesisResult {
                    outcome: SynthesisOutcome::Unavailable,
                    verdict: None,
                    rejection_reason_zh: Some(
                        "基因工坊的后台线程异常退出，这次没有产出。".to_owned(),
                    ),
                    patch: None,
                    strain: None,
                    events: Vec::new(),
                }),
            },
        }
    }
}

/// 在后台线程执行的一次 AI 调用。
pub struct AiJob {
    kind: AiTaskKind,
    started: Instant,
    /// 线程没能启动时为 `None`，取结果时直接给降级结果。
    handle: Option<JoinHandle<AiResult>>,
    degraded: AiResult,
    done: bool,
}

impl AiJob {
    /// 把任务丢到一条新线程上执行。
    pub fn spawn(bio: Arc<dyn IBioAIEngine>, task: AiTask) -> Self {
        let kind = task.kind();
        let degraded = task.degraded();
        let name = match kind {
            AiTaskKind::Evolution => "bio-ai-evolution",
            AiTaskKind::Synthesis => "bio-ai-synthesis",
        };
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || task.run(bio.as_ref()))
            .ok();
        Self {
            kind,
            started: Instant::now(),
            handle,
            degraded,
            done: false,
        }
    }

    pub fn kind(&self) -> AiTaskKind {
        self.kind
    }

    /// 已经跑了多久。
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// 跑完了就取回结果；还在跑、或结果已经取走，返回 `None`。
    pub fn try_finish(&mut self) -> Option<AiResult> {
        if self.done {
            return None;
        }
        if self
            .handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
        {
            return None;
        }
        self.done = true;
        let result = match self.handle.take() {
            Some(handle) => handle.join().unwrap_or_else(|_| self.degraded.clone()),
            None => self.degraded.clone(),
        };
        Some(result)
    }
}
