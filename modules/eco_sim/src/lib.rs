//! [阶段一 / 模块 1] 行星生态与物理仿真沙盒：`IEcoSimEngine` 的实现。
//!
//! 只依赖 `contracts`。纯确定性 Code：零 AI 调用、零资金限制。
//!
//! - [`atmosphere`]：温室温度模型、大氧化反应、冰盖反照率、臭氧屏蔽；
//! - [`ecology`]：环境适应度、ATP 能量守恒、逻辑斯蒂增殖、本土生态、病毒宿主；
//! - [`planet`]：宜居指数；
//! - [`genes`]：18 个预设基因与三种底盘的静态参数表；
//! - [`launch`]：探针 / 方舟投放结算；
//! - [`engine`]：按固定顺序逐年推进的引擎；
//! - [`rng`]：确定性随机数（只用于探针着陆）。

pub mod atmosphere;
pub mod ecology;
pub mod engine;
pub mod genes;
pub mod launch;
pub mod planet;
pub mod rng;

pub use engine::EcoSimEngine;
