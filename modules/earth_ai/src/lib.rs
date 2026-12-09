//! [阶段三 / 模块 3] 地球资本、舆论与博弈剧场：Code 账本 + Jev 单次 Fan-Out 路由 + LLM 剧场。
//!
//! 约束：
//! - 只依赖 `contracts` 和共享基础设施 `ai_infra`，不依赖 `eco_sim` / `bio_ai`：输入只有接口传进来的
//!   地球快照、星球当年结算后的快照和变化量、玩家的话和核心记忆；
//! - 三权分立：`facts` / `policy` / `settlement` / `ledger` 是 Code（先算事实、查表结算、
//!   管承诺和对赌的倒计时），Jev 与 LLM 只通过 `ports` 里的两个端口被调用；
//!   LLM 写的台词改不了账本上的任何一个数；
//! - 引擎不保存状态：承诺账本、对赌条款、核心记忆都以字符串形式放在契约里，
//!   由 Code 按 `ledger` 的固定格式写入、读回。
//!
//! 模块结构：
//! - `engine`：`IEarthAIEngine` 的实现，三条流水线；
//! - `ports`：本模块的 LLM 任务（端口本身在 `ai_infra`）；
//! - `prompts`：英文 state 切片、Jev 问题集、LLM 任务指令；
//! - `facts`：回合结算前由 Code 算好的事实；
//! - `policy`：路由阈值、Jev 档位 → 账本数值的阶梯表、对赌与质询的固定条款；
//! - `settlement`：回合账本结算与质询裁定；
//! - `ledger`：承诺、对赌条款、核心记忆的条目格式；
//! - `drafts`：LLM 结构化输出的解析类型；
//! - `schema`：真实 LLM 结构化输出用的 JSON Schema（与 `drafts` 一一对应）；
//! - `scripted`：硬编码剧本 Jev / LLM；
//! - `trace`：AI 调用记录，供体验台展示原始问答与耗时。

pub mod drafts;
pub mod engine;
pub mod facts;
pub mod ledger;
pub mod policy;
pub mod ports;
pub mod prompts;
pub mod schema;
pub mod scripted;
pub mod settlement;
pub mod trace;

pub use engine::EarthAiEngine;
