//! 生态突变剧本：按 Code 算好的事实，用固定规则归入一个场景，每个场景对应
//! 一组 Jev 回答和（过线的场景）一份 LLM 突变体草稿。
//!
//! 草稿里的数字全部取自 state，所以写出来的描述不会和星球事实对不上。

use contracts::StrainModifiers;

use crate::drafts::{MutationDraft, PatchDraft};
use crate::ports::{AiError, AiState};
use crate::prompts::{self, keys};

/// 剧本要用到的事实，从 state 里读回。
#[derive(Debug, Clone, PartialEq)]
pub struct PressureReading {
    /// 刚结算完的那一回合：同一场景有多个变体时按它轮换。
    pub turn: u32,
    pub temp_c: f64,
    pub temp_change_c: f64,
    pub o2_pct: f64,
    pub o2_change: f64,
    pub native_biomass: f64,
    pub native_change_pct: f64,
    /// 工程菌总量的相对变化（%）：负数是死亡比例。
    pub engineered_change_pct: f64,
    pub most_declined: Option<String>,
    pub top_o2_producer: Option<String>,
    pub top_ch4_producer: Option<String>,
    pub virus: Option<String>,
    pub largest_cellular: Option<String>,
}

impl PressureReading {
    pub fn from_state(state: &AiState) -> Result<Self, AiError> {
        let number = |key: &str| {
            state
                .number(key)
                .ok_or_else(|| AiError::Unavailable(format!("硬编码剧本需要 state 里的数值 {key}")))
        };
        let id = |key: &str| state.get(key).map(str::to_owned);
        // 回合数是整数，写进 state 时没有小数位，读回来不会有舍入。
        let turn = number(keys::TURN)? as u32;
        Ok(Self {
            turn,
            temp_c: number(keys::TEMP_C)?,
            temp_change_c: number(keys::TEMP_CHANGE_C)?,
            o2_pct: number(keys::O2_PCT)?,
            o2_change: number(keys::O2_CHANGE)?,
            native_biomass: number(keys::NATIVE_BIOMASS)?,
            native_change_pct: number(keys::NATIVE_CHANGE_PCT)?,
            engineered_change_pct: number(keys::ENGINEERED_CHANGE_PCT)?,
            most_declined: id(keys::MOST_DECLINED_STRAIN),
            top_o2_producer: id(keys::TOP_O2_PRODUCER),
            top_ch4_producer: id(keys::TOP_CH4_PRODUCER),
            virus: id(keys::VIRUS_STRAIN),
            largest_cellular: id(keys::LARGEST_CELLULAR_STRAIN),
        })
    }
}

/// 选择压力场景。前五个过唤醒线，后三个不过线。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scene {
    /// 冰点以下继续降温，工程菌大量冻死，本土菌还在（这个场景的突变体都是和本土菌共生）。
    /// 本土菌已经灭绝时不归这一类，按死亡比例落到后面的场景。
    ColdCrash,
    /// 氧气猛涨，毒杀了大批本土厌氧菌。
    OxygenShock,
    /// 本土宿主快被杀光，病毒断粮。
    HostCollapse,
    /// 星球过热还在快速升温，产甲烷菌仍在场。
    MethaneRunaway,
    /// 其他原因造成的大规模死亡。
    DieOff,
    /// 中度受挫。
    Moderate,
    /// 轻微波动。
    Mild,
    /// 风平浪静。
    Calm,
}

impl Scene {
    /// 固定规则，从上到下第一条命中的生效。
    pub fn classify(reading: &PressureReading) -> Self {
        let die_off = reading.engineered_change_pct;
        if die_off <= -30.0
            && reading.temp_change_c <= -3.0
            && reading.temp_c < 0.0
            && reading.native_biomass > 0.0
            && reading.most_declined.is_some()
        {
            Self::ColdCrash
        } else if reading.o2_change >= 3.0
            && reading.native_change_pct <= -30.0
            && reading.native_biomass > 0.0
            && reading.top_o2_producer.is_some()
        {
            Self::OxygenShock
        } else if reading.virus.is_some()
            && reading.largest_cellular.is_some()
            && reading.native_biomass <= 1.5
            && reading.native_change_pct <= -30.0
        {
            Self::HostCollapse
        } else if reading.temp_change_c >= 10.0
            && reading.temp_c >= 30.0
            && reading.top_ch4_producer.is_some()
        {
            Self::MethaneRunaway
        } else if die_off <= -40.0 && reading.most_declined.is_some() {
            Self::DieOff
        } else if die_off <= -15.0
            || reading.temp_change_c <= -5.0
            || reading.native_change_pct <= -30.0
        {
            Self::Moderate
        } else if die_off <= -5.0
            || reading.temp_change_c <= -2.0
            || reading.native_change_pct <= -10.0
            || reading.o2_change.abs() >= 2.0
        {
            Self::Mild
        } else {
            Self::Calm
        }
    }

    /// Jev Noul：是否存在足以催生关键突变的选择压力。
    pub fn pressure(self) -> f64 {
        match self {
            Self::ColdCrash => 0.91,
            Self::OxygenShock => 0.88,
            Self::HostCollapse => 0.86,
            Self::MethaneRunaway => 0.84,
            Self::DieOff => 0.80,
            Self::Moderate => 0.58,
            Self::Mild => 0.21,
            Self::Calm => 0.06,
        }
    }

    /// Jev Choice：突变方向。
    pub fn direction(self) -> &'static str {
        match self {
            Self::ColdCrash => "symbiosis",
            Self::OxygenShock => "predation",
            Self::HostCollapse => "parasitic_escape",
            Self::MethaneRunaway | Self::DieOff => "runaway_growth",
            Self::Moderate | Self::Mild | Self::Calm => prompts::DIRECTION_NONE,
        }
    }

    /// Jev Score 1-10：生态崩溃风险。
    pub fn collapse_risk(self) -> u8 {
        match self {
            Self::ColdCrash => 9,
            Self::OxygenShock => 7,
            Self::HostCollapse => 8,
            Self::MethaneRunaway => 6,
            Self::DieOff => 7,
            Self::Moderate => 5,
            Self::Mild => 3,
            Self::Calm => 1,
        }
    }

    /// LLM 草稿：这个场景下的突变体。同一场景有多个变体时按回合数轮换：
    /// 连着几年落在同一个场景里，每年出的是不同的突变体；同一回合的事实永远对应同一份草稿，
    /// 读档接着玩和不读档直接玩出的是同一个。不过线的场景没有草稿。
    pub fn mutation_draft(self, reading: &PressureReading) -> Option<MutationDraft> {
        match self {
            Self::ColdCrash => {
                let target = reading.most_declined.as_deref()?;
                Some(if reading.turn % 2 == 0 {
                    under_ice_mat(reading, target)
                } else {
                    ice_vein_lodger(reading, target)
                })
            }
            Self::OxygenShock => Some(cyanophage_predator(
                reading,
                reading.top_o2_producer.as_deref()?,
            )),
            Self::HostCollapse => Some(escaped_phage(
                reading,
                reading.virus.as_deref()?,
                reading.largest_cellular.as_deref()?,
            )),
            Self::MethaneRunaway => Some(thermophile_bloom(
                reading,
                reading.top_ch4_producer.as_deref()?,
            )),
            Self::DieOff => {
                let target = reading.most_declined.as_deref()?;
                Some(match reading.turn % 3 {
                    0 => hypermutator(reading, target),
                    1 => necromass_glutton(reading, target),
                    _ => unchecked_divider(reading, target),
                })
            }
            Self::Moderate | Self::Mild | Self::Calm => None,
        }
    }
}

fn patch(
    target: &str,
    trait_name_zh: &str,
    mechanism_zh: &str,
    hidden_side_effect_zh: &str,
    fact_en: String,
    modifiers: StrainModifiers,
) -> PatchDraft {
    PatchDraft {
        target_strain_id: target.to_owned(),
        trait_name_zh: trait_name_zh.to_owned(),
        mechanism_zh: mechanism_zh.to_owned(),
        hidden_side_effect_zh: hidden_side_effect_zh.to_owned(),
        fact_en,
        modifiers: modifiers.into(),
    }
}

/// 冷崩溃 · 变体一：幸存者与本土硫细菌结成冰下菌席。
fn under_ice_mat(reading: &PressureReading, target: &str) -> MutationDraft {
    let drop = -reading.temp_change_c;
    let temp = reading.temp_c;
    let die = -reading.engineered_change_pct;
    MutationDraft {
        name_zh: "冰下共生菌席".to_owned(),
        description_zh: format!(
            "气温一年内下降 {drop:.1}°C，跌到 {temp:.1}°C，工程菌死掉 {die:.0}%。\
             幸存的 {target} 钻进冰层下的盐水脉，与本土厌氧硫细菌叠成层状菌席：\
             硫细菌的代谢余热替它保温，它把有机碳回馈给对方。"
        ),
        fact_en: format!(
            "After temperature fell {drop:.1}C to {temp:.1}C and {die:.0}% of engineered \
             biomass died, survivors of strain {target} fused with native sulfur bacteria into \
             an under-ice symbiotic mat."
        ),
        patches: vec![patch(
            target,
            "冰下共生菌席",
            "与本土硫细菌结成互养菌席，靠对方的代谢余热在冰下存活：\
             耐温下限再降 15°C，维持能耗由双方分担。",
            "菌席离不开硫细菌，增殖被对方的节奏拖慢。",
            "formed an under-ice symbiotic mat with native sulfur bacteria: survives 15 C \
             colder and spends less ATP, but grows more slowly."
                .to_owned(),
            StrainModifiers {
                temp_min: -15.0,
                atp_cost: -0.5,
                growth_rate: -0.10,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 冷崩溃 · 变体二：幸存者寄居在冰晶缝隙的防冻黏液里。
fn ice_vein_lodger(reading: &PressureReading, target: &str) -> MutationDraft {
    let drop = -reading.temp_change_c;
    let temp = reading.temp_c;
    let die = -reading.engineered_change_pct;
    MutationDraft {
        name_zh: "冰晶寄居共生体".to_owned(),
        description_zh: format!(
            "气温一年内下降 {drop:.1}°C，跌到 {temp:.1}°C，工程菌死掉 {die:.0}%。\
             {target} 的幸存细胞被本土硫细菌分泌的防冻黏液包住，寄居在冰晶缝隙里：\
             对方提供黏液，它提供有机碳，两者合起来还顺带氧化周围的硫化物。"
        ),
        fact_en: format!(
            "After temperature fell {drop:.1}C to {temp:.1}C and {die:.0}% of engineered \
             biomass died, survivors of strain {target} became lodgers inside ice-crystal \
             veins, wrapped in antifreeze slime secreted by native sulfur bacteria."
        ),
        patches: vec![patch(
            target,
            "冰晶寄居共生体",
            "寄居在冰晶缝隙的防冻黏液里：耐温下限再降 20°C，共生体顺带氧化硫化物。",
            "寄居体几乎停止分裂，只是活着。",
            "became an ice-vein lodger protected by native antifreeze slime: survives 20 C \
             colder and clears some toxins, but barely divides."
                .to_owned(),
            StrainModifiers {
                temp_min: -20.0,
                growth_rate: -0.20,
                toxin_clear_rate: 0.5,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 氧气冲击：耐氧的本土硫杆菌开始捕食产氧菌。
fn cyanophage_predator(reading: &PressureReading, target: &str) -> MutationDraft {
    let rise = reading.o2_change;
    let o2 = reading.o2_pct;
    let native_loss = -reading.native_change_pct;
    MutationDraft {
        name_zh: "噬蓝硫杆菌".to_owned(),
        description_zh: format!(
            "氧气一年内上升 {rise:.1} 个百分点，到 {o2:.1}%，本土厌氧硫细菌死掉 {native_loss:.0}%。\
             活下来的一支进化出了耐氧能力，并开始直接捕食氧气的来源：\
             它附着在 {target} 的细胞表面，分泌裂解酶吸食内容物。"
        ),
        fact_en: format!(
            "After oxygen rose {rise:.1} points to {o2:.1}% and killed {native_loss:.0}% of \
             native biomass, a surviving native sulfur bacterium became oxygen-tolerant and \
             started preying on strain {target}."
        ),
        patches: vec![patch(
            target,
            "遭噬蓝硫杆菌捕食",
            "耐氧的本土硫杆菌附着在细胞表面并裂解细胞，菌群的增殖和产氧同时下滑。",
            "捕食压力逼着菌群加快变异。",
            "is preyed upon by an oxygen-tolerant native sulfur bacterium, losing growth and \
             oxygen output."
                .to_owned(),
            StrainModifiers {
                growth_rate: -0.25,
                o2_delta: -0.4,
                mutation_risk: 0.05,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 宿主崩溃：断粮的病毒跳到己方工程菌上。
fn escaped_phage(reading: &PressureReading, virus: &str, cell: &str) -> MutationDraft {
    let native_loss = -reading.native_change_pct;
    let native = reading.native_biomass;
    MutationDraft {
        name_zh: "跨界逃逸噬菌体".to_owned(),
        description_zh: format!(
            "本土宿主一年内减少 {native_loss:.0}%，只剩 {native:.1}。\
             断粮的 {virus} 里出现了尾丝蛋白突变株，识别的受体从本土菌换成了工程菌：\
             它开始感染你自己的 {cell}。"
        ),
        fact_en: format!(
            "With native hosts down {native_loss:.0}% to {native:.1}, a tail-fiber mutant of \
             virus strain {virus} jumped hosts and began infecting engineered strain {cell}."
        ),
        patches: vec![
            patch(
                virus,
                "宿主范围跃迁",
                "尾丝蛋白突变，宿主从本土菌换成工程菌，重新有了充足的宿主。",
                "逃逸株摆脱了靶向约束，后续突变更快。",
                format!(
                    "jumped hosts from native microbes to engineered strain {cell}, regaining \
                     growth and mutating faster."
                ),
                StrainModifiers {
                    growth_rate: 0.20,
                    mutation_risk: 0.10,
                    ..StrainModifiers::default()
                },
            ),
            patch(
                cell,
                "遭逃逸噬菌体感染",
                "被己方病毒的逃逸株持续裂解，菌群增殖明显下滑。",
                "幸存细胞靠削减表面受体自保，吸收养分变慢，能耗上升。",
                format!("is being lysed by an escaped phage derived from virus strain {virus}."),
                StrainModifiers {
                    growth_rate: -0.30,
                    atp_cost: 0.5,
                    ..StrainModifiers::default()
                },
            ),
        ],
    }
}

/// 失控升温：嗜热的产甲烷突变株越热长得越快。
fn thermophile_bloom(reading: &PressureReading, target: &str) -> MutationDraft {
    let rise = reading.temp_change_c;
    let temp = reading.temp_c;
    MutationDraft {
        name_zh: "嗜热产甲烷暴发株".to_owned(),
        description_zh: format!(
            "气温一年内上升 {rise:.1}°C，到 {temp:.1}°C。\
             {target} 里一支丢掉密度调控基因的嗜热突变株占了上风：\
             越热长得越快，产的甲烷越多，甲烷又让星球更热。"
        ),
        fact_en: format!(
            "After temperature rose {rise:.1}C to {temp:.1}C, a heat-loving mutant of strain \
             {target} lost its density control: it grows faster and emits more methane as the \
             planet warms."
        ),
        patches: vec![patch(
            target,
            "嗜热失控增殖",
            "密度调控基因失活，耐温上限抬高 10°C，产甲烷通路超量表达。",
            "失控株不再响应基因锁，变异风险上升。",
            "lost its density control and now thrives in heat, growing faster and emitting \
             more methane."
                .to_owned(),
            StrainModifiers {
                growth_rate: 0.30,
                ch4_delta: 1.0,
                temp_max: 10.0,
                mutation_risk: 0.10,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 大规模死亡 · 变体一：靠高突变率试错活下来的幸存株。
fn hypermutator(reading: &PressureReading, target: &str) -> MutationDraft {
    let die = -reading.engineered_change_pct;
    let temp = reading.temp_c;
    let o2 = reading.o2_pct;
    MutationDraft {
        name_zh: "高突变幸存株".to_owned(),
        description_zh: format!(
            "工程菌一年内死掉 {die:.0}%（当前气温 {temp:.1}°C，氧气 {o2:.1}%）。\
             {target} 的幸存者里，DNA 错配修复失活的高突变株靠快速试错活了下来：\
             基因组精简、分裂加快，但不再稳定。"
        ),
        fact_en: format!(
            "After {die:.0}% of engineered biomass died (temperature {temp:.1}C, O2 {o2:.1}%), \
             a hypermutator lineage of strain {target} survived: leaner and faster, but \
             genetically unstable."
        ),
        patches: vec![patch(
            target,
            "高突变幸存株",
            "错配修复失活，基因组精简，分裂周期缩短，维持能耗下降。",
            "高突变率会不断丢掉你设计的功能基因。",
            "survived the die-off as a hypermutator lineage: faster and leaner, but \
             genetically unstable."
                .to_owned(),
            StrainModifiers {
                growth_rate: 0.25,
                atp_cost: -0.5,
                mutation_risk: 0.20,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 大规模死亡 · 变体二：幸存者改吃同类的残骸，疯长。
fn necromass_glutton(reading: &PressureReading, target: &str) -> MutationDraft {
    let die = -reading.engineered_change_pct;
    let temp = reading.temp_c;
    let o2 = reading.o2_pct;
    MutationDraft {
        name_zh: "残骸暴食株".to_owned(),
        description_zh: format!(
            "工程菌一年内死掉 {die:.0}%（当前气温 {temp:.1}°C，氧气 {o2:.1}%）。\
             遍地都是同类的残骸，{target} 的一支幸存者丢掉了营养感应的开关，\
             泡在死细胞释放的有机碳和磷里敞开了分裂：长得快，也省事。"
        ),
        fact_en: format!(
            "After {die:.0}% of engineered biomass died (temperature {temp:.1}C, O2 {o2:.1}%), \
             a lineage of strain {target} lost its nutrient-sensing brake and began bingeing on \
             the remains of its own dead."
        ),
        patches: vec![patch(
            target,
            "残骸暴食株",
            "营养感应开关失活，直接吸收死细胞释放的有机碳和磷：分裂加快，维持能耗下降。",
            "残骸吃完之后，这种长法供不起。",
            "lost its nutrient-sensing brake and feeds on the remains of dead cells: divides \
             faster at a lower running cost, for as long as the remains last."
                .to_owned(),
            StrainModifiers {
                growth_rate: 0.30,
                atp_cost: -0.3,
                mutation_risk: 0.10,
                ..StrainModifiers::default()
            },
        )],
    }
}

/// 大规模死亡 · 变体三：细胞周期检查点失活，分裂停不下来。
fn unchecked_divider(reading: &PressureReading, target: &str) -> MutationDraft {
    let die = -reading.engineered_change_pct;
    let temp = reading.temp_c;
    let o2 = reading.o2_pct;
    MutationDraft {
        name_zh: "分裂失控株".to_owned(),
        description_zh: format!(
            "工程菌一年内死掉 {die:.0}%（当前气温 {temp:.1}°C，氧气 {o2:.1}%）。\
             {target} 的幸存者里，一支细胞周期检查点失活的谱系占了上风：\
             不等 DNA 复制完就分裂，分裂得比谁都快，子代却一代比一代小。"
        ),
        fact_en: format!(
            "After {die:.0}% of engineered biomass died (temperature {temp:.1}C, O2 {o2:.1}%), \
             a lineage of strain {target} with a broken cell-cycle checkpoint took over: it \
             divides before its DNA has finished copying."
        ),
        patches: vec![patch(
            target,
            "分裂失控株",
            "细胞周期检查点失活，不等 DNA 复制完就分裂：增殖大幅加快。",
            "分裂太快，能耗上升，复制出错的子代越来越多。",
            "lost its cell-cycle checkpoint: divides much faster, at a higher ATP cost and \
             with more replication errors."
                .to_owned(),
            StrainModifiers {
                growth_rate: 0.35,
                atp_cost: 0.5,
                mutation_risk: 0.15,
                ..StrainModifiers::default()
            },
        )],
    }
}
