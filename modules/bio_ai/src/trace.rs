//! AI 调用记录：给任意 Jev / LLM 实现套一层，记下每次调用的请求、回答与耗时。
//!
//! 体验台靠它展示 Jev 的原始回答（包括没触发突变、接口只返回 `None` 的时候），并统计延迟。
//! 记录不参与流水线的任何判断。

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ports::{AiError, JevJudge, JevRequest, JevResponse, LlmGenerator, LlmRequest};

/// 一次 AI 调用。
#[derive(Debug, Clone, PartialEq)]
pub enum AiCall {
    Jev {
        request: JevRequest,
        outcome: Result<JevResponse, AiError>,
        elapsed: Duration,
    },
    Llm {
        /// 哪个生成器做的这次调用（如 "Claude"、"DeepSeek（兜底）"、"剧本"）。
        source: String,
        request: LlmRequest,
        /// 成功时是 LLM 返回的 JSON 文本。
        outcome: Result<String, AiError>,
        elapsed: Duration,
    },
}

impl AiCall {
    pub fn elapsed(&self) -> Duration {
        match self {
            Self::Jev { elapsed, .. } | Self::Llm { elapsed, .. } => *elapsed,
        }
    }
}

/// 可共享的调用记录：克隆出来的每一份都指向同一份记录。
#[derive(Debug, Clone, Default)]
pub struct TraceLog {
    calls: Arc<Mutex<Vec<AiCall>>>,
}

impl TraceLog {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<AiCall>> {
        // 记录只是追加，线程 panic 留下的锁中毒不影响数据可用性。
        self.calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 已记录的调用次数。先记下它，之后用 [`TraceLog::since`] 取出这之后新增的调用。
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// 第 `start` 次之后的全部调用。
    pub fn since(&self, start: usize) -> Vec<AiCall> {
        self.lock().iter().skip(start).cloned().collect()
    }

    fn push(&self, call: AiCall) {
        self.lock().push(call);
    }
}

/// 带记录的 Jev。
pub struct TracedJev {
    inner: Box<dyn JevJudge>,
    log: TraceLog,
}

impl TracedJev {
    pub fn new(inner: Box<dyn JevJudge>, log: TraceLog) -> Self {
        Self { inner, log }
    }
}

impl JevJudge for TracedJev {
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError> {
        let started = Instant::now();
        let outcome = self.inner.fan_out(request);
        self.log.push(AiCall::Jev {
            request: request.clone(),
            outcome: outcome.clone(),
            elapsed: started.elapsed(),
        });
        outcome
    }
}

/// 带记录的 LLM。`source` 标明是哪个生成器，兜底切换才看得见。
pub struct TracedLlm {
    inner: Box<dyn LlmGenerator>,
    source: String,
    log: TraceLog,
}

impl TracedLlm {
    pub fn new(inner: Box<dyn LlmGenerator>, source: impl Into<String>, log: TraceLog) -> Self {
        Self {
            inner,
            source: source.into(),
            log,
        }
    }
}

impl LlmGenerator for TracedLlm {
    fn generate(&self, request: &LlmRequest) -> Result<String, AiError> {
        let started = Instant::now();
        let outcome = self.inner.generate(request);
        self.log.push(AiCall::Llm {
            source: self.source.clone(),
            request: request.clone(),
            outcome: outcome.clone(),
            elapsed: started.elapsed(),
        });
        outcome
    }
}
