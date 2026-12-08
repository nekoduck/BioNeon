//! 存档：整局状态写成一段 JSON 文本。
//!
//! 存的是 [`Session`]：账本、事件账本、图纸、逐回合战报，外加交给生态引擎的指令流水。
//! 生态引擎内部的状态（大气、冰盖、菌群、随机数）不在接口上，存档里没有它；读档时
//! 用同一个种子重开星球，把指令流水重放一遍。阶段一是纯确定性的，同种子同操作逐位一致，
//! 重放出来就是存档时的那颗星球。AI 的产出不重放：头条、突变、裁定都原样存在战报里。

use contracts::{IEcoSimEngine, PlanetSnapshot};
use serde::{Deserialize, Serialize};

use crate::session::{EcoCommand, Session};

/// 存档格式版本。格式变了就加一，老存档读的时候直接拒绝。
pub const SAVE_FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SaveFile {
    format: u32,
    session: Session,
}

/// 把一局状态写成存档文本。
pub fn write(session: &Session) -> String {
    let file = SaveFile {
        format: SAVE_FORMAT,
        session: session.clone(),
    };
    // 结构里只有字符串键和有限的数，序列化不会失败；万一失败，给一段读档时会被拒绝的文本。
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// 从存档文本读回一局状态。读不出来时返回中文原因。
pub fn read(text: &str) -> Result<Session, String> {
    let file: SaveFile =
        serde_json::from_str(text).map_err(|error| format!("存档读不出来：{error}"))?;
    if file.format != SAVE_FORMAT {
        return Err(format!(
            "存档是第 {} 版格式，当前程序只认第 {SAVE_FORMAT} 版",
            file.format
        ));
    }
    Ok(file.session)
}

/// 照指令流水把生态引擎重建到这一局现在的样子，返回重放出来的星球快照。
pub fn rebuild_eco(eco: &mut dyn IEcoSimEngine, session: &Session) -> PlanetSnapshot {
    let mut planet = eco.init_planet(session.seed);
    for command in &session.eco_log {
        match command {
            EcoCommand::Deploy {
                strain,
                payload_tier,
            } => eco.deploy_strain(strain.clone(), *payload_tier),
            EcoCommand::Step { patches } => {
                let patches = (!patches.is_empty()).then(|| patches.clone());
                planet = eco.step_turn(patches).0;
            }
        }
    }
    planet
}
