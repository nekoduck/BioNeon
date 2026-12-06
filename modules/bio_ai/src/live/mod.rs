//! 真实 AI 端口：HTTP 接入 Jev（TypeSafe System-1）与 LLM（Claude Messages API）。
//!
//! 方案“各写一份”：Jev 与 LLM 的请求 / 回包处理各自独立（[`jev`] / [`llm`]），
//! 阶段三再考虑合并。[`http`] 只造共用的 HTTP 客户端（代理 + 根证书），不含协议逻辑；
//! [`schema`] 放 Claude 结构化输出的 JSON Schema。
//!
//! 流水线、阈值、钳制、事件记录都不动：`engine` 只认 `ports` 的两个 trait，
//! 这里换的只是 trait 背后的实现。

mod http;
mod schema;

pub mod jev;
pub mod llm;

pub use jev::LiveJev;
pub use llm::LiveLlm;
