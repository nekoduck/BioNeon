//! 兜底装饰器：主 LLM 被内容安全分类器拒答时，换兜底 LLM 再试一次。
//!
//! 只认 `AiError::Refused`。网络失败、结构不符一律原样抛出不兜底：换个模型重试这些问题没有意义，
//! 还会白费一次调用。它对具体是哪家 LLM 无知——主、兜底都只是 `LlmGenerator`，所以这一层逻辑
//! 很薄，也能套在任意两个生成器上。

use crate::ports::{AiError, LlmGenerator, LlmRequest, LlmTask};

/// 主 LLM 拒答时切到兜底 LLM 的组合生成器。
pub struct FallbackLlm<T: LlmTask> {
    primary: Box<dyn LlmGenerator<T>>,
    fallback: Box<dyn LlmGenerator<T>>,
}

impl<T: LlmTask> FallbackLlm<T> {
    pub fn new(primary: Box<dyn LlmGenerator<T>>, fallback: Box<dyn LlmGenerator<T>>) -> Self {
        Self { primary, fallback }
    }
}

impl<T: LlmTask> LlmGenerator<T> for FallbackLlm<T> {
    fn generate(&self, request: &LlmRequest<T>) -> Result<String, AiError> {
        match self.primary.generate(request) {
            Err(error) if error.is_refusal() => self.fallback.generate(request),
            other => other,
        }
    }
}
