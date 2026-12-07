//! 真实 AI 端口：HTTP 接入 Jev（TypeSafe System-1）与 LLM（Claude Messages API）。
//!
//! 方案“各写一份”：Jev 与 LLM 的请求 / 回包处理各自独立（[`jev`] / [`llm`]），
//! 阶段三再考虑合并。[`deepseek`] 是被 Claude 拒答时的兜底 LLM，也各写一份协议逻辑；
//! [`fallback`] 把主、兜底两个 LLM 组合起来。[`http`] 只造共用的 HTTP 客户端（代理 + 根证书），
//! 不含协议逻辑；[`schema`] 放 Claude 结构化输出的 JSON Schema。
//!
//! 流水线、阈值、钳制、事件记录都不动：`engine` 只认 `ports` 的两个 trait，
//! 这里换的只是 trait 背后的实现。

mod http;
mod schema;

pub mod deepseek;
pub mod fallback;
pub mod jev;
pub mod llm;

pub use deepseek::LiveDeepSeek;
pub use fallback::FallbackLlm;
pub use jev::LiveJev;
pub use llm::LiveLlm;
