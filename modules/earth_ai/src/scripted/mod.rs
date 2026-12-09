//! 硬编码阶段的 AI：照剧本作答的 Jev 和 LLM，不发任何网络请求。
//!
//! 剧本是写死的表加固定规则，让方案 Gate 3 的典型结局直接成立：
//! 连续画饼先涨热度、拿到钱，再被拆穿暴雷；老实路线靠政府拨款慢慢走，画饼路线靠 VC 对赌和众筹；
//! 质询时摆烂、甩锅许愿、坦诚止损各有各的下场；到期的承诺被拿原话打脸。
//!
//! 剧本怎么认人：
//! - 发言按关键词归成四种口径（`statements`），英文摘要以口径的固定短语开头；
//! - 辩护按关键词归成几种风格（`defenses`），英文摘要以风格的固定短语开头；
//! - 一年的数据按变化量归成五种场景，预期值归成三档（`scenes`）。
//!
//! 剧本 Jev（`jev`）拿“口径 × 场景 × 预期档位”查分数表；剧本 LLM（`llm`）从
//! `newsroom` / `scientists` / `hearing` 取台词，台词里的数字只取自 state。
//!
//! 接入真实 Jev / LLM 时，被替换的只有这个目录；流水线、阈值和结算规则不动。

pub mod defenses;
pub mod scenes;
pub mod statements;

mod hearing;
mod jev;
mod llm;
mod newsroom;
mod scientists;

pub use jev::ScriptedJev;
pub use llm::ScriptedLlm;
