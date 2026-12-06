//! [阶段一 / 模块 1] 行星生态与物理仿真沙盒。
//!
//! 纯确定性 Code 引擎：零 AI 调用、零资金限制、零 I/O，只依赖 `contracts`。
//! 可以无头跑在终端验收台里，也可以原样嵌进发售版客户端。
//!
//! 当前是架构骨架：每个子系统都按《MVP 落地方案》的公式形态硬编码实现，
//! 系数是占位值，尚未调平（调平属于 Gate 1 的工作）。
//!
//! | 子系统 | 文件 | 方案对应 |
//! | --- | --- | --- |
//! | 星球定义 + 宜居度 | `planet.rs` | 锈铁荒漠 Rust-1 初始值、胜利条件 |
//! | 18 基因静态表 + 菌株组装 | `genes.rs` | 细菌 / 真菌 / 病毒各 6 个节点 |
//! | 大气与气候 | `atmosphere.rs` | 温室温度模型、大氧化反应 |
//! | 菌群生态 | `ecology.rs` | 逻辑斯蒂增长、ATP 过载、本土竞争 |
//! | 火箭投放 | `launch.rs` | 探针 / 方舟 |
//! | 确定性随机数 | `rng.rs` | 固定种子比特级可复现 |
//! | 引擎 | `engine.rs` | `IEcoSimEngine` 实现 |

mod atmosphere;
mod ecology;
mod engine;
mod genes;
mod launch;
mod planet;
mod rng;

pub use ecology::{ATP_BUDGET, CARRYING_CAPACITY};
pub use engine::EcoSimEngine;
pub use genes::{GENE_TABLE, GeneNode, GeneTrack, assemble_strain, chassis, genes_of};
pub use planet::{
    HABITABLE_O2_PCT, HABITABLE_TEMP_C, RADIATION_SAFE_IDX, RUST_ONE, SOIL_ARABLE, TOXIN_SAFE_IDX,
};
