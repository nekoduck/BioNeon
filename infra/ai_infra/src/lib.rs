//! [共享基础设施] Jev（System-1 判断）与 LLM（System-2 生成）的调用端口、调用记录和真实 HTTP 客户端。
//!
//! `bio_ai` 与 `earth_ai` 都依赖它，二者之间仍然互不依赖。这里只放与玩法无关的东西：
//! - `ports`：两个端口 trait 和请求 / 回答类型。LLM 请求对“任务”泛型：每个模块定义自己的任务枚举，
//!   实现 [`ports::LlmTask`]，告诉真实客户端用哪个模型档位、多大输出预算、哪份 JSON Schema；
//! - `trace`：给任意端口实现套一层调用记录，供体验台展示原始问答与耗时；
//! - `live`：TypeSafe Jev、Claude、DeepSeek（Claude 拒答时兜底）的 HTTP 实现；
//! - `text`：LLM 写出来的文本的通用整理（中文里的半角标点换成全角）。
//!
//! 提示词、阈值、钳制、剧本都留在各模块里：它们是玩法，不是基础设施。
//! 端口也不进 `contracts`：`contracts` 管模块之间怎么通信，这里管模块自己怎么调用 AI。

pub mod live;
pub mod ports;
pub mod text;
pub mod trace;
