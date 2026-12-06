//! 硬编码阶段的 AI：照剧本作答的 Jev 和 LLM，不发任何网络请求。
//!
//! 剧本是写死的表加固定规则，让方案 Gate 2 的典型结局直接成立：
//! 许愿式魔改被拦截或吃到致命 ATP 惩罚，有真实生物学依据的巧思合成成功，
//! 温和状态不触发突变，极端压力下给出与星球事实一致的突变体。
//!
//! 接入真实 Jev / LLM 时，被替换的只有这个目录；流水线、阈值和钳制规则不动。

pub mod ideas;
pub mod mutations;

mod jev;
mod llm;

pub use jev::ScriptedJev;
pub use llm::ScriptedLlm;
