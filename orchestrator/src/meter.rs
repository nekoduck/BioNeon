//! AI 调用计量：每调完一次 AI 模块，从模块的调用记录里取出这次新增的调用，
//! 逐条转成契约里的 [`AiCallRecord`]。
//!
//! 只有真实装配才计量。硬编码装配不发 AI 请求；它的剧本调用也不记，因为耗时每次运行都不一样，
//! 记进存档就不能逐字节复现了。

use std::time::Duration;

use bio_ai::ports::{AiError, Usage};
use contracts::{AiCallRecord, SourceModule};

/// 两个 AI 模块的调用记录，以及各自已经取到第几条。
#[derive(Default)]
pub struct AiMeter {
    bio: Option<bio_ai::trace::TraceLog>,
    earth: Option<earth_ai::trace::TraceLog>,
    bio_taken: usize,
    earth_taken: usize,
}

impl AiMeter {
    /// 不计量（硬编码装配）。
    pub fn off() -> Self {
        Self::default()
    }

    /// 计量这两份调用记录。
    pub fn new(bio: bio_ai::trace::TraceLog, earth: earth_ai::trace::TraceLog) -> Self {
        let bio_taken = bio.len();
        let earth_taken = earth.len();
        Self {
            bio: Some(bio),
            earth: Some(earth),
            bio_taken,
            earth_taken,
        }
    }

    /// 取出 `module` 在 `step` 这一步新发出的调用。
    pub fn take(&mut self, turn: u32, module: SourceModule, step: &str) -> Vec<AiCallRecord> {
        match module {
            SourceModule::BioAi => {
                let Some(log) = &self.bio else {
                    return Vec::new();
                };
                let calls = log.since(self.bio_taken);
                self.bio_taken += calls.len();
                calls
                    .iter()
                    .map(|call| Call::from_bio(call).record(turn, module, step))
                    .collect()
            }
            SourceModule::EarthAi => {
                let Some(log) = &self.earth else {
                    return Vec::new();
                };
                let calls = log.since(self.earth_taken);
                self.earth_taken += calls.len();
                calls
                    .iter()
                    .map(|call| Call::from_earth(call).record(turn, module, step))
                    .collect()
            }
            SourceModule::EcoSim | SourceModule::Orchestrator => Vec::new(),
        }
    }
}

/// 两个模块的调用记录任务类型不同，先拆成共同的几样。
struct Call<'a> {
    task: String,
    provider: String,
    elapsed: Duration,
    usage: Option<&'a Usage>,
    /// 请求失败的原因；回包到了、模块却没收下时，是没收下的原因。
    error: Option<String>,
}

impl<'a> Call<'a> {
    fn from_bio(call: &'a bio_ai::trace::AiCall) -> Self {
        let (task, provider, rejected) = match call {
            bio_ai::trace::AiCall::Jev { .. } => ("jev".to_owned(), "Jev".to_owned(), None),
            bio_ai::trace::AiCall::Llm {
                source,
                request,
                outcome,
                ..
            } => (
                request.task.name().to_owned(),
                source.clone(),
                outcome
                    .as_ref()
                    .ok()
                    .and_then(|json| bio_ai::drafts::rejection(request.task, json)),
            ),
        };
        Self {
            task,
            provider,
            elapsed: call.elapsed(),
            usage: call.usage(),
            error: failure(call.error(), rejected),
        }
    }

    fn from_earth(call: &'a earth_ai::trace::AiCall) -> Self {
        let (task, provider, rejected) = match call {
            earth_ai::trace::AiCall::Jev { .. } => ("jev".to_owned(), "Jev".to_owned(), None),
            earth_ai::trace::AiCall::Llm {
                source,
                request,
                outcome,
                ..
            } => (
                request.task.name().to_owned(),
                source.clone(),
                outcome
                    .as_ref()
                    .ok()
                    .and_then(|json| earth_ai::drafts::rejection(request.task, json)),
            ),
        };
        Self {
            task,
            provider,
            elapsed: call.elapsed(),
            usage: call.usage(),
            error: failure(call.error(), rejected),
        }
    }

    fn record(self, turn: u32, module: SourceModule, step: &str) -> AiCallRecord {
        AiCallRecord {
            turn,
            module,
            step: step.to_owned(),
            task: self.task,
            provider: self.provider,
            model: self
                .usage
                .map(|usage| usage.model.clone())
                .unwrap_or_default(),
            error_zh: self.error,
            latency_ms: u64::try_from(self.elapsed.as_millis()).unwrap_or(u64::MAX),
            input_tokens: self.usage.map_or(0, |usage| usage.input_tokens),
            output_tokens: self.usage.map_or(0, |usage| usage.output_tokens),
            cost_usd: self.usage.and_then(|usage| usage.cost_usd),
        }
    }
}

/// 调用失败的原因：请求本身失败，或者回包到了、模块没收下。
fn failure(error: Option<&AiError>, rejected: Option<AiError>) -> Option<String> {
    match (error, rejected) {
        (Some(error), _) => Some(error.to_string()),
        (None, Some(rejected)) => Some(format!("回包到了，模块没收下：{rejected}")),
        (None, None) => None,
    }
}
