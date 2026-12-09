//! 契约里各个枚举的中文叫法，以及菌株、补丁的一行描述。

use contracts::{
    CrisisKind, GameEnding, GamePhase, MediaAngle, PayloadTier, PlanetLook, Scientist,
    SourceModule, StrainCategory, StrainModifiers, StrainSpec, SynthesisOutcome,
};

/// 状态球：颜色名和一句说明。
pub fn look_zh(look: PlanetLook) -> (&'static str, &'static str) {
    match look {
        PlanetLook::RustRed => ("锈红", "锈铁荒漠，工程菌还没成气候"),
        PlanetLook::PurpleBrown => ("紫褐", "工程菌已经铺开，星球在被改造"),
        PlanetLook::IceWhite => ("冰白", "整颗星球冻成了冰球"),
        PlanetLook::Green => ("翠绿", "宜居指数过了半程"),
    }
}

/// 状态球在终端里的颜色（ANSI 256 色）。
pub fn look_ansi(look: PlanetLook) -> &'static str {
    match look {
        PlanetLook::RustRed => "\u{1b}[38;5;166m",
        PlanetLook::PurpleBrown => "\u{1b}[38;5;96m",
        PlanetLook::IceWhite => "\u{1b}[38;5;153m",
        PlanetLook::Green => "\u{1b}[38;5;41m",
    }
}

pub const ANSI_RESET: &str = "\u{1b}[0m";

pub fn category_zh(category: StrainCategory) -> &'static str {
    match category {
        StrainCategory::Bacteria => "细菌",
        StrainCategory::Fungi => "真菌",
        StrainCategory::Virus => "病毒",
    }
}

pub fn tier_zh(payload_tier: PayloadTier) -> &'static str {
    match payload_tier {
        PayloadTier::Probe => "探针",
        PayloadTier::Ark => "方舟",
    }
}

/// 事件 / 调用来自哪个模块。
pub fn module_zh(module: SourceModule) -> &'static str {
    match module {
        SourceModule::EcoSim => "生态仿真",
        SourceModule::BioAi => "基因工坊",
        SourceModule::EarthAi => "地球结算",
        SourceModule::Orchestrator => "编排器",
    }
}

pub fn phase_zh(phase: GamePhase) -> &'static str {
    match phase {
        GamePhase::Planning => "备战",
        GamePhase::Crisis => "质询",
        GamePhase::Over => "已结局",
    }
}

pub fn ending_zh(ending: GameEnding) -> &'static str {
    match ending {
        GameEnding::HabitableVictory => "宜居胜利",
        GameEnding::Bankruptcy => "资金断链破产",
        GameEnding::TrustCollapse => "信任崩盘",
        GameEnding::IceballWipeout => "大氧化冰球团灭",
        GameEnding::TimeUp => "20 回合期满",
    }
}

/// 危机的名字和筹码的含义。
pub fn crisis_zh(kind: CrisisKind) -> (&'static str, &'static str) {
    match kind {
        CrisisKind::VcCovenantReview => ("ApexVC 对赌质询", "ApexVC 要追回的金额"),
        CrisisKind::GovHearing => ("政府听证会", "冻结待议的续拨款"),
    }
}

pub fn angle_zh(angle: MediaAngle) -> &'static str {
    match angle {
        MediaAngle::Miracle => "奇迹",
        MediaAngle::Mediocre => "平庸",
        MediaAngle::EcoColonialism => "生态殖民",
        MediaAngle::Scam => "骗局",
    }
}

pub fn scientist_zh(scientist: Scientist) -> &'static str {
    match scientist {
        Scientist::DrChen => "Dr. Chen",
        Scientist::DrVance => "Dr. Vance",
    }
}

pub fn synthesis_zh(outcome: SynthesisOutcome) -> &'static str {
    match outcome {
        SynthesisOutcome::Synthesized => "合成成功",
        SynthesisOutcome::RejectedAsCheat => "驳回：许愿式无敌词条",
        SynthesisOutcome::RejectedAsImplausible => "驳回：不符合生物学",
        SynthesisOutcome::Unavailable => "这一次没有产出",
    }
}

/// 去掉末尾多余的 0：14.0 → “14”，2.50 → “2.5”。
pub fn trim_number(value: f64, decimals: usize) -> String {
    let shown = format!("{value:.decimals$}");
    let shown = if shown.contains('.') {
        shown.trim_end_matches('0').trim_end_matches('.')
    } else {
        shown.as_str()
    };
    if shown == "-0" {
        "0".to_owned()
    } else {
        shown.to_owned()
    }
}

/// 带符号的增量：`+0.3` / `-15`。
fn signed_number(value: f64, decimals: usize) -> String {
    let shown = trim_number(value, decimals);
    if value > 0.0 && shown != "0" {
        format!("+{shown}")
    } else {
        shown
    }
}

/// 补丁改了哪些属性，只列非零项。
pub fn modifiers_zh(modifiers: &StrainModifiers) -> String {
    let fields = [
        ("ATP", modifiers.atp_cost, 1),
        ("增殖率", modifiers.growth_rate, 2),
        ("产氧", modifiers.o2_delta, 2),
        ("产甲烷", modifiers.ch4_delta, 2),
        ("降毒", modifiers.toxin_clear_rate, 1),
        ("抗辐射", modifiers.radiation_resist, 0),
        ("耐温下限", modifiers.temp_min, 0),
        ("耐温上限", modifiers.temp_max, 0),
        ("变异风险", modifiers.mutation_risk, 2),
    ];
    let parts: Vec<String> = fields
        .iter()
        .filter(|(_, value, _)| value.abs() > 1e-9)
        .map(|(name, value, decimals)| format!("{name} {}", signed_number(*value, *decimals)))
        .collect();
    if parts.is_empty() {
        "没有数值变化".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// 一株菌的性状：代谢产出只列非零项，其余固定列出。
pub fn traits_zh(strain: &StrainSpec) -> String {
    let mut parts = Vec::new();
    for (name, value) in [
        ("产氧", strain.o2_delta),
        ("产甲烷", strain.ch4_delta),
        ("降毒", strain.toxin_clear_rate),
    ] {
        if value.abs() > 1e-9 {
            parts.push(format!("{name} {}", trim_number(value, 2)));
        }
    }
    parts.push(format!("增殖率 {}", trim_number(strain.growth_rate, 2)));
    parts.push(format!(
        "耐温 {}~{}°C",
        trim_number(strain.temp_min, 0),
        trim_number(strain.temp_max, 0)
    ));
    parts.push(format!(
        "抗辐射 {}",
        trim_number(strain.radiation_resist, 0)
    ));
    parts.push(format!("变异风险 {}", trim_number(strain.mutation_risk, 2)));
    parts.join(" · ")
}
