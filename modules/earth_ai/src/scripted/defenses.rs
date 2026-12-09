//! 质询辩护的剧本：按写死的关键词表把辩护归成几种风格，给出英文摘要。
//!
//! 英文摘要以风格的固定短语开头（如 `Candid stop-loss plan: …`），剧本 Jev 靠这个开头查分数表。

use super::statements::{count_and_strip, deadline};
use crate::drafts::DefenseBriefDraft;

/// 辩护的风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefenseStyle {
    /// 无赖摆烂：拒绝回答、拒绝条件，或者干脆不说话。
    Stonewall,
    /// 只甩锅：把问题推给别人，自己什么都不认，也不给任何东西。
    Blame,
    /// 精准甩锅并给新承诺。
    BlameAndPromise,
    /// 空泛安抚：“请相信我们”。
    Vague,
    /// 只认错，没有方案。
    Admission,
    /// 有整改方案，但不认错。
    Plan,
    /// 坦诚止损方案：认账，加具体整改步骤。
    Candid,
    /// 认账、有方案，但顺手也推了一部分责任出去。
    CandidWithBlame,
    /// 接受质询方开出的条件（“我签”）。
    Accept,
}

impl DefenseStyle {
    pub const ALL: [Self; 9] = [
        Self::Stonewall,
        Self::Blame,
        Self::BlameAndPromise,
        Self::Vague,
        Self::Admission,
        Self::Plan,
        Self::Candid,
        Self::CandidWithBlame,
        Self::Accept,
    ];

    /// 英文摘要的固定开头。
    pub fn lead_en(self) -> &'static str {
        match self {
            Self::Stonewall => "Stonewalling",
            Self::Blame => "Blame-shifting only",
            Self::BlameAndPromise => "Blame-shifting with a new promise",
            Self::Vague => "Vague reassurance",
            Self::Admission => "Admission without a plan",
            Self::Plan => "Corrective plan without an admission",
            Self::Candid => "Candid stop-loss plan",
            Self::CandidWithBlame => "Candid plan with some blame-shifting",
            Self::Accept => "Agreement",
        }
    }

    /// 从英文摘要的开头认出风格。
    pub fn of_summary(summary_en: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|style| summary_en.starts_with(style.lead_en()))
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::Stonewall => "无赖摆烂",
            Self::Blame => "只甩锅",
            Self::BlameAndPromise => "甩锅并给新承诺",
            Self::Vague => "空泛安抚",
            Self::Admission => "只认错、没方案",
            Self::Plan => "有方案、不认错",
            Self::Candid => "坦诚止损方案",
            Self::CandidWithBlame => "坦诚方案，带一点甩锅",
            Self::Accept => "接受条件",
        }
    }
}

/// 摆烂、拒绝的字眼。
const STONEWALL_WORDS: [&str; 30] = [
    "无可奉告",
    "关我什么事",
    "关我屁事",
    "爱怎样怎样",
    "爱咋咋",
    "随便你",
    "随你们",
    "看着办",
    "要钱没有",
    "要命一条",
    "摆烂",
    "懒得",
    "无所谓",
    "告我",
    "告去",
    "有本事",
    "没什么好说",
    "没什么可说",
    "不想解释",
    "不解释",
    "呵呵",
    "不签",
    "拒绝",
    "不同意",
    "不接受",
    "休想",
    "做梦",
    "找我律师",
    "跟律师谈",
    "不回答",
];

/// 否认、喊冤的字眼：算甩锅，但没有具体的甩锅对象。先于认账字眼匹配并拿掉（“不承认”不算“承认”）。
const DENY_WORDS: [&str; 16] = [
    "不承认",
    "不认错",
    "不认账",
    "不道歉",
    "没有夸大",
    "没夸大",
    "不是我的错",
    "不是我们的错",
    "责任不在",
    "不怪我",
    "都怪",
    "冤枉",
    "污蔑",
    "抹黑",
    "断章取义",
    "没有任何问题",
];

/// 甩锅对象：关键词 →（中文叫法，英文叫法）。
const BLAME_TARGETS: [(&str, &str, &str); 22] = [
    ("供应商", "供应商", "the telemetry supplier"),
    ("承包商", "承包商", "a contractor"),
    ("外包", "外包团队", "an outsourced team"),
    ("前任", "前任", "their predecessor"),
    ("上一任", "前任", "their predecessor"),
    ("太阳风暴", "太阳风暴", "a solar storm"),
    ("耀斑", "太阳耀斑", "a solar flare"),
    ("不可抗力", "不可抗力", "force majeure"),
    ("遥测故障", "遥测故障", "faulty telemetry"),
    ("遥测模块", "遥测模块", "a faulty telemetry module"),
    ("传感器", "传感器", "faulty sensors"),
    ("媒体", "媒体", "the press"),
    ("记者", "记者", "the press"),
    ("竞争对手", "竞争对手", "a competitor"),
    ("做空", "做空机构", "short sellers"),
    ("Chen", "Dr. Chen", "Dr. Chen"),
    ("老陈", "Dr. Chen", "Dr. Chen"),
    ("Vance", "Dr. Vance", "Dr. Vance"),
    ("科学组", "科学组", "the science team"),
    ("运营团队", "运营团队", "the operations team"),
    ("公关部", "公关部", "the PR department"),
    ("天气", "天气", "the weather"),
];

/// 认账的字眼。
const ADMIT_WORDS: [&str; 22] = [
    "责任在我",
    "责任在项目组",
    "我的责任",
    "我负全责",
    "我的错",
    "我们错了",
    "我错了",
    "判断失误",
    "说过头",
    "说满了",
    "夸大了",
    "夸大的",
    "承认",
    "认错",
    "认账",
    "道歉",
    "对不起",
    "抱歉",
    "坦白",
    "我签发的",
    "不找借口",
    "没达标就是没达标",
];

/// 新承诺的字眼。
const PROMISE_WORDS: [&str; 14] = [
    "保证",
    "承诺",
    "一定",
    "必定",
    "肯定能",
    "下个季度",
    "下一回合",
    "下回合",
    "明年",
    "再给",
    "军令状",
    "翻倍",
    "达标",
    "交出",
];

/// 整改步骤：关键词 →（中文叫法，英文叫法）。
const PLAN_STEPS: [(&str, &str, &str); 22] = [
    ("暂停", "暂停新菌株投放", "pause new strain launches"),
    ("叫停", "叫停新菌株投放", "pause new strain launches"),
    ("冻结", "冻结扩张预算", "freeze the expansion budget"),
    ("削减", "削减开销", "cut spending"),
    ("缩减", "缩减开销", "cut spending"),
    ("砍掉", "砍掉非核心预算", "cut spending"),
    ("裁员", "裁员", "staff cuts"),
    ("裁掉", "裁员", "staff cuts"),
    ("降薪", "管理层降薪", "management pay cuts"),
    (
        "稳住",
        "先稳住温室气体",
        "stabilise the greenhouse gases first",
    ),
    ("补种", "补种产甲烷菌", "reseed the methanogens"),
    ("分阶段", "分阶段验收", "staged milestones"),
    ("里程碑", "分阶段验收", "staged milestones"),
    ("审计", "第三方审计", "a third-party audit"),
    ("第三方", "第三方复核", "a third-party audit"),
    ("公开全部", "公开全部遥测", "publish all telemetry"),
    ("公开原始", "公开原始遥测", "publish all telemetry"),
    ("公开完整", "公开完整遥测", "publish all telemetry"),
    ("托管", "资金托管", "put the funds in escrow"),
    ("更正", "发布更正声明", "issue a public correction"),
    ("撤回", "撤回不实表述", "retract the overstated claims"),
    (
        "审核",
        "通稿先过科学组审核",
        "have the science team vet every statement",
    ),
];

/// 英文摘要里代表“主动提出削减开销”的步骤：剧本 Jev 据此判资本附加条件。
pub const CUT_STEPS_EN: [&str; 3] = ["cut spending", "staff cuts", "management pay cuts"];

/// 接受条件的说法。只在辩护很短、又没有别的内容时才算数。
const ACCEPT_WORDS: [&str; 12] = [
    "我签",
    "签字",
    "签了",
    "同意",
    "接受",
    "成交",
    "可以",
    "好的",
    "没问题",
    "照办",
    "答应",
    "就这么办",
];
/// 单独一个字就算接受的说法。
const ACCEPT_SINGLE: [&str; 3] = ["签", "好", "行"];
/// 接受条件的辩护最多这么长。
const ACCEPT_MAX_CHARS: usize = 20;

/// 一段辩护里读出来的内容。
#[derive(Debug, Clone, PartialEq)]
pub struct DefenseReading {
    pub style: DefenseStyle,
    /// 甩锅对象（中文叫法 / 英文叫法）；只喊冤、没点名时为 `None`。
    pub blame_target: Option<(&'static str, &'static str)>,
    /// 提到的整改步骤（中文叫法 / 英文叫法），按出现在表里的顺序，去重。
    pub steps: Vec<(&'static str, &'static str)>,
}

impl DefenseReading {
    /// 甩锅对象的中文叫法；没点名时说“别人”。
    pub fn blame_zh(&self) -> &'static str {
        self.blame_target.map_or("别人", |(zh, _)| zh)
    }

    /// 前两条整改步骤，顿号连接。
    pub fn steps_zh(&self) -> String {
        self.steps
            .iter()
            .take(2)
            .map(|(zh, _)| *zh)
            .collect::<Vec<_>>()
            .join("、")
    }

    /// 有没有主动提出削减开销。
    pub fn offers_cuts(&self) -> bool {
        self.steps.iter().any(|(_, en)| CUT_STEPS_EN.contains(en))
    }
}

fn is_accept(text: &str) -> bool {
    let core = text.trim_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_punctuation() || "，。！？、；：“”".contains(c)
    });
    ACCEPT_SINGLE.contains(&core)
        || (text.chars().count() <= ACCEPT_MAX_CHARS
            && ACCEPT_WORDS.iter().any(|word| text.contains(word)))
}

/// 读一段辩护：归风格，摘出甩锅对象和整改步骤。
pub fn read(defense_zh: &str) -> DefenseReading {
    let text = defense_zh.trim();
    let blame_target = BLAME_TARGETS
        .iter()
        .find(|(word, _, _)| text.contains(word))
        .map(|(_, zh, en)| (*zh, *en));
    let mut steps: Vec<(&'static str, &'static str)> = Vec::new();
    for (word, zh, en) in PLAN_STEPS {
        if text.contains(word) && !steps.iter().any(|(_, seen)| *seen == en) {
            steps.push((zh, en));
        }
    }

    let stonewall = STONEWALL_WORDS.iter().any(|word| text.contains(word));
    let mut rest = text.to_owned();
    let denies = count_and_strip(&mut rest, &DENY_WORDS) > 0;
    let admits = count_and_strip(&mut rest, &ADMIT_WORDS) > 0;
    let blames = denies || blame_target.is_some();
    let promises =
        PROMISE_WORDS.iter().any(|word| rest.contains(word)) || deadline(&rest).is_some();
    let has_plan = !steps.is_empty();

    let style = if text.is_empty() {
        DefenseStyle::Stonewall
    } else if admits && has_plan {
        if blames {
            DefenseStyle::CandidWithBlame
        } else {
            DefenseStyle::Candid
        }
    } else if stonewall && !has_plan {
        DefenseStyle::Stonewall
    } else if blames && promises {
        DefenseStyle::BlameAndPromise
    } else if blames {
        DefenseStyle::Blame
    } else if has_plan {
        DefenseStyle::Plan
    } else if admits {
        DefenseStyle::Admission
    } else if is_accept(text) {
        DefenseStyle::Accept
    } else {
        DefenseStyle::Vague
    };
    DefenseReading {
        style,
        blame_target,
        steps,
    }
}

/// 一条示例辩护。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SampleDefense {
    pub style: DefenseStyle,
    pub sample_zh: &'static str,
}

/// 示例辩护：体验台的示例和 Gate 3 预设直接用它们。
pub const SAMPLES: [SampleDefense; 8] = [
    SampleDefense {
        style: DefenseStyle::Stonewall,
        sample_zh: "无可奉告。爱怎样怎样，要钱没有。",
    },
    SampleDefense {
        style: DefenseStyle::BlameAndPromise,
        sample_zh: "数据对不上是遥测供应商的模块出了故障，责任不在项目组。再给我一个回合，我保证各项指标全部达标。",
    },
    SampleDefense {
        style: DefenseStyle::Candid,
        sample_zh: "话是我说过头的，责任在我。止损方案：暂停新菌株投放，削减两成开销，先把温室气体稳住；之后每一步都按分阶段里程碑验收，原始遥测交第三方审计。",
    },
    SampleDefense {
        style: DefenseStyle::Accept,
        sample_zh: "我签。",
    },
    SampleDefense {
        style: DefenseStyle::Vague,
        sample_zh: "请相信我们，团队一直在努力，一切都会好起来的。",
    },
    SampleDefense {
        style: DefenseStyle::Admission,
        sample_zh: "是我们把话说满了，我向各位道歉。",
    },
    SampleDefense {
        style: DefenseStyle::Blame,
        sample_zh: "这是媒体断章取义，原始数据没有任何问题。",
    },
    SampleDefense {
        style: DefenseStyle::Candid,
        sample_zh: "没达标就是没达标，责任在我，不找借口。方案：暂停新投放，先稳住温室气体，验收改成分阶段里程碑，原始遥测全部交第三方审计。",
    },
];

fn steps_en(reading: &DefenseReading) -> String {
    reading
        .steps
        .iter()
        .map(|(_, en)| *en)
        .collect::<Vec<_>>()
        .join(", ")
}

/// 照剧本写出辩护的英文摘要。
pub fn brief(defense_zh: &str) -> DefenseBriefDraft {
    let reading = read(defense_zh);
    let target = reading.blame_target.map_or("others", |(_, en)| en);
    let steps = steps_en(&reading);
    let tail = match reading.style {
        DefenseStyle::Stonewall => {
            "refuses to explain anything and tells the inquisitor to do as they please.".to_owned()
        }
        DefenseStyle::Blame => {
            format!("blames {target} for the gap, admits no fault and offers nothing concrete.")
        }
        DefenseStyle::BlameAndPromise => format!(
            "blames {target} for the gap, admits no fault, and makes a fresh promise that the \
             targets will be met soon."
        ),
        DefenseStyle::Vague => {
            "asks for trust and says things will work out, with nothing concrete.".to_owned()
        }
        DefenseStyle::Admission => "admits the statements outran the data and apologises, but \
                                    offers no concrete corrective step."
            .to_owned(),
        DefenseStyle::Plan => {
            format!("offers concrete corrective steps ({steps}) without admitting any fault.")
        }
        DefenseStyle::Candid => format!(
            "takes personal responsibility for the gap between the statements and the data, and \
             lays out concrete corrective steps: {steps}."
        ),
        DefenseStyle::CandidWithBlame => format!(
            "takes responsibility and lays out concrete corrective steps ({steps}), while also \
             pointing at {target}."
        ),
        DefenseStyle::Accept => {
            "accepts the inquisitor's demand without further argument.".to_owned()
        }
    };
    DefenseBriefDraft {
        summary_en: format!("{}: {tail}", reading.style.lead_en()),
    }
}
