//! AI 调用记录：给任意 Jev / LLM 实现套一层，记下每次调用的请求、回答与耗时。
//!
//! 体验台靠它展示 Jev 的原始回答、LLM 的原始输出（包括接口最终只返回 `None` 或降级结果的时候），
//! 并统计延迟。记录不参与流水线的任何判断。

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ports::{
    AiError, JevJudge, JevRequest, JevResponse, LlmGenerator, LlmRequest, LlmTask, Usage,
};

/// 一次 AI 调用。
#[derive(Debug, Clone, PartialEq)]
pub enum AiCall<T: LlmTask> {
    Jev {
        request: JevRequest,
        outcome: Result<JevResponse, AiError>,
        elapsed: Duration,
        /// 服务方报的用量；剧本后端没有。
        usage: Option<Usage>,
    },
    Llm {
        /// 哪个生成器做的这次调用（如 "Claude"、"DeepSeek（兜底）"、"剧本"）。
        source: String,
        request: LlmRequest<T>,
        /// 成功时是 LLM 返回的 JSON 文本。
        outcome: Result<String, AiError>,
        elapsed: Duration,
        /// 服务方报的用量；剧本后端没有。
        usage: Option<Usage>,
    },
}

impl<T: LlmTask> AiCall<T> {
    pub fn elapsed(&self) -> Duration {
        match self {
            Self::Jev { elapsed, .. } | Self::Llm { elapsed, .. } => *elapsed,
        }
    }

    pub fn usage(&self) -> Option<&Usage> {
        match self {
            Self::Jev { usage, .. } | Self::Llm { usage, .. } => usage.as_ref(),
        }
    }

    /// 这次调用失败的原因；成功时为 `None`。
    pub fn error(&self) -> Option<&AiError> {
        match self {
            Self::Jev { outcome, .. } => outcome.as_ref().err(),
            Self::Llm { outcome, .. } => outcome.as_ref().err(),
        }
    }
}

/// 可共享的调用记录：克隆出来的每一份都指向同一份记录。
#[derive(Debug)]
pub struct TraceLog<T: LlmTask> {
    calls: Arc<Mutex<Vec<AiCall<T>>>>,
}

impl<T: LlmTask> Clone for TraceLog<T> {
    fn clone(&self) -> Self {
        Self {
            calls: Arc::clone(&self.calls),
        }
    }
}

impl<T: LlmTask> Default for TraceLog<T> {
    fn default() -> Self {
        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl<T: LlmTask> TraceLog<T> {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<AiCall<T>>> {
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
    pub fn since(&self, start: usize) -> Vec<AiCall<T>> {
        self.lock().iter().skip(start).cloned().collect()
    }

    fn push(&self, call: AiCall<T>) {
        self.lock().push(call);
    }
}

/// 带记录的 Jev。
pub struct TracedJev<T: LlmTask> {
    inner: Box<dyn JevJudge>,
    log: TraceLog<T>,
}

impl<T: LlmTask> TracedJev<T> {
    pub fn new(inner: Box<dyn JevJudge>, log: TraceLog<T>) -> Self {
        Self { inner, log }
    }
}

impl<T: LlmTask> JevJudge for TracedJev<T> {
    fn fan_out(&self, request: &JevRequest) -> Result<JevResponse, AiError> {
        self.fan_out_metered(request).0
    }

    fn fan_out_metered(
        &self,
        request: &JevRequest,
    ) -> (Result<JevResponse, AiError>, Option<Usage>) {
        let started = Instant::now();
        let (outcome, usage) = self.inner.fan_out_metered(request);
        self.log.push(AiCall::Jev {
            request: request.clone(),
            outcome: outcome.clone(),
            elapsed: started.elapsed(),
            usage: usage.clone(),
        });
        (outcome, usage)
    }
}

/// 带记录的 LLM。`source` 标明是哪个生成器，兜底切换才看得见。
pub struct TracedLlm<T: LlmTask> {
    inner: Box<dyn LlmGenerator<T>>,
    source: String,
    log: TraceLog<T>,
}

impl<T: LlmTask> TracedLlm<T> {
    pub fn new(
        inner: Box<dyn LlmGenerator<T>>,
        source: impl Into<String>,
        log: TraceLog<T>,
    ) -> Self {
        Self {
            inner,
            source: source.into(),
            log,
        }
    }
}

impl<T: LlmTask> LlmGenerator<T> for TracedLlm<T> {
    fn generate(&self, request: &LlmRequest<T>) -> Result<String, AiError> {
        self.generate_metered(request).0
    }

    fn generate_metered(
        &self,
        request: &LlmRequest<T>,
    ) -> (Result<String, AiError>, Option<Usage>) {
        let started = Instant::now();
        let (outcome, usage) = self.inner.generate_metered(request);
        self.log.push(AiCall::Llm {
            source: self.source.clone(),
            request: request.clone(),
            outcome: outcome.clone(),
            elapsed: started.elapsed(),
            usage: usage.clone(),
        });
        (outcome, usage)
    }
}
