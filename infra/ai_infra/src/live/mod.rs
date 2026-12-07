//! 真实 AI 端口：HTTP 接入 Jev（TypeSafe System-1）与 LLM（Claude Messages API）。
//!
//! Jev 与 LLM 的请求 / 回包处理各自独立（[`jev`] / [`llm`]）。[`deepseek`] 是被 Claude 拒答时的
//! 兜底 LLM，也各写一份协议逻辑；[`fallback`] 把主、兜底两个 LLM 组合起来。[`http`] 只造共用的
//! HTTP 客户端（代理 + 根证书），不含协议逻辑。
//!
//! 各模块的流水线、阈值、钳制都不动：流水线只认 `ports` 的两个 trait，这里换的只是 trait 背后的实现。

mod http;

pub mod deepseek;
pub mod fallback;
pub mod jev;
pub mod llm;

pub use deepseek::LiveDeepSeek;
pub use fallback::FallbackLlm;
pub use jev::LiveJev;
pub use llm::LiveLlm;

use crate::ports::{AiError, JevJudge, LlmGenerator, LlmTask};
use crate::trace::{TraceLog, TracedJev, TracedLlm};

/// 真实 Jev：读 `JEV_KEY`。给了调用记录就套一层记录。
pub fn jev_from_env<T: LlmTask>(log: Option<&TraceLog<T>>) -> Result<Box<dyn JevJudge>, AiError> {
    let jev: Box<dyn JevJudge> = Box::new(LiveJev::from_env()?);
    Ok(match log {
        Some(log) => Box::new(TracedJev::new(jev, log.clone())),
        None => jev,
    })
}

/// 真实 LLM：Claude 读 `CLAUDE_KEY`；配了 `DPSK_KEY` 时，Claude 拒答的请求由 DeepSeek 兜底。
/// 给了调用记录就给主、兜底各套一层记录，兜底切换在记录里看得见。
pub fn llm_from_env<T: LlmTask>(
    log: Option<&TraceLog<T>>,
) -> Result<Box<dyn LlmGenerator<T>>, AiError> {
    fn traced<T: LlmTask>(
        inner: Box<dyn LlmGenerator<T>>,
        source: &str,
        log: Option<&TraceLog<T>>,
    ) -> Box<dyn LlmGenerator<T>> {
        match log {
            Some(log) => Box::new(TracedLlm::new(inner, source, log.clone())),
            None => inner,
        }
    }

    let claude = traced(Box::new(LiveLlm::from_env()?), "Claude", log);
    match LiveDeepSeek::from_env() {
        Ok(deepseek) => {
            let deepseek = traced(Box::new(deepseek), "DeepSeek（兜底）", log);
            Ok(Box::new(FallbackLlm::new(claude, deepseek)))
        }
        // 没配 DPSK_KEY：没有兜底，只有主模型。拒答仍按“没有产出”降级。
        Err(_) => Ok(claude),
    }
}

/// 兜底 LLM 配没配（只看 `DPSK_KEY` 在不在，不验证 key 是否有效）。
pub fn fallback_configured() -> bool {
    std::env::var(deepseek::API_KEY_ENV).is_ok_and(|key| !key.trim().is_empty())
}
