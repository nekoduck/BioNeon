//! [阶段一 / 模块 1] 行星生态仿真沙盒：`IEcoSimEngine` 的硬编码实现。
//!
//! 只依赖 `contracts`。零 AI 调用、零资金限制。
//!
//! - [`script`]：Rust-1 的硬编码剧本（五条阶梯、达标线、规则常量）；
//! - [`genes`]：18 个预设基因与三种底盘的数值表；
//! - [`engine`]：按写死的规则逐年推进的引擎；
//! - [`rng`]：确定性随机数，只用于探针坠毁判定。

pub mod engine;
pub mod genes;
pub mod rng;
pub mod script;

pub use engine::EcoSimEngine;
