//! 结局判定：一年全部结算完（含质询）之后，由 Code 按固定顺序核对。
//!
//! 胜负条件来自方案的 MVP 规格：20 回合内宜居指数 ≥ 80 即胜利；资金小于 0，
//! 或连续 3 回合公众 / 政府信任崩盘即失败。冰球团灭是 Gate 4 点名的结局，判定线是这里定的。

use contracts::{
    EndingReport, GameEnding, HABITABILITY_WIN_THRESHOLD, MVP_TOTAL_TURNS, PlanetSnapshot,
};
use eco_sim::atmosphere::ICEBALL_TEMP_C;

use crate::rules;
use crate::session::Session;

/// 这一年结算完之后分没分出结局。从上到下第一条命中的生效：
///
/// 1. 宜居指数到了胜利线：胜利。同一年账上是负的也算赢，星球已经改造成了；
/// 2. 星球是冰球，而且落过地的工程菌一株不剩：冰球团灭；
/// 3. 现金小于 0：这一年的拨款、注资、众筹都已经算进去了，仍然是负的，就是没人肯再出钱；
/// 4. 政府信任或公众热度连续崩盘满 3 回合：项目被叫停；
/// 5. 20 回合打完。
pub fn judge(session: &Session) -> Option<EndingReport> {
    let turn = session.turn;
    let planet = &session.ledger.planet;
    let earth = &session.ledger.earth;
    let strains = &session.ledger.strains;

    let (ending, summary_zh) = if planet.habitability >= HABITABILITY_WIN_THRESHOLD {
        (
            GameEnding::HabitableVictory,
            format!(
                "第 {turn} 回合，锈铁荒漠的宜居指数达到 {:.0}，越过胜利线 {HABITABILITY_WIN_THRESHOLD:.0}：\
                 {}。项目账上还有 {:.0} M$。",
                planet.habitability,
                readings_zh(planet),
                earth.cash_musd
            ),
        )
    } else if planet.temp_c <= ICEBALL_TEMP_C
        && !strains.is_empty()
        && strains.iter().all(|strain| strain.biomass <= 0.0)
    {
        let start = PlanetSnapshot::default();
        (
            GameEnding::IceballWipeout,
            format!(
                "第 {turn} 回合，锈铁荒漠冻成了冰球，落过地的 {} 株工程菌全部灭绝：{}。\
                 开局时甲烷有 {:.1}%、气温 {:.0}°C。项目终止。",
                strains.len(),
                readings_zh(planet),
                start.ch4_pct,
                start.temp_c
            ),
        )
    } else if earth.cash_musd < 0.0 {
        (
            GameEnding::Bankruptcy,
            format!(
                "第 {turn} 回合结算后，账上是 {:.0} M$：这一回合的拨款、注资和众筹都算进去了，还是没能付清开销。\
                 资金断链，项目破产清算。星球停在宜居指数 {:.0}（{}）。",
                earth.cash_musd,
                planet.habitability,
                readings_zh(planet)
            ),
        )
    } else if session.gov_collapse_streak >= rules::COLLAPSE_TURNS {
        (
            GameEnding::TrustCollapse,
            format!(
                "第 {turn} 回合，政府信任连续 {} 回合不高于 {:.0}，议会叫停了项目。\
                 账上还剩 {:.0} M$，星球停在宜居指数 {:.0}。",
                rules::COLLAPSE_TURNS,
                rules::COLLAPSE_LEVEL,
                earth.cash_musd,
                planet.habitability
            ),
        )
    } else if session.hype_collapse_streak >= rules::COLLAPSE_TURNS {
        (
            GameEnding::TrustCollapse,
            format!(
                "第 {turn} 回合，公众热度连续 {} 回合不高于 {:.0}，项目无人问津、就地解散。\
                 账上还剩 {:.0} M$，星球停在宜居指数 {:.0}。",
                rules::COLLAPSE_TURNS,
                rules::COLLAPSE_LEVEL,
                earth.cash_musd,
                planet.habitability
            ),
        )
    } else if turn >= MVP_TOTAL_TURNS {
        (
            GameEnding::TimeUp,
            format!(
                "{MVP_TOTAL_TURNS} 回合期满，宜居指数停在 {:.0}，没到胜利线 {HABITABILITY_WIN_THRESHOLD:.0}（{}）。\
                 账上还剩 {:.0} M$。",
                planet.habitability,
                readings_zh(planet),
                earth.cash_musd
            ),
        )
    } else {
        return None;
    };

    Some(EndingReport {
        ending,
        turn,
        summary_zh,
    })
}

/// 结局的中文名。
pub fn ending_zh(ending: GameEnding) -> &'static str {
    match ending {
        GameEnding::HabitableVictory => "宜居胜利",
        GameEnding::Bankruptcy => "资金断链破产",
        GameEnding::TrustCollapse => "信任崩盘",
        GameEnding::IceballWipeout => "大氧化冰球团灭",
        GameEnding::TimeUp => "20 回合期满",
    }
}

/// 结局的英文事实（写进事件账本）。
pub fn ending_en(report: &EndingReport, planet: &PlanetSnapshot, cash_musd: f64) -> String {
    let outcome = match report.ending {
        GameEnding::HabitableVictory => "the planet reached the habitability win threshold",
        GameEnding::Bankruptcy => "the project ran out of cash and was liquidated",
        GameEnding::TrustCollapse => {
            "trust collapsed for three straight years and the project was shut down"
        }
        GameEnding::IceballWipeout => {
            "the planet froze into an iceball and every engineered strain went extinct"
        }
        GameEnding::TimeUp => "the 20-year window closed below the habitability win threshold",
    };
    format!(
        "The project ended at turn {}: {outcome}. Habitability {:.0}, mean temperature {:.1} C, \
         oxygen {:.1}%, methane {:.1}%, cash {:.0} M$.",
        report.turn, planet.habitability, planet.temp_c, planet.o2_pct, planet.ch4_pct, cash_musd
    )
}

fn readings_zh(planet: &PlanetSnapshot) -> String {
    format!(
        "气温 {:.1}°C、氧气 {:.1}%、甲烷 {:.1}%",
        planet.temp_c, planet.o2_pct, planet.ch4_pct
    )
}
