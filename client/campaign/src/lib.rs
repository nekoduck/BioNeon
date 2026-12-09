//! [阶段四 · 游戏客户端] 战役层：客户端 `bioneon` 的一局状态机，按方案的总装时序串联星球侧模块。
//!
//! 方案里 `TurnOrchestrator.execute_turn()` 的 5 步，本 crate 只实现星球侧的前 3 步：
//! 1. 战前备战：基因工坊合成（bio_ai）→ 投放（eco_sim）；
//! 2. 客观物理推演：`step_turn`（eco_sim）；
//! 3. 外星生态涌现：`evaluate_and_spawn_mutation`（bio_ai），突变补丁下一年生效。
//!
//! 第 4、5 步（地球结算、危机听证、记忆归档）在工作区的 `orchestrator`（`TurnOrchestrator`，
//! 五步总装三个引擎）里，游戏客户端尚未接入。
//!
//! 约束：
//! - 只依赖 `contracts`，各模块都以 trait object 传进来，由调用方（客户端）选择具体实现；
//! - 战役层本身是纯状态机，不碰线程也不碰渲染。AI 调用被打包成 [`AiTask`]，
//!   调用方可以同步执行（[`AiTask::run`]），也可以丢到后台线程（[`AiJob`]），
//!   拿到 [`AiResult`] 后交回战役层落账。

pub mod campaign;
pub mod jobs;

pub use campaign::*;
pub use jobs::*;
