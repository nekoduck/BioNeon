//! [阶段二 / 模块 2] AI 基因工坊与生态涌现引擎：Jev（System-1 裁判与防作弊）+ LLM（System-2 创世合成）。
//!
//! 约束：
//! - 只依赖 `contracts`，不依赖 `eco_sim`：输入只有接口传进来的快照、变化量和菌株；
//! - 三权分立：`facts` / `policy` 是 Code（先算事实、按阈值路由、钳制数值），
//!   Jev 与 LLM 只通过 `ports` 里的两个端口被调用；
//! - 两套端口实现可换：`scripted` 是硬编码剧本（不发网络请求），`live` 接真实
//!   Jev（TypeSafe System-1）与 LLM（Claude），流水线、阈值、钳制都不动。
//!
//! 模块结构：
//! - `engine`：`IBioAIEngine` 的实现，两条流水线；
//! - `ports`：Jev / LLM 调用端口与请求、回答类型；
//! - `prompts`：英文 state 切片、Jev 问题集、LLM 任务指令；
//! - `facts`：突变评估前由 Code 算好的事实，以及混合触发的危机裁定；
//! - `policy`：阈值、惩罚档位表、数值钳制；
//! - `drafts`：LLM 结构化输出的解析类型；
//! - `scripted`：硬编码剧本 Jev / LLM；
//! - `live`：真实 Jev / LLM 的 HTTP 实现；
//! - `trace`：AI 调用记录，供体验台展示原始问答与耗时。

pub mod drafts;
pub mod engine;
pub mod facts;
pub mod live;
pub mod policy;
pub mod ports;
pub mod prompts;
pub mod scripted;
pub mod trace;

pub use engine::BioAiEngine;
