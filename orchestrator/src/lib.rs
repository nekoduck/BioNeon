//! [阶段四 · 编排器] 主循环状态机：按方案的总装时序把各模块串起来。
//!
//! 方案里 `TurnOrchestrator.execute_turn()` 的 5 步，本 crate 目前实现星球侧的前 3 步：
//! 1. 战前备战：基因工坊合成（bio_ai）→ 投放（eco_sim）；
//! 2. 客观物理推演：`step_turn`（eco_sim）；
//! 3. 外星生态涌现：`evaluate_and_spawn_mutation`（bio_ai），突变补丁下一年生效。
//!
//! 第 4、5 步（地球结算、危机听证、记忆归档）属于阶段三的 earth_ai，尚未接入。
//!
//! 约束：
//! - 只依赖 `contracts`，各模块都以 trait object 传进来，由调用方（客户端）选择具体实现；
//! - 编排器本身是纯状态机，不碰线程也不碰渲染。AI 调用被打包成 [`AiTask`]，
//!   调用方可以同步执行（[`AiTask::run`]），也可以丢到后台线程（[`AiJob`]），
//!   拿到 [`AiResult`] 后交回编排器落账。

pub mod campaign;
pub mod jobs;

pub use campaign::*;
pub use jobs::*;
