//! 把一局的状态拼成双屏视图。只读，不改任何状态。

use contracts::{
    EarthSnapshot, GameView, HabitabilityCheck, HeadquartersView, ObservatoryView, PlanetLook,
    PlanetSnapshot,
};
use earth_ai::ledger::{CovenantTerms, PromiseMemory, PromiseRecord};
use eco_sim::atmosphere::ICEBALL_TEMP_C;
use eco_sim::ecology::ATP_BUDGET;
use eco_sim::planet::habitability_checklist;

use crate::rules;
use crate::session::Session;
use crate::workshop;

/// 状态球的颜色档。从上到下第一条命中的生效：冰球 → 冰白；宜居过半 → 翠绿；
/// 工程菌铺开 → 紫褐；否则还是开局的锈红。
pub fn planet_look(planet: &PlanetSnapshot, engineered_biomass: f64) -> PlanetLook {
    if planet.temp_c <= ICEBALL_TEMP_C {
        PlanetLook::IceWhite
    } else if planet.habitability >= rules::GREEN_HABITABILITY {
        PlanetLook::Green
    } else if engineered_biomass >= rules::SPREAD_BIOMASS {
        PlanetLook::PurpleBrown
    } else {
        PlanetLook::RustRed
    }
}

/// 宜居指数的五项明细：阶段一的计分规则原样转出来。
pub fn habitability_items(planet: &PlanetSnapshot) -> Vec<HabitabilityCheck> {
    habitability_checklist(planet)
        .iter()
        .map(|item| HabitabilityCheck {
            name_zh: item.name_zh.to_owned(),
            target_zh: item.target_zh.to_owned(),
            value: item.value,
            met: item.met,
            score: item.score(),
            weight: item.weight,
        })
        .collect()
}

/// 对赌条款的中文说明；没有对赌时为空串。条款不是 Code 写的格式时原样给出。
pub fn covenant_zh(earth: &EarthSnapshot) -> String {
    match earth.active_covenant.trim() {
        "" => String::new(),
        line => {
            CovenantTerms::parse(line).map_or_else(|| line.to_owned(), |terms| terms.describe_zh())
        }
    }
}

/// 承诺账本里的一条，写成中文：原话还在核心记忆里就引原话。
fn promise_zh(line: &str, memories: &[String]) -> String {
    let Some(record) = PromiseRecord::parse(line) else {
        return line.to_owned();
    };
    let target = record.check.as_ref().map_or_else(String::new, |check| {
        format!("（验收：{}）", check.target_zh())
    });
    let deadline = match (record.due_turn, record.closed) {
        (_, Some((closed, outcome))) => {
            format!("第 {closed} 回合到期结账：{}{target}", outcome.name_zh())
        }
        (Some(due), None) => format!("第 {due} 回合到期{target}"),
        (None, None) => format!("没有期限{target}"),
    };
    match PromiseMemory::find(memories, &record) {
        Some(memory) => format!(
            "第 {} 回合立下，{deadline}：“{}”",
            record.made_turn, memory.quote_zh
        ),
        None => format!("第 {} 回合立下，{deadline}", record.made_turn),
    }
}

/// 承诺账本的中文说明。`pinned_memories` 用来找回玩家的原话。
pub fn promises_zh(earth: &EarthSnapshot, pinned_memories: &[String]) -> Vec<String> {
    earth
        .promised_milestones
        .iter()
        .map(|line| promise_zh(line, pinned_memories))
        .collect()
}

/// 当前的双屏视图。
pub fn game_view(session: &Session) -> GameView {
    let ledger = &session.ledger;
    let pinned_memories = session.pinned_memories();
    GameView {
        seed: session.seed,
        turn: session.turn,
        phase: session.phase,
        ending: session.ending.clone(),
        observatory: ObservatoryView {
            planet: ledger.planet.clone(),
            look: planet_look(&ledger.planet, session.engineered_biomass()),
            habitability_items: habitability_items(&ledger.planet),
            iceball_temp_c: ICEBALL_TEMP_C,
            strains: ledger.strains.clone(),
            pending_patches: session.pending_patches.clone(),
            gene_catalog: workshop::gene_catalog(),
            atp_budget: ATP_BUDGET,
            designs: session.designs.clone(),
            probe_fee_musd: rules::PROBE_FEE_MUSD,
            ark_fee_musd: rules::ARK_FEE_MUSD,
            launches_this_turn: session.launches_this_turn.clone(),
            commercial_rider_zh: session
                .commercial_rider_due
                .then(|| rules::COMMERCIAL_STRAIN_NAME.to_owned()),
        },
        headquarters: HeadquartersView {
            covenant_zh: covenant_zh(&ledger.earth),
            promises_zh: promises_zh(&ledger.earth, &pinned_memories),
            earth: ledger.earth.clone(),
            pinned_memories,
            crisis: session.crisis.clone(),
            collapse_level: rules::COLLAPSE_LEVEL,
            collapse_turns: rules::COLLAPSE_TURNS,
            hype_collapse_streak: session.hype_collapse_streak,
            gov_collapse_streak: session.gov_collapse_streak,
        },
    }
}
