//! [阶段四 / 模块 4] 主循环编排器与 MVP 总装：`ITurnOrchestrator` 的实现。
//!
//! 这是装配点：三个模块彼此不依赖，只有这里同时依赖它们。回合流程只走三个接口的十个方法
//! （`IEcoSimEngine` 五个、`IBioAIEngine` 两个、`IEarthAIEngine` 三个），不碰任何模块的内部状态。
//! 另外从模块里借用三样公开的东西，都不是流程：
//! - `eco_sim::genes`：18 个预设基因的目录和组装规则（基因工坊要展示、要组装）；
//! - `earth_ai::ledger`：核心记忆、对赌条款、承诺条目的书写格式（把近期大事写成记忆、
//!   把账本条目翻成给玩家看的中文）；
//! - 两个 AI 模块的 `trace`：真实装配时读它们的调用记录，统计延迟与成本。
//!
//! 模块结构：
//! - `orchestrator`：`TurnOrchestrator`，五步时序和状态机；
//! - `session`：一局游戏的全部状态（单一事实来源 `WorldLedger`、事件账本、图纸、战报），可整体序列化；
//! - `rules`：编排器自己的规则表（发射费、崩盘线、裁剪节奏、商业菌株、状态球颜色）；
//! - `workshop`：基因工坊的目录、组装和起名；
//! - `endings`：结局判定和结语；
//! - `save`：存档格式，以及读档时怎样重建生态引擎；
//! - `meter`：把 AI 模块的调用记录转成契约里的调用记录；
//! - `view`：把状态拼成双屏视图。

pub mod endings;
pub mod meter;
pub mod orchestrator;
pub mod rules;
pub mod save;
pub mod session;
pub mod view;
pub mod workshop;

pub use orchestrator::TurnOrchestrator;
