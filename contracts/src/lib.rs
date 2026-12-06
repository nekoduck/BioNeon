//! [底座 / Day 0 冻结] 全局唯一数据契约与接口总线。
//!
//! 约束：
//! - 只有数据定义与 trait 声明，不含业务逻辑；
//! - 所有模块（`eco_sim` / `bio_ai` / `earth_ai` / 编排器 / 客户端）只依赖本 crate 通信，
//!   模块之间禁止互相依赖（由 Cargo 依赖图强制）；
//! - 全部类型可 serde 序列化：既是存档格式，也是喂给 Jev / LLM 的状态切片来源。

pub mod interfaces;
pub mod models;

pub use interfaces::*;
pub use models::*;
